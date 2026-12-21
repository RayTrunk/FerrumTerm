# FAROTERM Milestone 3: Settings Subsystem, Bundled Fonts & Tab-Bar Polish Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a native GPU-rendered In-App Settings Panel (`⚙` in tab bar & `Ctrl+,`) with live preview and comment-preserving `toml_edit` persistence to `%APPDATA%\faroterm\faroterm.toml`, bundle 3 OFL-1.1 terminal fonts (`JetBrains Mono`, `Cascadia Mono`, `Fira Code`) with zero-admin Windows DirectWrite registration, add PowerShell 5/7 auto-detection and a Per-User Explorer context-menu toggle, and polish window/tab titles + centered `FAROTERM` tab-bar branding.

**Architecture:** All settings state, theme presets, shell detection, Explorer HKCU registry helpers, `toml_edit` persistence, and panel geometry live in pure, unit-tested modules under `alacritty/src/settings/` and `alacritty/src/fonts.rs`. `Display::draw` renders the settings overlay on demand using existing `RectRenderer`, `Renderer::draw_string_at_pixel`, and `IconRenderer` (zero overhead when closed). `WindowContext` intercepts keyboard/mouse events while settings are open, applies changes live via `update_config`, rolls back cleanly on cancel, and notifies `Processor` on save (`EventType::ConfigSaved`) so `ConfigMonitor` tracks newly created `faroterm.toml` files.

**Tech Stack:** Rust 2024 edition (`rustc 1.100.0`), `toml_edit 0.24.0` (already in workspace), `windows-sys 0.59` (`Win32_System_Registry`, `Win32_Graphics_Gdi`), `winit 0.30.9`, OpenGL 3.3 / GLES2, SIL OFL 1.1 static TTF fonts.

**Spec:** `docs/superpowers/specs/2026-12-13-faroterm-settings-design.md`

## Global Constraints

- Repository path: `E:\gemmini\FAROTERM`, local Git branch `main`.
- Target platform priority: Windows-first, while keeping non-Windows `#[cfg(...)]` branches compilable.
- Internal workspace crate names (`alacritty`, `alacritty_terminal`, `alacritty_config`, `alacritty_config_derive`) MUST NOT be renamed.
- Strict lints in `alacritty/src/main.rs` (`#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]`, `#![cfg_attr(clippy, deny(warnings))]`) MUST pass with 0 warnings on all new and modified files (verify with `cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn`).
- Any temporary `#[allow(dead_code)]` introduced in intermediate Tasks 3–6 MUST be completely removed by Task 7.
- In-app icons MUST come from bundled Iconify Lucide SVGs (`IconId::Settings`, `IconId::Close`, etc.).
- Bundled fonts MUST be SIL OFL 1.1 static TTFs (`JetBrains Mono`, `Cascadia Mono`, `Fira Code`), documented in `THIRD_PARTY_NOTICES.md`.
- On Windows, cargo commands needing MSVC linker/network may require `BypassSandbox: true` (try sandboxed first, retry unsandboxed with identical toolSummary if blocked).

---

### Task 1: Tab-Bar Polish (`format_tab_title`, `Settings` Button, Centered `FAROTERM` Label), Window Defaults & `Action::ToggleSettings`

**Files:**
- Modify: `alacritty/src/config/window.rs` (`WindowConfig::default()` -> `dynamic_title: false`, `padding: Delta { x: 6, y: 4 }`; add `raw_padding(&self) -> (u16, u16)` and `set_padding(&mut self, x: u16, y: u16)`)
- Modify: `alacritty/src/config/bindings.rs` (add `Action::ToggleSettings`; bind `Ctrl + ,` in `common_keybindings()` and `Super + ,` on macOS; add unit test)
- Modify: `alacritty/src/tabs/mod.rs` (add `pub fn format_tab_title(raw: &str) -> String` + `TabCommand::ToggleSettings` + unit tests)
- Modify: `alacritty/src/tabs/bar.rs` (add `TabBarHit::Settings`, `settings_rect`, `settings_icon_rect`, `brand_label`, reserve right-side settings button width, center `"FAROTERM"` label when non-overlapping, update `hit_test` & `click_command`, add unit tests)
- Modify: `alacritty/src/input/mod.rs` (wire `Action::ToggleSettings => ctx.tab_command(TabCommand::ToggleSettings)`)
- Modify: `alacritty/src/display/mod.rs` (render centered `"FAROTERM"` brand label and right-anchored `IconId::Settings` button in `Display::draw_tab_bar`)
- Modify: `alacritty/src/window_context.rs` & `alacritty/src/event.rs` (apply `format_tab_title` on tab title updates; add placeholder arm for `TabCommand::ToggleSettings` wired to `SettingsState` in Task 7)
- Modify if needed: `alacritty/src/cli.rs` tests if any test asserts `WindowConfig::default().dynamic_title == true`

