# FAROTERM Milestone 2: Tabs Subsystem Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a native GPU-accelerated multi-tab subsystem to FAROTERM with multiple `Term`/PTY sessions per window, type-safe `TabId` event routing, a top OpenGL tab bar with Iconify Lucide SVG icons, full keyboard & mouse controls, and live-reloadable `[tabs]` config in `faroterm.toml`.

**Architecture:** `WindowContext` owns a `TabManager<Tab>` (each `Tab` encapsulates its own `Term`, `Notifier`, PTY loop, title, and search state) while sharing one OpenGL `Display`. `SizeInfo` gains `top_inset` (`padding_top() = padding_y + top_inset`, `padding_bottom() = padding_y`) so the terminal viewport, cursor, mouse selection, IME, and message bar shift cleanly below the tab bar. Pure geometry/hit-testing lives in `tabs/bar.rs`, vendored Iconify Lucide SVGs rasterize at DPI scale via `resvg` into a dedicated OpenGL `IconRenderer`, and `Display::draw` draws the tab bar using existing `RectRenderer` + pixel-viewport `TextRenderer` + `IconRenderer`.

**Tech Stack:** Rust 2024 edition (`rustc 1.100.0`), `winit 0.30.9`, `glutin 0.32.2`, OpenGL 3.3 Core / GLES2, `resvg` (pure Rust SVG rasterizer, `default-features = false`), Iconify Lucide SVGs (ISC license).

**Spec:** `docs/superpowers/specs/2026-12-12-faroterm-tabs-design.md`

## Global Constraints

- Repository path: `E:\gemmini\FAROTERM`, local Git branch `main`.
- Target platform priority: Windows-first, while keeping non-Windows `#[cfg(...)]` branches compilable.
- Internal workspace crate names (`alacritty`, `alacritty_terminal`, `alacritty_config`, `alacritty_config_derive`) MUST NOT be renamed.
- Strict lints in `alacritty/src/main.rs` (`#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]`, `#![cfg_attr(clippy, deny(warnings))]`) MUST pass with 0 warnings on all new and modified files (check via `cargo clippy --bin faroterm --tests -- --cap-lints warn`).
- In-app icons MUST come from Iconify (`https://icon-sets.iconify.design/`, Lucide set: `terminal`, `plus`, `x`, `settings`).
- Existing `Action` tab variants (`CreateNewTab`, `SelectNextTab`, `SelectPreviousTab`, `SelectTab1`..`SelectTab9`, `SelectLastTab`) MUST be reused; add only `Action::CloseTab`.
- Keep changes focused on M2 (no drag-and-drop tab reorder, no tab renaming, no split panes, no settings UI yet).

---

### Task 1: `[tabs]` Configuration & Keybindings (`TabsConfig`, `Action::CloseTab`, Default Bindings)

**Files:**
- Create: `alacritty/src/config/tabs.rs`
- Modify: `alacritty/src/config/mod.rs:13-28` (export `pub mod tabs;`)
- Modify: `alacritty/src/config/ui_config.rs:1-95` (add `pub tabs: TabsConfig`)
- Modify: `alacritty/src/config/bindings.rs:220-230`, `544-565`, and `mod tests`
- Modify: `alacritty/src/input/mod.rs:410-445` (exhaustive match arm for `Action::CloseTab` — placeholder wired to `TabCommand` in Task 6)

**Interfaces:**
- Consumes: `alacritty_config_derive::ConfigDeserialize`, `serde::Serialize`, existing `Action` variants in `alacritty/src/config/bindings.rs`.
- Produces:
  - `crate::config::tabs::{TabBarVisibility, TabsConfig}` with `TabsConfig::is_bar_visible(&self, tab_count: usize) -> bool`.
  - `UiConfig.tabs: TabsConfig`.
  - `Action::CloseTab` and Windows/Linux default tab bindings in `common_keybindings()` (`Ctrl+Shift+T` -> `CreateNewTab`, `Ctrl+Shift+W` -> `CloseTab`, `Ctrl+Tab` -> `SelectNextTab`, `Ctrl+Shift+Tab` -> `SelectPreviousTab`, `Ctrl+1..9` -> `SelectTab1..SelectTab9`).

- [ ] **Step 1: Create `alacritty/src/config/tabs.rs` with TDD unit tests and implementation**

Create `alacritty/src/config/tabs.rs`:
```rust
use serde::Serialize;

use alacritty_config_derive::ConfigDeserialize;

/// Controls when the tab bar is displayed.
#[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabBarVisibility {
    /// Always show the tab bar, even with a single tab.
    #[default]
    Always,

    /// Show the tab bar only when two or more tabs are open.
    Auto,

    /// Never show the tab bar.
    Never,
}

/// Tab bar configuration (`[tabs]` in `faroterm.toml`).
#[derive(ConfigDeserialize, Serialize, Default, Debug, Clone, PartialEq, Eq)]
pub struct TabsConfig {
    /// Tab bar visibility mode.
    pub visibility: TabBarVisibility,
}

impl TabsConfig {
    /// Return whether the tab bar should be visible for the given number of open tabs.
    #[inline]
    pub fn is_bar_visible(&self, tab_count: usize) -> bool {
        match self.visibility {
            TabBarVisibility::Always => true,
            TabBarVisibility::Auto => tab_count > 1,
            TabBarVisibility::Never => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UiConfig;

    #[test]
    fn default_tabs_config_is_always_visible() {
        let config = TabsConfig::default();
        assert_eq!(config.visibility, TabBarVisibility::Always);
        assert!(config.is_bar_visible(1));
        assert!(config.is_bar_visible(3));
    }

    #[test]
    fn visibility_modes_deserialize_from_toml() {
        let always: UiConfig = toml::from_str("[tabs]\nvisibility = \"always\"\n").unwrap();
        assert_eq!(always.tabs.visibility, TabBarVisibility::Always);
        assert!(always.tabs.is_bar_visible(1));

        let auto: UiConfig = toml::from_str("[tabs]\nvisibility = \"auto\"\n").unwrap();
        assert_eq!(auto.tabs.visibility, TabBarVisibility::Auto);
        assert!(!auto.tabs.is_bar_visible(1));
        assert!(auto.tabs.is_bar_visible(2));

        let never: UiConfig = toml::from_str("[tabs]\nvisibility = \"never\"\n").unwrap();
        assert_eq!(never.tabs.visibility, TabBarVisibility::Never);
        assert!(!never.tabs.is_bar_visible(1));
        assert!(!never.tabs.is_bar_visible(5));
    }
}
```

- [ ] **Step 2: Wire `pub mod tabs;` in `alacritty/src/config/mod.rs` and `pub tabs: TabsConfig` in `alacritty/src/config/ui_config.rs`**

1. In `alacritty/src/config/mod.rs`, add `pub mod tabs;` alphabetically next to `pub mod terminal;`.
2. In `alacritty/src/config/ui_config.rs`, import `use crate::config::tabs::TabsConfig;` and add to `pub struct UiConfig`:
```rust
    /// Tab bar configuration.
    pub tabs: TabsConfig,
```

- [ ] **Step 3: Add `Action::CloseTab`, Windows/Linux default tab keybindings, and tests**

1. In `alacritty/src/config/bindings.rs`:
   - Under `CreateNewTab,` add:
     ```rust
     /// Close the active tab (closes window if it is the last tab).
     CloseTab,
     ```
   - In `common_keybindings()` (change `#[cfg(not(any(target_os = "macos", test)))]` to `#[cfg(not(target_os = "macos"))]` so tests can directly verify `common_keybindings()` while keeping `#[cfg(test)] pub fn platform_key_bindings() -> Vec<KeyBinding>` empty for existing tests):
     Add inside `bindings!(KeyBinding; ...)`:
     ```rust
     // Tab management.
     "t",    ModifiersState::CONTROL | ModifiersState::SHIFT; Action::CreateNewTab;
     "w",    ModifiersState::CONTROL | ModifiersState::SHIFT; Action::CloseTab;
     Tab,    ModifiersState::CONTROL;                         Action::SelectNextTab;
     Tab,    ModifiersState::CONTROL | ModifiersState::SHIFT; Action::SelectPreviousTab;
     "1",    ModifiersState::CONTROL;                         Action::SelectTab1;
     "2",    ModifiersState::CONTROL;                         Action::SelectTab2;
     "3",    ModifiersState::CONTROL;                         Action::SelectTab3;
     "4",    ModifiersState::CONTROL;                         Action::SelectTab4;
     "5",    ModifiersState::CONTROL;                         Action::SelectTab5;
     "6",    ModifiersState::CONTROL;                         Action::SelectTab6;
     "7",    ModifiersState::CONTROL;                         Action::SelectTab7;
     "8",    ModifiersState::CONTROL;                         Action::SelectTab8;
     "9",    ModifiersState::CONTROL;                         Action::SelectTab9;
     ```
   - Add unit tests in `alacritty/src/config/bindings.rs` `mod tests`:
     ```rust
     #[test]
     fn close_tab_action_deserializes() {
         let binding: KeyBinding =
             toml::from_str(r#"key = "W", mods = "Control|Shift", action = "CloseTab""#).unwrap();
         assert_eq!(binding.action, Action::CloseTab);
     }

     #[cfg(not(target_os = "macos"))]
     #[test]
     fn common_keybindings_include_tab_shortcuts() {
         let bindings = common_keybindings();
         let has = |action: Action| bindings.iter().any(|b| b.action == action);
         assert!(has(Action::CreateNewTab));
         assert!(has(Action::CloseTab));
         assert!(has(Action::SelectNextTab));
         assert!(has(Action::SelectPreviousTab));
         assert!(has(Action::SelectTab1));
         assert!(has(Action::SelectTab9));
     }
     ```
