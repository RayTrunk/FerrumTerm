//! Tab data model and management.

#[cfg(not(windows))]
use std::os::unix::io::RawFd;
use std::sync::Arc;

use alacritty_terminal::event_loop::{Msg, Notifier};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Term;

use crate::event::{EventProxy, InlineSearchState, SearchState};
use crate::settings::shells::ShellOption;

pub mod bar;

/// Unique, monotonically increasing identifier for a tab within a window.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub struct TabId(pub u64);

/// Trait implemented by tab items that carry a [`TabId`].
pub trait HasTabId {
    fn id(&self) -> TabId;
}

/// Live terminal session and per-tab UI state owned by a window.
pub struct Tab {
    pub id: TabId,
    pub terminal: Arc<FairMutex<Term<EventProxy>>>,
    pub notifier: Notifier,
    pub title: String,
    pub custom_title: Option<String>,
    pub search_state: SearchState,
    pub inline_search_state: InlineSearchState,
    pub cursor_blink_timed_out: bool,
    pub ssh_state: crate::ssh::SshTabState,
    pub working_directory: Option<std::path::PathBuf>,
    pub split: Option<crate::panes::TabSplit>,
    #[cfg(windows)]
    pub shell_pid: Option<u32>,
    #[cfg(not(windows))]
    pub master_fd: RawFd,
    #[cfg(not(windows))]
    pub shell_pid: u32,
}

impl Tab {
    /// Return the custom title when set and non-empty, otherwise the formatted terminal title.
    pub fn display_title(&self) -> String {
        resolve_tab_display_title(&self.title, self.custom_title.as_deref())
    }
}

impl HasTabId for Tab {
    #[inline]
    fn id(&self) -> TabId {
        self.id
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        // Shutdown this tab's PTY event loop when closed or dropped with its window.
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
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

/// Target awaiting a second close action to confirm closing an active SSH session or multi-tab window.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum CloseTarget {
    Tab(TabId),
    Window,
}

/// Time window during which a second close action confirms closing.
pub const CLOSE_CONFIRM_WINDOW: std::time::Duration = std::time::Duration::from_secs(4);

/// MessageBuffer target for close-confirmation warning banners.
pub const LOG_TARGET_CLOSE_CONFIRM: &str = "ferrumterm_close_confirm";

/// Non-blocking two-step confirmation guard for destructive close actions.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CloseConfirmGuard {
    pending: Option<(CloseTarget, std::time::Instant)>,
}

impl CloseConfirmGuard {
    /// Check whether `target` is confirmed (second attempt within `CLOSE_CONFIRM_WINDOW`).
    ///
    /// Returns `true` when closing should proceed immediately, or `false` when the first
    /// attempt was armed and a warning banner should be shown.
    pub fn check_or_arm(&mut self, target: CloseTarget, now: std::time::Instant) -> bool {
        if let Some((prev_target, prev_time)) = self.pending {
            if prev_target == target
                && now.saturating_duration_since(prev_time) <= CLOSE_CONFIRM_WINDOW
            {
                self.pending = None;
                return true;
            }
        }
        self.pending = Some((target, now));
        false
    }

    /// Clear any pending confirmation.
    pub fn clear(&mut self) {
        self.pending = None;
    }
}

/// Deferred tab mutations queued during input processing and executed after releasing term lock.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::enum_variant_names)]
pub enum TabCommand {
    CreateNewTab,
    CreateTabWithShell(Option<String>),
    CreateTabWithCommand(String, Vec<String>),
    CloseActiveTab,
    CloseTab(usize),
    SelectTab(usize),
    SelectNextTab,
    SelectPreviousTab,
    SelectLastTab,
    ToggleSettings,
    ToggleCommandPalette,
    SplitPaneVertical,
    SplitPaneHorizontal,
    FocusNextPane,
    TogglePaneZoom,
    ClosePane,
    ClearTerminal,
    ToggleProfileMenu,
}

/// Maximum number of Unicode scalar values permitted in a custom tab title.
pub const MAX_TAB_TITLE_CHARS: usize = 64;