**Interfaces:**
- Consumes: Existing `TabBarLayout`, `TabBarHit`, `IconId::Settings`, `TabCommand`.
- Produces:
  - `WindowConfig::raw_padding(&self) -> (u16, u16)` and `WindowConfig::set_padding(&mut self, x: u16, y: u16)`.
  - `crate::tabs::format_tab_title(raw: &str) -> String`.
  - `TabBarHit::Settings`, `TabBarLayout::{settings_rect, settings_icon_rect, brand_label}`.
  - `Action::ToggleSettings` (`Ctrl + ,`) and `TabCommand::ToggleSettings`.

- [ ] **Step 1: Write TDD tests for `format_tab_title`, `TabBarHit::Settings`, `brand_label`, and `Action::ToggleSettings`**

1. In `alacritty/src/tabs/mod.rs` `mod tests`:
   - Test `format_tab_title("C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\powershell.exe") == "powershell"`
   - Test `format_tab_title("C:\\Program Files\\PowerShell\\7\\pwsh.exe") == "pwsh"`
   - Test `format_tab_title("vim Cargo.toml") == "vim Cargo.toml"`
   - Test `format_tab_title("   ") == "FAROTERM"`
2. In `alacritty/src/tabs/bar.rs` `mod tests`:
   - Test `settings_rect` sits at right edge (`x + width == window_width`), `hit_test` returns `Some(TabBarHit::Settings)`, `click_command` maps left-click on `Settings` to `Some(TabCommand::ToggleSettings)`.
   - Test `brand_label` is `Some(...)` and centered horizontally when window is wide (e.g. 900px with 1 tab), and `None` when tabs/buttons occupy the center (e.g. narrow 300px window with 2 tabs).
3. In `alacritty/src/config/bindings.rs` `mod tests`:
   - Test `Action::ToggleSettings` deserializes from TOML and is present in `common_keybindings()` on `Ctrl + ,`.

- [ ] **Step 2: Implement changes across `window.rs`, `bindings.rs`, `tabs/mod.rs`, `tabs/bar.rs`, `input/mod.rs`, `display/mod.rs`, `event.rs`, `window_context.rs`**

1. `WindowConfig::default()` sets `dynamic_title: false` and `padding: Delta { x: 6, y: 4 }`; expose `raw_padding` & `set_padding` (`#[allow(dead_code)]` only if unused until Task 4, removed by Task 7).
2. `format_tab_title`: if trimmed string is empty -> `"FAROTERM"`; else if it contains `\` or `/` and ends ASCII-case-insensitively with `.exe` -> strip directory prefix and `.exe` suffix (falling back to trimmed string if stem is empty); else return trimmed string.
3. In `TabBarLayout::compute`:
   - Reserve `button_size` at far right for `settings_rect` (`x = (window_width - button_size).max(0.0)`), centered `14.0 * scale_factor` `settings_icon_rect`.
   - `available_for_tabs = (window_width - 2.0 * button_size).max(0.0)`.
   - Compute `brand_width = "FAROTERM".len() as f32 * cell_width` + small horizontal margin (`16.0 * scale_factor`); centered `brand_x = ((window_width - brand_width) / 2.0).floor()`. Set `brand_label = Some(TabBarRect::new(brand_x, 0.0, brand_width, (top_inset - 1.0).max(0.0)))` ONLY if `brand_x >= new_tab_right + 12.0 * scale_factor && brand_x + brand_width <= settings_x - 12.0 * scale_factor`!
4. In `Display::draw_tab_bar`:
   - Accept `settings_open: bool` parameter (passed `false` in Task 1, live `self.settings.open` in Task 7).
   - Draw `settings_rect` hover/active highlight + `IconId::Settings` icon (accent color when `settings_open`, else active/inactive fg).
   - If `brand_label` is `Some(rect)`, draw `"FAROTERM"` vertically centered with subtle `colors.inactive_fg` via `draw_string_at_pixel` (remembering to restore `self.renderer.resize(&size_info)`!).
5. Update `WindowContext` / `event.rs` so `TerminalEvent::Title(title)` formats via `format_tab_title(&title)` when setting `tab.title` (and OS title only updates if `!preserve_title && config.window.dynamic_title`).

- [ ] **Step 3: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All tests PASS, 0 warnings in modified files.

- [ ] **Step 4: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/config/window.rs alacritty/src/config/bindings.rs alacritty/src/tabs/ alacritty/src/input/mod.rs alacritty/src/display/mod.rs alacritty/src/window_context.rs alacritty/src/event.rs alacritty/src/cli.rs
git -C E:\gemmini\FAROTERM commit -m "feat(tabs): polish tab titles, centered FAROTERM brand, settings button, and window defaults"
```

---

### Task 2: Bundled OFL-1.1 Terminal Fonts (`JetBrains Mono`, `Cascadia Mono`, `Fira Code`), Windows DirectWrite Registration & `THIRD_PARTY_NOTICES.md`

