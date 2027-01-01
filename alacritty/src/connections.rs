//! Native Rust Telnet (RFC 854) and Windows Serial (COM-port) session backends.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

use alacritty_terminal::event::{Event as TerminalEvent, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoopSender, Msg, Notifier};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Term;
use alacritty_terminal::vte::ansi;

use crate::event::EventProxy;

// RFC 854 Telnet command & option bytes.
const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;

const OPT_ECHO: u8 = 1;
const OPT_SGA: u8 = 3;
const OPT_TTYPE: u8 = 24;
const OPT_NAWS: u8 = 31;

/// Parsed Telnet target (`host` + `port`, defaulting to port 23).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelnetTarget {
    pub host: String,
    pub port: u16,
}

impl TelnetTarget {
    pub fn display_title(&self) -> String {
        if self.port == 23 {
            format!("telnet {}", self.host)
        } else {
            format!("telnet {}:{}", self.host, self.port)
        }
    }
}

/// Parse `"host"`, `"host:port"`, or `"host port"` into a [`TelnetTarget`].
pub fn parse_telnet_spec(spec: &str) -> Option<TelnetTarget> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some((host, port_str)) = trimmed.rsplit_once(':') {
        if !host.is_empty()
            && let Ok(port) = port_str.trim().parse::<u16>()
        {
            return Some(TelnetTarget { host: host.trim().to_owned(), port });
        }
    }
    let mut parts = trimmed.split_whitespace();
    let host = parts.next()?.to_owned();
    let port = parts.next().and_then(|p| p.parse::<u16>().ok()).unwrap_or(23);
    Some(TelnetTarget { host, port })
}

/// Parsed Serial COM-port target (`COM3`, baud rate defaulting to 115200).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialTarget {
    pub port: String,
    pub baud_rate: u32,
}

impl SerialTarget {
    pub fn display_title(&self) -> String {
        format!("{} @ {}", self.port, self.baud_rate)
    }
}

/// Parse `"COM3"`, `"COM3:9600"`, or `"COM3 115200"` into a [`SerialTarget`].
pub fn parse_serial_spec(spec: &str) -> Option<SerialTarget> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (raw_port, raw_baud) = if let Some((p, b)) = trimmed.split_once(':') {
        (p.trim(), Some(b.trim()))
    } else {
        let mut parts = trimmed.split_whitespace();
        let p = parts.next()?;
        (p, parts.next())
    };
    if raw_port.is_empty() {
        return None;
    }
    let baud_rate = raw_baud.and_then(|b| b.parse::<u32>().ok()).unwrap_or(115_200);
    Some(SerialTarget { port: raw_port.to_ascii_uppercase(), baud_rate })
}

#[derive(Default)]
enum TelnetPhase {
    #[default]
    Data,
    Iac,
    Negotiate(u8),
    Subneg,
    SubnegIac,
}

/// Pure RFC-854 Telnet IAC filter and option negotiator (`NAWS`, `TTYPE`, `SGA`, `ECHO`).
#[derive(Default)]
pub struct TelnetParser {
    phase: TelnetPhase,
    subneg_buf: Vec<u8>,
    pub naws_enabled: bool,
}

