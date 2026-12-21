#[cfg(any(windows, test))]
use std::fs;
#[cfg(any(windows, test))]
use std::io;
#[cfg(any(windows, test))]
use std::path::{Path, PathBuf};

/// Bundled font families installed by FerrumTerm on startup.
pub const BUNDLED_FONT_FAMILIES: &[&str] = &[
    "JetBrains Mono",
    "Cascadia Mono",
    "Fira Code",
    "IBM Plex Mono",
    "Hack",
    "Source Code Pro",
    "Geist Mono",
    "Inconsolata",
];

#[cfg(any(windows, test))]
struct BundledFont {
    file_name: &'static str,
    display_name: &'static str,
    bytes: &'static [u8],
}

#[cfg(any(windows, test))]
const BUNDLED_FONTS: &[BundledFont] = &[
    BundledFont {
        file_name: "JetBrainsMono-Regular.ttf",
        display_name: "JetBrains Mono (TrueType)",
        bytes: include_bytes!("../res/fonts/JetBrainsMono-Regular.ttf"),
    },
    BundledFont {
        file_name: "JetBrainsMono-Bold.ttf",
        display_name: "JetBrains Mono Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/JetBrainsMono-Bold.ttf"),
    },
    BundledFont {
        file_name: "JetBrainsMono-Italic.ttf",
        display_name: "JetBrains Mono Italic (TrueType)",
        bytes: include_bytes!("../res/fonts/JetBrainsMono-Italic.ttf"),
    },
    BundledFont {
        file_name: "JetBrainsMono-BoldItalic.ttf",
        display_name: "JetBrains Mono Bold Italic (TrueType)",
        bytes: include_bytes!("../res/fonts/JetBrainsMono-BoldItalic.ttf"),
    },
    BundledFont {
        file_name: "CascadiaMono-Regular.ttf",
        display_name: "Cascadia Mono (TrueType)",
        bytes: include_bytes!("../res/fonts/CascadiaMono-Regular.ttf"),
    },
    BundledFont {
        file_name: "CascadiaMono-Bold.ttf",
        display_name: "Cascadia Mono Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/CascadiaMono-Bold.ttf"),
    },
    BundledFont {
        file_name: "FiraCode-Regular.ttf",
        display_name: "Fira Code (TrueType)",
        bytes: include_bytes!("../res/fonts/FiraCode-Regular.ttf"),
    },
    BundledFont {
        file_name: "FiraCode-Bold.ttf",
        display_name: "Fira Code Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/FiraCode-Bold.ttf"),
    },
    BundledFont {
        file_name: "IBMPlexMono-Regular.ttf",
        display_name: "IBM Plex Mono (TrueType)",
        bytes: include_bytes!("../res/fonts/IBMPlexMono-Regular.ttf"),
    },
    BundledFont {
        file_name: "IBMPlexMono-Bold.ttf",
        display_name: "IBM Plex Mono Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/IBMPlexMono-Bold.ttf"),
    },
    BundledFont {
        file_name: "Hack-Regular.ttf",
        display_name: "Hack (TrueType)",
        bytes: include_bytes!("../res/fonts/Hack-Regular.ttf"),
    },
    BundledFont {
        file_name: "Hack-Bold.ttf",
        display_name: "Hack Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/Hack-Bold.ttf"),
    },
    BundledFont {
        file_name: "SourceCodePro-Regular.ttf",
        display_name: "Source Code Pro (TrueType)",
        bytes: include_bytes!("../res/fonts/SourceCodePro-Regular.ttf"),
    },
    BundledFont {
        file_name: "SourceCodePro-Bold.ttf",
        display_name: "Source Code Pro Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/SourceCodePro-Bold.ttf"),
    },
    BundledFont {
        file_name: "GeistMono-Regular.ttf",
        display_name: "Geist Mono (TrueType)",
        bytes: include_bytes!("../res/fonts/GeistMono-Regular.ttf"),
    },
    BundledFont {
        file_name: "GeistMono-Bold.ttf",
        display_name: "Geist Mono Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/GeistMono-Bold.ttf"),
    },
    BundledFont {
        file_name: "Inconsolata-Regular.ttf",
        display_name: "Inconsolata (TrueType)",
        bytes: include_bytes!("../res/fonts/Inconsolata-Regular.ttf"),
    },
    BundledFont {
        file_name: "Inconsolata-Bold.ttf",
        display_name: "Inconsolata Bold (TrueType)",
        bytes: include_bytes!("../res/fonts/Inconsolata-Bold.ttf"),
    },
];

