//! GPU Command Palette / Quick Switcher (`Ctrl+Shift+P`).

use crate::fonts::BUNDLED_FONT_FAMILIES;
use crate::settings::presets::THEME_PRESETS;
use crate::settings::shells::ShellOption;
use crate::tabs::bar::TabBarRect;

/// Maximum number of visible result rows in the Command Palette dropdown.
pub const MAX_VISIBLE_PALETTE_ROWS: usize = 8;

/// Maximum characters allowed in the Command Palette filter query.
const MAX_QUERY_CHARS: usize = 64;

/// Action executed when the user confirms an item in the Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    NewTab,
    CloseTab,
    OpenSettings,
    SwitchTab(usize),
    ApplyTheme(usize),
    ApplyFont(&'static str),
    NewTabWithShell(Option<String>),
    ConnectSshHost(String),
    SplitPaneVertical,
    SplitPaneHorizontal,
    TogglePaneZoom,
    ClosePane,
    ClearTerminal,
    SaveSession,
    RestoreSession,
    CheckForUpdates,
}

/// Single selectable entry in the Command Palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteItem {
    pub label: String,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
    pub action: PaletteAction,
}

/// Interactive state for the Command Palette modal.
#[derive(Debug, Default)]
pub struct CommandPaletteState {
    pub open: bool,
    pub query: String,
    pub items: Vec<PaletteItem>,
    pub filtered: Vec<usize>,
    pub selected: usize,
    pub panel_rect: TabBarRect,
    pub row_rects: Vec<(usize, TabBarRect)>,
}

impl CommandPaletteState {
    /// Open the palette populated with `items`, resetting query and selection.
    pub fn open_with(&mut self, items: Vec<PaletteItem>) {
        self.open = true;
        self.query.clear();
        self.items = items;
        self.selected = 0;
        self.refilter();
    }

    /// Close the palette and clear transient query state.
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.panel_rect = TabBarRect::default();
        self.row_rects.clear();
    }

    /// Return the action for the row hit at pixel `(x, y)`, if any.
    pub fn hit_test_action(&self, x: f32, y: f32) -> Option<PaletteAction> {
        let filtered_pos = self
            .row_rects
            .iter()
            .find_map(|&(pos, rect)| rect.contains(x, y).then_some(pos))?;
        let item_idx = *self.filtered.get(filtered_pos)?;
        self.items.get(item_idx).map(|item| item.action.clone())
    }

    /// Append printable characters to the filter query and refresh results.
    pub fn push_str(&mut self, text: &str) {
        let mut count = self.query.chars().count();
        let mut changed = false;
        for ch in text.chars() {
            if count >= MAX_QUERY_CHARS {
                break;
            }
            if ch.is_control() {
                continue;
            }
            self.query.push(ch);
            count += 1;
            changed = true;
        }
        if changed {
            self.refilter();
        }
    }

    /// Delete the last character from the filter query and refresh results.
    pub fn backspace(&mut self) {
        if self.query.pop().is_some() {
            self.refilter();
        }
    }

    /// Move selection up or down with wrap-around across filtered results.
    pub fn move_selection(&mut self, delta: i32) {
        let len = self.filtered.len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = (self.selected as i32 + delta).rem_euclid(len as i32);
        self.selected = next as usize;
    }

    /// Return the action for the currently selected filtered item, if any.
    pub fn selected_action(&self) -> Option<PaletteAction> {
        let item_idx = *self.filtered.get(self.selected)?;
        self.items.get(item_idx).map(|item| item.action.clone())
    }

    /// Return the visible slice of `(filtered_pos, &PaletteItem)` around `self.selected`.
    pub fn visible_items(&self) -> Vec<(usize, &PaletteItem)> {
        let total = self.filtered.len();
        if total == 0 {
            return Vec::new();
        }
        let start = if self.selected >= MAX_VISIBLE_PALETTE_ROWS {
            self.selected + 1 - MAX_VISIBLE_PALETTE_ROWS
        } else {
            0
        };
        let end = (start + MAX_VISIBLE_PALETTE_ROWS).min(total);
        (start..end)
            .filter_map(|pos| self.filtered.get(pos).and_then(|&idx| self.items.get(idx)).map(|it| (pos, it)))
            .collect()
    }

    /// Recompute `filtered` indices matching `self.query` (case-insensitive substring + token match).
    fn refilter(&mut self) {
        let q = self.query.trim().to_lowercase();
        if q.is_empty() {
            self.filtered = (0..self.items.len()).collect();
            self.selected = 0;
            return;
        }

        let tokens: Vec<&str> = q.split_whitespace().collect();
        let mut scored: Vec<(u8, usize)> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                let label_lower = item.label.to_lowercase();
                let cat_lower = item.category.to_lowercase();
                let haystack = format!("{cat_lower} {label_lower}");
                if !tokens.iter().all(|tok| haystack.contains(tok)) {
                    return None;
                }
                let rank = if label_lower.starts_with(&q) {
                    0
                } else if label_lower.contains(&q) {
                    1
                } else {
                    2
                };
                Some((rank, idx))
            })
            .collect();

        scored.sort_by_key(|&(rank, idx)| (rank, idx));
        self.filtered = scored.into_iter().map(|(_, idx)| idx).collect();
        if self.selected >= self.filtered.len() {
            self.selected = 0;
        }
    }
}