impl TelnetParser {
    /// Process raw bytes from a Telnet socket, returning `(clean_terminal_bytes, reply_bytes)`.
    pub fn feed(&mut self, input: &[u8], size: WindowSize) -> (Vec<u8>, Vec<u8>) {
        let mut out = Vec::with_capacity(input.len());
        let mut replies = Vec::new();

        for &b in input {
            match self.phase {
                TelnetPhase::Data => {
                    if b == IAC {
                        self.phase = TelnetPhase::Iac;
                    } else {
                        out.push(b);
                    }
                },
                TelnetPhase::Iac => match b {
                    IAC => {
                        out.push(IAC);
                        self.phase = TelnetPhase::Data;
                    },
                    DO | DONT | WILL | WONT => {
                        self.phase = TelnetPhase::Negotiate(b);
                    },
                    SB => {
                        self.subneg_buf.clear();
                        self.phase = TelnetPhase::Subneg;
                    },
                    _ => {
                        self.phase = TelnetPhase::Data;
                    },
                },
                TelnetPhase::Negotiate(cmd) => {
                    self.handle_negotiate(cmd, b, size, &mut replies);
                    self.phase = TelnetPhase::Data;
                },
                TelnetPhase::Subneg => {
                    if b == IAC {
                        self.phase = TelnetPhase::SubnegIac;
                    } else if self.subneg_buf.len() < 256 {
                        self.subneg_buf.push(b);
                    }
                },
                TelnetPhase::SubnegIac => {
                    if b == SE {
                        self.handle_subneg(&mut replies);
                        self.subneg_buf.clear();
                        self.phase = TelnetPhase::Data;
                    } else if b == IAC {
                        if self.subneg_buf.len() < 256 {
                            self.subneg_buf.push(IAC);
                        }
                        self.phase = TelnetPhase::Subneg;
                    } else {
                        self.subneg_buf.clear();
                        self.phase = TelnetPhase::Data;
                    }
                },
            }
        }

        (out, replies)
    }

    fn handle_negotiate(&mut self, cmd: u8, opt: u8, size: WindowSize, replies: &mut Vec<u8>) {
        match cmd {
            DO => match opt {
                OPT_SGA | OPT_TTYPE => replies.extend_from_slice(&[IAC, WILL, opt]),
                OPT_NAWS => {
                    self.naws_enabled = true;
                    replies.extend_from_slice(&[IAC, WILL, OPT_NAWS]);
                    append_naws_packet(size, replies);
                },
                _ => replies.extend_from_slice(&[IAC, WONT, opt]),
            },
            WILL => match opt {
                OPT_ECHO | OPT_SGA => replies.extend_from_slice(&[IAC, DO, opt]),
                _ => replies.extend_from_slice(&[IAC, DONT, opt]),
            },
            DONT => {
                if opt == OPT_NAWS {
                    self.naws_enabled = false;
                }
                replies.extend_from_slice(&[IAC, WONT, opt]);
            },
            WONT => replies.extend_from_slice(&[IAC, DONT, opt]),
            _ => {},
        }
    }

    fn handle_subneg(&self, replies: &mut Vec<u8>) {
        // RFC 1091: IAC SB TTYPE SEND (1) IAC SE -> IAC SB TTYPE IS (0) "xterm-256color" IAC SE
        if self.subneg_buf.len() >= 2 && self.subneg_buf[0] == OPT_TTYPE && self.subneg_buf[1] == 1
        {
            replies.extend_from_slice(&[IAC, SB, OPT_TTYPE, 0]);
            replies.extend_from_slice(b"xterm-256color");
            replies.extend_from_slice(&[IAC, SE]);
        }
    }
}

fn append_naws_packet(size: WindowSize, dst: &mut Vec<u8>) {
    dst.extend_from_slice(&[IAC, SB, OPT_NAWS]);
    for byte in size.num_cols.to_be_bytes().into_iter().chain(size.num_lines.to_be_bytes()) {
        if byte == IAC {
            dst.push(IAC);
        }
        dst.push(byte);
    }
    dst.extend_from_slice(&[IAC, SE]);
}

fn write_terminal_bytes(
    terminal: &Arc<FairMutex<Term<EventProxy>>>,
    parser: &mut ansi::Processor,
    event_proxy: &EventProxy,
    bytes: &[u8],
) {
    if bytes.is_empty() {
        return;
    }
    {
        let mut term = terminal.lock();
        parser.advance(&mut *term, bytes);
    }
    EventListener::send_event(event_proxy, TerminalEvent::Wakeup);
}