2. In `alacritty/src/input/mod.rs`, add a temporary compile-clean arm next to the existing `Action::CreateNewTab` block (Task 6 replaces this with full `TabCommand` dispatch):
   ```rust
   Action::CloseTab => (),
   ```
   (Ensure no unreachable-pattern warnings on any platform.)

- [ ] **Step 4: Run tests & clippy check**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm config::tabs::tests
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm config::bindings::tests
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All tests PASS, 0 warnings in touched/created files.

- [ ] **Step 5: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/config/tabs.rs alacritty/src/config/mod.rs alacritty/src/config/ui_config.rs alacritty/src/config/bindings.rs alacritty/src/input/mod.rs
git -C E:\gemmini\FAROTERM commit -m "feat(tabs): add [tabs] config, CloseTab action, and default tab keybindings"
```

---

### Task 2: Pure Tab Data Model (`TabId`, `TabManager<T>`, `TabCommand`, `CloseOutcome`)

**Files:**
- Create: `alacritty/src/tabs/mod.rs`
- Modify: `alacritty/src/main.rs:30-50` (add `mod tabs;`)

**Interfaces:**
- Consumes: Standard library only (zero OpenGL / PTY dependency).
- Produces:
  - `crate::tabs::TabId(u64)` (`Copy, Clone, Debug, PartialEq, Eq, Hash`)
  - `crate::tabs::HasTabId` trait (`fn id(&self) -> TabId;`)
  - `crate::tabs::CloseOutcome<T>` (`Closed { removed: T, new_active: usize } | LastTabClosed(T) | InvalidIndex`)
  - `crate::tabs::TabManager<T>` (`new`, `len`, `is_empty`, `active_index`, `active`, `active_mut`, `tabs`, `tabs_mut`, `get`, `get_mut`, `next_id`, `push_and_activate`, `select`, `select_next`, `select_prev`, `select_last`, `close_index`, plus `index_by_id` / `by_id_mut` when `T: HasTabId`)
  - `crate::tabs::TabCommand` (`CreateNewTab | CloseActiveTab | CloseTab(usize) | SelectTab(usize) | SelectNextTab | SelectPreviousTab | SelectLastTab`)

- [ ] **Step 1: Create `alacritty/src/tabs/mod.rs` with TDD unit tests and implementation**

Create `alacritty/src/tabs/mod.rs`:
```rust
//! Tab data model and management.

/// Unique, monotonically increasing identifier for a tab within a window.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct TabId(pub u64);

/// Trait implemented by tab items that carry a [`TabId`].
pub trait HasTabId {
    fn id(&self) -> TabId;
}

/// Outcome of attempting to close a tab by index.
#[derive(Debug, PartialEq, Eq)]
pub enum CloseOutcome<T> {
    /// Tab was removed and at least one tab remains open.
    Closed { removed: T, new_active: usize },
    /// The removed tab was the last tab in the window.
    LastTabClosed(T),
    /// The requested index was out of bounds.
    InvalidIndex,
}

/// Deferred tab mutations queued during input processing and executed after releasing term lock.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum TabCommand {
    CreateNewTab,
    CloseActiveTab,
    CloseTab(usize),
    SelectTab(usize),
    SelectNextTab,
    SelectPreviousTab,
    SelectLastTab,
}

/// Manages the ordered list of open tabs and active selection for a single window.
#[derive(Debug)]
pub struct TabManager<T> {
    tabs: Vec<T>,
    active: usize,
    next_id: u64,
}

impl<T> TabManager<T> {
    /// Create a manager containing the initial tab (`TabId(0)`).
    pub fn new(initial: T) -> Self {
        Self { tabs: vec![initial], active: 0, next_id: 1 }
    }

    /// Allocate the next unique [`TabId`].
    pub fn next_id(&mut self) -> TabId {
        let id = TabId(self.next_id);
        self.next_id += 1;
        id
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    #[inline]
    pub fn active_index(&self) -> usize {
        self.active
    }

    #[inline]
    pub fn active(&self) -> &T {
        &self.tabs[self.active]
    }

    #[inline]
    pub fn active_mut(&mut self) -> &mut T {
        &mut self.tabs[self.active]
    }

    #[inline]
    pub fn tabs(&self) -> &[T] {
        &self.tabs
    }

    #[inline]
    pub fn tabs_mut(&mut self) -> &mut [T] {
        &mut self.tabs
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<&T> {
        self.tabs.get(index)
    }

    #[inline]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.tabs.get_mut(index)
    }

    /// Append a new tab and make it active, returning its index.
    pub fn push_and_activate(&mut self, tab: T) -> usize {
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.active
    }

    /// Activate tab at `index`. Returns `true` if the active tab changed.
    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() || index == self.active {
            return false;
        }
        self.active = index;
        true
    }

    /// Activate the next tab with wrap-around. Returns `true` if active tab changed.
    pub fn select_next(&mut self) -> bool {
        if self.tabs.len() <= 1 {
            return false;
        }
        self.active = (self.active + 1) % self.tabs.len();
        true
    }

    /// Activate the previous tab with wrap-around. Returns `true` if active tab changed.
    pub fn select_prev(&mut self) -> bool {
        if self.tabs.len() <= 1 {
            return false;
        }
        self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        true
    }

    /// Activate the last tab. Returns `true` if active tab changed.
    pub fn select_last(&mut self) -> bool {
        if self.tabs.is_empty() {
            return false;
        }
        self.select(self.tabs.len() - 1)
    }

    /// Close the tab at `index`, adjusting `active` cleanly.
    pub fn close_index(&mut self, index: usize) -> CloseOutcome<T> {
        if index >= self.tabs.len() {
            return CloseOutcome::InvalidIndex;
        }

        if self.tabs.len() == 1 {
            let removed = self.tabs.remove(0);
            self.active = 0;
            return CloseOutcome::LastTabClosed(removed);
        }

        let removed = self.tabs.remove(index);
        if index < self.active {
            self.active -= 1;
        } else if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }

        CloseOutcome::Closed { removed, new_active: self.active }
    }
}

