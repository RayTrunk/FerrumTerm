//! Hybrid SSH session close detection (Windows process-tree monitor + OpenSSH output fallback).

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

use crate::message_bar::MessageType;
use crate::tabs::TabId;

/// MessageBuffer target used for SSH session close notifications.
pub const LOG_TARGET_SSH: &str = "ferrumterm_ssh";

/// Interval for polling per-tab SSH child processes and WSL/nested SSH output.
pub const SSH_POLL_INTERVAL: Duration = Duration::from_millis(750);

/// Auto-dismiss duration for subtle normal-exit SSH info banners.
pub const SSH_INFO_DISMISS_DURATION: Duration = Duration::from_secs(4);

/// Deduplication window preventing process-exit and output-line detection from firing twice.
pub const SSH_DEDUP_WINDOW: Duration = Duration::from_secs(2);

/// Classification of how an SSH session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshCloseReason {
    NormalExit,
    UnexpectedDisconnect { exit_code: Option<u32>, detail: Option<String> },
}

/// Event emitted when a tab's SSH session finishes or disconnects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshSessionClosed {
    pub tab_id: TabId,
    pub host: Option<String>,
    pub reason: SshCloseReason,
}

/// Entry parsed from `~/.ssh/config` for quick-connect pickers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHostEntry {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
}

impl SshHostEntry {
    /// Human-readable display label (e.g. `prod (root@10.0.0.5)` or `prod`).
    pub fn display_label(&self) -> String {
        match (&self.user, &self.hostname) {
            (Some(u), Some(h)) => format!("{} ({u}@{h})", self.alias),
            (None, Some(h)) if h != &self.alias => format!("{} ({h})", self.alias),
            _ => self.alias.clone(),
        }
    }
}

/// Parse concrete `Host` entries from an OpenSSH config file, skipping wildcard patterns.
pub fn parse_ssh_config_hosts(contents: &str) -> Vec<SshHostEntry> {
    let mut entries: Vec<SshHostEntry> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut current_indices: Vec<usize> = Vec::new();

    for raw_line in contents.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }

        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };

        if keyword.eq_ignore_ascii_case("host") {
            current_indices.clear();
            for token in parts {
                if token.contains('*') || token.contains('?') || token.starts_with('!') {
                    continue;
                }
                if seen.insert(token.to_lowercase()) {
                    let idx = entries.len();
                    entries.push(SshHostEntry {
                        alias: token.to_owned(),
                        hostname: None,
                        user: None,
                    });
                    current_indices.push(idx);
                }
            }
        } else if keyword.eq_ignore_ascii_case("hostname") {
            if let Some(val) = parts.next() {
                for &idx in &current_indices {
                    if entries[idx].hostname.is_none() {
                        entries[idx].hostname = Some(val.to_owned());
                    }
                }
            }
        } else if keyword.eq_ignore_ascii_case("user") {
            if let Some(val) = parts.next() {
                for &idx in &current_indices {
                    if entries[idx].user.is_none() {
                        entries[idx].user = Some(val.to_owned());
                    }
                }
            }
        }
    }

    entries
}

/// Load concrete `Host` entries from the user's `~/.ssh/config` if readable.
pub fn load_ssh_config_hosts() -> Vec<SshHostEntry> {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    let Some(home) = home else {
        return Vec::new();
    };
    let path = home.join(".ssh").join("config");
    match std::fs::read_to_string(path) {
        Ok(contents) => parse_ssh_config_hosts(&contents),
        Err(_) => Vec::new(),
    }
}

/// Minimal process entry from a system process snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessEntry {
    pub pid: u32,
    pub parent_pid: u32,
    pub exe_name: String,
}

/// RAII wrapper around a Win32 process `HANDLE` opened for exit-code inspection.
#[cfg(windows)]
pub struct OwnedProcessHandle {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl OwnedProcessHandle {
    /// Open a limited-information handle to `pid` so `GetExitCodeProcess` succeeds even after exit.
    pub fn open(pid: u32) -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            log::debug!("OpenProcess failed for SSH pid {pid}");
            None
        } else {
            Some(Self { handle })
        }
    }

    /// Return the process exit code if it has terminated, or `None` if still active / unavailable.
    pub fn exit_code(&self) -> Option<u32> {
        use windows_sys::Win32::Foundation::STILL_ACTIVE;
        use windows_sys::Win32::System::Threading::GetExitCodeProcess;

        let mut code = 0u32;
        let ok = unsafe { GetExitCodeProcess(self.handle, &mut code) };
        if ok == 0 || code == STILL_ACTIVE as u32 { None } else { Some(code) }
    }
}