**Files:**
- Create: `alacritty/res/fonts/JetBrainsMono-Regular.ttf`, `JetBrainsMono-Bold.ttf`, `JetBrainsMono-Italic.ttf`, `JetBrainsMono-BoldItalic.ttf`
- Create: `alacritty/res/fonts/CascadiaMono-Regular.ttf`, `CascadiaMono-Bold.ttf`
- Create: `alacritty/res/fonts/FiraCode-Regular.ttf`, `FiraCode-Bold.ttf`
- Create: `alacritty/src/fonts.rs`
- Create: `THIRD_PARTY_NOTICES.md`
- Modify: `alacritty/Cargo.toml` (add `"Win32_System_Registry"`, `"Win32_Graphics_Gdi"` to Windows `windows-sys` features)
- Modify: `alacritty/src/main.rs` (declare `mod fonts;` and call `fonts::ensure_bundled_fonts_installed();` before `EventLoop::with_user_event()`)
- Modify: `alacritty/src/config/font.rs` (Windows default family `"JetBrains Mono"`; add `set_normal_family(&mut self, family: String)` and `set_size(&mut self, size: FontSize)`)
- Modify: `alacritty/src/config/scrolling.rs` (add `set_history(&mut self, lines: u32)`)

**Interfaces:**
- Consumes: `dirs::data_local_dir()`, `windows-sys` (`Win32_System_Registry`, `Win32_Graphics_Gdi`).
- Produces:
  - `crate::fonts::BUNDLED_FONT_FAMILIES: &[&str]` (`&["JetBrains Mono", "Cascadia Mono", "Fira Code"]`)
  - `crate::fonts::ensure_bundled_fonts_installed()`
  - `Font::set_normal_family(&mut self, family: String)`, `Font::set_size(&mut self, size: FontSize)`
  - `Scrolling::set_history(&mut self, lines: u32)`
  - `THIRD_PARTY_NOTICES.md`

- [ ] **Step 1: Fetch official SIL OFL 1.1 static TTF files into `alacritty/res/fonts/`**

Download directly from official GitHub release/raw repos (using `BypassSandbox: true` for network download):
- JetBrains Mono (`JetBrains/JetBrainsMono`, `fonts/ttf/JetBrainsMono-{Regular,Bold,Italic,BoldItalic}.ttf`)
- Cascadia Mono (`microsoft/cascadia-code`, static `ttf/static/CascadiaMono-{Regular,Bold}.ttf` from latest release zip or raw)
- Fira Code (`tonsky/FiraCode`, `distr/ttf/FiraCode-{Regular,Bold}.ttf`)
Verify every single `.ttf` file exists, is > 50 KB, and starts with a valid TrueType/OpenType magic header (`00 01 00 00` or `4F 54 54 4F`).

- [ ] **Step 2: Add `Win32_System_Registry` and `Win32_Graphics_Gdi` to `alacritty/Cargo.toml`**

In `[target.'cfg(windows)'.dependencies]` `windows-sys` features, add `"Win32_System_Registry"` and `"Win32_Graphics_Gdi"`.

- [ ] **Step 3: Create `alacritty/src/fonts.rs` with TDD unit tests and implementation**

Implement:
- `struct BundledFont { file_name: &'static str, display_name: &'static str, bytes: &'static [u8] }` containing all 8 static TTFs via `include_bytes!`.
- `pub const BUNDLED_FONT_FAMILIES: &[&str] = &["JetBrains Mono", "Cascadia Mono", "Fira Code"];`
- `pub fn extract_fonts_to_dir(dir: &Path) -> Result<Vec<(&'static str, PathBuf)>, io::Error>` (creates `dir`, writes each `.ttf` only if missing or length differs — idempotent!).
- `pub fn ensure_bundled_fonts_installed()`:
  - On `#[cfg(windows)]`: resolves `%LOCALAPPDATA%\Microsoft\Windows\Fonts` via `dirs::data_local_dir()`, calls `extract_fonts_to_dir`, registers each font in `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Fonts` (`RegCreateKeyExW` + `RegSetValueExW` with `REG_SZ` UTF-16 nul-terminated full path), and calls `AddFontResourceW` so DirectWrite immediately discovers all 3 font families on first launch! Logs warnings on failure without panicking.
  - On `#[cfg(not(windows))]`: clean no-op (or logs debug).
- Unit tests:
  - `all_bundled_fonts_have_valid_sfnt_headers`: verifies all 8 `BUNDLED_FONTS` start with `[0x00, 0x01, 0x00, 0x00]` or `b"OTTO"`.
  - `extract_fonts_to_dir_is_idempotent`: extracts into `tempfile::tempdir()`, verifies all 8 files & byte lengths match, calls a second time and verifies unchanged mtime/contents.

- [ ] **Step 4: Wire `fonts::ensure_bundled_fonts_installed()` in `main.rs`, update `font.rs` & `scrolling.rs`, and create `THIRD_PARTY_NOTICES.md`**