impl<T: HasTabId> TabManager<T> {
    /// Locate a tab's current index by its [`TabId`].
    pub fn index_by_id(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id() == id)
    }

    /// Borrow a tab mutably by its [`TabId`].
    pub fn by_id_mut(&mut self, id: TabId) -> Option<&mut T> {
        self.tabs.iter_mut().find(|tab| tab.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq)]
    struct MockTab {
        id: TabId,
        name: &'static str,
    }

    impl HasTabId for MockTab {
        fn id(&self) -> TabId {
            self.id
        }
    }

    fn mock(id: u64, name: &'static str) -> MockTab {
        MockTab { id: TabId(id), name }
    }

    #[test]
    fn push_select_and_wrap_around() {
        let mut mgr = TabManager::new(mock(0, "t0"));
        assert_eq!(mgr.len(), 1);
        assert_eq!(mgr.active_index(), 0);
        assert!(!mgr.select_next());
        assert!(!mgr.select_prev());

        let id1 = mgr.next_id();
        assert_eq!(id1, TabId(1));
        assert_eq!(mgr.push_and_activate(mock(id1.0, "t1")), 1);
        assert_eq!(mgr.active().name, "t1");

        let id2 = mgr.next_id();
        assert_eq!(id2, TabId(2));
        mgr.push_and_activate(mock(id2.0, "t2"));
        assert_eq!(mgr.active_index(), 2);

        // Wrap around forward: 2 -> 0
        assert!(mgr.select_next());
        assert_eq!(mgr.active_index(), 0);

        // Wrap around backward: 0 -> 2
        assert!(mgr.select_prev());
        assert_eq!(mgr.active_index(), 2);

        // Out-of-bounds select is ignored
        assert!(!mgr.select(99));
        assert_eq!(mgr.active_index(), 2);

        // Select existing
        assert!(mgr.select(1));
        assert_eq!(mgr.active().name, "t1");
        assert!(!mgr.select(1));
    }

    #[test]
    fn close_adjusts_active_index_and_handles_last_tab() {
        let mut mgr = TabManager::new(mock(0, "t0"));
        mgr.push_and_activate(mock(1, "t1"));
        mgr.push_and_activate(mock(2, "t2"));
        mgr.select(1); // active = t1

        // Closing left of active shifts active left (1 -> 0, still t1)
        assert_eq!(
            mgr.close_index(0),
            CloseOutcome::Closed { removed: mock(0, "t0"), new_active: 0 }
        );
        assert_eq!(mgr.active().name, "t1");

        // Closing out of bounds returns InvalidIndex
        assert_eq!(mgr.close_index(5), CloseOutcome::InvalidIndex);

        // Closing last-positioned active tab clamps to new last
        mgr.select(1); // active = t2
        assert_eq!(
            mgr.close_index(1),
            CloseOutcome::Closed { removed: mock(2, "t2"), new_active: 0 }
        );
        assert_eq!(mgr.active().name, "t1");

        // Closing final remaining tab returns LastTabClosed
        assert_eq!(mgr.close_index(0), CloseOutcome::LastTabClosed(mock(1, "t1")));
        assert!(mgr.is_empty());
    }

    #[test]
    fn lookup_by_tab_id() {
        let mut mgr = TabManager::new(mock(0, "t0"));
        mgr.push_and_activate(mock(1, "t1"));
        assert_eq!(mgr.index_by_id(TabId(0)), Some(0));
        assert_eq!(mgr.index_by_id(TabId(1)), Some(1));
        assert_eq!(mgr.index_by_id(TabId(42)), None);
        assert_eq!(mgr.by_id_mut(TabId(0)).unwrap().name, "t0");
    }
}
```

- [ ] **Step 2: Declare `mod tabs;` in `alacritty/src/main.rs`**

Add `mod tabs;` (with `#[allow(dead_code)]` temporarily until Task 6 wires `WindowContext` if needed — verify with `cargo check` / `cargo clippy` so zero warnings!).

- [ ] **Step 3: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm tabs::tests
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All 3 tests PASS, 0 warnings in `alacritty/src/tabs/mod.rs`.

- [ ] **Step 4: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/tabs/mod.rs alacritty/src/main.rs
git -C E:\gemmini\FAROTERM commit -m "feat(tabs): add pure TabId, TabManager, and TabCommand data model"
```

---

### Task 3: Tab Bar Geometry Layout & Hit-Testing (`alacritty/src/tabs/bar.rs`)

**Files:**
- Create: `alacritty/src/tabs/bar.rs`
- Modify: `alacritty/src/tabs/mod.rs` (add `pub mod bar;`)

**Interfaces:**
- Consumes: Standard library only (pure geometry, zero OpenGL dependency).
- Produces:
  - `crate::tabs::bar::{TabBarRect, TabBarHit, TabSlotLayout, TabBarLayout, TabBarState}`
  - `TabBarLayout::compute(window_width: f32, top_inset: f32, cell_width: f32, scale_factor: f32, tab_count: usize, active_index: usize, hovered: Option<TabBarHit>) -> Self`
  - `TabBarLayout::hit_test(&self, x: f32, y: f32) -> Option<TabBarHit>`
  - `TabBarLayout::bar_height(cell_height: f32, scale_factor: f32) -> f32`

- [ ] **Step 1: Create `alacritty/src/tabs/bar.rs` with geometry layout, hit-testing, and comprehensive unit tests**

Create `alacritty/src/tabs/bar.rs`:
```rust
//! Pure geometry layout and hit-testing for the top tab bar.

/// Pixel-space rectangle in top-down window coordinates (`(0, 0)` at top-left).
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TabBarRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl TabBarRect {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    #[inline]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.width > 0.0
            && self.height > 0.0
            && x >= self.x
            && x < self.x + self.width
            && y >= self.y
            && y < self.y + self.height
    }
}

/// Interactive element hit inside the tab bar.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum TabBarHit {
    Tab(usize),
    CloseTab(usize),
    NewTab,
    EmptyBar,
}

impl TabBarHit {
    /// Whether hovering this target should display a pointer hand cursor.
    #[inline]
    pub fn is_interactive(self) -> bool {
        matches!(self, Self::Tab(_) | Self::CloseTab(_) | Self::NewTab)
    }
}

/// Computed layout for a single tab slot.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TabSlotLayout {
    pub index: usize,
    pub tab_rect: TabBarRect,
    pub icon_rect: Option<TabBarRect>,
    pub title_x: f32,
    pub title_width: f32,
    pub title_max_chars: usize,
    pub close_rect: Option<TabBarRect>,
    pub close_icon_rect: Option<TabBarRect>,
}

/// Full computed geometry of the tab bar for one frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabBarLayout {
    pub bar_rect: Option<TabBarRect>,
    pub separator_rect: Option<TabBarRect>,
    pub tabs: Vec<TabSlotLayout>,
    pub new_tab_rect: Option<TabBarRect>,
    pub new_tab_icon_rect: Option<TabBarRect>,
}

impl TabBarLayout {
    /// Compute canonical tab bar height in physical pixels.
    #[inline]
    pub fn bar_height(cell_height: f32, scale_factor: f32) -> f32 {
        (cell_height * 1.6).max(30.0 * scale_factor).round()
    }

    /// Compute tab bar geometry for the current window state.
    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        window_width: f32,
        top_inset: f32,
        cell_width: f32,
        scale_factor: f32,
        tab_count: usize,
        active_index: usize,
        hovered: Option<TabBarHit>,
    ) -> Self {
        if top_inset <= 0.0 || window_width <= 0.0 || tab_count == 0 {
            return Self::default();
        }

        let bar_rect = TabBarRect::new(0.0, 0.0, window_width, top_inset);
        let separator_rect = TabBarRect::new(0.0, (top_inset - 1.0).max(0.0), window_width, 1.0);

        let button_size = top_inset.min(window_width);
        let available_for_tabs = (window_width - button_size).max(0.0);

        let min_tab_width = 72.0 * scale_factor;
        let max_tab_width = 220.0 * scale_factor;
        let raw_tab_width = available_for_tabs / tab_count as f32;
        let tab_width = if raw_tab_width < min_tab_width {
            raw_tab_width.max(24.0 * scale_factor).min(available_for_tabs)
        } else {
            raw_tab_width.min(max_tab_width)
        };

        let pad_x = (8.0 * scale_factor).round();
        let gap = (6.0 * scale_factor).round();
        let term_icon_size = (14.0 * scale_factor).round();
        let close_btn_size = (20.0 * scale_factor).round().min(top_inset - 2.0).max(12.0);
        let close_icon_size = (12.0 * scale_factor).round();
        let narrow_threshold = 80.0 * scale_factor;

        let mut tabs = Vec::with_capacity(tab_count);
        let mut cursor_x = 0.0;

        for index in 0..tab_count {
            if cursor_x + tab_width > available_for_tabs + 0.5 && index > 0 {
                break;
            }
            let actual_width = tab_width.min((available_for_tabs - cursor_x).max(0.0));
            if actual_width <= 0.0 {
                break;
            }

            let tab_rect = TabBarRect::new(cursor_x, 0.0, actual_width, (top_inset - 1.0).max(0.0));

            let is_active = index == active_index;
            let is_hovered =
                matches!(hovered, Some(TabBarHit::Tab(i) | TabBarHit::CloseTab(i)) if i == index);
            let show_close = (actual_width >= narrow_threshold || is_active || is_hovered)
                && actual_width >= close_btn_size + pad_x;

            let (close_rect, close_icon_rect) = if show_close {
                let cx = cursor_x + actual_width - pad_x / 2.0 - close_btn_size;
                let cy = ((tab_rect.height - close_btn_size) / 2.0).floor().max(0.0);
                let btn = TabBarRect::new(cx, cy, close_btn_size, close_btn_size);
                let ix = cx + ((close_btn_size - close_icon_size) / 2.0).floor();
                let iy = cy + ((close_btn_size - close_icon_size) / 2.0).floor();
                (Some(btn), Some(TabBarRect::new(ix, iy, close_icon_size, close_icon_size)))
            } else {
                (None, None)
            };

            let show_icon = actual_width >= term_icon_size + pad_x * 2.0 + close_btn_size;
            let icon_rect = if show_icon {
                let ix = cursor_x + pad_x;
                let iy = ((tab_rect.height - term_icon_size) / 2.0).floor().max(0.0);
                Some(TabBarRect::new(ix, iy, term_icon_size, term_icon_size))
            } else {
                None
            };

            let title_x = match icon_rect {
                Some(r) => r.x + r.width + gap,
                None => cursor_x + pad_x,
            };
            let title_right = match close_rect {
                Some(r) => (r.x - gap * 0.5).max(title_x),
                None => (cursor_x + actual_width - pad_x).max(title_x),
            };
            let title_width = (title_right - title_x).max(0.0);
            let title_max_chars =
                if cell_width > 0.0 { (title_width / cell_width).floor() as usize } else { 0 };

            tabs.push(TabSlotLayout {
                index,
                tab_rect,
                icon_rect,
                title_x,
                title_width,
                title_max_chars,
                close_rect,
                close_icon_rect,
            });

            cursor_x += actual_width;
        }

        let new_tab_x = cursor_x.min((window_width - button_size).max(0.0));
        let new_tab_rect = TabBarRect::new(new_tab_x, 0.0, button_size, (top_inset - 1.0).max(0.0));
        let plus_size = (14.0 * scale_factor).round();
        let new_tab_icon_rect = TabBarRect::new(
            new_tab_x + ((button_size - plus_size) / 2.0).floor(),
            ((new_tab_rect.height - plus_size) / 2.0).floor().max(0.0),
            plus_size,
            plus_size,
        );

        Self {
            bar_rect: Some(bar_rect),
            separator_rect: Some(separator_rect),
            tabs,
            new_tab_rect: Some(new_tab_rect),
            new_tab_icon_rect: Some(new_tab_icon_rect),
        }
    }

    /// Hit-test pixel coordinates `(x, y)` against the tab bar.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<TabBarHit> {
        let bar_rect = self.bar_rect?;
        if !bar_rect.contains(x, y) {
            return None;
        }

        for slot in &self.tabs {
            if let Some(close_rect) = slot.close_rect {
                if close_rect.contains(x, y) {
                    return Some(TabBarHit::CloseTab(slot.index));
                }
            }
            if slot.tab_rect.contains(x, y) {
                return Some(TabBarHit::Tab(slot.index));
            }
        }

        if let Some(new_tab_rect) = self.new_tab_rect {
            if new_tab_rect.contains(x, y) {
                return Some(TabBarHit::NewTab);
            }
        }

        Some(TabBarHit::EmptyBar)
    }
}

