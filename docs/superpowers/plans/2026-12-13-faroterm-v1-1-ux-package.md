# FAROTERM v1.1 UX Package Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** Deliver FAROTERM v1.1 (Windows 11 Dark Titlebar & Backdrop, Shell Profile Dropdown on `+`, Tab Rename / Drag-Reorder / Overflow Scroll, Settings Polish with Start Directory & About/Open Config, plus rebuilt v1.1.0 MSIX & Inno Setup installers).

**Spec:** `docs/superpowers/specs/2026-12-13-faroterm-v1-1-ux-design.md`

---

### Task 1: Windows 11 Dark Titlebar & Backdrop (`DwmSetWindowAttribute`)

**Files:**
- Modify: `alacritty/Cargo.toml`
- Modify: `alacritty/src/config/window.rs`
- Modify: `alacritty/src/display/window.rs`
- Modify: `alacritty/src/window_context.rs`

- [ ] Add `"Win32_Graphics_Dwm"` and `"Win32_UI_Shell"` features to `windows-sys` in `alacritty/Cargo.toml`.
- [ ] Add `WindowBackdrop` (`Auto`, `None`, `Mica`, `Acrylic`, `#[default] Auto`) and `pub backdrop: WindowBackdrop` to `WindowConfig` in `alacritty/src/config/window.rs`, plus `pub fn is_dark_background(rgb: Rgb) -> bool`.
- [ ] Add `Window::apply_windows_appearance(&self, dark_titlebar: bool, backdrop: WindowBackdrop)` in `alacritty/src/display/window.rs` (calls `DwmSetWindowAttribute` for `DWMWA_USE_IMMERSIVE_DARK_MODE` (`20`, fallback `19`) and `DWMWA_SYSTEMBACKDROP_TYPE` (`38`: `Auto=0, None=1, Mica=2, Acrylic=3`), updates `set_transparent` when backdrop is `Mica`/`Acrylic` or opacity < 1.0; safe no-op on non-Windows).
- [ ] Invoke `apply_windows_appearance` on window creation and inside `WindowContext::update_config` / `apply_live_settings`.
- [ ] Add unit tests for `WindowBackdrop` deserialization and `is_dark_background`, run `cargo test --bin faroterm`, commit.

---

### Task 2: Lucide Chevron Icons, Tab Data Model & Pure Layout (Overflow, Rename, Drag, Profile Menu)

**Files:**
- Create: `alacritty/res/icons/chevron-down.svg`
- Create: `alacritty/res/icons/chevron-left.svg`
- Create: `alacritty/res/icons/chevron-right.svg`
- Modify: `alacritty/src/renderer/icons.rs`
- Modify: `alacritty/src/tabs/mod.rs`
- Modify: `alacritty/src/tabs/bar.rs`

- [ ] Vendor Lucide `chevron-down.svg`, `chevron-left.svg`, `chevron-right.svg` and register `IconId::{ChevronDown, ChevronLeft, ChevronRight}` in `IconRenderer`.
- [ ] Extend `Tab` with `pub custom_title: Option<String>` and `display_title(&self) -> String`.
- [ ] Add `TabManager::move_tab(&mut self, from: usize, to: usize) -> bool` preserving `active` accurately.
- [ ] Add `TabCommand::CreateTabWithShell(Option<String>)` and `TabCommand::ToggleProfileMenu`.
- [ ] Add pure state structs `TabRenameState`, `TabDragState`, `ProfileMenuState`, and `ProfileMenuLayout` (`compute`, `hit_test`).
- [ ] Extend `TabBarLayout` & `TabBarState` with `scroll_offset`, `overflowing`, `scroll_left_rect`, `scroll_right_rect`, `profile_btn_rect`, `profile_icon_rect`, `TabBarHit::{ScrollLeft, ScrollRight, ProfileDropdown}`, `ensure_visible(index)`, `scroll_by(delta)`, and `drop_target_index(x)`.
- [ ] Add comprehensive unit tests for `move_tab`, `custom_title`, `TabRenameState`, overflow scrolling, `ProfileDropdown`, and `ProfileMenuLayout`; run `cargo test --bin faroterm`, commit.

---

### Task 3: Tab Bar Rendering & Interactive Wiring (Rename, Drag & Drop, Overflow Scroll, Profile Menu)