/// Inline rename editing buffer for a single tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabRenameState {
    pub tab_id: TabId,
    pub buffer: String,
}

impl TabRenameState {
    pub fn new(tab_id: TabId, initial: String) -> Self {
        let mut state = Self { tab_id, buffer: String::new() };
        state.push_str(&initial);
        state
    }

    /// Append text while stripping control characters and enforcing the 64-character cap.
    pub fn push_str(&mut self, text: &str) {
        let mut len = self.buffer.chars().count();
        for ch in text.chars() {
            if len >= MAX_TAB_TITLE_CHARS {
                break;
            }
            if ch.is_control() {
                continue;
            }
            self.buffer.push(ch);
            len += 1;
        }
    }

    /// Delete the last character from the rename buffer.
    pub fn backspace(&mut self) {
        self.buffer.pop();
    }

    /// Commit the edited buffer: returns `Some(trimmed)` if non-empty, else `None` to restore the
    /// automatic terminal title.
    pub fn finish_title(&self) -> Option<String> {
        let trimmed = self.buffer.trim();
        if trimmed.is_empty() { None } else { Some(trimmed.to_string()) }
    }
}

/// Horizontal drag-reorder tracking state for a tab slot.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct TabDragState {
    pub from_index: usize,
    pub start_x: f32,
    pub current_x: f32,
    pub active: bool,
}

impl TabDragState {
    pub fn new(from_index: usize, start_x: f32) -> Self {
        Self { from_index, start_x, current_x: start_x, active: false }
    }

    /// Update cursor X position and activate dragging once movement reaches `8.0 * scale_factor`.
    pub fn update_x(&mut self, x: f32, scale_factor: f32) -> bool {
        self.current_x = x;
        if !self.active && (x - self.start_x).abs() >= 8.0 * scale_factor {
            self.active = true;
        }
        self.active
    }
}

/// Runtime state for the shell profile dropdown menu anchored under the tab bar.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ProfileMenuState {
    pub open: bool,
    pub options: Vec<ShellOption>,
    pub hovered: Option<usize>,
    pub layout: bar::ProfileMenuLayout,
}

impl ProfileMenuState {
    pub fn open_with(&mut self, options: Vec<ShellOption>) {
        self.open = true;
        self.options = options;
        self.hovered = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.hovered = None;
        self.layout = bar::ProfileMenuLayout::default();
    }
}

/// Resolve the displayed title for a tab from its raw title and optional custom override.
pub fn resolve_tab_display_title(raw_title: &str, custom_title: Option<&str>) -> String {
    if let Some(custom) = custom_title.map(str::trim).filter(|s| !s.is_empty()) {
        custom.to_string()
    } else {
        format_tab_title(raw_title)
    }
}