1. In `alacritty/src/main.rs`: declare `mod fonts;` and call `fonts::ensure_bundled_fonts_installed();` at the start of `alacritty(options)` before `EventLoop::with_user_event()`.
2. In `alacritty/src/config/font.rs`: change Windows default family from `"Consolas"` to `"JetBrains Mono"`, add `set_normal_family` & `set_size` (with temporary `#[allow(dead_code)]` until Task 4).
3. In `alacritty/src/config/scrolling.rs`: add `pub fn set_history(&mut self, lines: u32)` clamped to `MAX_SCROLLBACK_LINES` (temporary `#[allow(dead_code)]` until Task 4).
4. Create `THIRD_PARTY_NOTICES.md` documenting Alacritty (`Apache-2.0`), FAROTERM additions (`MIT OR Apache-2.0`), `resvg` (`MPL-2.0`), Lucide Icons (`ISC`), JetBrains Mono (`OFL-1.1`), Cascadia Mono (`OFL-1.1`), and Fira Code (`OFL-1.1`).

- [ ] **Step 5: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm fonts::tests
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All tests PASS, 0 warnings in new/modified files.

- [ ] **Step 6: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/res/fonts/ alacritty/src/fonts.rs alacritty/Cargo.toml alacritty/src/main.rs alacritty/src/config/font.rs alacritty/src/config/scrolling.rs THIRD_PARTY_NOTICES.md
git -C E:\gemmini\FAROTERM commit -m "feat(fonts): bundle OFL terminal fonts with Windows DirectWrite registration and notices"
```

---

### Task 3: Theme Presets (`settings/presets.rs`), PowerShell 5/7 Detection (`settings/shells.rs`) & Explorer Context Menu (`settings/explorer.rs`)

**Files:**
- Create: `alacritty/src/settings/presets.rs`
- Create: `alacritty/src/settings/shells.rs`
- Create: `alacritty/src/settings/explorer.rs`
- Create (minimal shell, expanded in Task 4): `alacritty/src/settings/mod.rs`
- Modify: `alacritty/src/main.rs` (declare `mod settings;`)

**Interfaces:**
- Consumes: `crate::config::color::Colors`, `crate::display::color::Rgb`, `windows-sys` (`Win32_System_Registry`).
- Produces:
  - `crate::settings::presets::{ThemePreset, THEME_PRESETS, match_preset}` (6 curated presets: *FAROTERM Dark*, *Tokyo Night*, *Catppuccin Mocha*, *Gruvbox Dark*, *One Dark*, *Solarized Light*, with `apply_to_colors(&self, colors: &mut Colors)`).
  - `crate::settings::shells::{ShellOption, detect_available_shells, detect_shells_with}` (explicit PowerShell 5 vs PowerShell 7 vs CMD vs WSL detection).
  - `crate::settings::explorer::{is_explorer_context_menu_enabled, set_explorer_context_menu_enabled, is_explorer_menu_supported, format_launch_command}` (Per-User HKCU Windows Explorer `"In FAROTERM öffnen"` toggle + non-Windows stub).

- [ ] **Step 1: Create `alacritty/src/settings/presets.rs` with 6 curated themes and unit tests**

Include all 6 themes with full `primary` (`background`, `foreground`), `normal` (8 ANSI colors), and `bright` (8 ANSI colors), `apply_to_colors(&self, colors: &mut Colors)`, `match_preset(colors: &Colors) -> Option<usize>`, and unit tests proving every preset roundtrips through `apply_to_colors` -> `match_preset == Some(idx)` and custom colors return `None`.

- [ ] **Step 2: Create `alacritty/src/settings/shells.rs` with PowerShell 5 / PowerShell 7 detection and unit tests**

Implement:
- `ShellOption { pub label: String, pub program: Option<String> }`
- `detect_shells_with<F: Fn(&str) -> Option<PathBuf>>(probe: F) -> Vec<ShellOption>`:
  - Always starts with `ShellOption { label: "Auto (Default)".into(), program: None }`.
  - Probes PowerShell 5 (`powershell.exe` / `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`) -> `"PowerShell 5 (powershell.exe)"`.
  - Probes PowerShell 7 (`pwsh.exe` / `%ProgramFiles%\PowerShell\7\pwsh.exe` / `%ProgramFiles%\PowerShell\7-preview\pwsh.exe`) -> `"PowerShell 7 (pwsh.exe)"`.
  - Probes `cmd.exe` -> `"Command Prompt (cmd.exe)"`.
  - Probes `wsl.exe` -> `"WSL (wsl.exe)"`.
- `pub fn detect_available_shells() -> Vec<ShellOption>` using real PATH + standard Windows paths (and Unix shells on `#[cfg(not(windows))]`).
- Unit tests proving both PS5-only and PS5+PS7+CMD+WSL environments are detected accurately in deterministic order.

