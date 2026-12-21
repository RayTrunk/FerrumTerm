//! Native desktop notification dispatch for OSC 9 / OSC 777 terminal notifications.

/// MessageBuffer target used when echoing desktop notifications as a transient in-app banner.
pub const LOG_TARGET_NOTIFICATION: &str = "ferrumterm_notification";

/// Show a native Windows desktop notification (Action Center / balloon via `Shell_NotifyIconW`)
/// on a detached background thread so the GPU/event loop never blocks.
#[cfg(windows)]
pub fn show_desktop_notification(title: String, body: String) {
    std::thread::Builder::new()
        .name("ferrumterm-notify".into())
        .spawn(move || {
            dispatch_win32_notification(&title, &body);
        })
        .ok();
}

#[cfg(windows)]
fn dispatch_win32_notification(title: &str, body: &str) {
    use std::mem;
    use std::ptr;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};

    static NEXT_UID: AtomicU32 = AtomicU32::new(1);
    let uid = NEXT_UID.fetch_add(1, Ordering::Relaxed);

    let mut nid: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    nid.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = ptr::null_mut();
    nid.uID = uid;
    nid.uFlags = NIF_INFO | NIF_ICON | NIF_TIP;
    nid.dwInfoFlags = NIIF_INFO;
    nid.hIcon = unsafe { LoadIconW(ptr::null_mut(), IDI_APPLICATION) };

    copy_utf16_truncated("FerrumTerm", &mut nid.szTip);
    copy_utf16_truncated(title, &mut nid.szInfoTitle);
    copy_utf16_truncated(body, &mut nid.szInfo);

    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid) };
    if added != 0 {
        // Brief pause so Windows Explorer hands the toast off to Action Center before cleanup.
        std::thread::sleep(Duration::from_millis(250));
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &nid);
        }
    }
}

#[cfg(any(windows, test))]
fn copy_utf16_truncated(text: &str, dst: &mut [u16]) {
    if dst.is_empty() {
        return;
    }
    let max_units = dst.len() - 1;
    let mut written = 0;
    for unit in text.encode_utf16().take(max_units) {
        dst[written] = unit;
        written += 1;
    }
    dst[written] = 0;
}

/// No-op on non-Windows platforms.
#[cfg(not(windows))]
pub fn show_desktop_notification(_title: String, _body: String) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_utf16_truncated_nul_terminates_and_clamps() {
        let mut buf = [0xFFFFu16; 5];
        copy_utf16_truncated("FerrumTerm", &mut buf);
        assert_eq!(buf[4], 0);
        assert_eq!(String::from_utf16_lossy(&buf[..4]), "Ferr");
    }
}