#[cfg(windows)]
impl Drop for OwnedProcessHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;

        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

/// Per-tab SSH tracking state.
#[derive(Default)]
pub struct SshTabState {
    pub active_ssh_pid: Option<u32>,
    #[cfg(windows)]
    active_ssh_handle: Option<OwnedProcessHandle>,
    pub pre_ssh_title: Option<String>,
    last_notice_at: Option<Instant>,
    last_scanned_line_hash: Option<u64>,
}

impl SshTabState {
    /// Return `true` when another notice was emitted within `SSH_DEDUP_WINDOW`.
    pub fn should_suppress_dedup(&self, now: Instant) -> bool {
        self.last_notice_at
            .is_some_and(|prev| now.saturating_duration_since(prev) < SSH_DEDUP_WINDOW)
    }

    /// Record that an SSH close notice was emitted at `now`.
    pub fn record_notice(&mut self, now: Instant) {
        self.last_notice_at = Some(now);
    }
}

/// Strip ANSI CSI and OSC escape sequences from `input`.
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    // Consume CSI parameter/intermediate bytes until final byte 0x40..=0x7E.
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                },
                Some(']') => {
                    chars.next();
                    // Consume OSC until BEL (\x07) or ST (\x1b\\).
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                },
                _ => {},
            }
        } else {
            out.push(ch);
        }
    }

    out
}

/// Match strict OpenSSH line-start disconnect/close messages.
///
/// Rejects arbitrary substrings inside timestamped logs or `grep` output to avoid false positives.
pub fn match_ssh_disconnect_line(raw_line: &str) -> Option<(Option<String>, SshCloseReason)> {
    let cleaned = strip_ansi(raw_line);
    let line = cleaned.trim();
    if line.is_empty() {
        return None;
    }

    // 1. "Connection to <host> closed by remote host."
    if let Some(rest) = line.strip_prefix("Connection to ") {
        if let Some(host) = rest.strip_suffix(" closed by remote host.") {
            let host = host.trim();
            if is_valid_host_token(host) {
                return Some((
                    Some(host.to_owned()),
                    SshCloseReason::UnexpectedDisconnect {
                        exit_code: None,
                        detail: Some("Connection closed by remote host".to_owned()),
                    },
                ));
            }
        }

        // 2. "Connection to <host> closed."
        if let Some(host) = rest.strip_suffix(" closed.") {
            let host = host.trim();
            if is_valid_host_token(host) {
                return Some((Some(host.to_owned()), SshCloseReason::NormalExit));
            }
        }
    }

    // 3. "client_loop: send disconnect: <reason>"
    if let Some(detail) = line.strip_prefix("client_loop: send disconnect:") {
        let detail = detail.trim();
        return Some((
            None,
            SshCloseReason::UnexpectedDisconnect {
                exit_code: None,
                detail: (!detail.is_empty()).then(|| detail.to_owned()),
            },
        ));
    }

    // 4. "Read from remote host <host>: <reason>"
    if let Some(rest) = line.strip_prefix("Read from remote host ") {
        if let Some((host, detail)) = rest.split_once(':') {
            let host = host.trim();
            let detail = detail.trim();
            if is_valid_host_token(host) {
                return Some((
                    Some(host.to_owned()),
                    SshCloseReason::UnexpectedDisconnect {
                        exit_code: None,
                        detail: (!detail.is_empty()).then(|| detail.to_owned()),
                    },
                ));
            }
        }
    }

    // 5. "packet_write_wait: Connection to <host> port <port>: <reason>"
    if let Some(rest) = line.strip_prefix("packet_write_wait: Connection to ") {
        if let Some((host_part, detail)) = rest.split_once(':') {
            let host = host_part.split_whitespace().next().unwrap_or("").trim();
            let detail = detail.trim();
            if is_valid_host_token(host) {
                return Some((
                    Some(host.to_owned()),
                    SshCloseReason::UnexpectedDisconnect {
                        exit_code: None,
                        detail: (!detail.is_empty()).then(|| detail.to_owned()),
                    },
                ));
            }
        }
    }

    // 6. "ssh: connect to host <host> port <port>: <reason>"
    if let Some(rest) = line.strip_prefix("ssh: connect to host ") {
        if let Some((host_part, detail)) = rest.split_once(':') {
            let host = host_part.split_whitespace().next().unwrap_or("").trim();
            let detail = detail.trim();
            if is_valid_host_token(host) {
                return Some((
                    Some(host.to_owned()),
                    SshCloseReason::UnexpectedDisconnect {
                        exit_code: None,
                        detail: (!detail.is_empty()).then(|| detail.to_owned()),
                    },
                ));
            }
        }
    }

    None
}