/// Format a raw terminal title for concise display inside a tab slot.
pub fn format_tab_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "FerrumTerm".to_string();
    }

    let ends_with_exe = trimmed.len() >= 4
        && trimmed.as_bytes()[trimmed.len() - 4..].eq_ignore_ascii_case(b".exe");
    if ends_with_exe
        && (trimmed.contains('\\') || trimmed.contains('/'))
        && let Some(last) = trimmed.rsplit(['\\', '/']).next()
        && last.len() > 4
    {
        return last[..last.len() - 4].to_string();
    }

    trimmed.to_string()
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

    #[cfg(test)]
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
    pub fn tabs_mut(&mut self) -> &mut [T] {
        &mut self.tabs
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

    /// Move tab at `from` to `to`, keeping `active` pointing at the same tab.
    pub fn move_tab(&mut self, from: usize, to: usize) -> bool {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return false;
        }

        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);

        if self.active == from {
            self.active = to;
        } else if from < self.active && to >= self.active {
            self.active -= 1;
        } else if from > self.active && to <= self.active {
            self.active += 1;
        }

        true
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

        // Select last
        assert!(mgr.select_last());
        assert_eq!(mgr.active_index(), 2);
        assert!(!mgr.select_last());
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

    #[test]
    fn format_tab_title_shortens_windows_exe_paths_and_handles_blank() {
        assert_eq!(
            format_tab_title(r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe"),
            "powershell"
        );
        assert_eq!(format_tab_title(r"C:\Program Files\PowerShell\7\pwsh.exe"), "pwsh");
        assert_eq!(format_tab_title(r"C:\Windows\System32\CMD.EXE"), "CMD");
        assert_eq!(format_tab_title("C:/msys64/usr/bin/bash.exe"), "bash");
        assert_eq!(format_tab_title("vim Cargo.toml"), "vim Cargo.toml");
        assert_eq!(format_tab_title("   "), "FerrumTerm");
        assert_eq!(format_tab_title(r"C:\foo\.exe"), r"C:\foo\.exe");
    }

    #[test]
    fn resolve_tab_display_title_prefers_non_empty_custom_title() {
        assert_eq!(
            resolve_tab_display_title(
                r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe",
                None
            ),
            "powershell"
        );
        assert_eq!(
            resolve_tab_display_title("powershell.exe", Some("   ")),
            "powershell.exe"
        );
        assert_eq!(
            resolve_tab_display_title("powershell.exe", Some("  Build Server  ")),
            "Build Server"
        );
    }

    #[test]
    fn move_tab_updates_order_and_preserves_active_tab() {
        let mut mgr = TabManager::new(mock(0, "t0"));
        mgr.push_and_activate(mock(1, "t1"));
        mgr.push_and_activate(mock(2, "t2"));
        mgr.push_and_activate(mock(3, "t3"));

        // Invalid / no-op moves return false.
        assert!(!mgr.move_tab(1, 1));
        assert!(!mgr.move_tab(4, 1));
        assert!(!mgr.move_tab(1, 4));

        // Active is t1 (index 1). Move active forward 1 -> 3.
        mgr.select(1);
        assert!(mgr.move_tab(1, 3));
        assert_eq!(mgr.active_index(), 3);
        assert_eq!(mgr.active().name, "t1");
        assert_eq!(
            mgr.tabs_mut().iter().map(|t| t.name).collect::<Vec<_>>(),
            vec!["t0", "t2", "t3", "t1"]
        );

        // Move active backward 3 -> 1.
        assert!(mgr.move_tab(3, 1));
        assert_eq!(mgr.active_index(), 1);
        assert_eq!(mgr.active().name, "t1");
        assert_eq!(
            mgr.tabs_mut().iter().map(|t| t.name).collect::<Vec<_>>(),
            vec!["t0", "t1", "t2", "t3"]
        );

        // Move non-active across active: before -> at/after active (0 -> 2).
        // Active is t1 at index 1; after move, order is [t1, t2, t0, t3], active becomes 0.
        assert!(mgr.move_tab(0, 2));
        assert_eq!(mgr.active_index(), 0);
        assert_eq!(mgr.active().name, "t1");
        assert_eq!(
            mgr.tabs_mut().iter().map(|t| t.name).collect::<Vec<_>>(),
            vec!["t1", "t2", "t0", "t3"]
        );

        // Move non-active across active: after -> at/before active (3 -> 0).
        // Active is t1 at index 0; after move, order is [t3, t1, t2, t0], active becomes 1.
        assert!(mgr.move_tab(3, 0));
        assert_eq!(mgr.active_index(), 1);
        assert_eq!(mgr.active().name, "t1");
        assert_eq!(
            mgr.tabs_mut().iter().map(|t| t.name).collect::<Vec<_>>(),
            vec!["t3", "t1", "t2", "t0"]
        );

        // Move non-active strictly on the same side of active (2 -> 3) leaves active unchanged.
        assert!(mgr.move_tab(2, 3));
        assert_eq!(mgr.active_index(), 1);
        assert_eq!(mgr.active().name, "t1");
    }

    #[test]
    fn tab_rename_state_filters_control_chars_caps_length_and_handles_empty() {
        let mut rename = TabRenameState::new(TabId(7), "Dev\r\n\tBox".to_string());
        assert_eq!(rename.tab_id, TabId(7));
        assert_eq!(rename.buffer, "DevBox");

        rename.push_str("\x1b-1\n");
        assert_eq!(rename.buffer, "DevBox-1");

        rename.backspace();
        assert_eq!(rename.buffer, "DevBox-");
        assert_eq!(rename.finish_title(), Some("DevBox-".to_string()));

        // Enforce 64-character cap.
        rename.push_str(&"x".repeat(100));
        assert_eq!(rename.buffer.chars().count(), MAX_TAB_TITLE_CHARS);

        // Enforce 64-character cap on multi-byte UTF-8 without splitting code points.
        let mut utf8_rename = TabRenameState::new(TabId(8), String::new());
        utf8_rename.push_str(&"ü".repeat(70));
        assert_eq!(utf8_rename.buffer.chars().count(), MAX_TAB_TITLE_CHARS);
        assert_eq!(utf8_rename.buffer, "ü".repeat(MAX_TAB_TITLE_CHARS));
        utf8_rename.backspace();
        assert_eq!(utf8_rename.buffer.chars().count(), MAX_TAB_TITLE_CHARS - 1);

        // Empty or whitespace-only title clears custom title.
        let mut blank = TabRenameState::new(TabId(2), "   ".to_string());
        assert_eq!(blank.finish_title(), None);
        blank.buffer.clear();
        blank.backspace(); // Safe no-op on empty buffer.
        assert_eq!(blank.finish_title(), None);
    }

    #[test]
    fn tab_drag_state_activates_at_scaled_threshold() {
        let mut drag = TabDragState::new(2, 100.0);
        assert!(!drag.active);
        assert!(!drag.update_x(107.5, 1.0));
        assert!(!drag.active);
        assert!(drag.update_x(108.0, 1.0));
        assert!(drag.active);
        // Once active, returning close to start_x stays active.
        assert!(drag.update_x(101.0, 1.0));
        assert!(drag.active);

        // 2x DPI requires 16px movement (leftward works too).
        let mut hidpi_drag = TabDragState::new(1, 200.0);
        assert!(!hidpi_drag.update_x(185.0, 2.0));
        assert!(hidpi_drag.update_x(184.0, 2.0));
    }

    #[test]
    fn profile_menu_state_open_and_close() {
        let mut menu = ProfileMenuState::default();
        assert!(!menu.open);
        assert!(menu.options.is_empty());

        let opts = vec![
            ShellOption { label: "Auto (Default)".to_string(), program: None },
            ShellOption {
                label: "PowerShell 7 (pwsh.exe)".to_string(),
                program: Some("pwsh.exe".to_string()),
            },
        ];
        menu.open_with(opts.clone());
        assert!(menu.open);
        assert_eq!(menu.options, opts);
        assert_eq!(menu.hovered, None);

        menu.hovered = Some(1);
        menu.close();
        assert!(!menu.open);
        assert_eq!(menu.hovered, None);
        assert_eq!(menu.layout, bar::ProfileMenuLayout::default());
    }

    #[test]
    fn close_confirm_guard_requires_second_attempt_within_window() {
        let mut guard = CloseConfirmGuard::default();
        let t0 = std::time::Instant::now();

        // First attempt arms the guard.
        assert!(!guard.check_or_arm(CloseTarget::Tab(TabId(1)), t0));
        // Different target re-arms instead of confirming.
        assert!(!guard.check_or_arm(CloseTarget::Window, t0 + std::time::Duration::from_secs(1)));
        // Same target within 4s confirms and resets.
        assert!(guard.check_or_arm(CloseTarget::Window, t0 + std::time::Duration::from_secs(3)));
        // After confirmation, a fresh attempt arms again.
        assert!(!guard.check_or_arm(CloseTarget::Window, t0 + std::time::Duration::from_secs(4)));
        // Expired attempt (> 4s) re-arms instead of confirming.
        assert!(!guard.check_or_arm(CloseTarget::Window, t0 + std::time::Duration::from_secs(10)));
    }
}