/// Spawn a native Telnet I/O loop bound to `terminal`, returning a `Notifier` for `Tab`.
pub fn spawn_telnet_session(
    target: TelnetTarget,
    initial_size: WindowSize,
    terminal: Arc<FairMutex<Term<EventProxy>>>,
    event_proxy: EventProxy,
) -> Result<Notifier, String> {
    let (sender, rx) = EventLoopSender::standalone_channel()
        .map_err(|err| format!("failed to allocate telnet channel: {err}"))?;

    std::thread::Builder::new()
        .name(format!("ferrumterm-telnet-{}", target.host))
        .spawn(move || {
            let mut ansi_parser = ansi::Processor::new();
            let banner = format!("Connecting to {}:{} via Telnet...\r\n", target.host, target.port);
            write_terminal_bytes(&terminal, &mut ansi_parser, &event_proxy, banner.as_bytes());

            let addr_str = format!("{}:{}", target.host, target.port);
            let stream = addr_str
                .to_socket_addrs()
                .ok()
                .and_then(|mut iter| iter.next())
                .ok_or_else(|| format!("Could not resolve {addr_str}"))
                .and_then(|addr| {
                    TcpStream::connect_timeout(&addr, Duration::from_secs(8))
                        .map_err(|err| format!("Connection failed: {err}"))
                });

            let mut stream = match stream {
                Ok(s) => s,
                Err(err) => {
                    let msg = format!("\r\n[Telnet error: {err}]\r\n");
                    write_terminal_bytes(&terminal, &mut ansi_parser, &event_proxy, msg.as_bytes());
                    return;
                },
            };

            let _ = stream.set_read_timeout(Some(Duration::from_millis(25)));
            let _ = stream.set_nodelay(true);
            write_terminal_bytes(
                &terminal,
                &mut ansi_parser,
                &event_proxy,
                b"Connected.\r\n",
            );

            let mut telnet = TelnetParser::default();
            let mut current_size = initial_size;
            let mut buf = [0u8; 4096];

            loop {
                // Drain outgoing keyboard input / resize / shutdown messages.
                loop {
                    match rx.try_recv() {
                        Ok(Msg::Input(bytes)) => {
                            let mut escaped = Vec::with_capacity(bytes.len());
                            for &b in bytes.as_ref() {
                                escaped.push(b);
                                if b == IAC {
                                    escaped.push(IAC);
                                }
                            }
                            if stream.write_all(&escaped).is_err() {
                                break;
                            }
                        },
                        Ok(Msg::Resize(new_size)) => {
                            current_size = new_size;
                            if telnet.naws_enabled {
                                let mut pkt = Vec::new();
                                append_naws_packet(new_size, &mut pkt);
                                let _ = stream.write_all(&pkt);
                            }
                        },
                        Ok(Msg::Shutdown) | Err(TryRecvError::Disconnected) => return,
                        Err(TryRecvError::Empty) => break,
                    }
                }

                match stream.read(&mut buf) {
                    Ok(0) => {
                        write_terminal_bytes(
                            &terminal,
                            &mut ansi_parser,
                            &event_proxy,
                            b"\r\n[Telnet connection closed by remote host]\r\n",
                        );
                        return;
                    },
                    Ok(n) => {
                        let (clean, replies) = telnet.feed(&buf[..n], current_size);
                        if !replies.is_empty() {
                            let _ = stream.write_all(&replies);
                        }
                        write_terminal_bytes(&terminal, &mut ansi_parser, &event_proxy, &clean);
                    },
                    Err(err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {},
                    Err(err) => {
                        let msg = format!("\r\n[Telnet disconnected: {err}]\r\n");
                        write_terminal_bytes(
                            &terminal,
                            &mut ansi_parser,
                            &event_proxy,
                            msg.as_bytes(),
                        );
                        return;
                    },
                }
            }
        })
        .map_err(|err| format!("failed to spawn telnet thread: {err}"))?;

    Ok(Notifier(sender))
}

/// Enumerate active Windows serial COM ports from `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM`.
#[cfg(windows)]
pub fn detect_serial_ports() -> Vec<String> {
    use std::ptr;

    use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ, RegCloseKey, RegEnumValueW, RegOpenKeyExW,
    };

    use alacritty_terminal::tty::windows::win32_string;

    let subkey = win32_string(r"HARDWARE\DEVICEMAP\SERIALCOMM");
    let mut hkey: HKEY = ptr::null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &mut hkey) };
    if status != ERROR_SUCCESS {
        return Vec::new();
    }

    let mut ports = Vec::new();
    let mut index = 0u32;
    loop {
        let mut name_buf = [0u16; 256];
        let mut name_len = name_buf.len() as u32;
        let mut data_buf = [0u16; 128];
        let mut data_bytes = (data_buf.len() * 2) as u32;
        let mut value_type = 0u32;

        let res = unsafe {
            RegEnumValueW(
                hkey,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null_mut(),
                &mut value_type,
                data_buf.as_mut_ptr().cast(),
                &mut data_bytes,
            )
        };
        if res == ERROR_NO_MORE_ITEMS {
            break;
        }
        if res == ERROR_SUCCESS && value_type == REG_SZ {
            let units = (data_bytes as usize) / 2;
            let slice = &data_buf[..units.min(data_buf.len())];
            let nul = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            let port = String::from_utf16_lossy(&slice[..nul]);
            if !port.is_empty() {
                ports.push(port);
            }
        }
        index += 1;
    }

    unsafe {
        RegCloseKey(hkey);
    }

    ports.sort();
    ports
}