/// Build the full list of Command Palette actions for the current window state.
pub fn build_palette_items(
    tab_titles: &[String],
    shells: &[ShellOption],
    ssh_hosts: &[crate::ssh::SshHostEntry],
) -> Vec<PaletteItem> {
    let mut items = vec![
        PaletteItem {
            label: "New Tab".into(),
            category: "Tab",
            shortcut: Some("Ctrl+Shift+T"),
            action: PaletteAction::NewTab,
        },
        PaletteItem {
            label: "Close Tab".into(),
            category: "Tab",
            shortcut: Some("Ctrl+Shift+W"),
            action: PaletteAction::CloseTab,
        },
        PaletteItem {
            label: "Split Pane Right (Vertical)".into(),
            category: "Pane",
            shortcut: Some("Ctrl+Shift+D"),
            action: PaletteAction::SplitPaneVertical,
        },
        PaletteItem {
            label: "Split Pane Down (Horizontal)".into(),
            category: "Pane",
            shortcut: Some("Ctrl+Shift+E"),
            action: PaletteAction::SplitPaneHorizontal,
        },
        PaletteItem {
            label: "Toggle Pane Zoom".into(),
            category: "Pane",
            shortcut: Some("Ctrl+Shift+Z"),
            action: PaletteAction::TogglePaneZoom,
        },
        PaletteItem {
            label: "Close Active Pane".into(),
            category: "Pane",
            shortcut: Some("Ctrl+Shift+X"),
            action: PaletteAction::ClosePane,
        },
        PaletteItem {
            label: "Clear Terminal & Scrollback".into(),
            category: "Terminal",
            shortcut: Some("Ctrl+Shift+L"),
            action: PaletteAction::ClearTerminal,
        },
        PaletteItem {
            label: "Save Current Session".into(),
            category: "Session",
            shortcut: None,
            action: PaletteAction::SaveSession,
        },
        PaletteItem {
            label: "Restore Saved Session".into(),
            category: "Session",
            shortcut: None,
            action: PaletteAction::RestoreSession,
        },
        PaletteItem {
            label: "Check & Install GitHub Update".into(),
            category: "App",
            shortcut: None,
            action: PaletteAction::CheckForUpdates,
        },
        PaletteItem {
            label: "Open Settings".into(),
            category: "App",
            shortcut: Some("Ctrl+,"),
            action: PaletteAction::OpenSettings,
        },
    ];

    for (idx, title) in tab_titles.iter().enumerate() {
        items.push(PaletteItem {
            label: format!("Switch to Tab {}: {title}", idx + 1),
            category: "Tab",
            shortcut: None,
            action: PaletteAction::SwitchTab(idx),
        });
    }

    for shell in shells {
        items.push(PaletteItem {
            label: format!("New Tab: {}", shell.label),
            category: "Shell",
            shortcut: None,
            action: PaletteAction::NewTabWithShell(shell.program.clone()),
        });
    }

    for host in ssh_hosts {
        items.push(PaletteItem {
            label: format!("SSH: {}", host.display_label()),
            category: "SSH",
            shortcut: None,
            action: PaletteAction::ConnectSshHost(host.alias.clone()),
        });
    }

    for (idx, preset) in THEME_PRESETS.iter().enumerate() {
        items.push(PaletteItem {
            label: format!("Theme: {}", preset.name),
            category: "Theme",
            shortcut: None,
            action: PaletteAction::ApplyTheme(idx),
        });
    }

    for &family in BUNDLED_FONT_FAMILIES {
        items.push(PaletteItem {
            label: format!("Font: {family}"),
            category: "Font",
            shortcut: None,
            action: PaletteAction::ApplyFont(family),
        });
    }

    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_filters_ranks_and_navigates_actions() {
        let items = build_palette_items(&["PowerShell".into(), "SSH Prod".into()], &[], &[]);
        let mut palette = CommandPaletteState::default();
        palette.open_with(items);
        assert!(palette.open);
        assert!(!palette.filtered.is_empty());

        palette.push_str("tokyo");
        assert_eq!(palette.filtered.len(), 1);
        assert!(matches!(palette.selected_action(), Some(PaletteAction::ApplyTheme(_))));

        palette.close();
        assert!(!palette.open);
        assert!(palette.query.is_empty());
    }

    #[test]
    fn palette_handles_font_search_and_selection_wrap() {
        let items = build_palette_items(&["Tab 1".into()], &[], &[]);
        let mut palette = CommandPaletteState::default();
        palette.open_with(items);

        palette.push_str("font mono");
        assert!(palette.filtered.len() >= 4);

        palette.move_selection(-1);
        assert_eq!(palette.selected, palette.filtered.len() - 1);
        palette.move_selection(1);
        assert_eq!(palette.selected, 0);
    }
}
