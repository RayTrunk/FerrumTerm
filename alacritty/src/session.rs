//! Lightweight tab session persistence (`%APPDATA%\ferrumterm\session.json`).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Saved metadata for a single tab in a persisted session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTab {
    pub custom_title: Option<String>,
    pub working_directory: Option<PathBuf>,
}

/// Snapshot of open tabs and active tab index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSession {
    pub tabs: Vec<SavedTab>,
    pub active_index: usize,
}

/// Resolve the default session persistence path alongside `ferrumterm.toml`.
pub fn default_session_path() -> Option<PathBuf> {
    crate::config::default_config_path()
        .and_then(|cfg| cfg.parent().map(|dir| dir.join("session.json")))
}

/// Save `session` to `path`, creating parent directories as needed.
pub fn save_session_to_path(path: &Path, session: &SavedSession) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|err| format!("create session dir: {err}"))?;
    }
    let json = serde_json::to_string_pretty(session)
        .map_err(|err| format!("serialize session: {err}"))?;
    fs::write(path, json).map_err(|err| format!("write session: {err}"))
}

/// Load a saved session from `path` if it exists and is valid JSON.
pub fn load_session_from_path(path: &Path) -> Option<SavedSession> {
    let raw = fs::read_to_string(path).ok()?;
    let session: SavedSession = serde_json::from_str(&raw).ok()?;
    (!session.tabs.is_empty()).then_some(session)
}

/// Save `session` to the default FerrumTerm session file.
pub fn save_default_session(session: &SavedSession) -> Result<PathBuf, String> {
    let path = default_session_path()
        .ok_or_else(|| "Failed to resolve FerrumTerm session path".to_string())?;
    save_session_to_path(&path, session)?;
    Ok(path)
}

/// Load the saved FerrumTerm session if present.
pub fn load_default_session() -> Option<SavedSession> {
    let path = default_session_path()?;
    load_session_from_path(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_roundtrips_through_json_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.json");
        let session = SavedSession {
            tabs: vec![
                SavedTab {
                    custom_title: Some("Prod SSH".into()),
                    working_directory: Some(PathBuf::from(r"C:\Projects\FerrumTerm")),
                },
                SavedTab { custom_title: None, working_directory: None },
            ],
            active_index: 1,
        };

        save_session_to_path(&path, &session).expect("save session");
        let loaded = load_session_from_path(&path).expect("load session");
        assert_eq!(loaded, session);
    }
}