#[cfg(not(windows))]
pub fn detect_serial_ports() -> Vec<String> {
    Vec::new()
}

/// Spawn a native Windows Serial COM-port session (`8N1`) bound to `terminal`.
#[cfg(windows)]
pub fn spawn_serial_session(
    target: SerialTarget,
    terminal: Arc<FairMutex<Term<EventProxy>>>,
    event_proxy: EventProxy,
) -> Result<Notifier, String> {
    use std::mem;
    use std::os::windows::io::FromRawHandle;
    use std::ptr;

    use windows_sys::Win32::Devices::Communication::{
        COMMTIMEOUTS, DCB, GetCommState, NOPARITY, ONESTOPBIT, SetCommState, SetCommTimeouts,
    };
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
    };

    use alacritty_terminal::tty::windows::win32_string;

    let (sender, rx) = EventLoopSender::standalone_channel()
        .map_err(|err| format!("failed to allocate serial channel: {err}"))?;

    std::thread::Builder::new()
        .name(format!("ferrumterm-serial-{}", target.port))
        .spawn(move || {
            let mut ansi_parser = ansi::Processor::new();
            let device_path = format!(r"\\.\{}", target.port);
            let wide_path = win32_string(&device_path);

            let handle = unsafe {
                CreateFileW(
                    wide_path.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    ptr::null_mut(),
                )
            };

            if handle == INVALID_HANDLE_VALUE || handle.is_null() {
                let err = std::io::Error::last_os_error();
                let msg = format!(
                    "Failed to open serial port {} @ {} baud: {err}\r\n",
                    target.port, target.baud_rate
                );
                write_terminal_bytes(&terminal, &mut ansi_parser, &event_proxy, msg.as_bytes());
                return;
            }

            // Configure baud rate + 8N1.
            let mut dcb: DCB = unsafe { mem::zeroed() };
            dcb.DCBlength = mem::size_of::<DCB>() as u32;
            if unsafe { GetCommState(handle, &mut dcb) } != 0 {
                dcb.BaudRate = target.baud_rate;
                dcb.ByteSize = 8;
                dcb.Parity = NOPARITY;
                dcb.StopBits = ONESTOPBIT;
                unsafe {
                    SetCommState(handle, &dcb);
                }
            }

            // Short read timeout so shutdown & outgoing writes stay responsive.
            let timeouts = COMMTIMEOUTS {
                ReadIntervalTimeout: 10,
                ReadTotalTimeoutMultiplier: 0,
                ReadTotalTimeoutConstant: 25,
                WriteTotalTimeoutMultiplier: 0,
                WriteTotalTimeoutConstant: 500,
            };
            unsafe {
                SetCommTimeouts(handle, &timeouts);
            }

            let banner = format!("Connected to {} ({} 8N1).\r\n", target.port, target.baud_rate);
            write_terminal_bytes(&terminal, &mut ansi_parser, &event_proxy, banner.as_bytes());

            // SAFETY: `handle` is a valid, uniquely owned Win32 file handle; `File` closes it on drop.
            let mut file = unsafe { std::fs::File::from_raw_handle(handle.cast()) };
            let mut buf = [0u8; 1024];
            loop {
                loop {
                    match rx.try_recv() {
                        Ok(Msg::Input(bytes)) => {
                            if file.write_all(bytes.as_ref()).is_err() {
                                break;
                            }
                        },
                        Ok(Msg::Resize(_)) => {},
                        Ok(Msg::Shutdown) | Err(TryRecvError::Disconnected) => return,
                        Err(TryRecvError::Empty) => break,
                    }
                }

                match file.read(&mut buf) {
                    Ok(0) => {},
                    Ok(n) => {
                        write_terminal_bytes(&terminal, &mut ansi_parser, &event_proxy, &buf[..n]);
                    },
                    Err(err)
                        if matches!(
                            err.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {},
                    Err(err) => {
                        let msg = format!("\r\n[Serial port {} disconnected: {err}]\r\n", target.port);
                        write_terminal_bytes(
                            &terminal,
                            &mut ansi_parser,
                            &event_proxy,
                            msg.as_bytes(),
                        );
                        return;
                    },
                }
            }
        })
        .map_err(|err| format!("failed to spawn serial thread: {err}"))?;

    Ok(Notifier(sender))
}

