use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use toml_edit::{DocumentMut, Entry, Item, Table, TableLike, Value};

use crate::config::cursor::{CursorBlinking, CursorShape};
use crate::config::tabs::TabBarVisibility;
use crate::config::window::WindowBackdrop;
use crate::display::color::Rgb;
use crate::settings::{SettingsDraft, presets};

const ANSI_COLOR_KEYS: [&str; 8] =
    ["black", "red", "green", "yellow", "blue", "magenta", "cyan", "white"];

/// Persist `draft` to `path` while preserving existing TOML comments and unrelated sections.
pub fn save_draft_to_path(path: &Path, draft: &SettingsDraft) -> Result<(), String> {
    let mut doc = if path.exists() {
        let contents = fs::read_to_string(path)
            .map_err(|err| format!("Failed to read {}: {err}", path.display()))?;
        let body = contents.strip_prefix('\u{FEFF}').unwrap_or(&contents);
        body.parse::<DocumentMut>()
            .map_err(|err| format!("Existing config has invalid TOML syntax: {err}"))?
    } else {
        DocumentMut::new()
    };

    apply_draft_to_document(&mut doc, draft);

    let parent_dir =
        path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent_dir).map_err(|err| {
        format!("Failed to create config directory {}: {err}", parent_dir.display())
    })?;

    let serialized = doc.to_string();
    write_atomic_with_fallback(path, parent_dir, serialized.as_bytes())
}

/// Persist `draft` to the canonical FerrumTerm config path (`ferrumterm.toml`).
pub fn save_draft(draft: &SettingsDraft) -> Result<PathBuf, String> {
    let path = crate::config::default_config_path()
        .ok_or_else(|| "Failed to resolve default FerrumTerm config path".to_string())?;
    save_draft_to_path(&path, draft)?;
    Ok(path)
}

fn apply_draft_to_document(doc: &mut DocumentMut, draft: &SettingsDraft) {
    let root = doc.as_table_mut();

    {
        let window = ensure_table(root, "window", false);
        set_value(window, "backdrop", window_backdrop_toml(draft.backdrop));
        set_value(window, "opacity", f64::from(draft.opacity_percent) / 100.0);

        let padding = ensure_table(window, "padding", false);
        set_value(padding, "x", i64::from(draft.padding_x));
        set_value(padding, "y", i64::from(draft.padding_y));
    }

    {
        let font = ensure_table(root, "font", false);
        set_value(font, "size", f64::from(draft.font_size_half_pt) / 2.0);

        let normal = ensure_table(font, "normal", false);
        set_value(normal, "family", draft.font_family.as_str());

        let offset = ensure_table(font, "offset", false);
        set_value(offset, "y", i64::from(draft.font_offset_y));
    }

    {
        let cursor = ensure_table(root, "cursor", true);
        let style = ensure_table(cursor, "style", false);
        set_value(style, "shape", cursor_shape_toml(draft.cursor_shape));
        set_value(style, "blinking", cursor_blinking_toml(draft.cursor_blinking));
    }

    {
        let tabs = ensure_table(root, "tabs", false);
        set_value(tabs, "visibility", tab_bar_visibility_toml(draft.tab_bar_visibility));
    }

    {
        let selection = ensure_table(root, "selection", false);
        set_value(selection, "save_to_clipboard", draft.copy_on_select);
    }

    {
        let scrolling = ensure_table(root, "scrolling", false);
        set_value(scrolling, "history", i64::from(draft.scrolling_history));
    }

    match draft.shell_program.as_deref() {
        Some(program) => {
            let terminal = ensure_table(root, "terminal", false);
            match terminal.get_mut("shell") {
                Some(Item::Table(shell_table)) => {
                    set_value(shell_table, "program", program);
                },
                Some(Item::Value(Value::InlineTable(inline))) => {
                    set_value(inline, "program", program);
                },
                _ => {
                    set_value(terminal, "shell", program);
                },
            }
        },
        None => {
            if let Some(terminal) = root.get_mut("terminal").and_then(Item::as_table_like_mut) {
                terminal.remove("shell");
            }
        },
    }

    match draft.working_directory.as_deref() {
        Some(dir) => {
            let general = ensure_table(root, "general", false);
            set_value(general, "working_directory", dir.to_string_lossy().as_ref());
        },
        None => {
            if let Some(general) = root.get_mut("general").and_then(Item::as_table_like_mut) {
                general.remove("working_directory");
            }
        },
    }

    if let Some(preset) = draft.theme_preset.and_then(|idx| presets::THEME_PRESETS.get(idx)) {
        let colors = ensure_table(root, "colors", true);

        let primary = ensure_table(colors, "primary", false);
        set_value(primary, "background", preset.background.to_string());
        set_value(primary, "foreground", preset.foreground.to_string());

        let normal = ensure_table(colors, "normal", false);
        write_ansi_colors(normal, &preset.normal);

        let bright = ensure_table(colors, "bright", false);
        write_ansi_colors(bright, &preset.bright);
    }
}