- [ ] **Step 3: Create `alacritty/src/settings/explorer.rs` with HKCU Windows Explorer integration and unit tests**

Implement:
- `pub fn format_launch_command(exe_path: &Path) -> String` -> `format!("\"{}\" --working-directory \"%V\"", exe_path.display())`
- `pub fn format_icon_value(exe_path: &Path) -> String` -> `format!("{},0", exe_path.display())`
- `pub fn is_explorer_menu_supported() -> bool` (`true` on Windows, `false` on non-Windows)
- `pub fn is_explorer_context_menu_enabled() -> bool` (checks `HKCU\Software\Classes\Directory\Background\shell\FAROTERM`)
- `pub fn set_explorer_context_menu_enabled(enabled: bool) -> Result<(), String>` (creates or deletes both `Software\Classes\Directory\Background\shell\FAROTERM` and `Software\Classes\Directory\shell\FAROTERM` under `HKEY_CURRENT_USER` using `windows-sys`, zero admin rights).
- Unit tests for `format_launch_command` and `format_icon_value`.

- [ ] **Step 4: Wire `alacritty/src/settings/mod.rs` and `mod settings;` in `main.rs`, run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm settings::
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All `settings::*` tests PASS, 0 warnings in new/modified files.

- [ ] **Step 5: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/settings/ alacritty/src/main.rs
git -C E:\gemmini\FAROTERM commit -m "feat(settings): add theme presets, PowerShell 5/7 detection, and Explorer context menu helpers"
```

---

### Task 4: `SettingsDraft`, `SettingsState` & Comment-Preserving `toml_edit` Persistence

**Files:**
- Modify: `alacritty/src/settings/mod.rs` (implement `SettingsCategory`, `SettingsDraft`, `SettingsState`, row adjustment/cycling/keyboard/reset/cancel logic, unit tests)
- Create: `alacritty/src/settings/persistence.rs` (implement `save_draft_to_path`, `save_draft` via `toml_edit::DocumentMut`, plus comprehensive comment-preserving + `UiConfig` roundtrip unit tests)
- Modify: `alacritty/src/config/font.rs`, `alacritty/src/config/scrolling.rs`, `alacritty/src/config/window.rs` (remove temporary `#[allow(dead_code)]` on setters now called by `SettingsDraft::apply_to_config`)

**Interfaces:**
- Consumes: `UiConfig`, `TabsConfig`, `TabBarVisibility`, `CursorShape`, `CursorBlinking`, `ConfigCursorStyle`, `Program`, `default_config_path()`, `THEME_PRESETS`, `match_preset`, `detect_available_shells`, `BUNDLED_FONT_FAMILIES`, `is_explorer_context_menu_enabled`, `toml_edit::DocumentMut`.
- Produces:
  - `SettingsCategory::{Appearance, Font, Cursor, TabsAndWindow, ShellAndScroll}` (`ALL`, `label()`, `next()`, `prev()`, `row_count()`)
  - `SettingsDraft::{from_config, apply_to_config, defaults_draft}`
  - `SettingsState::{open_with_config, close_and_revert, reset_to_defaults, adjust_row, toggle_row, select_category, move_selection, rows_for_active_category}`
  - `persistence::{save_draft_to_path, save_draft}`

- [ ] **Step 1: Implement `SettingsCategory`, `SettingsDraft`, and `SettingsState` in `alacritty/src/settings/mod.rs` with TDD unit tests**

Ensure:
- `SettingsDraft::from_config(&UiConfig, explorer_menu_enabled: bool)` accurately reads every field (`theme_preset`, `opacity_percent`, `padding_x`, `padding_y`, `font_family`, `font_size_half_pt`, `cursor_shape`, `cursor_blinking`, `tab_bar_visibility`, `dynamic_title`, `scrolling_history`, `shell_program`, `explorer_context_menu`).
- `SettingsDraft::apply_to_config(&self, base: &UiConfig) -> UiConfig` applies all fields cleanly (preserving untouched fields like keybindings/imports/custom colors when `theme_preset.is_none()`).
- `SettingsState::open_with_config` captures `original_config: Some(Rc::clone(config))`, builds `available_fonts` (deduplicated: `BUNDLED_FONT_FAMILIES` + `"Consolas"` + current `config.font.normal().family`), builds `available_shells` (deduplicated: `detect_available_shells()` + custom configured shell if not already listed).
- `SettingsState::rows_for_active_category(&self) -> Vec<SettingRowView>` returns pure label/value/control-kind descriptors (`Stepper`, `Toggle`, `Slider { fraction }`) so Task 5 (`layout.rs`) and Task 6 (`Display::draw_settings_overlay`) stay clean and decoupled!
- Unit tests covering `from_config` -> modify -> `apply_to_config`, `close_and_revert` returning original `Rc<UiConfig>`, row stepping/wrapping for every category, and `reset_to_defaults`.