/// Runtime tab bar UI state cached per window.
#[derive(Debug, Default)]
pub struct TabBarState {
    pub hovered: Option<TabBarHit>,
    pub layout: TabBarLayout,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_bar_produces_empty_layout_and_no_hits() {
        let layout = TabBarLayout::compute(800.0, 0.0, 8.0, 1.0, 2, 0, None);
        assert!(layout.bar_rect.is_none());
        assert!(layout.tabs.is_empty());
        assert_eq!(layout.hit_test(10.0, 10.0), None);
    }

    #[test]
    fn hit_test_prioritizes_close_then_tab_then_new_tab_then_empty() {
        let layout = TabBarLayout::compute(800.0, 32.0, 8.0, 1.0, 2, 0, None);
        assert_eq!(layout.tabs.len(), 2);

        let tab0 = layout.tabs[0];
        let close0 = tab0.close_rect.expect("close button visible at normal width");
        assert_eq!(
            layout.hit_test(close0.x + 1.0, close0.y + 1.0),
            Some(TabBarHit::CloseTab(0))
        );
        assert_eq!(
            layout.hit_test(tab0.tab_rect.x + 4.0, 16.0),
            Some(TabBarHit::Tab(0))
        );

        let new_btn = layout.new_tab_rect.unwrap();
        assert_eq!(
            layout.hit_test(new_btn.x + 4.0, 16.0),
            Some(TabBarHit::NewTab)
        );

        // Far right beyond new-tab button is empty bar
        assert_eq!(layout.hit_test(790.0, 16.0), Some(TabBarHit::EmptyBar));

        // Below tab bar returns None
        assert_eq!(layout.hit_test(10.0, 35.0), None);
    }

    #[test]
    fn narrow_window_and_many_tabs_do_not_panic_and_keep_new_tab_button() {
        let layout = TabBarLayout::compute(100.0, 30.0, 8.0, 1.0, 25, 0, None);
        let new_btn = layout.new_tab_rect.expect("new tab button must remain reachable");
        assert!(new_btn.x >= 0.0 && new_btn.x + new_btn.width <= 100.0 + 0.5);
        assert_eq!(layout.hit_test(new_btn.x + 2.0, 15.0), Some(TabBarHit::NewTab));
    }

    #[test]
    fn bar_height_respects_dpi_and_cell_height() {
        assert_eq!(TabBarLayout::bar_height(16.0, 1.0), 30.0);
        assert_eq!(TabBarLayout::bar_height(24.0, 1.0), 38.0);
        assert_eq!(TabBarLayout::bar_height(16.0, 2.0), 60.0);
    }
}
```

- [ ] **Step 2: Export `pub mod bar;` in `alacritty/src/tabs/mod.rs`**

Add `pub mod bar;` at the top of `alacritty/src/tabs/mod.rs`.

- [ ] **Step 3: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm tabs::bar::tests
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All 4 tests PASS, 0 warnings in `alacritty/src/tabs/`.

- [ ] **Step 4: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/tabs/bar.rs alacritty/src/tabs/mod.rs
git -C E:\gemmini\FAROTERM commit -m "feat(tabs): add pure tab bar geometry layout and hit-testing"
```

---

### Task 4: Iconify Lucide SVG Assets & GPU `IconRenderer` (`resvg` + GLSL3/GLES2 Shader)

**Files:**
- Modify: `alacritty/Cargo.toml` (add `resvg = { version = "0.45", default-features = false }`)
- Create: `alacritty/res/icons/terminal.svg` (`lucide:terminal`, ISC license)
- Create: `alacritty/res/icons/plus.svg` (`lucide:plus`, ISC license)
- Create: `alacritty/res/icons/x.svg` (`lucide:x`, ISC license)
- Create: `alacritty/res/icons/settings.svg` (`lucide:settings`, ISC license — asset prep for M3)
- Create: `alacritty/res/icon.v.glsl`
- Create: `alacritty/res/icon.f.glsl`
- Create: `alacritty/src/renderer/icons.rs`
- Modify: `alacritty/src/renderer/mod.rs` (expose `pub mod icons;` and integrate `icon_renderer: IconRenderer` into `Renderer`)

**Interfaces:**
- Consumes: `resvg` crate, `crate::renderer::shader::{ShaderProgram, ShaderVersion}`, `crate::display::color::Rgb`, `crate::display::SizeInfo`, `crate::gl`.
- Produces:
  - `crate::renderer::icons::{IconId, IconRenderer, rasterize_svg}`
  - `IconId::{Terminal, Plus, Close, Settings}`
  - `Renderer::draw_icon(&mut self, icon: IconId, x: f32, y: f32, width: f32, height: f32, color: Rgb, alpha: f32, size_info: &SizeInfo)`
  - `Renderer::ensure_icon_scale(&mut self, scale_factor: f32)`

- [ ] **Step 1: Add `resvg` dependency to `alacritty/Cargo.toml`**

In `alacritty/Cargo.toml` `[dependencies]`, add alphabetically:
```toml
resvg = { version = "0.45", default-features = false }
```

- [ ] **Step 2: Create the 4 vendored Iconify Lucide SVG files in `alacritty/res/icons/`**

1. `alacritty/res/icons/terminal.svg` (Iconify `lucide:terminal`):
```xml
<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="4 17 10 11 4 5"/><line x1="12" x2="20" y1="19" y2="19"/></svg>
```
2. `alacritty/res/icons/plus.svg` (Iconify `lucide:plus`):
```xml
<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14"/><path d="M12 5v14"/></svg>
```
3. `alacritty/res/icons/x.svg` (Iconify `lucide:x`):
```xml
<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 6 6 18"/><path d="m6 6 12 12"/></svg>
```
4. `alacritty/res/icons/settings.svg` (Iconify `lucide:settings`):
```xml
<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#ffffff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/></svg>
```

- [ ] **Step 3: Create `alacritty/res/icon.v.glsl` and `alacritty/res/icon.f.glsl`**

1. `alacritty/res/icon.v.glsl`:
```glsl
#if defined(GLES2_RENDERER)
attribute vec2 aPos;
attribute vec2 aUv;

varying vec2 vUv;
#else
layout (location = 0) in vec2 aPos;
layout (location = 1) in vec2 aUv;

out vec2 vUv;
#endif

void main() {
    vUv = aUv;
    gl_Position = vec4(aPos.x, aPos.y, 0.0, 1.0);
}
```
2. `alacritty/res/icon.f.glsl`:
```glsl
#if defined(GLES2_RENDERER)
precision mediump float;
varying vec2 vUv;
uniform sampler2D uIconTex;
uniform vec4 uColor;
#define FRAG_COLOR gl_FragColor
#define TEX_SAMPLE texture2D
#else
in vec2 vUv;
out vec4 FragColor;
uniform sampler2D uIconTex;
uniform vec4 uColor;
#define FRAG_COLOR FragColor
#define TEX_SAMPLE texture
#endif

void main() {
    vec4 texel = TEX_SAMPLE(uIconTex, vUv);
    FRAG_COLOR = vec4(uColor.rgb, texel.a * uColor.a);
}
```