fn is_valid_host_token(host: &str) -> bool {
    !host.is_empty() && !host.chars().any(char::is_whitespace)
}

fn is_ssh_executable(exe_name: &str) -> bool {
    exe_name.eq_ignore_ascii_case("ssh.exe") || exe_name.eq_ignore_ascii_case("sftp.exe")
}

/// Find any descendant `ssh.exe` or `sftp.exe` process under `root_pid` using cycle-safe BFS.
pub fn find_ssh_descendant(root_pid: u32, entries: &[ProcessEntry]) -> Option<u32> {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    visited.insert(root_pid);
    queue.push_back(root_pid);

    while let Some(parent) = queue.pop_front() {
        for entry in entries {
            if entry.parent_pid != parent || !visited.insert(entry.pid) {
                continue;
            }
            if is_ssh_executable(&entry.exe_name) {
                return Some(entry.pid);
            }
            queue.push_back(entry.pid);
        }
    }

    None
}

/// Format a user-facing banner message and severity for an `SshSessionClosed` event.
pub fn format_ssh_notice(
    event: &SshSessionClosed,
    background_tab_title: Option<&str>,
) -> (String, MessageType) {
    match &event.reason {
        SshCloseReason::NormalExit => {
            let mut text = String::from("SSH session closed");
            if let Some(host) = &event.host {
                text.push_str(&format!(" ({host})"));
            }
            if let Some(tab_title) = background_tab_title {
                text.push_str(&format!(" [Tab: {tab_title}]"));
            }
            (text, MessageType::Info)
        },
        SshCloseReason::UnexpectedDisconnect { exit_code, detail } => {
            let mut text = String::from("SSH disconnected");
            if let Some(host) = &event.host {
                text.push_str(&format!(" ({host})"));
            }
            if let Some(tab_title) = background_tab_title {
                text.push_str(&format!(" [Tab: {tab_title}]"));
            }
            if let Some(detail) = detail {
                text.push_str(&format!(": {detail}"));
            }
            if let Some(code) = exit_code {
                text.push_str(&format!(" [exit {code}]"));
            }
            (text, MessageType::Warning)
        },
    }
}

fn hash_line(line: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    line.hash(&mut hasher);
    hasher.finish()
}

/// Scan recent terminal lines (bottom-most first) for an OpenSSH close/disconnect line.
///
/// Used as a fallback for WSL / nested SSH sessions where Win32 cannot see remote/Linux PIDs.
pub fn check_tab_ssh_output_lines(
    tab_id: TabId,
    state: &mut SshTabState,
    recent_lines: &[String],
    now: Instant,
) -> Option<SshSessionClosed> {
    if state.should_suppress_dedup(now) {
        return None;
    }

    for line in recent_lines {
        if let Some((host, reason)) = match_ssh_disconnect_line(line) {
            let line_hash = hash_line(line);
            if state.last_scanned_line_hash == Some(line_hash) {
                return None;
            }
            state.last_scanned_line_hash = Some(line_hash);
            state.record_notice(now);
            return Some(SshSessionClosed { tab_id, host, reason });
        }
    }

    None
}

/// Capture a Win32 Toolhelp32 snapshot of running processes.
#[cfg(windows)]
pub fn snapshot_processes() -> Option<Vec<ProcessEntry>> {
    use std::mem;

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        log::debug!("CreateToolhelp32Snapshot failed");
        return None;
    }

    let mut entries = Vec::with_capacity(128);
    let mut entry: PROCESSENTRY32W = unsafe { mem::zeroed() };
    entry.dwSize = mem::size_of::<PROCESSENTRY32W>() as u32;

    let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) };
    while ok != 0 {
        let nul_pos =
            entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        let exe_name = String::from_utf16_lossy(&entry.szExeFile[..nul_pos]);
        entries.push(ProcessEntry {
            pid: entry.th32ProcessID,
            parent_pid: entry.th32ParentProcessID,
            exe_name,
        });
        ok = unsafe { Process32NextW(snapshot, &mut entry) };
    }

    unsafe {
        CloseHandle(snapshot);
    }

    Some(entries)
}