- [ ] **Step 2: Implement `alacritty/src/settings/persistence.rs` with `toml_edit` roundtrip TDD tests**

Implement `save_draft_to_path(path: &Path, draft: &SettingsDraft) -> Result<(), String>`:
- Formats hex colors cleanly as `"#rrggbb"`.
- Preserves existing comments and unrelated sections (like `[[keyboard.bindings]]`).
- Writes `[window]` (`opacity`, `dynamic_title`, `padding.x`, `padding.y`), `[font]` (`size`, `normal.family`), `[cursor.style]` (`shape`, `blinking`), `[tabs]` (`visibility`), `[scrolling]` (`history`), `[terminal]` (`shell` set or removed when `None`), and `[colors.{primary,normal,bright}]` when `theme_preset.is_some()`.
- Creates parent directories if missing and writes cleanly.
- Unit tests in `tempfile::tempdir()`:
  1. Creating a brand new `faroterm.toml` in a non-existent nested folder -> deserializes cleanly back into `UiConfig` with every field matching the draft!
  2. Updating an existing `faroterm.toml` containing `# user comment` and `[[keyboard.bindings]]` -> comment and custom keybinding remain intact verbatim AND updated values deserialize cleanly into `UiConfig`!
  3. Saving `shell_program = None` removes a previously saved `terminal.shell` entry!

- [ ] **Step 3: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm settings::
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All `settings::*` tests PASS, 0 warnings in new/modified files.

- [ ] **Step 4: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/settings/ alacritty/src/config/font.rs alacritty/src/config/scrolling.rs alacritty/src/config/window.rs
git -C E:\gemmini\FAROTERM commit -m "feat(settings): add SettingsDraft, SettingsState, and comment-preserving toml_edit persistence"
```

---

### Task 5: Pure Settings Panel Geometry & Hit-Testing (`alacritty/src/settings/layout.rs`)

**Files:**
- Create: `alacritty/src/settings/layout.rs`
- Modify: `alacritty/src/settings/mod.rs` (export `pub mod layout;` and hold `pub layout: SettingsLayout` on `SettingsState`)

**Interfaces:**
- Consumes: `TabBarRect` (reuse clean pixel rect!), `SettingsCategory`, `SettingRowView`.
- Produces:
  - `SettingsHit::{OutsideBackdrop, Close, Category(SettingsCategory), RowPrev(usize), RowNext(usize), RowToggle(usize), Reset, Cancel, Save, PanelBody}` (`is_interactive()`)
  - `SettingsLayout::compute(window_width, window_height, top_inset, scale_factor, rows_len) -> Self`
  - `SettingsLayout::hit_test(&self, x, y) -> SettingsHit`

- [ ] **Step 1: Create `alacritty/src/settings/layout.rs` with geometry layout, hit-testing, and unit tests**

Compute centered modal card inside `y >= top_inset`:
- `backdrop_rect`: `(0, top_inset, window_width, (window_height - top_inset).max(0.0))`
- `panel_rect`: centered, width `(window_width - 48 * scale).clamp(320 * scale, 680 * scale).min(window_width)`, height `(avail_h - 36 * scale).clamp(260 * scale, 460 * scale).min(avail_h)`
- `header_rect`, `header_icon_rect`, `close_rect`, `close_icon_rect`
- `sidebar_rect` + 5 `category_rects: [(SettingsCategory, TabBarRect); 5]`
- `content_rect` + `row_layouts: Vec<SettingRowLayout>` (`row_rect`, `label_x`, `label_width`, `control_rect`, `prev_rect`, `next_rect`, `value_rect`)
- `footer_rect` + `reset_rect`, `cancel_rect`, `save_rect`, `status_x`, `status_width`
- Unit tests verifying:
  - Normal desktop window (1000×700, `top_inset = 32.0`): every hit zone (`OutsideBackdrop`, `Close`, each `Category`, `RowPrev`/`RowNext`, `Reset`, `Cancel`, `Save`, `PanelBody`) resolves accurately.
  - Small window (360×300): zero panics, all rectangles stay inside window bounds, `Save`/`Cancel` remain clickable.

- [ ] **Step 2: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm settings::layout::tests
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All tests PASS, 0 warnings in `alacritty/src/settings/`.

- [ ] **Step 3: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/settings/
git -C E:\gemmini\FAROTERM commit -m "feat(settings): add pure settings panel geometry layout and hit-testing"
```

---

### Task 6: GPU Settings Overlay Rendering (`Display::draw_settings_overlay`)

**Files:**
- Modify: `alacritty/src/display/mod.rs` (accept `settings: &mut SettingsState` in `Display::draw`, implement `Display::draw_settings_overlay` rendering backdrop, card, border, header + icons, sidebar, controls, opacity slider bar, footer buttons & status, restoring viewport/projection via `self.renderer.resize(&size_info)`)
- Modify: `alacritty/src/window_context.rs` (hold `settings: SettingsState` on `WindowContext` and pass `self.settings.open` to tab bar + `&mut self.settings` to `Display::draw`)