/// Extract all bundled TTF files into `dir`, skipping files whose existing byte
/// length already matches the bundled asset.
#[cfg(any(windows, test))]
pub fn extract_fonts_to_dir(dir: &Path) -> Result<Vec<(&'static str, PathBuf)>, io::Error> {
    fs::create_dir_all(dir)?;

    let mut installed = Vec::with_capacity(BUNDLED_FONTS.len());
    for font in BUNDLED_FONTS {
        let dest = dir.join(font.file_name);
        let needs_write = match fs::metadata(&dest) {
            Ok(meta) => meta.len() != font.bytes.len() as u64,
            Err(_) => true,
        };
        if needs_write {
            fs::write(&dest, font.bytes)?;
        }
        installed.push((font.display_name, dest));
    }

    Ok(installed)
}

/// Extract and register bundled terminal fonts per-user on Windows so DirectWrite
/// discovers them without administrator privileges.
#[cfg(windows)]
pub fn ensure_bundled_fonts_installed() {
    use std::mem;
    use std::ptr;

    use log::{debug, warn};
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::Graphics::Gdi::AddFontResourceW;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_FONTCHANGE,
    };

    use alacritty_terminal::tty::windows::win32_string;

    let Some(local_app_data) = dirs::data_local_dir() else {
        warn!("Failed to resolve LocalAppData directory for bundled font installation");
        return;
    };
    let fonts_dir = local_app_data.join("Microsoft").join("Windows").join("Fonts");

    let installed = match extract_fonts_to_dir(&fonts_dir) {
        Ok(fonts) => fonts,
        Err(err) => {
            warn!("Failed to extract bundled fonts to {}: {err}", fonts_dir.display());
            return;
        },
    };

    let subkey = win32_string(r"Software\Microsoft\Windows NT\CurrentVersion\Fonts");
    let mut hkey: HKEY = ptr::null_mut();
    let create_status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            ptr::null(),
            &mut hkey,
            ptr::null_mut(),
        )
    };
    if create_status != ERROR_SUCCESS {
        warn!("RegCreateKeyExW failed for HKCU Fonts key with error {create_status}");
    }

    let mut any_font_added = false;
    for (display_name, path) in &installed {
        let wide_path = win32_string(path);

        if create_status == ERROR_SUCCESS {
            let wide_name = win32_string(display_name);
            let byte_len = (wide_path.len() * mem::size_of::<u16>()) as u32;
            let set_status = unsafe {
                RegSetValueExW(
                    hkey,
                    wide_name.as_ptr(),
                    0,
                    REG_SZ,
                    wide_path.as_ptr().cast::<u8>(),
                    byte_len,
                )
            };
            if set_status != ERROR_SUCCESS {
                warn!("RegSetValueExW failed for '{display_name}' with error {set_status}");
            }
        }

        let added = unsafe { AddFontResourceW(wide_path.as_ptr()) };
        if added == 0 {
            warn!("AddFontResourceW returned 0 for {}", path.display());
        } else {
            any_font_added = true;
        }
    }

    if create_status == ERROR_SUCCESS {
        let close_status = unsafe { RegCloseKey(hkey) };
        if close_status != ERROR_SUCCESS {
            warn!("RegCloseKey failed with error {close_status}");
        }
    }

    if any_font_added {
        let result = unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_FONTCHANGE,
                0,
                0,
                SMTO_ABORTIFHUNG,
                500,
                ptr::null_mut(),
            )
        };
        if result == 0 {
            debug!("SendMessageTimeoutW(WM_FONTCHANGE) failed or timed out");
        }
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(windows))]
pub fn ensure_bundled_fonts_installed() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bundled_fonts_have_valid_sfnt_headers() {
        assert_eq!(BUNDLED_FONTS.len(), 18);
        for font in BUNDLED_FONTS {
            assert!(
                font.bytes.len() > 10_000,
                "font {} is unexpectedly small ({} bytes)",
                font.file_name,
                font.bytes.len()
            );
            let header = &font.bytes[..4];
            assert!(
                header == [0x00, 0x01, 0x00, 0x00] || header == b"OTTO",
                "font {} has invalid SFNT header: {header:?}",
                font.file_name
            );
        }
    }

    #[test]
    fn extract_fonts_to_dir_is_idempotent() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let first = extract_fonts_to_dir(temp_dir.path()).expect("first extraction");
        assert_eq!(first.len(), BUNDLED_FONTS.len());

        for (font, (_, path)) in BUNDLED_FONTS.iter().zip(first.iter()) {
            let meta = fs::metadata(path).expect("font file metadata");
            assert_eq!(meta.len(), font.bytes.len() as u64);
        }

        let second = extract_fonts_to_dir(temp_dir.path()).expect("second extraction");
        assert_eq!(second.len(), BUNDLED_FONTS.len());

        for (font, (_, path)) in BUNDLED_FONTS.iter().zip(second.iter()) {
            let meta = fs::metadata(path).expect("font file metadata after second pass");
            assert_eq!(meta.len(), font.bytes.len() as u64);
        }
    }
}
