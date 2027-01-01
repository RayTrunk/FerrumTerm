//! Split-pane layout math and per-tab secondary pane state.

use std::sync::Arc;

use alacritty_terminal::event::WindowSize;
use alacritty_terminal::event_loop::{Msg, Notifier};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Term;

use crate::display::SizeInfo;
use crate::event::EventProxy;
use crate::ssh::SshTabState;
use crate::tabs::TabId;
use crate::tabs::bar::TabBarRect;

/// Orientation of a two-pane split inside a tab.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SplitDirection {
    /// Side-by-side (left = primary, right = secondary).
    Vertical,
    /// Stacked (top = primary, bottom = secondary).
    Horizontal,
}

/// Grid dimensions for a single split pane.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct PaneDimensions {
    pub columns: usize,
    pub screen_lines: usize,
    pub cell_width: f32,
    pub cell_height: f32,
}

impl Dimensions for PaneDimensions {
    fn total_lines(&self) -> usize {
        self.screen_lines
    }

    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

impl From<PaneDimensions> for WindowSize {
    fn from(dims: PaneDimensions) -> Self {
        WindowSize {
            num_lines: dims.screen_lines as u16,
            num_cols: dims.columns as u16,
            cell_width: dims.cell_width as u16,
            cell_height: dims.cell_height as u16,
        }
    }
}

/// Pixel and cell geometry for a 2-pane split inside a window viewport.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct SplitLayout {
    pub primary_rect: TabBarRect,
    pub secondary_rect: TabBarRect,
    pub divider_rect: TabBarRect,
    pub primary_dims: PaneDimensions,
    pub secondary_dims: PaneDimensions,
}

const DIVIDER_THICKNESS_PX: f32 = 2.0;
const MIN_PANE_COLS: usize = 4;
const MIN_PANE_LINES: usize = 2;
pub const MIN_SPLIT_RATIO: f32 = 0.20;
pub const MAX_SPLIT_RATIO: f32 = 0.80;

impl SplitLayout {
    /// Compute pixel rects and cell dimensions for splitting `size_info` 50/50 along `direction`.
    #[allow(dead_code)]
    pub fn compute(size_info: &SizeInfo, direction: SplitDirection) -> Option<Self> {
        Self::compute_with_ratio(size_info, direction, 0.5)
    }

    /// Compute pixel rects and cell dimensions using a custom `ratio` in `0.20..=0.80`.
    pub fn compute_with_ratio(
        size_info: &SizeInfo,
        direction: SplitDirection,
        ratio: f32,
    ) -> Option<Self> {
        let ratio = ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
        let cell_w = size_info.cell_width().max(1.0);
        let cell_h = size_info.cell_height().max(1.0);
        let total_cols = size_info.columns();
        let total_lines = size_info.screen_lines();

        let origin_x = size_info.padding_x();
        let origin_y = size_info.padding_top();
        let content_w = total_cols as f32 * cell_w;
        let content_h = total_lines as f32 * cell_h;

        match direction {
            SplitDirection::Vertical => {
                // Reserve 1 column gap for the divider so primary and secondary cells never overlap.
                if total_cols < MIN_PANE_COLS * 2 + 1 || total_lines < MIN_PANE_LINES {
                    return None;
                }
                let usable = total_cols - 1;
                let primary_cols = ((usable as f32 * ratio).floor() as usize)
                    .clamp(MIN_PANE_COLS, usable - MIN_PANE_COLS);
                let secondary_cols = usable - primary_cols;
                let primary_w = primary_cols as f32 * cell_w;
                let gap_x = origin_x + primary_w;
                let divider_x = gap_x + ((cell_w - DIVIDER_THICKNESS_PX) / 2.0).floor().max(0.0);
                let secondary_x = gap_x + cell_w;
                let secondary_w = secondary_cols as f32 * cell_w;

                Some(Self {
                    primary_rect: TabBarRect::new(origin_x, origin_y, primary_w, content_h),
                    divider_rect: TabBarRect::new(
                        divider_x,
                        origin_y,
                        DIVIDER_THICKNESS_PX,
                        content_h,
                    ),
                    secondary_rect: TabBarRect::new(secondary_x, origin_y, secondary_w, content_h),
                    primary_dims: PaneDimensions {
                        columns: primary_cols,
                        screen_lines: total_lines,
                        cell_width: cell_w,
                        cell_height: cell_h,
                    },
                    secondary_dims: PaneDimensions {
                        columns: secondary_cols,
                        screen_lines: total_lines,
                        cell_width: cell_w,
                        cell_height: cell_h,
                    },
                })
            },
            SplitDirection::Horizontal => {
                if total_lines < MIN_PANE_LINES * 2 + 1 || total_cols < MIN_PANE_COLS {
                    return None;
                }
                let usable = total_lines - 1;
                let primary_lines = ((usable as f32 * ratio).floor() as usize)
                    .clamp(MIN_PANE_LINES, usable - MIN_PANE_LINES);
                let secondary_lines = usable - primary_lines;
                let primary_h = primary_lines as f32 * cell_h;
                let gap_y = origin_y + primary_h;
                let divider_y = gap_y + ((cell_h - DIVIDER_THICKNESS_PX) / 2.0).floor().max(0.0);
                let secondary_y = gap_y + cell_h;
                let secondary_h = secondary_lines as f32 * cell_h;

                Some(Self {
                    primary_rect: TabBarRect::new(origin_x, origin_y, content_w, primary_h),
                    divider_rect: TabBarRect::new(
                        origin_x,
                        divider_y,
                        content_w,
                        DIVIDER_THICKNESS_PX,
                    ),
                    secondary_rect: TabBarRect::new(origin_x, secondary_y, content_w, secondary_h),
                    primary_dims: PaneDimensions {
                        columns: total_cols,
                        screen_lines: primary_lines,
                        cell_width: cell_w,
                        cell_height: cell_h,
                    },
                    secondary_dims: PaneDimensions {
                        columns: total_cols,
                        screen_lines: secondary_lines,
                        cell_width: cell_w,
                        cell_height: cell_h,
                    },
                })
            },
        }
    }