**Interfaces:**
- Consumes: `SettingsState`, `SettingsLayout`, `SettingsHit`, `SettingControlKind`, `TabBarColors`, `Renderer::{draw_rects, draw_string_at_pixel, draw_icon, ensure_icon_scale, resize}`, `IconId::{Settings, Close}`.
- Produces: Complete crisp GPU rendering of the settings overlay whenever `settings.open == true`, with zero draw cost when `settings.open == false`.

- [ ] **Step 1: Implement `Display::draw_settings_overlay` in `alacritty/src/display/mod.rs`**

Sequence cleanly right after `draw_tab_bar`:
1. If `!settings.open`, return immediately (zero frame overhead!).
2. Recompute `settings.layout = SettingsLayout::compute(...)` for the current `size_info`, `scale_factor`, and `rows.len()`.
3. Derive crisp surface/accent/hover/border colors via `TabBarColors::from_palette(...)` (plus panel card surface & semi-transparent dark backdrop `alpha = 0.55`).
4. Draw all rects in one batched `self.renderer.draw_rects(&size_info, metrics, overlay_rects)` call:
   - Backdrop (`0, top_inset, width, height - top_inset`, `Rgb::new(0, 0, 0)`, `0.55`)
   - Panel shadow/border + card fill + header divider + sidebar fill + active/hovered category pills + selected/hovered row highlights + stepper buttons (`<`, `>`) + opacity progress fill bar + footer divider + `Reset`/`Cancel`/`Save` buttons (with `Save` highlighted in `colors.accent`).
5. Draw all labels, values, header title (`"FAROTERM Settings"`), sidebar categories, `<`/`>` chevrons, footer status & button texts via `self.renderer.draw_string_at_pixel(...)` (with `StrShortener` for overflow safety!), then immediately restore `self.renderer.resize(&size_info)`.
6. Draw `IconId::Settings` in the panel header and `IconId::Close` in the panel close button via `self.renderer.draw_icon(...)`.
7. Mark full frame damage (`self.damage_tracker.frame().mark_fully_damaged()` and `next_frame().mark_fully_damaged()`) while open so backdrop transparency never leaves stale damage tiles.

- [ ] **Step 2: Wire `settings: SettingsState` field on `WindowContext` and pass into `Display::draw`**

Pass `self.settings.open` into `draw_tab_bar` (so the `⚙` gear highlights when open) and `&mut self.settings` into `Display::draw`.

- [ ] **Step 3: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All tests PASS, 0 warnings in modified files.

- [ ] **Step 4: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/display/mod.rs alacritty/src/window_context.rs
git -C E:\gemmini\FAROTERM commit -m "feat(settings): render GPU settings overlay on Display::draw"
```

---

### Task 7: Live Integration in `WindowContext` & `Processor` (Input Isolation, Live Preview, Save/Undo, `ConfigSaved` Sync & Dead-Code Cleanup)

**Files:**
- Modify: `alacritty/src/event.rs` (add `EventType::ConfigSaved(PathBuf)` so `Processor` updates `self.config` and starts/restarts `ConfigMonitor` if `faroterm.toml` was newly created!)
- Modify: `alacritty/src/window_context.rs` (wire `TabCommand::ToggleSettings`, mouse & keyboard interception while `settings.open`, live preview via `update_config`, `Save` -> `persistence::save_draft` + `explorer::set_explorer_context_menu_enabled` + `EventType::ConfigSaved`, `Cancel`/`Esc`/Backdrop -> revert to `original_config`, `Reset` -> defaults live preview)
- Modify: `alacritty/src/settings/mod.rs`, `alacritty/src/settings/layout.rs`, `alacritty/src/settings/presets.rs`, `alacritty/src/settings/shells.rs`, `alacritty/src/settings/explorer.rs`, `alacritty/src/settings/persistence.rs`, `alacritty/src/fonts.rs` (remove ALL remaining temporary `#[allow(dead_code)]` attributes!)

**Interfaces:**
- Consumes: `SettingsState`, `SettingsLayout`, `SettingsHit`, `persistence::save_draft`, `explorer::set_explorer_context_menu_enabled`, `TabCommand::ToggleSettings`.
- Produces: Complete end-to-end interactive Settings Panel with live preview, undo on cancel, comment-preserving save to `%APPDATA%\faroterm\faroterm.toml`, Explorer context menu toggle, and zero leftover `#[allow(dead_code)]` warnings.

- [ ] **Step 1: Add `EventType::ConfigSaved(PathBuf)` in `alacritty/src/event.rs`**

Handle `(EventType::ConfigSaved(path), _)` in `Processor::user_event`:
- Reloads `path` into `self.config` (and updates all other open windows cleanly), and if `self.config_monitor.is_none()` (because no `faroterm.toml` existed at startup) or `monitor.needs_restart(&paths)`, starts `ConfigMonitor::new(paths, self.proxy.clone())` so future manual edits to `faroterm.toml` also live-reload immediately!