/// Poll a single tab's Windows process tree for `ssh.exe`/`sftp.exe` start and exit.
#[cfg(windows)]
pub fn poll_tab_ssh_process<F>(
    tab_id: TabId,
    shell_pid: u32,
    current_title: &str,
    state: &mut SshTabState,
    entries: &[ProcessEntry],
    read_recent_lines: F,
    now: Instant,
) -> Option<SshSessionClosed>
where
    F: FnOnce() -> Vec<String>,
{
    if let Some(tracked_pid) = state.active_ssh_pid {
        let still_in_snapshot = entries.iter().any(|e| e.pid == tracked_pid);
        if still_in_snapshot {
            return None;
        }

        // Tracked SSH process has exited.
        let exit_code = state.active_ssh_handle.as_ref().and_then(OwnedProcessHandle::exit_code);
        state.active_ssh_pid = None;
        state.active_ssh_handle = None;

        if state.should_suppress_dedup(now) {
            return None;
        }

        // Inspect recent terminal lines to enrich host/detail if OpenSSH printed a close message.
        let recent_lines = read_recent_lines();
        let mut matched_host = None;
        let mut matched_reason = None;
        for line in &recent_lines {
            if let Some((host, reason)) = match_ssh_disconnect_line(line) {
                state.last_scanned_line_hash = Some(hash_line(line));
                matched_host = host;
                matched_reason = Some(reason);
                break;
            }
        }

        let reason = match (exit_code, matched_reason) {
            (Some(0), Some(SshCloseReason::UnexpectedDisconnect { detail, .. })) => {
                SshCloseReason::UnexpectedDisconnect { exit_code: Some(0), detail }
            },
            (Some(0), _) => SshCloseReason::NormalExit,
            (Some(code), Some(SshCloseReason::UnexpectedDisconnect { detail, .. })) => {
                SshCloseReason::UnexpectedDisconnect { exit_code: Some(code), detail }
            },
            (Some(code), _) => {
                SshCloseReason::UnexpectedDisconnect { exit_code: Some(code), detail: None }
            },
            (None, Some(reason)) => reason,
            (None, None) => SshCloseReason::NormalExit,
        };

        state.record_notice(now);
        return Some(SshSessionClosed { tab_id, host: matched_host, reason });
    }

    // No SSH currently tracked: check whether a descendant ssh.exe/sftp.exe has appeared.
    if let Some(ssh_pid) = find_ssh_descendant(shell_pid, entries) {
        state.active_ssh_pid = Some(ssh_pid);
        state.active_ssh_handle = OwnedProcessHandle::open(ssh_pid);
        state.pre_ssh_title = Some(current_title.to_owned());
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_normal_ssh_close() {
        let (host, reason) = match_ssh_disconnect_line("Connection to prod.example.com closed.")
            .expect("should match normal close");
        assert_eq!(host.as_deref(), Some("prod.example.com"));
        assert_eq!(reason, SshCloseReason::NormalExit);
    }

    #[test]
    fn match_remote_host_disconnect() {
        let (host, reason) =
            match_ssh_disconnect_line("Connection to 10.0.0.5 closed by remote host.")
                .expect("should match remote close");
        assert_eq!(host.as_deref(), Some("10.0.0.5"));
        assert_eq!(
            reason,
            SshCloseReason::UnexpectedDisconnect {
                exit_code: None,
                detail: Some("Connection closed by remote host".into()),
            }
        );
    }

    #[test]
    fn match_broken_pipe_and_reset_and_connect_error() {
        let (host, reason) =
            match_ssh_disconnect_line("client_loop: send disconnect: Broken pipe").unwrap();
        assert_eq!(host, None);
        assert_eq!(
            reason,
            SshCloseReason::UnexpectedDisconnect {
                exit_code: None,
                detail: Some("Broken pipe".into()),
            }
        );

        let (host, reason) =
            match_ssh_disconnect_line("Read from remote host db.internal: Connection reset by peer")
                .unwrap();
        assert_eq!(host.as_deref(), Some("db.internal"));
        assert_eq!(
            reason,
            SshCloseReason::UnexpectedDisconnect {
                exit_code: None,
                detail: Some("Connection reset by peer".into()),
            }
        );

        let (host, reason) = match_ssh_disconnect_line(
            "packet_write_wait: Connection to 192.168.1.2 port 22: Broken pipe",
        )
        .unwrap();
        assert_eq!(host.as_deref(), Some("192.168.1.2"));
        assert_eq!(
            reason,
            SshCloseReason::UnexpectedDisconnect {
                exit_code: None,
                detail: Some("Broken pipe".into()),
            }
        );

        let (host, reason) = match_ssh_disconnect_line(
            "ssh: connect to host bastion.local port 22: Connection timed out",
        )
        .unwrap();
        assert_eq!(host.as_deref(), Some("bastion.local"));
        assert_eq!(
            reason,
            SshCloseReason::UnexpectedDisconnect {
                exit_code: None,
                detail: Some("Connection timed out".into()),
            }
        );
    }

    #[test]
    fn match_strips_ansi_and_rejects_false_positives() {
        let ansi = "\x1b[31mConnection to web01 closed by remote host.\x1b[0m";
        assert!(match_ssh_disconnect_line(ansi).is_some());

        // Timestamped log lines or grep output must NOT trigger.
        assert!(
            match_ssh_disconnect_line(
                "2026-12-17 12:00:00 INFO Connection to web01 closed by remote host."
            )
            .is_none()
        );
        assert!(
            match_ssh_disconnect_line("app.log:42:client_loop: send disconnect: Broken pipe")
                .is_none()
        );
        assert!(match_ssh_disconnect_line("   ").is_none());
    }

    #[test]
    fn find_ssh_descendant_handles_direct_nested_case_and_cycles() {
        let entries = vec![
            ProcessEntry { pid: 100, parent_pid: 1, exe_name: "pwsh.exe".into() },
            ProcessEntry { pid: 200, parent_pid: 100, exe_name: "cmd.exe".into() },
            ProcessEntry { pid: 300, parent_pid: 200, exe_name: "SSH.EXE".into() },
            ProcessEntry { pid: 400, parent_pid: 1, exe_name: "powershell.exe".into() },
            ProcessEntry { pid: 401, parent_pid: 400, exe_name: "sftp.exe".into() },
            // Cycle edge back to root.
            ProcessEntry { pid: 100, parent_pid: 300, exe_name: "pwsh.exe".into() },
        ];

        assert_eq!(find_ssh_descendant(100, &entries), Some(300));
        assert_eq!(find_ssh_descendant(400, &entries), Some(401));
        assert_eq!(find_ssh_descendant(999, &entries), None);
    }

    #[test]
    fn dedup_and_static_line_hash_prevent_duplicate_notices() {
        let mut state = SshTabState::default();
        let t0 = Instant::now();
        let lines = vec!["Connection to prod closed by remote host.".to_owned()];

        let first = check_tab_ssh_output_lines(TabId(1), &mut state, &lines, t0);
        assert!(first.is_some());

        // Within dedup window -> suppressed.
        let second =
            check_tab_ssh_output_lines(TabId(1), &mut state, &lines, t0 + Duration::from_secs(1));
        assert!(second.is_none());

        // After dedup window, same static line on screen -> still suppressed by hash.
        let third =
            check_tab_ssh_output_lines(TabId(1), &mut state, &lines, t0 + Duration::from_secs(5));
        assert!(third.is_none());

        // New distinct line after dedup window -> fires.
        let new_lines = vec!["Connection to staging closed.".to_owned()];
        let fourth = check_tab_ssh_output_lines(
            TabId(1),
            &mut state,
            &new_lines,
            t0 + Duration::from_secs(5),
        );
        assert!(fourth.is_some());
    }

    #[test]
    fn format_ssh_notice_formats_normal_and_unexpected_banners() {
        let normal = SshSessionClosed {
            tab_id: TabId(1),
            host: Some("prod".into()),
            reason: SshCloseReason::NormalExit,
        };
        assert_eq!(
            format_ssh_notice(&normal, None),
            ("SSH session closed (prod)".into(), MessageType::Info)
        );

        let unexpected = SshSessionClosed {
            tab_id: TabId(2),
            host: Some("db01".into()),
            reason: SshCloseReason::UnexpectedDisconnect {
                exit_code: Some(255),
                detail: Some("Broken pipe".into()),
            },
        };
        assert_eq!(
            format_ssh_notice(&unexpected, Some("DB Tab")),
            (
                "SSH disconnected (db01) [Tab: DB Tab]: Broken pipe [exit 255]".into(),
                MessageType::Warning,
            )
        );
    }

    #[test]
    fn parse_ssh_config_hosts_extracts_concrete_aliases_and_skips_wildcards() {
        let cfg = r#"
            # Global defaults
            Host *
                ServerAliveInterval 60

            Host prod-web
                HostName 10.0.0.10
                User deploy

            Host bastion *.internal !blocked
                HostName bastion.example.com
        "#;
        let hosts = parse_ssh_config_hosts(cfg);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "prod-web");
        assert_eq!(hosts[0].display_label(), "prod-web (deploy@10.0.0.10)");
        assert_eq!(hosts[1].alias, "bastion");
        assert_eq!(hosts[1].display_label(), "bastion (bastion.example.com)");
    }
}