    /// Return `true` if pixel coordinate `(x, y)` lies inside the secondary pane region.
    pub fn hit_is_secondary(&self, x: f32, y: f32) -> bool {
        self.secondary_rect.contains(x, y)
    }

    /// Return `true` if `(x, y)` is within `margin_px` of the split divider bar.
    pub fn hit_divider(&self, x: f32, y: f32, margin_px: f32) -> bool {
        let d = self.divider_rect;
        x >= d.x - margin_px
            && x <= d.x + d.width + margin_px
            && y >= d.y - margin_px
            && y <= d.y + d.height + margin_px
    }

    /// Compute a clamped split ratio (`0.20..=0.80`) from a dragged cursor coordinate.
    pub fn ratio_from_cursor(
        size_info: &SizeInfo,
        direction: SplitDirection,
        x: f32,
        y: f32,
    ) -> f32 {
        match direction {
            SplitDirection::Vertical => {
                let w = (size_info.columns() as f32 * size_info.cell_width()).max(1.0);
                ((x - size_info.padding_x()) / w).clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
            },
            SplitDirection::Horizontal => {
                let h = (size_info.screen_lines() as f32 * size_info.cell_height()).max(1.0);
                ((y - size_info.padding_top()) / h).clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
            },
        }
    }
}

/// Secondary PTY/terminal session owned by a split tab.
pub struct SecondaryPane {
    pub id: TabId,
    pub terminal: Arc<FairMutex<Term<EventProxy>>>,
    pub notifier: Notifier,
    pub ssh_state: SshTabState,
    #[cfg(windows)]
    pub shell_pid: Option<u32>,
}

impl SecondaryPane {
    /// Promote this secondary pane into `tab`'s primary slot, shutting down the previous primary PTY.
    pub fn promote_into(mut self, tab: &mut crate::tabs::Tab) {
        std::mem::swap(&mut tab.id, &mut self.id);
        std::mem::swap(&mut tab.terminal, &mut self.terminal);
        std::mem::swap(&mut tab.notifier, &mut self.notifier);
        std::mem::swap(&mut tab.ssh_state, &mut self.ssh_state);
        #[cfg(windows)]
        std::mem::swap(&mut tab.shell_pid, &mut self.shell_pid);
        // `self` drops here, sending `Msg::Shutdown` to the displaced primary PTY.
    }
}

impl Drop for SecondaryPane {
    fn drop(&mut self) {
        let _ = self.notifier.0.send(Msg::Shutdown);
    }
}

/// Active split state attached to a `Tab`.
pub struct TabSplit {
    pub direction: SplitDirection,
    pub secondary: SecondaryPane,
    pub active_secondary: bool,
    pub ratio: f32,
    pub zoomed: bool,
    pub dragging_divider: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertical_split_divides_columns_and_leaves_divider_gap() {
        // 800x400, 10x20 cells -> 80 cols x 20 lines
        let size = SizeInfo::new(800.0, 400.0, 10.0, 20.0, 0.0, 0.0, false);
        let layout = SplitLayout::compute(&size, SplitDirection::Vertical).expect("valid split");

        assert_eq!(layout.primary_dims.columns, 39);
        assert_eq!(layout.secondary_dims.columns, 40);
        assert_eq!(layout.primary_dims.screen_lines, 20);
        assert_eq!(layout.secondary_dims.screen_lines, 20);
        assert!(layout.secondary_rect.x > layout.primary_rect.x + layout.primary_rect.width);
        assert!(!layout.hit_is_secondary(50.0, 50.0));
        assert!(layout.hit_is_secondary(500.0, 50.0));
    }

    #[test]
    fn horizontal_split_divides_lines_and_guards_tiny_viewports() {
        let size = SizeInfo::new(800.0, 400.0, 10.0, 20.0, 0.0, 0.0, false);
        let layout = SplitLayout::compute(&size, SplitDirection::Horizontal).expect("valid split");

        assert_eq!(layout.primary_dims.screen_lines, 9);
        assert_eq!(layout.secondary_dims.screen_lines, 10);
        assert_eq!(layout.primary_dims.columns, 80);
        assert!(!layout.hit_is_secondary(50.0, 50.0));
        assert!(layout.hit_is_secondary(50.0, 300.0));

        let tiny = SizeInfo::new(60.0, 40.0, 10.0, 20.0, 0.0, 0.0, false);
        assert!(SplitLayout::compute(&tiny, SplitDirection::Vertical).is_none());
        assert!(SplitLayout::compute(&tiny, SplitDirection::Horizontal).is_none());
    }
}