- [ ] **Step 2: Wire full Settings interactivity in `alacritty/src/window_context.rs`**

1. **`toggle_settings()`:**
   - If closed: call `self.settings.open_with_config(&self.config)`, mark `dirty = true` + full damage.
   - If open: call `self.cancel_settings()` (reverts to `original_config` if unsaved!).
2. **`apply_settings_preview()`:**
   - Builds `Rc::new(self.settings.draft.apply_to_config(base))` and calls `self.update_config(preview_config)` (which immediately updates theme colors, font family/size, opacity, padding, cursor style, tab bar visibility, and dynamic title!).
3. **`save_settings(event_proxy)`:**
   - Calls `persistence::save_draft(&self.settings.draft)`:
     - On `Ok(path)`: if `explorer::is_explorer_menu_supported()` and `draft.explorer_context_menu != original_explorer_menu`, calls `explorer::set_explorer_context_menu_enabled(draft.explorer_context_menu)` (reporting error in `status_message` if registry fails, otherwise updating `original_explorer_menu`). Updates `original_config = Some(Rc::clone(&self.config))`, sets `dirty = false`, sets `status_message = Some("Saved to faroterm.toml".into())`, and sends `Event::new(EventType::ConfigSaved(path), None)` via `event_proxy`!
     - On `Err(err)`: sets `status_message = Some(format!("Save failed: {err}"))` without closing or losing user edits.
4. **`cancel_settings()`:**
   - Closes panel and restores `original_config` via `self.update_config(orig)` if `self.settings.dirty` was true, restores terminal mouse cursor, marks full damage.
5. **Input interception in `WindowContext::handle_event` when `self.settings.open`:**
   - Tab bar (`y < top_inset`) mouse events still route to tab bar (clicking `⚙` toggles settings closed!).
   - All `CursorMoved` / `MouseInput` / `MouseWheel` events with `y >= top_inset` route ONLY to Settings (`hover`, `CursorIcon::Pointer` on interactive hits, left-click on `Category` / `RowPrev` / `RowNext` / `RowToggle` / `Reset` / `Cancel` / `Save` / `Close` / `OutsideBackdrop`), never reaching `input::Processor`!
   - All `WindowEvent::KeyboardInput` events route ONLY to Settings (`Escape` -> cancel, `ArrowUp`/`ArrowDown` -> row nav, `ArrowLeft`/`ArrowRight` -> adjust value + live preview, `Tab`/`BackTab` -> category nav, `Enter`/`Space` -> toggle row or save if on button, `Ctrl+,` -> toggle closed), never leaking characters into PowerShell!
   - Note: `WindowEvent::Resized`, `ScaleFactorChanged`, `CloseRequested`, `Focused`, `Occluded`, and background tab `TerminalEvent`s continue to work normally while settings are open!
6. **Clean up ALL temporary `#[allow(dead_code)]` attributes** across `settings/` and `fonts.rs` and verify 0 warnings!

- [ ] **Step 3: Run full workspace tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All workspace tests PASS, 0 warnings in all M3 files, 0 leftover `#[allow(dead_code)]`.

- [ ] **Step 4: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/event.rs alacritty/src/window_context.rs alacritty/src/settings/ alacritty/src/fonts.rs
git -C E:\gemmini\FAROTERM commit -m "feat(settings): wire interactive settings input, live preview, save/undo, and ConfigSaved sync"
```

---

### Task 8: Full Workspace Verification, Windows Build & CLI Smoke Test

**Files:**
- Verification only (no code edits unless a regression is found)

**Interfaces:**
- Consumes: All Milestone 3 changes from Tasks 1–7.
- Produces: Verified green workspace test suite, 0 M3 clippy warnings, compiled `E:\gemmini\FAROTERM\target\debug\faroterm.exe`, and verified CLI output.

- [ ] **Step 1: Run full workspace test suite**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace
```
Expected: PASS across all 4 crates with all new M3 unit tests passing.

- [ ] **Step 2: Run clippy across workspace with `--cap-lints warn`**

Run:
```powershell
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace --all-targets -- --cap-lints warn
```
Expected: Exit 0, ZERO warnings in any file created or modified by Milestone 3.

- [ ] **Step 3: Build Windows `faroterm.exe` and verify binary & CLI**

Run:
```powershell
cargo build --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
Get-Item E:\gemmini\FAROTERM\target\debug\faroterm.exe | Select-Object FullName, Length, LastWriteTime
& "E:\gemmini\FAROTERM\target\debug\faroterm.exe" --version | Out-String
```
Expected: Build succeeds with 0 errors and 0 warnings; `faroterm.exe` exists and `--version` prints cleanly; `git status -sb` is clean (`## main`).