**Files:**
- Modify: `alacritty/src/display/mod.rs`
- Modify: `alacritty/src/window_context.rs`

- [ ] Render `<` / `>` overflow scroll buttons, `v` profile dropdown button, inline rename border + text + cursor inside the active renamed tab, drag-active indicator, and `Display::draw_profile_menu` popup overlay.
- [ ] Wire double-click on `Tab(index)` -> inline rename mode (intercepts keyboard input while active: printable chars, Backspace, Enter=commit, Esc=cancel, click outside=commit; empty string clears `custom_title`).
- [ ] Wire left-mouse press + horizontal drag (`>= 8px * scale`) -> live `move_tab` reordering without misfiring clicks/double-clicks.
- [ ] Wire `<` / `>` clicks and `MouseWheel` over tab bar to scroll `scroll_offset`; keep active tab visible via `ensure_visible` on create/select/close/resize.
- [ ] Wire `ProfileDropdown` left-click and `NewTab` right-click to toggle `ProfileMenuState`; clicking a shell entry spawns a new tab with that shell override (`create_new_tab_with_shell`) without altering global config; `Esc` / click outside dismisses.
- [ ] Run `cargo test --bin faroterm` and `cargo clippy --bin faroterm --tests -- --cap-lints warn`, commit.

---

### Task 4: Settings Polish (Window Backdrop, Start Directory & About Category with Open Config)

**Files:**
- Modify: `alacritty/src/settings/mod.rs`
- Modify: `alacritty/src/settings/layout.rs`
- Modify: `alacritty/src/settings/persistence.rs`
- Modify: `alacritty/src/display/mod.rs`
- Modify: `alacritty/src/window_context.rs`

- [ ] Add `SettingsCategory::About` (6 categories total) and `SettingControlKind::{Action, ReadOnly}`.
- [ ] Add `backdrop: WindowBackdrop` to `SettingsDraft` (`Appearance` row 1), applied live to `UiConfig` & DWM, persisted to `[window] backdrop`.
- [ ] Add `working_directory: Option<PathBuf>` to `SettingsDraft` + preset discovery (`Auto (Default)`, `Home (~)`, `Desktop`, `Documents`, `C:\` + preserving custom config path) under `Shell & Scroll`, persisted to `[general] working_directory`.
- [ ] Implement `About` category rows (`Version`, `License`, `Config File` with `Open File` action, `Config Folder` with `Open Folder` action) and OS shell-open helpers (`ShellExecuteW` on Windows, `open`/`xdg-open` on Unix, creating `faroterm.toml` first if missing).
- [ ] Update `SettingsLayout` for 6 categories (`max panel height 480.0 * scale`), `SettingsHit::RowAction(usize)`, and rendering for `Action` button & `ReadOnly` value.
- [ ] Add unit tests for `backdrop`, `working_directory` round-trip persistence, `About` rows, and layout geometry; run `cargo test --bin faroterm` and `cargo clippy`, commit.

---

### Task 5: Release v1.1.0 Bump, Full Verification, Final Review & Installer Rebuilds

**Files:**
- Modify: `alacritty/Cargo.toml`, `Cargo.lock`
- Modify: `alacritty/src/config/window.rs` (update literal version test assertion to `1.1.0`)
- Modify: `alacritty/windows/alacritty.rc` (`1,1,0,0` / `"1.1.0.0"`)
- Modify: `packaging/msix/AppxManifest.xml` (`1.1.0.0`)
- Regenerate: `packaging/inno/assets/wizard-sidebar*.bmp` (shows `v1.1.0` badge)

- [ ] Bump version to `1.1.0` across Cargo, RC, MSIX manifest, and regenerate Inno wizard BMPs.
- [ ] Run `cargo test --workspace` and `cargo clippy --bin faroterm --tests -- --cap-lints warn`.
- [ ] Run `packaging/msix/build-msix.ps1` -> verify `dist/FAROTERM-1.1.0-x64.msix`.
- [ ] Run `packaging/inno/build-inno.ps1 -SkipCargoBuild` -> verify `dist/FAROTERM-1.1.0-Setup.exe` (unsigned).
- [ ] Perform Final Whole-Milestone Branch Review and confirm clean `git status`.