fn ensure_table<'a>(parent: &'a mut Table, key: &str, implicit: bool) -> &'a mut Table {
    let needs_new = match parent.get(key) {
        Some(Item::Table(_)) => false,
        Some(Item::Value(Value::InlineTable(_))) => {
            if let Some(Item::Value(Value::InlineTable(inline))) = parent.remove(key) {
                let mut converted = inline.into_table();
                converted.set_implicit(implicit);
                parent.insert(key, Item::Table(converted));
            }
            false
        },
        _ => true,
    };

    if needs_new {
        let mut table = Table::new();
        table.set_implicit(implicit);
        parent.insert(key, Item::Table(table));
    }

    let table = parent.get_mut(key).and_then(Item::as_table_mut).expect("inserted item is a Table");
    if !implicit {
        table.set_implicit(false);
    }
    table
}

fn set_value(table: &mut dyn TableLike, key: &str, new_val: impl Into<Value>) {
    let mut new_val = new_val.into();
    match table.entry(key) {
        Entry::Occupied(mut entry) => {
            if let Some(old_decor) = entry.get().as_value().map(Value::decor) {
                *new_val.decor_mut() = old_decor.clone();
            }
            *entry.get_mut() = Item::Value(new_val);
        },
        Entry::Vacant(entry) => {
            entry.insert(Item::Value(new_val));
        },
    }
}

fn write_ansi_colors(table: &mut Table, colors: &[Rgb; 8]) {
    for (key, rgb) in ANSI_COLOR_KEYS.iter().zip(colors.iter()) {
        set_value(table, key, rgb.to_string());
    }
}

fn cursor_shape_toml(shape: CursorShape) -> &'static str {
    match shape {
        CursorShape::Block => "Block",
        CursorShape::Underline => "Underline",
        CursorShape::Beam => "Beam",
    }
}

fn cursor_blinking_toml(blinking: CursorBlinking) -> &'static str {
    match blinking {
        CursorBlinking::Never => "Never",
        CursorBlinking::Off => "Off",
        CursorBlinking::On => "On",
        CursorBlinking::Always => "Always",
    }
}

fn window_backdrop_toml(backdrop: WindowBackdrop) -> &'static str {
    match backdrop {
        WindowBackdrop::Auto => "auto",
        WindowBackdrop::None => "none",
        WindowBackdrop::Mica => "mica",
        WindowBackdrop::Acrylic => "acrylic",
    }
}

fn tab_bar_visibility_toml(visibility: TabBarVisibility) -> &'static str {
    match visibility {
        TabBarVisibility::Always => "always",
        TabBarVisibility::Auto => "auto",
        TabBarVisibility::Never => "never",
    }
}

trait TempFileTarget: Write {
    fn persist_to(self, path: &Path) -> std::io::Result<()>;
}

impl TempFileTarget for NamedTempFile {
    fn persist_to(self, path: &Path) -> std::io::Result<()> {
        self.persist(path).map(|_| ()).map_err(|err| err.error)
    }
}

fn write_atomic_with_fallback(path: &Path, parent_dir: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomic_with_target(path, bytes, || NamedTempFile::new_in(parent_dir))
}

