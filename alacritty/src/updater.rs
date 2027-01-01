//! GitHub Releases auto-update checker and SHA-256 verified installer downloader.

use std::path::PathBuf;
use std::process::Command;

use serde::Deserialize;

/// GitHub API endpoint for the latest FerrumTerm release.
pub const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/RayTrunk/FerrumTerm/releases/latest";

/// MessageBuffer target for update notices.
pub const LOG_TARGET_UPDATE: &str = "ferrumterm_update";

/// Summary of an available GitHub release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub setup_url: Option<String>,
    pub sha256sums_url: Option<String>,
    pub html_url: String,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

/// Compare two `X.Y.Z` (optional leading `v`) version strings; returns `true` when `latest > current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> Option<(u32, u32, u32)> {
        let clean = s.trim().trim_start_matches('v').split('-').next()?;
        let mut parts = clean.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        Some((major, minor, patch))
    };

    match (parse(current), parse(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Parse a GitHub `/releases/latest` JSON payload into [`UpdateInfo`] if it is newer than `current_version`.
pub fn parse_release_json(json: &str, current_version: &str) -> Result<Option<UpdateInfo>, String> {
    let release: GitHubRelease =
        serde_json::from_str(json).map_err(|err| format!("parse release JSON: {err}"))?;
    if !is_newer_version(current_version, &release.tag_name) {
        return Ok(None);
    }

    let setup_url = release
        .assets
        .iter()
        .find(|a| a.name.ends_with("-Setup.exe"))
        .map(|a| a.browser_download_url.clone());
    let sha256sums_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone());

    Ok(Some(UpdateInfo {
        version: release.tag_name.trim_start_matches('v').to_owned(),
        tag_name: release.tag_name,
        setup_url,
        sha256sums_url,
        html_url: release.html_url,
    }))
}

/// Extract the expected lowercase hex SHA-256 digest for `filename` from a `SHA256SUMS.txt` file.
pub fn find_expected_sha256(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let trimmed = line.trim();
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        if name.eq_ignore_ascii_case(filename) && hash.len() == 64 {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Query GitHub Releases for a newer FerrumTerm version using Windows' built-in `curl.exe`.
pub fn check_latest_release_sync(current_version: &str) -> Result<Option<UpdateInfo>, String> {
    let output = hidden_command("curl.exe")
        .args([
            "-fsSL",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: FerrumTerm-Updater",
            GITHUB_LATEST_RELEASE_URL,
        ])
        .output()
        .map_err(|err| format!("failed to run curl.exe: {err}"))?;

    if !output.status.success() {
        return Err(format!("GitHub API request failed ({})", output.status));
    }

    let body = String::from_utf8(output.stdout)
        .map_err(|err| format!("invalid UTF-8 from GitHub API: {err}"))?;
    parse_release_json(&body, current_version)
}

/// Download the Setup installer from `info`, verify its SHA-256 hash when `SHA256SUMS.txt` is present,
/// and return the local path ready to launch.
pub fn download_and_verify_installer(info: &UpdateInfo) -> Result<PathBuf, String> {
    let setup_url = info
        .setup_url
        .as_deref()
        .ok_or_else(|| "Release has no Windows Setup.exe asset".to_string())?;
    let file_name = setup_url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("FerrumTerm-Setup.exe");
    let dest = std::env::temp_dir().join(file_name);

    let status = hidden_command("curl.exe")
        .args(["-fsSL", "--max-time", "120", "-o"])
        .arg(&dest)
        .arg(setup_url)
        .status()
        .map_err(|err| format!("download failed: {err}"))?;
    if !status.success() {
        return Err(format!("installer download failed ({status})"));
    }

    if let Some(sums_url) = info.sha256sums_url.as_deref() {
        let sums_out = hidden_command("curl.exe")
            .args(["-fsSL", "--max-time", "15", sums_url])
            .output()
            .map_err(|err| format!("failed to fetch SHA256SUMS.txt: {err}"))?;
        if sums_out.status.success() {
            let sums_text = String::from_utf8_lossy(&sums_out.stdout);
            if let Some(expected) = find_expected_sha256(&sums_text, file_name) {
                let actual = compute_file_sha256(&dest)?;
                if actual != expected {
                    let _ = std::fs::remove_file(&dest);
                    return Err(format!(
                        "SHA-256 mismatch for {file_name}: expected {expected}, got {actual}"
                    ));
                }
            }
        }
    }

    Ok(dest)
}

#[cfg(windows)]
fn compute_file_sha256(path: &std::path::Path) -> Result<String, String> {
    let out = hidden_command("certutil.exe")
        .arg("-hashfile")
        .arg(path)
        .arg("SHA256")
        .output()
        .map_err(|err| format!("certutil failed: {err}"))?;
    if !out.status.success() {
        return Err("certutil -hashfile failed".into());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .lines()
        .map(str::trim)
        .find(|line| line.len() == 64 && line.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| "could not parse SHA-256 from certutil output".into())
}

#[cfg(not(windows))]
fn compute_file_sha256(_path: &std::path::Path) -> Result<String, String> {
    Err("SHA-256 verification via certutil is only available on Windows".into())
}

/// Launch a downloaded Windows installer executable detached from FerrumTerm.
pub fn launch_installer(path: &std::path::Path) -> Result<(), String> {
    Command::new(path)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("failed to launch installer {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_ordering() {
        assert!(is_newer_version("1.2.1", "v1.2.2"));
        assert!(is_newer_version("1.2.1", "v1.3.0"));
        assert!(is_newer_version("1.2.1", "v2.0.0"));
        assert!(!is_newer_version("1.2.1", "v1.2.1"));
        assert!(!is_newer_version("1.3.0", "v1.2.9"));
    }

    #[test]
    fn parse_release_json_extracts_setup_and_sums_urls() {
        let json = r#"{
            "tag_name": "v1.3.0",
            "html_url": "https://github.com/RayTrunk/FerrumTerm/releases/tag/v1.3.0",
            "assets": [
                { "name": "FerrumTerm-1.3.0-Setup.exe", "browser_download_url": "https://example.com/Setup.exe" },
                { "name": "SHA256SUMS.txt", "browser_download_url": "https://example.com/SHA256SUMS.txt" }
            ]
        }"#;
        let info = parse_release_json(json, "1.2.1").unwrap().expect("update available");
        assert_eq!(info.version, "1.3.0");
        assert_eq!(info.setup_url.as_deref(), Some("https://example.com/Setup.exe"));
        assert_eq!(info.sha256sums_url.as_deref(), Some("https://example.com/SHA256SUMS.txt"));
        assert!(parse_release_json(json, "1.3.0").unwrap().is_none());
    }

    #[test]
    fn find_expected_sha256_matches_filename_case_insensitively() {
        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  FerrumTerm-1.3.0-Setup.exe\n";
        assert_eq!(
            find_expected_sha256(sums, "ferrumterm-1.3.0-setup.exe").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
    }
}
