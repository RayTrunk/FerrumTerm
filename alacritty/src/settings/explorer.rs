#[cfg(any(windows, test))]
use std::path::Path;

/// Returns `true` on platforms that support Windows Explorer context menu integration.
pub fn is_explorer_menu_supported() -> bool {
    cfg!(windows)
}

/// Formats the Explorer `command` registry value for launching FerrumTerm in a folder.
#[cfg(any(windows, test))]
pub fn format_launch_command(exe_path: &Path) -> String {
    format!("\"{}\" --working-directory \"%V\\.\"", exe_path.display())
}

/// Formats the Explorer `Icon` registry value for the FerrumTerm executable.
#[cfg(any(windows, test))]
pub fn format_icon_value(exe_path: &Path) -> String {
    format!("{},0", exe_path.display())
}

/// Returns `true` if the per-user Explorer context menu entry is currently registered.
pub fn is_explorer_context_menu_enabled() -> bool {
    #[cfg(windows)]
    {
        win::is_enabled()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Registers or unregisters the per-user Windows Explorer context menu entries under `HKCU`.
pub fn set_explorer_context_menu_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::set_enabled(enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Explorer context menu is only supported on Windows".to_string())
    }
}

#[cfg(windows)]
mod win {
    use std::mem;
    use std::ptr;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegSetValueExW,
    };

    use alacritty_terminal::tty::windows::win32_string;

    const EXPLORER_BG_KEY: &str = r"Software\Classes\Directory\Background\shell\FerrumTerm";
    const EXPLORER_DIR_KEY: &str = r"Software\Classes\Directory\shell\FerrumTerm";
    const MENU_LABEL: &str = "In FerrumTerm öffnen";

    struct RegKeyGuard(HKEY);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    RegCloseKey(self.0);
                }
            }
        }
    }

    pub(super) fn is_enabled() -> bool {
        let wide_subkey = win32_string(EXPLORER_BG_KEY);
        let mut hkey: HKEY = ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, wide_subkey.as_ptr(), 0, KEY_READ, &mut hkey)
        };
        if status == ERROR_SUCCESS {
            let _guard = RegKeyGuard(hkey);
            true
        } else {
            false
        }
    }

    pub(super) fn set_enabled(enabled: bool) -> Result<(), String> {
        if enabled {
            let exe_path = std::env::current_exe()
                .map_err(|err| format!("Failed to resolve current executable path: {err}"))?;
            let icon = super::format_icon_value(&exe_path);
            let command = super::format_launch_command(&exe_path);

            install_shell_entry(EXPLORER_BG_KEY, &icon, &command)?;
            install_shell_entry(EXPLORER_DIR_KEY, &icon, &command)?;
        } else {
            remove_shell_entry(EXPLORER_BG_KEY)?;
            remove_shell_entry(EXPLORER_DIR_KEY)?;
        }

        Ok(())
    }

    fn create_reg_key(subkey: &str) -> Result<RegKeyGuard, String> {
        let wide_subkey = win32_string(subkey);
        let mut hkey: HKEY = ptr::null_mut();
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide_subkey.as_ptr(),
                0,
                ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                ptr::null(),
                &mut hkey,
                ptr::null_mut(),
            )
        };

        if status == ERROR_SUCCESS {
            Ok(RegKeyGuard(hkey))
        } else {
            Err(format!("RegCreateKeyExW failed for '{subkey}' with error {status}"))
        }
    }

    fn write_reg_sz(hkey: HKEY, value_name: Option<&str>, value: &str) -> Result<(), String> {
        let wide_name = value_name.map(win32_string);
        let name_ptr = wide_name.as_ref().map_or(ptr::null(), |wide| wide.as_ptr());
        let wide_value = win32_string(value);
        let byte_len = u32::try_from(wide_value.len() * mem::size_of::<u16>())
            .map_err(|_| "Registry string exceeds u32 byte length".to_string())?;

        let status = unsafe {
            RegSetValueExW(hkey, name_ptr, 0, REG_SZ, wide_value.as_ptr().cast::<u8>(), byte_len)
        };

        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("RegSetValueExW failed with error {status}"))
        }
    }

    fn install_shell_entry(subkey: &str, icon: &str, command: &str) -> Result<(), String> {
        let key = create_reg_key(subkey)?;
        write_reg_sz(key.0, None, MENU_LABEL)?;
        write_reg_sz(key.0, Some("Icon"), icon)?;

        let command_subkey = format!(r"{subkey}\command");
        let command_key = create_reg_key(&command_subkey)?;
        write_reg_sz(command_key.0, None, command)?;

        Ok(())
    }

    fn remove_shell_entry(subkey: &str) -> Result<(), String> {
        let wide_subkey = win32_string(subkey);
        let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide_subkey.as_ptr()) };

        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("RegDeleteTreeW failed for '{subkey}' with error {status}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn format_launch_command_quotes_exe_and_working_dir() {
        let exe = Path::new(r"C:\Program Files\FerrumTerm\ferrumterm.exe");
        assert_eq!(
            format_launch_command(exe),
            r#""C:\Program Files\FerrumTerm\ferrumterm.exe" --working-directory "%V\.""#,
        );
    }

    #[test]
    fn format_icon_value_appends_zero_index() {
        let exe = Path::new(r"C:\Program Files\FerrumTerm\ferrumterm.exe");
        assert_eq!(format_icon_value(exe), r"C:\Program Files\FerrumTerm\ferrumterm.exe,0");
    }

    #[test]
    fn is_explorer_menu_supported_matches_platform() {
        assert_eq!(is_explorer_menu_supported(), cfg!(windows));
    }
}