fn write_atomic_with_target<T, F>(path: &Path, bytes: &[u8], create_temp: F) -> Result<(), String>
where
    T: TempFileTarget,
    F: FnOnce() -> std::io::Result<T>,
{
    if let Ok(mut temp_file) = create_temp() {
        temp_file
            .write_all(bytes)
            .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
        temp_file.flush().map_err(|err| format!("Failed to flush {}: {err}", path.display()))?;
        if temp_file.persist_to(path).is_ok() {
            return Ok(());
        }
    }

    fs::write(path, bytes).map_err(|err| format!("Failed to write {}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use alacritty_terminal::term::Osc52;

    use crate::config::UiConfig;
    use crate::config::cursor::{CursorBlinking, CursorShape};
    use crate::config::tabs::TabBarVisibility;
    use crate::config::ui_config::Program;
    use crate::display::color::Rgb;
    use crate::settings::SettingsDraft;

    use super::*;

    #[test]
    fn save_creates_new_config_file_that_deserializes_to_ui_config() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("nested").join("config").join("ferrumterm.toml");

        let draft = SettingsDraft {
            theme_preset: Some(5),
            backdrop: WindowBackdrop::Mica,
            opacity_percent: 85,
            padding_x: 10,
            padding_y: 6,
            font_family: "Fira Code".to_string(),
            font_size_half_pt: 25,
            font_offset_y: 2,
            cursor_shape: CursorShape::Beam,
            cursor_blinking: CursorBlinking::On,
            tab_bar_visibility: TabBarVisibility::Auto,
            copy_on_select: true,
            scrolling_history: 50_000,
            shell_program: Some("pwsh.exe".to_string()),
            working_directory: Some(PathBuf::from(r"C:\Users\Demo\Projects")),
            explorer_context_menu: true,
        };

        save_draft_to_path(&path, &draft).expect("save draft to new nested path");
        assert!(path.exists());

        let contents = fs::read_to_string(&path).expect("read saved config");
        assert!(contents.contains("#282c34"));
        assert!(contents.contains("backdrop = \"mica\""));

        let parsed: UiConfig = toml::from_str(&contents).expect("deserialize into UiConfig");
        assert_eq!(SettingsDraft::from_config(&parsed, true), draft);
    }

    #[test]
    fn save_preserves_user_comments_and_custom_keybindings() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm.toml");

        let initial = r##"# My custom header
[window]
# Keep this window comment
opacity = 0.70

[[keyboard.bindings]]
key = "K"
mods = "Control|Shift"
action = "ClearHistory"

[colors.primary]
background = "#101010"
foreground = "#f0f0f0"
"##;
        fs::write(&path, initial).expect("write initial config");

        let original_parsed: UiConfig = toml::from_str(initial).expect("parse initial");

        let draft = SettingsDraft {
            theme_preset: None,
            backdrop: WindowBackdrop::Acrylic,
            opacity_percent: 90,
            padding_x: 14,
            padding_y: 8,
            font_family: "Cascadia Mono".to_string(),
            font_size_half_pt: 22,
            font_offset_y: 0,
            cursor_shape: CursorShape::Underline,
            cursor_blinking: CursorBlinking::Always,
            tab_bar_visibility: TabBarVisibility::Never,
            copy_on_select: false,
            scrolling_history: 100_000,
            shell_program: Some("powershell.exe".to_string()),
            working_directory: None,
            explorer_context_menu: false,
        };

        save_draft_to_path(&path, &draft).expect("update existing config");

        let updated = fs::read_to_string(&path).expect("read updated config");
        assert!(updated.contains("# My custom header"));
        assert!(updated.contains("# Keep this window comment"));
        assert!(updated.contains("[[keyboard.bindings]]"));
        assert!(updated.contains("action = \"ClearHistory\""));
        assert!(updated.contains("#101010"));

        let parsed: UiConfig = toml::from_str(&updated).expect("deserialize updated config");
        assert_eq!(SettingsDraft::from_config(&parsed, false), draft);
        assert_eq!(parsed.colors.primary.background, Rgb::new(0x10, 0x10, 0x10));
        assert_eq!(parsed.colors.primary.foreground, Rgb::new(0xf0, 0xf0, 0xf0));
        assert_eq!(parsed.key_bindings(), original_parsed.key_bindings());
    }

    #[test]
    fn save_with_none_shell_removes_terminal_shell_key() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm.toml");

        let initial = r#"[terminal]
osc52 = "CopyPaste"
shell = "pwsh.exe"
"#;
        fs::write(&path, initial).expect("write initial config");

        let mut draft = SettingsDraft::defaults_draft(false);
        draft.shell_program = None;

        save_draft_to_path(&path, &draft).expect("save without shell");

        let updated = fs::read_to_string(&path).expect("read updated config");
        let doc = updated.parse::<toml_edit::DocumentMut>().expect("parse updated toml_edit doc");
        let terminal =
            doc.get("terminal").and_then(|item| item.as_table()).expect("terminal table");
        assert!(terminal.get("shell").is_none());

        let parsed: UiConfig = toml::from_str(&updated).expect("deserialize updated config");
        assert_eq!(parsed.terminal.shell, None);
        assert_eq!(parsed.terminal.osc52.0, Osc52::CopyPaste);
    }

    #[test]
    fn save_preserves_terminal_shell_args_table_when_program_updated() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm.toml");

        let initial = r#"[terminal.shell]
program = "pwsh.exe"
args = ["-NoLogo"]
"#;
        fs::write(&path, initial).expect("write initial config");

        let mut draft = SettingsDraft::defaults_draft(false);
        draft.shell_program = Some("powershell.exe".to_string());

        save_draft_to_path(&path, &draft).expect("save updated shell program");

        let updated = fs::read_to_string(&path).expect("read updated config");
        let parsed: UiConfig = toml::from_str(&updated).expect("deserialize updated config");
        assert_eq!(
            parsed.terminal.shell,
            Some(Program::WithArgs {
                program: "powershell.exe".to_string(),
                args: vec!["-NoLogo".to_string()],
            })
        );
    }

    #[test]
    fn save_working_directory_roundtrip_and_none_removal_preserves_general_section() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm.toml");

        let initial = r#"[general]