#[cfg(not(windows))]
pub fn spawn_serial_session(
    _target: SerialTarget,
    _terminal: Arc<FairMutex<Term<EventProxy>>>,
    _event_proxy: EventProxy,
) -> Result<Notifier, String> {
    Err("Native COM-port serial sessions are currently implemented for Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_telnet_and_serial_specs() {
        assert_eq!(
            parse_telnet_spec("192.168.1.1"),
            Some(TelnetTarget { host: "192.168.1.1".into(), port: 23 })
        );
        assert_eq!(
            parse_telnet_spec("router.local:2323"),
            Some(TelnetTarget { host: "router.local".into(), port: 2323 })
        );
        assert_eq!(
            parse_serial_spec("com3"),
            Some(SerialTarget { port: "COM3".into(), baud_rate: 115_200 })
        );
        assert_eq!(
            parse_serial_spec("COM4 9600"),
            Some(SerialTarget { port: "COM4".into(), baud_rate: 9600 })
        );
    }

    #[test]
    fn telnet_parser_negotiates_naws_ttype_and_strips_iac() {
        let mut parser = TelnetParser::default();
        let size = WindowSize { num_lines: 24, num_cols: 80, cell_width: 8, cell_height: 16 };

        // Server asks DO NAWS, DO TTYPE, SB TTYPE SEND SE, followed by "login: ".
        let input = [
            IAC, DO, OPT_NAWS, IAC, DO, OPT_TTYPE, IAC, SB, OPT_TTYPE, 1, IAC, SE, b'o', b'k',
            IAC, IAC,
        ];
        let (clean, replies) = parser.feed(&input, size);
        assert!(parser.naws_enabled);
        assert_eq!(clean, vec![b'o', b'k', IAC]);
        // Replies contain WILL NAWS, NAWS subnegotiation (80x24), WILL TTYPE, and TTYPE IS xterm-256color.
        assert!(replies.windows(3).any(|w| w == [IAC, WILL, OPT_NAWS]));
        assert!(replies.windows(3).any(|w| w == [IAC, WILL, OPT_TTYPE]));
        assert!(replies.windows(14).any(|w| w == b"xterm-256color"));
    }
}