- [ ] **Step 4: Create `alacritty/src/renderer/icons.rs` with `rasterize_svg`, `IconRenderer`, and unit tests**

Create `alacritty/src/renderer/icons.rs`:
```rust
//! DPI-aware SVG icon rasterization and OpenGL textured-quad renderer for Iconify icons.

use std::mem::size_of;
use std::ptr;

use crate::display::SizeInfo;
use crate::display::color::Rgb;
use crate::gl;
use crate::gl::types::*;
use crate::renderer::Error;
use crate::renderer::shader::{ShaderProgram, ShaderVersion};

const ICON_SHADER_V: &str = include_str!("../../res/icon.v.glsl");
const ICON_SHADER_F: &str = include_str!("../../res/icon.f.glsl");

const SVG_TERMINAL: &str = include_str!("../../res/icons/terminal.svg");
const SVG_PLUS: &str = include_str!("../../res/icons/plus.svg");
const SVG_CLOSE: &str = include_str!("../../res/icons/x.svg");
const SVG_SETTINGS: &str = include_str!("../../res/icons/settings.svg");

/// Logical UI icons bundled from Iconify Lucide (`https://icon-sets.iconify.design/lucide/`).
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum IconId {
    Terminal = 0,
    Plus = 1,
    Close = 2,
    Settings = 3,
}

impl IconId {
    pub const ALL: [IconId; 4] = [Self::Terminal, Self::Plus, Self::Close, Self::Settings];

    pub const fn svg_source(self) -> &'static str {
        match self {
            Self::Terminal => SVG_TERMINAL,
            Self::Plus => SVG_PLUS,
            Self::Close => SVG_CLOSE,
            Self::Settings => SVG_SETTINGS,
        }
    }
}

/// Rasterize an SVG document into an RGBA8 buffer (`size_px * size_px * 4` bytes).
pub fn rasterize_svg(svg: &str, size_px: u32) -> Result<Vec<u8>, String> {
    if size_px == 0 {
        return Err("icon size must be greater than zero".to_string());
    }

    let options = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(svg, &options)
        .map_err(|err| format!("failed to parse icon SVG: {err}"))?;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(size_px, size_px)
        .ok_or_else(|| format!("failed to allocate {size_px}x{size_px} icon pixmap"))?;

    let tree_size = tree.size();
    let sx = size_px as f32 / tree_size.width();
    let sy = size_px as f32 / tree_size.height();
    let transform = resvg::tiny_skia::Transform::from_scale(sx, sy);

    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // Unpremultiply RGB for clean straight-alpha sampling (alpha channel is used directly in shader).
    Ok(pixmap.take())
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
struct IconVertex {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
}

/// OpenGL renderer for rasterized Iconify UI icons.
#[derive(Debug)]
pub struct IconRenderer {
    program: ShaderProgram,
    vao: GLuint,
    vbo: GLuint,
    u_color: GLint,
    u_icon_tex: GLint,
    textures: [GLuint; 4],
    raster_size_px: u32,
    is_glsl3: bool,
    dual_source_blending: bool,
}

impl IconRenderer {
    pub fn new(shader_version: ShaderVersion, dual_source_blending: bool) -> Result<Self, Error> {
        let is_glsl3 = matches!(shader_version, ShaderVersion::Glsl3);
        let header = if is_glsl3 { None } else { Some("#define GLES2_RENDERER\n") };
        let program = ShaderProgram::new(shader_version, header, ICON_SHADER_V, ICON_SHADER_F)?;

        let u_color = program.get_uniform_location(c"uColor")?;
        let u_icon_tex = program.get_uniform_location(c"uIconTex")?;

        let mut vao: GLuint = 0;
        let mut vbo: GLuint = 0;
        let mut textures: [GLuint; 4] = [0; 4];

        unsafe {
            if is_glsl3 {
                gl::GenVertexArrays(1, &mut vao);
                gl::BindVertexArray(vao);
            }

            gl::GenBuffers(1, &mut vbo);
            gl::BindBuffer(gl::ARRAY_BUFFER, vbo);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                (6 * size_of::<IconVertex>()) as isize,
                ptr::null(),
                gl::STREAM_DRAW,
            );

            if is_glsl3 {
                gl::VertexAttribPointer(
                    0,
                    2,
                    gl::FLOAT,
                    gl::FALSE,
                    size_of::<IconVertex>() as i32,
                    ptr::null(),
                );
                gl::EnableVertexAttribArray(0);
                gl::VertexAttribPointer(
                    1,
                    2,
                    gl::FLOAT,
                    gl::FALSE,
                    size_of::<IconVertex>() as i32,
                    (2 * size_of::<f32>()) as *const _,
                );
                gl::EnableVertexAttribArray(1);
                gl::BindVertexArray(0);
            }

            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
            gl::GenTextures(textures.len() as i32, textures.as_mut_ptr());
        }

        let mut renderer = Self {
            program,
            vao,
            vbo,
            u_color,
            u_icon_tex,
            textures,
            raster_size_px: 0,
            is_glsl3,
            dual_source_blending,
        };
        renderer.ensure_scale(1.0);
        Ok(renderer)
    }

    /// Re-rasterize bundled icons if DPI scale changed.
    pub fn ensure_scale(&mut self, scale_factor: f32) {
        let target_px = (24.0 * scale_factor.clamp(1.0, 4.0)).round() as u32;
        if target_px == self.raster_size_px {
            return;
        }
        self.raster_size_px = target_px;

        for icon in IconId::ALL {
            if let Ok(rgba) = rasterize_svg(icon.svg_source(), target_px) {
                let tex = self.textures[icon as usize];
                unsafe {
                    gl::ActiveTexture(gl::TEXTURE0);
                    gl::BindTexture(gl::TEXTURE_2D, tex);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
                    gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
                    gl::TexImage2D(
                        gl::TEXTURE_2D,
                        0,
                        gl::RGBA as i32,
                        target_px as i32,
                        target_px as i32,
                        0,
                        gl::RGBA,
                        gl::UNSIGNED_BYTE,
                        rgba.as_ptr().cast(),
                    );
                    gl::BindTexture(gl::TEXTURE_2D, 0);
                }
            }
        }
    }

    /// Draw a single icon in top-down window pixel coordinates.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        icon: IconId,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: Rgb,
        alpha: f32,
        size_info: &SizeInfo,
    ) {
        if width <= 0.0 || height <= 0.0 || size_info.width() <= 0.0 || size_info.height() <= 0.0 {
            return;
        }

        let half_w = size_info.width() / 2.0;
        let half_h = size_info.height() / 2.0;
        let x0 = x / half_w - 1.0;
        let x1 = (x + width) / half_w - 1.0;
        let y0 = 1.0 - y / half_h;
        let y1 = 1.0 - (y + height) / half_h;

        let vertices = [
            IconVertex { x: x0, y: y0, u: 0.0, v: 0.0 },
            IconVertex { x: x1, y: y0, u: 1.0, v: 0.0 },
            IconVertex { x: x1, y: y1, u: 1.0, v: 1.0 },
            IconVertex { x: x0, y: y0, u: 0.0, v: 0.0 },
            IconVertex { x: x1, y: y1, u: 1.0, v: 1.0 },
            IconVertex { x: x0, y: y1, u: 0.0, v: 1.0 },
        ];

        unsafe {
            gl::Viewport(0, 0, size_info.width() as i32, size_info.height() as i32);
            gl::BlendFunc(gl::SRC_ALPHA, gl::ONE_MINUS_SRC_ALPHA);

            gl::UseProgram(self.program.id());
            gl::Uniform4f(
                self.u_color,
                f32::from(color.r) / 255.0,
                f32::from(color.g) / 255.0,
                f32::from(color.b) / 255.0,
                alpha,
            );
            gl::Uniform1i(self.u_icon_tex, 0);

            gl::ActiveTexture(gl::TEXTURE0);
            gl::BindTexture(gl::TEXTURE_2D, self.textures[icon as usize]);

            if self.is_glsl3 {
                gl::BindVertexArray(self.vao);
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, self.vbo);
            gl::BufferSubData(
                gl::ARRAY_BUFFER,
                0,
                (vertices.len() * size_of::<IconVertex>()) as isize,
                vertices.as_ptr().cast(),
            );

            if !self.is_glsl3 {
                gl::VertexAttribPointer(
                    0,
                    2,
                    gl::FLOAT,
                    gl::FALSE,
                    size_of::<IconVertex>() as i32,
                    ptr::null(),
                );
                gl::EnableVertexAttribArray(0);
                gl::VertexAttribPointer(
                    1,
                    2,
                    gl::FLOAT,
                    gl::FALSE,
                    size_of::<IconVertex>() as i32,
                    (2 * size_of::<f32>()) as *const _,
                );
                gl::EnableVertexAttribArray(1);
            }

            gl::DrawArrays(gl::TRIANGLES, 0, 6);

            if !self.is_glsl3 {
                gl::DisableVertexAttribArray(0);
                gl::DisableVertexAttribArray(1);
            } else {
                gl::BindVertexArray(0);
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, 0);
            gl::BindTexture(gl::TEXTURE_2D, 0);
            gl::UseProgram(0);

            // Restore Alacritty's standard blend mode for dual-source text rendering.
            if self.dual_source_blending {
                gl::BlendFunc(gl::SRC1_COLOR, gl::ONE_MINUS_SRC1_COLOR);
            }
        }
    }
}