# Keep this comment
live_config_reload = false
working_directory = "C:\\Old\\Path"
"#;
        fs::write(&path, initial).expect("write initial config");

        // Update working_directory to Some(new_path).
        let mut draft = SettingsDraft::defaults_draft(false);
        draft.working_directory = Some(PathBuf::from(r"C:\New\Workspace"));
        save_draft_to_path(&path, &draft).expect("save with working_directory");

        let with_dir = fs::read_to_string(&path).expect("read config with working_directory");
        assert!(with_dir.contains("# Keep this comment"));
        let parsed_with: UiConfig = toml::from_str(&with_dir).expect("parse config with dir");
        assert_eq!(
            parsed_with.general.working_directory,
            Some(PathBuf::from(r"C:\New\Workspace"))
        );
        assert!(!parsed_with.general.live_config_reload);

        // Clearing working_directory removes only that key from [general].
        draft.working_directory = None;
        save_draft_to_path(&path, &draft).expect("save without working_directory");

        let without_dir = fs::read_to_string(&path).expect("read config without working_directory");
        assert!(without_dir.contains("# Keep this comment"));
        let doc = without_dir.parse::<toml_edit::DocumentMut>().expect("parse toml_edit doc");
        let general = doc.get("general").and_then(|item| item.as_table()).expect("general table");
        assert!(general.get("working_directory").is_none());

        let parsed_without: UiConfig =
            toml::from_str(&without_dir).expect("parse config without dir");
        assert_eq!(parsed_without.general.working_directory, None);
        assert!(!parsed_without.general.live_config_reload);
    }

    #[test]
    fn save_returns_err_on_invalid_existing_toml_without_overwriting() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm.toml");
        let broken = "invalid = [toml\n";
        fs::write(&path, broken).expect("write broken config");

        let draft = SettingsDraft::defaults_draft(false);
        let err = save_draft_to_path(&path, &draft).expect_err("invalid TOML must error");
        assert!(!err.is_empty());

        let still_broken = fs::read_to_string(&path).expect("read unchanged file");
        assert_eq!(still_broken, broken);
    }

    struct MockTempFile {
        fail_write: bool,
        fail_flush: bool,
        fail_persist: bool,
        written: Vec<u8>,
    }

    impl Write for MockTempFile {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if self.fail_write {
                return Err(std::io::Error::other("simulated disk full"));
            }
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            if self.fail_flush {
                return Err(std::io::Error::other("simulated flush failure"));
            }
            Ok(())
        }
    }

    impl TempFileTarget for MockTempFile {
        fn persist_to(self, path: &Path) -> std::io::Result<()> {
            if self.fail_persist {
                return Err(std::io::Error::other("simulated persist failure"));
            }
            fs::write(path, &self.written)
        }
    }

    #[test]
    fn write_atomic_propagates_write_and_flush_errors_without_truncating_existing_file() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm.toml");
        let original = "[window]\nopacity = 0.95\n";
        fs::write(&path, original).expect("write original config");

        let err = write_atomic_with_target(&path, b"new content", || {
            Ok(MockTempFile {
                fail_write: true,
                fail_flush: false,
                fail_persist: false,
                written: Vec::new(),
            })
        })
        .expect_err("write_all failure must return Err");
        assert!(err.contains("Failed to write"));
        assert_eq!(fs::read_to_string(&path).expect("read after write_all error"), original);

        let err = write_atomic_with_target(&path, b"new content", || {
            Ok(MockTempFile {
                fail_write: false,
                fail_flush: true,
                fail_persist: false,
                written: Vec::new(),
            })
        })
        .expect_err("flush failure must return Err");
        assert!(err.contains("Failed to flush"));
        assert_eq!(fs::read_to_string(&path).expect("read after flush error"), original);
    }

    #[test]
    fn write_atomic_falls_back_to_fs_write_only_on_create_or_persist_failure() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm.toml");
        fs::write(&path, "initial").expect("write initial config");

        write_atomic_with_target::<MockTempFile, _>(&path, b"after create fail", || {
            Err(std::io::Error::other("simulated temp creation failure"))
        })
        .expect("create_temp failure should fall back to fs::write");
        assert_eq!(
            fs::read_to_string(&path).expect("read after create fallback"),
            "after create fail"
        );

        write_atomic_with_target(&path, b"after persist fail", || {
            Ok(MockTempFile {
                fail_write: false,
                fail_flush: false,
                fail_persist: true,
                written: Vec::new(),
            })
        })
        .expect("persist failure should fall back to fs::write");
        assert_eq!(
            fs::read_to_string(&path).expect("read after persist fallback"),
            "after persist fail"
        );
    }
}
