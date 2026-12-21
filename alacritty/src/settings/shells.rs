use std::env;
use std::path::{Path, PathBuf};

/// Selectable shell entry displayed in the FerrumTerm Settings Panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellOption {
    pub label: String,
    pub program: Option<String>,
}

/// Detects available shells on the current host system.
///
/// Entry 0 is always `"Auto (Default)"` with `program: None`.
pub fn detect_available_shells() -> Vec<ShellOption> {
    detect_shells_with(probe_executable)
}

/// Detects available shells using a caller-supplied executable probe function.
///
/// Entry 0 is always `"Auto (Default)"` with `program: None`.
pub fn detect_shells_with<F: Fn(&str) -> Option<PathBuf>>(probe: F) -> Vec<ShellOption> {
    let mut options = vec![ShellOption { label: "Auto (Default)".to_string(), program: None }];

    for (label, command, fallbacks) in shell_candidates() {
        if let Some(program) = resolve_candidate(&probe, command, &fallbacks) {
            options.push(ShellOption { label: label.to_string(), program: Some(program) });
        }
    }

    options
}

fn resolve_candidate<F: Fn(&str) -> Option<PathBuf>>(
    probe: &F,
    command: &str,
    fallbacks: &[String],
) -> Option<String> {
    if probe(command).is_some() {
        return Some(command.to_string());
    }

    for fallback in fallbacks {
        if let Some(resolved) = probe(fallback) {
            return Some(resolved.to_string_lossy().into_owned());
        }
    }

    None
}

#[cfg(windows)]
fn shell_candidates() -> Vec<(&'static str, &'static str, Vec<String>)> {
    let system_root = env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let program_files =
        env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());

    vec![
        (
            "PowerShell 5 (powershell.exe)",
            "powershell.exe",
            vec![format!(r"{system_root}\System32\WindowsPowerShell\v1.0\powershell.exe")],
        ),
        (
            "PowerShell 7 (pwsh.exe)",
            "pwsh.exe",
            vec![
                format!(r"{program_files}\PowerShell\7\pwsh.exe"),
                format!(r"{program_files}\PowerShell\7-preview\pwsh.exe"),
            ],
        ),
        ("Command Prompt (cmd.exe)", "cmd.exe", vec![format!(r"{system_root}\System32\cmd.exe")]),
        ("WSL (wsl.exe)", "wsl.exe", Vec::new()),
    ]
}

#[cfg(not(windows))]
fn shell_candidates() -> Vec<(&'static str, &'static str, Vec<String>)> {
    vec![
        ("Zsh (zsh)", "zsh", vec!["/bin/zsh".to_string(), "/usr/bin/zsh".to_string()]),
        ("Bash (bash)", "bash", vec!["/bin/bash".to_string(), "/usr/bin/bash".to_string()]),
        (
            "Fish (fish)",
            "fish",
            vec![
                "/usr/bin/fish".to_string(),
                "/opt/homebrew/bin/fish".to_string(),
                "/usr/local/bin/fish".to_string(),
            ],
        ),
        ("POSIX Shell (sh)", "sh", vec!["/bin/sh".to_string()]),
    ]
}

fn probe_executable(candidate: &str) -> Option<PathBuf> {
    let candidate_path = Path::new(candidate);
    if candidate_path.is_absolute() || candidate_path.components().count() > 1 {
        return is_executable_path(candidate_path).then(|| candidate_path.to_path_buf());
    }

    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let full_path = dir.join(candidate);
        if is_executable_path(&full_path) {
            return Some(full_path);
        }
    }

    None
}

fn is_executable_path(path: &Path) -> bool {
    if path.is_file() {
        return true;
    }

    // Store-installed execution aliases (e.g. pwsh.exe / wsl.exe under WindowsApps)
    // are AppExecLink reparse points where `is_file()` can return false.
    #[cfg(windows)]
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_dir()) {
        return true;
    }

    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_ps5_only_machine_returns_auto_ps5_and_cmd() {
        let shells = detect_shells_with(|candidate| match candidate {
            "powershell.exe" => {
                Some(PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"))
            },
            "cmd.exe" => Some(PathBuf::from(r"C:\Windows\System32\cmd.exe")),
            _ => None,
        });

        assert_eq!(
            shells,
            vec![
                ShellOption { label: "Auto (Default)".to_string(), program: None },
                ShellOption {
                    label: "PowerShell 5 (powershell.exe)".to_string(),
                    program: Some("powershell.exe".to_string()),
                },
                ShellOption {
                    label: "Command Prompt (cmd.exe)".to_string(),
                    program: Some("cmd.exe".to_string()),
                },
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_ps5_ps7_program_files_cmd_and_wsl_returns_all_five() {
        let program_files =
            env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
        let ps7_path = format!(r"{program_files}\PowerShell\7\pwsh.exe");

        let shells = detect_shells_with(|candidate| {
            if candidate == "powershell.exe" {
                Some(PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"))
            } else if candidate == ps7_path {
                Some(PathBuf::from(&ps7_path))
            } else if candidate == "cmd.exe" {
                Some(PathBuf::from(r"C:\Windows\System32\cmd.exe"))
            } else if candidate == "wsl.exe" {
                Some(PathBuf::from(r"C:\Windows\System32\wsl.exe"))
            } else {
                None
            }
        });

        assert_eq!(
            shells,
            vec![
                ShellOption { label: "Auto (Default)".to_string(), program: None },
                ShellOption {
                    label: "PowerShell 5 (powershell.exe)".to_string(),
                    program: Some("powershell.exe".to_string()),
                },
                ShellOption {
                    label: "PowerShell 7 (pwsh.exe)".to_string(),
                    program: Some(ps7_path),
                },
                ShellOption {
                    label: "Command Prompt (cmd.exe)".to_string(),
                    program: Some("cmd.exe".to_string()),
                },
                ShellOption {
                    label: "WSL (wsl.exe)".to_string(),
                    program: Some("wsl.exe".to_string()),
                },
            ]
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_detect_shells_with_preserves_order() {
        let shells = detect_shells_with(|candidate| match candidate {
            "zsh" => Some(PathBuf::from("/usr/bin/zsh")),
            "bash" => Some(PathBuf::from("/bin/bash")),
            "/bin/sh" => Some(PathBuf::from("/bin/sh")),
            _ => None,
        });

        assert_eq!(
            shells,
            vec![
                ShellOption { label: "Auto (Default)".to_string(), program: None },
                ShellOption { label: "Zsh (zsh)".to_string(), program: Some("zsh".to_string()) },
                ShellOption { label: "Bash (bash)".to_string(), program: Some("bash".to_string()) },
                ShellOption {
                    label: "POSIX Shell (sh)".to_string(),
                    program: Some("/bin/sh".to_string()),
                },
            ]
        );
    }
}