impl Drop for IconRenderer {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteTextures(self.textures.len() as i32, self.textures.as_ptr());
            gl::DeleteBuffers(1, &self.vbo);
            if self.is_glsl3 && self.vao != 0 {
                gl::DeleteVertexArrays(1, &self.vao);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_iconify_svgs_rasterize_at_1x_and_2x_dpi() {
        for &size_px in &[16u32, 32u32] {
            for icon in IconId::ALL {
                let rgba = rasterize_svg(icon.svg_source(), size_px)
                    .unwrap_or_else(|e| panic!("failed to rasterize {icon:?} at {size_px}px: {e}"));
                assert_eq!(rgba.len(), (size_px * size_px * 4) as usize);
                let visible_pixels = rgba.chunks_exact(4).filter(|px| px[3] > 0).count();
                assert!(
                    visible_pixels > 0,
                    "icon {icon:?} at {size_px}px produced an empty transparent bitmap"
                );
            }
        }
    }

    #[test]
    fn rasterize_rejects_zero_size() {
        assert!(rasterize_svg(IconId::Plus.svg_source(), 0).is_err());
    }
}
```

- [ ] **Step 5: Wire `IconRenderer` into `alacritty/src/renderer/mod.rs`**

1. Add `pub mod icons;` in `alacritty/src/renderer/mod.rs` and `use crate::renderer::icons::{IconId, IconRenderer};`.
2. Add `icon_renderer: IconRenderer` field to `pub struct Renderer`, instantiate `IconRenderer::new(ShaderVersion::Glsl3, true)` / `IconRenderer::new(ShaderVersion::Gles2, allow_dsb)` in `Renderer::new`.
3. Expose `pub fn ensure_icon_scale(&mut self, scale_factor: f32)` and `pub fn draw_icon(...)` on `Renderer` (with `#[allow(dead_code)]` only until Task 7 calls them if needed, and verify 0 warnings!).

- [ ] **Step 6: Run tests & clippy**

Run (first run may need `BypassSandbox: true` to fetch `resvg` from crates.io):
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm renderer::icons::tests
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: Both icon rasterization tests PASS, 0 warnings in `alacritty/src/renderer/icons.rs` and `alacritty/src/renderer/mod.rs`.

- [ ] **Step 7: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/Cargo.toml Cargo.lock alacritty/res/icons/ alacritty/res/icon.v.glsl alacritty/res/icon.f.glsl alacritty/src/renderer/icons.rs alacritty/src/renderer/mod.rs
git -C E:\gemmini\FAROTERM commit -m "feat(renderer): add Iconify Lucide SVG assets and GPU IconRenderer"
```

---

### Task 5: `SizeInfo` with `top_inset` & OpenGL Viewport/Coordinate Alignment

**Files:**
- Modify: `alacritty/src/display/mod.rs:144-290`, `380-490`, `650-770`, `965-1140`, and add `#[cfg(test)] mod tests`
- Modify: `alacritty/src/display/cursor.rs:15-28`
- Modify: `alacritty/src/display/damage.rs:226-236`
- Modify: `alacritty/src/display/window.rs:450-462`
- Modify: `alacritty/src/renderer/mod.rs:329-341`
- Modify: `alacritty/src/renderer/rects.rs:140-156`, `464-482`
- Modify: `alacritty/src/renderer/text/mod.rs:199-221`
- Modify: `alacritty/src/event.rs:1815-1832`
- Modify: `alacritty/src/message_bar.rs:38-46`

**Interfaces:**
- Consumes: `crate::tabs::bar::TabBarLayout::bar_height`.
- Produces:
  - `SizeInfo::top_inset(&self) -> T`
  - `SizeInfo::padding_top(&self) -> T` (`self.padding_y + self.top_inset`)
  - `SizeInfo::padding_bottom(&self) -> T` (`self.padding_y`)
  - `SizeInfo::with_top_inset(width, height, cell_width, cell_height, padding_x, padding_y, top_inset, dynamic_padding)` (keep `SizeInfo::new(...)` calling `with_top_inset(..., 0.0)` so existing callers and tests stay intact!)
  - `Display::set_tab_bar_visible(&mut self, visible: bool)` (updates `tab_bar_visible` + recalculates `top_inset` and sets `pending_update.dirty = true` when visibility changes).

- [ ] **Step 1: Add failing unit tests for `SizeInfo::with_top_inset` in `alacritty/src/display/mod.rs`**

Add a `#[cfg(test)] mod tests` block at the bottom of `alacritty/src/display/mod.rs` (or extend existing tests if present):
```rust
#[cfg(test)]
mod size_info_tests {
    use super::*;

    #[test]
    fn size_info_top_inset_shifts_padding_top_and_excludes_tab_bar_from_contains_point() {
        let size = SizeInfo::with_top_inset(800.0, 600.0, 10.0, 20.0, 4.0, 4.0, 32.0, false);
        assert_eq!(size.top_inset(), 32.0);
        assert_eq!(size.padding_top(), 36.0);
        assert_eq!(size.padding_bottom(), 4.0);
        // Available vertical space: 600 - 36 - 4 = 560 -> 28 lines of 20px.
        assert_eq!(size.screen_lines(), 28);

        // Inside tab bar (y = 16) -> NOT inside terminal grid
        assert!(!size.contains_point(100, 16));
        // Inside top padding below tab bar (y = 35) -> NOT inside terminal grid
        assert!(!size.contains_point(100, 35));
        // Inside terminal grid (y = 50) -> inside terminal grid
        assert!(size.contains_point(100, 50));
    }
}
```

- [ ] **Step 2: Run test to verify RED**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm size_info_tests
```
Expected: FAIL (`with_top_inset` / `padding_top` not found).

- [ ] **Step 3: Implement `top_inset` in `SizeInfo` and update all coordinate call sites**

1. In `alacritty/src/display/mod.rs`:
   - Add `top_inset: T` field to `SizeInfo<T = f32>` and map it in `impl From<SizeInfo<f32>> for SizeInfo<u32>`.
   - Add `top_inset(&self) -> T`, `padding_top(&self) -> T` (`where T: std::ops::Add<Output = T>`), `padding_bottom(&self) -> T`.
   - Implement `SizeInfo::with_top_inset(...)`:
     ```rust
     let available_height = (height - top_inset).max(0.0);
     if dynamic_padding {
         padding_x = Self::dynamic_padding(padding_x.floor(), width, cell_width);
         padding_y = Self::dynamic_padding(padding_y.floor(), available_height, cell_height);
     }
     let lines = (available_height - 2. * padding_y) / cell_height;
     let screen_lines = cmp::max(lines as usize, MIN_SCREEN_LINES);
     ```
   - Update `SizeInfo::contains_point`:
     ```rust
     y <= (self.padding_top() + self.screen_lines as f32 * self.cell_height) as usize
         && y > self.padding_top() as usize
     ```
   - Add `top_inset: f32` field on `Display` (initialized from `config.tabs.is_bar_visible(1)` in `Display::new` using `TabBarLayout::bar_height(cell_height, window.scale_factor as f32)`, and updated inside `Display::handle_update` so resizes and font changes recalculate `top_inset` automatically via `set_tab_bar_visible(&mut self, visible: bool)`).
   - Update `Display::draw` message bar `y`, `highlight_damage` (`terminal_end`, `end_top`, `text_area_bottom`) to use `padding_top()` / `padding_bottom()`.
2. Update all remaining `padding_y` sites:
   - `alacritty/src/renderer/mod.rs`: `set_viewport` uses `size.padding_bottom() as i32` and `size.height() as i32 - size.padding_top() as i32 - size.padding_bottom() as i32`.
   - `alacritty/src/renderer/text/mod.rs`: `update_projection` uses `height - size.padding_top() - size.padding_bottom()`.
   - `alacritty/src/renderer/rects.rs`: line 149 uses `size.padding_top()`; line 468 uses `size_info.height() - size_info.padding_top()`.
   - `alacritty/src/display/cursor.rs`: line 20 uses `size_info.padding_top()`.
   - `alacritty/src/display/damage.rs`: line 229 uses `size_info.height() - size_info.padding_top()`.
   - `alacritty/src/display/window.rs`: line 456 uses `size.padding_top()`.
   - `alacritty/src/event.rs`: line 1823 (`Mouse::point`) uses `size.padding_top() as usize`.
   - `alacritty/src/message_bar.rs`: line 42 uses `size_info.height() - size_info.padding_top() - size_info.padding_bottom()`.

- [ ] **Step 4: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All unit tests PASS, 0 warnings in modified files.

- [ ] **Step 5: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/display/ alacritty/src/renderer/ alacritty/src/event.rs alacritty/src/message_bar.rs
git -C E:\gemmini\FAROTERM commit -m "feat(display): add SizeInfo top_inset and align viewport and coordinates"
```

---

### Task 6: Multi-Tab `WindowContext`, `Tab` Lifecycle, `TabId` Event Routing & Keyboard Dispatch

**Files:**
- Modify: `alacritty/src/tabs/mod.rs` (add `pub struct Tab` with `impl HasTabId` and `impl Drop`)
- Modify: `alacritty/src/event.rs` (`EventProxy` carries `tab_id: TabId`, `EventType::Terminal(TabId, TerminalEvent)`, `EventType::CloseWindow`, `ActionContext` tab command hook, `Processor::user_event` multi-tab `Wakeup`/`Exit`/`CloseWindow` handling, `WindowEvent::CloseRequested` -> `CloseWindow`)
- Modify: `alacritty/src/input/mod.rs` (wire `CreateNewTab`, `CloseTab`, `SelectNextTab`, `SelectPreviousTab`, `SelectTab1`..`SelectTab9`, `SelectLastTab` on `#[cfg(not(target_os = "macos"))]` to `ctx.tab_command(...)`, and `Action::Quit` -> `CloseWindow`)
- Modify: `alacritty/src/window_context.rs` (replace single `terminal`/`notifier`/`search_state` with `tabs: TabManager<Tab>`, `tab_bar: TabBarState`, `tab_commands: Vec<TabCommand>`, `window_options: WindowOptions`, `window_focused: bool`; implement `spawn_tab`, `execute_tab_command`, background `TerminalEvent` routing, resize-all-tabs, live-reload `tabs.visibility` update, OS title sync)

**Interfaces:**
- Consumes: `TabId`, `TabManager<T>`, `TabCommand`, `CloseOutcome`, `TabBarState` (Tasks 2–3), `TabsConfig::is_bar_visible` (Task 1), `Display::set_tab_bar_visible` (Task 5).
- Produces:
  - Working multi-tab `WindowContext` where keyboard shortcuts (`Ctrl+Shift+T`, `Ctrl+Shift+W`, `Ctrl+Tab`, `Ctrl+Shift+Tab`, `Ctrl+1..9`) create, switch, and close independent ConPTY shells, background tabs route `Title`/`Exit`/`PtyWrite`/`ColorRequest` safely by `TabId`, closing the last tab closes the window, and resizing updates all tabs.

- [ ] **Step 1: Add `Tab` struct to `alacritty/src/tabs/mod.rs`**

Add `Tab` (holding `id`, `terminal`, `notifier`, `title`, `search_state`, `inline_search_state`, `cursor_blink_timed_out`, plus Unix `master_fd`/`shell_pid`), `impl HasTabId for Tab`, and `impl Drop for Tab { fn drop(&mut self) { let _ = self.notifier.0.send(Msg::Shutdown); } }`.

- [ ] **Step 2: Update `EventProxy`, `EventType`, `Processor::user_event`, and `ActionContext` in `alacritty/src/event.rs` & `alacritty/src/input/mod.rs`**

1. `EventProxy::new(proxy, window_id, tab_id)` sends `EventType::Terminal(self.tab_id, event)`.
2. Add `EventType::CloseWindow` to `enum EventType`.
3. In `Processor::user_event`:
   - `(EventType::Terminal(tab_id, TerminalEvent::Wakeup), Some(window_id))`: only mark `window_context.dirty = true` + `request_redraw()` if `window_context.is_active_tab(*tab_id)`.
   - `(EventType::Terminal(tab_id, TerminalEvent::Exit), Some(window_id))`: call `window_context.handle_tab_exit(*tab_id)`; remove window & exit event loop ONLY if it returns `true` (last tab closed and `!hold`).
   - `(EventType::CloseWindow, Some(window_id))`: remove window from `self.windows`, unschedule window timers, exit event loop if `self.windows.is_empty() && !self.cli_options.daemon`.
4. Add `fn tab_command(&mut self, command: TabCommand);` and `fn close_window(&mut self);` to `input::ActionContext` trait (and implement on `event::ActionContext` & test `MockActionContext` if present in `input/mod.rs` tests).
5. In `alacritty/src/input/mod.rs`:
   - Wire `Action::CreateNewTab`, `Action::CloseTab`, `Action::SelectNextTab`, `Action::SelectPreviousTab`, `Action::SelectTab1`..`SelectTab9`, `Action::SelectLastTab` on `#[cfg(not(target_os = "macos"))]` to `ctx.tab_command(...)`.
   - Wire `Action::Quit` and `WindowEvent::CloseRequested` to `ctx.close_window()` (so closing the window closes all tabs cleanly!).

- [ ] **Step 3: Refactor `WindowContext` in `alacritty/src/window_context.rs` for multi-tab management**

1. Extract `fn create_tab(id: TabId, display: &Display, config: &UiConfig, options: &WindowOptions, proxy: EventLoopProxy<Event>) -> Result<Tab, Box<dyn Error>>` (reused for both initial tab and `TabCommand::CreateNewTab`).
2. Store `tabs: TabManager<Tab>`, `tab_bar: TabBarState`, `tab_commands: Vec<TabCommand>`, `window_options: WindowOptions`, `window_focused: bool` on `WindowContext` (removing the old `impl Drop for WindowContext` since `Drop for Tab` handles every tab's PTY shutdown automatically!).
3. In `WindowContext::handle_event`:
   - Route background-tab `EventType::Terminal(tab_id, term_event)` (where `tab_id != active_id`) directly before locking active tab:
     - `Title(t)` → update `tab.title = t; self.dirty = true;`
     - `ResetTitle` → `tab.title = self.config.window.identity.title.clone(); self.dirty = true;`
     - `PtyWrite(text)` → `tab.notifier.notify(text.into_bytes());`
     - `ColorRequest(idx, fmt)` → answer from `tab.terminal.lock().colors()[idx]` or `self.display.colors[idx]` to `tab.notifier`
     - `TextAreaSizeRequest(fmt)` → answer from `self.display.size_info` to `tab.notifier`
     - `Wakeup | Bell | CursorBlinkingChange | MouseCursorDirty | ClipboardStore(..) | ClipboardLoad(..) | Exit | ChildExit(_)` → no-op in background (`Exit` already handled by `Processor::user_event`).
   - Track `WindowEvent::Focused(is_focused)` in `self.window_focused`.
   - For active tab `TerminalEvent::Title(t)` / `ResetTitle`, update `active_tab.title` AND mark `self.dirty = true` (in addition to updating OS window title).
   - After draining `self.event_queue` and dropping the `Term` lock, drain and execute `self.tab_commands`:
     - `CreateNewTab`: allocate `TabId`, call `Self::create_tab(...)` (log error on failure without crashing), push & activate, sync focus & title, update `display.set_tab_bar_visible(...)`, mark full damage + `dirty = true`.
     - `CloseActiveTab` / `CloseTab(idx)`: `self.tabs.close_index(idx)`:
       - `LastTabClosed(_)` → send `EventType::CloseWindow` via `event_proxy`!
       - `Closed { .. }` → sync focus & OS title for new active tab, update `display.set_tab_bar_visible(...)`, mark full damage + `dirty = true`.
     - `SelectTab(idx)` / `SelectNextTab` / `SelectPreviousTab` / `SelectLastTab`: switch active tab, sync `is_focused`, update OS window title if `!preserve_title && config.window.dynamic_title`, mark full damage + `dirty = true`.
   - On `display.pending_update.dirty`: call `submit_display_update` for active tab, then resize all **other** tabs (`tab.terminal.lock().resize(self.display.size_info)` + `tab.notifier.on_resize(self.display.size_info.into())`) so every tab stays synchronized!
4. In `WindowContext::update_config`:
   - Update `set_options(self.config.term_options())` on **all** tabs.
   - Check `self.display.set_tab_bar_visible(self.config.tabs.is_bar_visible(self.tabs.len()))` so live-reloading `[tabs] visibility` immediately shows/hides the bar and resizes all tabs!

- [ ] **Step 4: Run full workspace tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All workspace tests PASS, 0 warnings in all touched files.

- [ ] **Step 5: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/tabs/mod.rs alacritty/src/event.rs alacritty/src/input/mod.rs alacritty/src/window_context.rs
git -C E:\gemmini\FAROTERM commit -m "feat(tabs): implement multi-tab WindowContext, TabId routing, and keyboard dispatch"
```

---

### Task 7: GPU Tab Bar Rendering (`Display::draw`) & Mouse Interaction (`WindowContext`)

**Files:**
- Modify: `alacritty/src/tabs/bar.rs` (add `TabBarItem<'a> { pub title: &'a str, pub active: bool }` + theme color derivation helper `TabBarColors::from_colors(&Colors)` with unit test)
- Modify: `alacritty/src/display/mod.rs` (pass tab bar items + `&mut TabBarState` to `Display::draw`, implement `Display::draw_tab_bar(...)` drawing rects via `RectRenderer`, titles via pixel-viewport `TextRenderer`, and Iconify icons via `IconRenderer`, then restoring terminal viewport & projection)
- Modify: `alacritty/src/renderer/mod.rs` (expose `draw_string_in_rect` or `resize_text_viewport` helper cleanly so `Display::draw_tab_bar` doesn't reach into private GL internals)
- Modify: `alacritty/src/window_context.rs` (intercept `CursorMoved`, `MouseInput`, and `CursorLeft` when `y < top_inset` to handle tab hover, pointer cursor, left-click switch/close/new-tab, and middle-click close)

**Interfaces:**
- Consumes: `TabBarLayout`, `TabBarHit`, `TabBarState` (Task 3), `Renderer::draw_icon` / `ensure_icon_scale` (Task 4), `SizeInfo::top_inset` (Task 5), `WindowContext.tabs` / `tab_commands` (Task 6).
- Produces: Complete visual GPU-rendered top tab bar with Iconify Lucide icons (`terminal`, `x`, `plus`), dynamic shell titles, hover highlights, and full mouse interaction.

- [ ] **Step 1: Add `TabBarItem` and `TabBarColors::from_palette` (theme-adaptive color derivation) + unit test in `alacritty/src/tabs/bar.rs`**

Add `TabBarColors` deriving `bar_bg`, `active_tab_bg`, `hover_tab_bg`, `active_fg`, `inactive_fg`, `accent`, `separator`, `close_hover_bg` cleanly from `primary_bg`, `primary_fg`, and `accent` `Rgb` (adapting lighten/darken automatically for both dark and light themes!) with a unit test checking dark and light theme contrast.

- [ ] **Step 2: Add pixel-positioned text helper on `Renderer` in `alacritty/src/renderer/mod.rs`**

Add `pub fn draw_string_at_pixel(&mut self, x: f32, y: f32, max_width: f32, fg: Rgb, bg: Rgb, text: &str, full_size: &SizeInfo, glyph_cache: &mut GlyphCache)`:
- Computes a tiny 1-row `SizeInfo::with_top_inset(max_width, full_size.cell_height(), full_size.cell_width(), full_size.cell_height(), 0.0, 0.0, 0.0, false)`.
- Sets `gl::Viewport(x.round() as i32, (full_size.height() - y - full_size.cell_height()).round() as i32, max_width.round() as i32, full_size.cell_height().round() as i32)`.
- Resizes text renderer projection to that 1-row `SizeInfo` and calls `self.draw_string(Point::new(0, Column(0)), fg, bg, text.chars(), &row_size, glyph_cache)`.
- After drawing all tab titles, caller restores `self.renderer.resize(size_info)`.

- [ ] **Step 3: Implement `Display::draw_tab_bar` in `alacritty/src/display/mod.rs`**

In `Display::draw`:
- Accept `tab_titles: &[&str]`, `active_tab: usize`, `tab_bar: &mut TabBarState`.
- When `size_info.top_inset() > 0.0`:
  1. Ensure `self.renderer.ensure_icon_scale(self.window.scale_factor as f32)`.
  2. Recompute `tab_bar.layout = TabBarLayout::compute(size_info.width(), size_info.top_inset(), size_info.cell_width(), self.window.scale_factor as f32, tab_titles.len(), active_tab, tab_bar.hovered)`.
  3. Build `RenderRect`s for bar background, active tab background + 2px top accent bar, hovered tab / close-button / new-tab-button highlights, and 1px bottom separator; draw them with `self.renderer.draw_rects(&size_info, &metrics, bar_rects)`.
  4. For each `slot` in `tab_bar.layout.tabs`:
     - Shorten `tab_titles[slot.index]` to `slot.title_max_chars` using `StrShortener::new(title, slot.title_max_chars, ShortenDirection::Right, Some(SHORTENER))`.
     - Draw title vertically centered in `slot.tab_rect` via `self.renderer.draw_string_at_pixel(...)`.
  5. Restore terminal viewport & projection via `self.renderer.resize(&size_info)`.
  6. Draw Iconify Lucide icons (`IconId::Terminal`, `IconId::Close`, `IconId::Plus`) via `self.renderer.draw_icon(...)`, then restore `self.renderer.set_viewport(&size_info)`.
  7. Damage the tab bar strip (`0, 0, width, top_inset`) in `self.damage_tracker.frame()`.

- [ ] **Step 4: Add mouse interception for the tab bar in `alacritty/src/window_context.rs`**

In `WindowContext::handle_event` (when draining `self.event_queue`, before handing to `input::Processor`):
- Track `last_cursor_pos: (f32, f32)` on `WindowContext`.
- On `WindowEvent::CursorMoved { position, .. }`:
  - Update `last_cursor_pos = (position.x as f32, position.y as f32)`.
  - If `self.display.size_info.top_inset() > 0.0 && y < self.display.size_info.top_inset()`:
    - Compute `hit = self.tab_bar.layout.hit_test(x, y)`.
    - If `hit != self.tab_bar.hovered`: set `self.tab_bar.hovered = hit; self.dirty = true;`.
    - Set cursor icon to `CursorIcon::Pointer` if `hit.is_some_and(TabBarHit::is_interactive)` else `CursorIcon::Default`.
    - Skip passing this event to `input::Processor`.
  - Else if `self.tab_bar.hovered.take().is_some()`:
    - Mark `self.dirty = true` (and let `input::Processor` handle the event normally + restore terminal cursor).
- On `WindowEvent::MouseInput { state, button, .. }`:
  - If `self.display.size_info.top_inset() > 0.0 && last_y < self.display.size_info.top_inset()`:
    - On `ElementState::Pressed`:
      - `MouseButton::Left`: `Tab(i)` -> `TabCommand::SelectTab(i)`, `CloseTab(i)` -> `TabCommand::CloseTab(i)`, `NewTab` -> `TabCommand::CreateNewTab`.
      - `MouseButton::Middle`: `Tab(i) | CloseTab(i)` -> `TabCommand::CloseTab(i)`.
    - Consume both `Pressed` and `Released` events in the tab bar so the terminal never starts a selection or pastes on middle-click!
- On `WindowEvent::CursorLeft { .. }`:
  - If `self.tab_bar.hovered.take().is_some()`: mark `self.dirty = true`.

- [ ] **Step 5: Run tests & clippy**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm --tests -- --cap-lints warn
```
Expected: All tests PASS, 0 warnings in touched files.

- [ ] **Step 6: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/tabs/bar.rs alacritty/src/display/mod.rs alacritty/src/renderer/mod.rs alacritty/src/window_context.rs
git -C E:\gemmini\FAROTERM commit -m "feat(tabs): render GPU tab bar with Iconify icons and handle mouse interaction"
```

---

### Task 8: Full Workspace Verification, Windows Build & CLI Smoke Test

**Files:**
- Verification only (no code changes unless a regression is discovered)

**Interfaces:**
- Consumes: All changes from Tasks 1–7.
- Produces: Verified green workspace test suite, 0 clippy warnings in all M2 files, compiled `E:\gemmini\FAROTERM\target\debug\faroterm.exe`, and verified CLI smoke output.

- [ ] **Step 1: Run full workspace test suite**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace
```
Expected: PASS across all 4 crates with all new M2 unit tests passing.

- [ ] **Step 2: Run clippy with warning cap across workspace**

Run:
```powershell
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace --all-targets -- --cap-lints warn
```
Expected: Exit 0, ZERO warnings in any file created or modified by Milestone 2.

- [ ] **Step 3: Build Windows `faroterm.exe` and verify binary & CLI**

Run:
```powershell
cargo build --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
E:\gemmini\FAROTERM\target\debug\faroterm.exe --version
```
Expected: Build succeeds with 0 errors and 0 warnings; `--version` prints `faroterm 0.18.0-dev (<commit>)`.
