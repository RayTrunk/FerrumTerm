//! Pure geometry layout and hit-testing for the top tab bar.

use winit::event::MouseButton;

use crate::display::color::Rgb;
use crate::tabs::{ProfileMenuState, TabCommand, TabDragState, TabRenameState};

/// Pixel-space rectangle in top-down window coordinates (`(0, 0)` at top-left).
#[derive(Debug, Copy, Clone, Default, PartialEq)]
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
    ScrollLeft,
    ScrollRight,
    NewTab,
    ProfileDropdown,
    Settings,
    EmptyBar,
}

impl TabBarHit {
    /// Whether hovering this target should display a pointer hand cursor.
    #[inline]
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            Self::Tab(_)
                | Self::CloseTab(_)
                | Self::ScrollLeft
                | Self::ScrollRight
                | Self::NewTab
                | Self::ProfileDropdown
                | Self::Settings
        )
    }

    /// Whether this hit target belongs to tab at `index` (either its body or close button).
    #[inline]
    pub fn targets_tab(self, index: usize) -> bool {
        matches!(self, Self::Tab(i) | Self::CloseTab(i) if i == index)
    }

    /// Map a mouse button press on this hit target to a [`TabCommand`], if any.
    #[inline]
    pub fn click_command(self, button: MouseButton) -> Option<TabCommand> {
        match (button, self) {
            (MouseButton::Left, Self::Tab(index)) => Some(TabCommand::SelectTab(index)),
            (MouseButton::Left | MouseButton::Middle, Self::CloseTab(index))
            | (MouseButton::Middle, Self::Tab(index)) => Some(TabCommand::CloseTab(index)),
            (MouseButton::Left, Self::NewTab) => Some(TabCommand::CreateNewTab),
            (MouseButton::Left, Self::ProfileDropdown) | (MouseButton::Right, Self::NewTab) => {
                Some(TabCommand::ToggleProfileMenu)
            },
            (MouseButton::Left, Self::Settings) => Some(TabCommand::ToggleSettings),
            _ => None,
        }
    }
}

/// Derived color palette for the tab bar based on the active terminal theme.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct TabBarColors {
    pub bar_bg: Rgb,
    pub active_tab_bg: Rgb,
    pub hover_tab_bg: Rgb,
    pub close_hover_bg: Rgb,
    pub active_fg: Rgb,
    pub inactive_fg: Rgb,
    pub accent: Rgb,
    pub separator: Rgb,
}

impl TabBarColors {
    /// Derive tab bar colors from theme background, foreground, and accent colors.
    pub fn from_palette(bg: Rgb, fg: Rgb, accent: Rgb) -> Self {
        let luminance =
            0.2126 * f32::from(bg.r) + 0.7152 * f32::from(bg.g) + 0.0722 * f32::from(bg.b);

        if luminance < 128.0 {
            let bar_bg = blend_rgb(bg, fg, 0.07);
            Self {
                bar_bg,
                active_tab_bg: bg,
                hover_tab_bg: blend_rgb(bar_bg, fg, 0.10),
                close_hover_bg: blend_rgb(bg, fg, 0.22),
                active_fg: fg,
                inactive_fg: blend_rgb(bg, fg, 0.65),
                accent,
                separator: blend_rgb(bg, fg, 0.14),
            }
        } else {
            let bar_bg = blend_rgb(bg, fg, 0.08);
            Self {
                bar_bg,
                active_tab_bg: bg,
                hover_tab_bg: blend_rgb(bar_bg, fg, 0.08),
                close_hover_bg: blend_rgb(bg, fg, 0.20),
                active_fg: fg,
                inactive_fg: blend_rgb(bg, fg, 0.65),
                accent,
                separator: blend_rgb(bg, fg, 0.16),
            }
        }
    }
}

#[inline]
fn blend_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let mix = |ca: u8, cb: u8| -> u8 {
        ((1.0 - t) * f32::from(ca) + t * f32::from(cb)).round().clamp(0.0, 255.0) as u8
    };
    Rgb::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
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
    pub scroll_left_rect: Option<TabBarRect>,
    pub scroll_left_icon_rect: Option<TabBarRect>,
    pub tabs: Vec<TabSlotLayout>,
    pub scroll_right_rect: Option<TabBarRect>,
    pub scroll_right_icon_rect: Option<TabBarRect>,
    pub new_tab_rect: Option<TabBarRect>,
    pub new_tab_icon_rect: Option<TabBarRect>,
    pub profile_btn_rect: Option<TabBarRect>,
    pub profile_icon_rect: Option<TabBarRect>,
    pub settings_rect: Option<TabBarRect>,
    pub settings_icon_rect: Option<TabBarRect>,
    pub scroll_offset: usize,
    pub visible_count: usize,
    pub can_scroll_left: bool,
    pub can_scroll_right: bool,
}

#[inline]
fn centered_icon_rect(container: TabBarRect, icon_size: f32) -> TabBarRect {
    TabBarRect::new(
        container.x + ((container.width - icon_size) / 2.0).floor().max(0.0),
        container.y + ((container.height - icon_size) / 2.0).floor().max(0.0),
        icon_size.min(container.width),
        icon_size.min(container.height),
    )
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
        scroll_offset: usize,
    ) -> Self {
        if top_inset <= 0.0 || window_width <= 0.0 || tab_count == 0 {
            return Self::default();
        }

        let bar_rect = TabBarRect::new(0.0, 0.0, window_width, top_inset);
        let bar_content_height = (top_inset - 1.0).max(0.0);
        let separator_rect = TabBarRect::new(0.0, bar_content_height, window_width, 1.0);

        let button_size = top_inset.min(window_width);
        let settings_w = button_size;
        let new_tab_w = button_size;
        let profile_w = (button_size * 0.72).round().max(18.0 * scale_factor);

        let settings_x = (window_width - settings_w).max(0.0);
        let settings_rect = TabBarRect::new(settings_x, 0.0, settings_w, bar_content_height);
        let button_icon_size = (14.0 * scale_factor).round();
        let chevron_icon_size = (12.0 * scale_factor).round();
        let settings_icon_rect = centered_icon_rect(settings_rect, button_icon_size);

        let available_without_scroll = (window_width - settings_w - new_tab_w - profile_w).max(0.0);
        let min_tab_width = 96.0 * scale_factor;
        let max_tab_width = 220.0 * scale_factor;
        let scroll_btn_w = (24.0 * scale_factor).round();

        let overflows =
            tab_count > 1 && (tab_count as f32 * min_tab_width > available_without_scroll);

        let (
            scroll_left_rect,
            scroll_left_icon_rect,
            scroll_right_rect,
            scroll_right_icon_rect,
            tabs_start_x,
            tabs_area_w,
            effective_offset,
            planned_visible,
            tab_width,
        ) = if !overflows {
            let tab_w = (available_without_scroll / tab_count as f32)
                .min(max_tab_width)
                .max(24.0 * scale_factor)
                .min(available_without_scroll);
            (
                None,
                None,
                None,
                None,
                0.0,
                available_without_scroll,
                0,
                tab_count,
                tab_w,
            )
        } else if available_without_scroll >= 2.0 * scroll_btn_w + 24.0 * scale_factor {
            let area_w = (available_without_scroll - 2.0 * scroll_btn_w).max(0.0);
            let vis = ((area_w / min_tab_width).floor().max(1.0) as usize).min(tab_count);
            let max_offset = tab_count.saturating_sub(vis);
            let eff_offset = scroll_offset.min(max_offset);
            let tab_w = if vis > 0 { area_w / vis as f32 } else { 0.0 };

            let left_rect = TabBarRect::new(0.0, 0.0, scroll_btn_w, bar_content_height);
            let left_icon = centered_icon_rect(left_rect, chevron_icon_size);
            let right_rect =
                TabBarRect::new(scroll_btn_w + area_w, 0.0, scroll_btn_w, bar_content_height);
            let right_icon = centered_icon_rect(right_rect, chevron_icon_size);

            (
                Some(left_rect),
                Some(left_icon),
                Some(right_rect),
                Some(right_icon),
                scroll_btn_w,
                area_w,
                eff_offset,
                vis,
                tab_w,
            )
        } else {
            // Ultra-narrow fallback: keep '+', 'v', and settings reachable without overlapping scroll arrows.
            let vis = 1.min(tab_count);
            let max_offset = tab_count.saturating_sub(vis);
            let eff_offset = scroll_offset.min(max_offset);
            (
                None,
                None,
                None,
                None,
                0.0,
                available_without_scroll,
                eff_offset,
                vis,
                available_without_scroll,
            )
        };

        let pad_x = (8.0 * scale_factor).round();
        let gap = (6.0 * scale_factor).round();
        let term_icon_size = (14.0 * scale_factor).round();
        let close_btn_size = (20.0 * scale_factor).round().min(top_inset - 2.0).max(12.0);
        let close_icon_size = (12.0 * scale_factor).round();
        let narrow_threshold = 80.0 * scale_factor;

        let end_index = (effective_offset + planned_visible).min(tab_count);
        let mut tabs = Vec::with_capacity(end_index.saturating_sub(effective_offset));
        let mut cursor_x = tabs_start_x;
        let tabs_right_limit = tabs_start_x + tabs_area_w;

        for index in effective_offset..end_index {
            let remaining = (tabs_right_limit - cursor_x).max(0.0);
            if remaining <= 0.0 {
                break;
            }
            let actual_width = if index + 1 == end_index && scroll_right_rect.is_some() {
                remaining
            } else {
                tab_width.min(remaining)
            };
            if actual_width <= 0.0 {
                break;
            }

            let tab_rect = TabBarRect::new(cursor_x, 0.0, actual_width, bar_content_height);

            let is_active = index == active_index;
            let is_hovered = hovered.is_some_and(|hit| hit.targets_tab(index));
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

        let new_tab_x = if let Some(right_rect) = scroll_right_rect {
            right_rect.x + right_rect.width
        } else {
            cursor_x.min((settings_x - new_tab_w - profile_w).max(0.0))
        };
        let actual_new_tab_w = new_tab_w.min((settings_x - new_tab_x).max(0.0));
        let (new_tab_rect, new_tab_icon_rect) = if actual_new_tab_w > 0.0 {
            let rect = TabBarRect::new(new_tab_x, 0.0, actual_new_tab_w, bar_content_height);
            (Some(rect), Some(centered_icon_rect(rect, button_icon_size)))
        } else {
            (None, None)
        };

        let profile_x = new_tab_x + actual_new_tab_w;
        let actual_profile_w = profile_w.min((settings_x - profile_x).max(0.0));
        let (profile_btn_rect, profile_icon_rect) = if actual_profile_w > 0.0 {
            let rect = TabBarRect::new(profile_x, 0.0, actual_profile_w, bar_content_height);
            (Some(rect), Some(centered_icon_rect(rect, chevron_icon_size)))
        } else {
            (None, None)
        };

        let visible_count = tabs.len();
        let has_scroll_arrows = scroll_left_rect.is_some() && scroll_right_rect.is_some();
        let effective_scroll_offset = if visible_count > 0 { effective_offset } else { 0 };
        let can_scroll_left = has_scroll_arrows && visible_count > 0 && effective_scroll_offset > 0;
        let can_scroll_right = has_scroll_arrows
            && visible_count > 0
            && effective_scroll_offset + visible_count < tab_count;

        Self {
            bar_rect: Some(bar_rect),
            separator_rect: Some(separator_rect),
            scroll_left_rect,
            scroll_left_icon_rect,
            tabs,
            scroll_right_rect,
            scroll_right_icon_rect,
            new_tab_rect,
            new_tab_icon_rect,
            profile_btn_rect,
            profile_icon_rect,
            settings_rect: Some(settings_rect),
            settings_icon_rect: Some(settings_icon_rect),
            scroll_offset: effective_scroll_offset,
            visible_count,
            can_scroll_left,
            can_scroll_right,
        }
    }

    /// Hit-test pixel coordinates `(x, y)` against the tab bar.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<TabBarHit> {
        let bar_rect = self.bar_rect?;
        if !bar_rect.contains(x, y) {
            return None;
        }

        if let Some(scroll_left_rect) = self.scroll_left_rect
            && scroll_left_rect.contains(x, y)
        {
            return Some(TabBarHit::ScrollLeft);
        }

        if let Some(scroll_right_rect) = self.scroll_right_rect
            && scroll_right_rect.contains(x, y)
        {
            return Some(TabBarHit::ScrollRight);
        }

        for slot in &self.tabs {
            if let Some(close_rect) = slot.close_rect
                && close_rect.contains(x, y)
            {
                return Some(TabBarHit::CloseTab(slot.index));
            }
            if slot.tab_rect.contains(x, y) {
                return Some(TabBarHit::Tab(slot.index));
            }
        }

        if let Some(new_tab_rect) = self.new_tab_rect
            && new_tab_rect.contains(x, y)
        {
            return Some(TabBarHit::NewTab);
        }

        if let Some(profile_btn_rect) = self.profile_btn_rect
            && profile_btn_rect.contains(x, y)
        {
            return Some(TabBarHit::ProfileDropdown);
        }

        if let Some(settings_rect) = self.settings_rect
            && settings_rect.contains(x, y)
        {
            return Some(TabBarHit::Settings);
        }

        Some(TabBarHit::EmptyBar)
    }

    /// Return the tab index targeted by horizontal drag coordinate `x` across visible tabs,
    /// clamping to the first or last visible tab when `x` lies outside the tab strip.
    pub fn drop_target_index(&self, x: f32) -> Option<usize> {
        let first = self.tabs.first()?;
        if x < first.tab_rect.x {
            return Some(first.index);
        }
        for slot in &self.tabs {
            if x < slot.tab_rect.x + slot.tab_rect.width {
                return Some(slot.index);
            }
        }
        self.tabs.last().map(|slot| slot.index)
    }
}

/// Computed popup menu layout for the shell profile dropdown under the tab bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfileMenuLayout {
    pub panel_rect: TabBarRect,
    pub items: Vec<TabBarRect>,
    pub item_icon_rects: Vec<TabBarRect>,
}

impl ProfileMenuLayout {
    /// Compute popup menu geometry anchored at `anchor_x` directly below `top_inset`, sized to fit
    /// `max_label_cols` at `cell_width` without truncating labels, and clamped horizontally and
    /// vertically within the window bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn compute(
        anchor_x: f32,
        top_inset: f32,
        window_width: f32,
        window_height: f32,
        scale_factor: f32,
        cell_width: f32,
        cell_height: f32,
        item_count: usize,
        max_label_cols: usize,
    ) -> Self {
        if item_count == 0 || window_width <= 0.0 || window_height <= 0.0 {
            return Self::default();
        }

        let margin = (6.0 * scale_factor).round();
        let pad_x = (4.0 * scale_factor).round();
        let pad_y = (4.0 * scale_factor).round();
        let icon_size = (14.0 * scale_factor).round();
        let icon_inset_x = (10.0 * scale_factor).round();
        let text_gap = (8.0 * scale_factor).round();
        let extra_right_pad = (6.0 * scale_factor).round();
        let row_height = (28.0 * scale_factor)
            .round()
            .max(if cell_height > 0.0 { (cell_height + 8.0 * scale_factor).ceil() } else { 0.0 });
        let min_width = (240.0 * scale_factor).round();
        let needed_text_width =
            if cell_width > 0.0 { (max_label_cols as f32 * cell_width).ceil() } else { 0.0 };
        let content_width = pad_x * 2.0
            + icon_inset_x
            + icon_size
            + text_gap * 2.0
            + needed_text_width
            + extra_right_pad;
        let desired_width = content_width.max(min_width);

        let panel_width = if window_width > margin * 2.0 {
            desired_width.min(window_width - margin * 2.0)
        } else {
            window_width
        };

        let max_x = (window_width - panel_width - margin).max(0.0);
        let min_x = margin.min(max_x);
        let panel_x = anchor_x.clamp(min_x, max_x);

        let panel_y = top_inset.max(0.0).min(window_height);
        let max_height = if window_height > panel_y + margin {
            window_height - panel_y - margin
        } else {
            (window_height - panel_y).max(0.0)
        };
        let desired_height = pad_y * 2.0 + row_height * item_count as f32;
        let panel_height = desired_height.min(max_height);

        let panel_rect = TabBarRect::new(panel_x, panel_y, panel_width, panel_height);
        let item_width = (panel_width - pad_x * 2.0).max(0.0);

        let mut items = Vec::with_capacity(item_count);
        let mut item_icon_rects = Vec::with_capacity(item_count);

        for idx in 0..item_count {
            let item_y = panel_y + pad_y + row_height * idx as f32;
            if item_y + row_height > panel_y + panel_height + 0.5 && idx > 0 {
                break;
            }
            let clipped_h = row_height.min((panel_y + panel_height - item_y).max(0.0));
            if clipped_h <= 0.0 {
                break;
            }

            items.push(TabBarRect::new(panel_x + pad_x, item_y, item_width, clipped_h));
            let icon_y = item_y + ((clipped_h - icon_size) / 2.0).floor().max(0.0);
            item_icon_rects.push(TabBarRect::new(
                panel_x + pad_x + icon_inset_x,
                icon_y,
                icon_size.min(item_width),
                icon_size.min(clipped_h),
            ));
        }

        Self { panel_rect, items, item_icon_rects }
    }

    /// Hit-test pixel coordinates `(x, y)` against profile menu items.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<usize> {
        if !self.panel_rect.contains(x, y) {
            return None;
        }
        self.items.iter().position(|rect| rect.contains(x, y))
    }

    /// Return whether `(x, y)` falls anywhere inside the profile menu panel.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.panel_rect.contains(x, y)
    }
}

/// Runtime tab bar UI state cached per window.
#[derive(Debug, Default)]
pub struct TabBarState {
    pub hovered: Option<TabBarHit>,
    pub layout: TabBarLayout,
    pub scroll_offset: usize,
    pub rename: Option<TabRenameState>,
    pub drag: Option<TabDragState>,
    pub profile_menu: ProfileMenuState,
}

impl TabBarState {
    /// Adjust `scroll_offset` so tab `index` falls within the visible window.
    pub fn ensure_visible(&mut self, index: usize, visible_count: usize, tab_count: usize) {
        if tab_count == 0 || visible_count == 0 {
            self.scroll_offset = 0;
            return;
        }
        let max_offset = tab_count.saturating_sub(visible_count);
        let clamped_index = index.min(tab_count - 1);
        if clamped_index < self.scroll_offset {
            self.scroll_offset = clamped_index;
        } else if clamped_index >= self.scroll_offset + visible_count {
            self.scroll_offset = clamped_index + 1 - visible_count;
        }
        self.scroll_offset = self.scroll_offset.min(max_offset);
    }

    /// Shift `scroll_offset` by `delta` tabs, clamped to valid bounds. Returns `true` if changed.
    pub fn scroll_by(&mut self, delta: isize, visible_count: usize, tab_count: usize) -> bool {
        if tab_count == 0 || visible_count == 0 {
            return false;
        }
        let max_offset = tab_count.saturating_sub(visible_count);
        let current = self.scroll_offset.min(max_offset);
        let next = if delta < 0 {
            current.saturating_sub(delta.unsigned_abs())
        } else {
            current.saturating_add(delta as usize).min(max_offset)
        };
        let changed = next != self.scroll_offset;
        self.scroll_offset = next;
        changed
    }

    /// Recompute cached tab bar layout and update hover state when `cursor_pos` is in the bar.
    ///
    /// Returns `true` if `hovered` changed.
    #[allow(clippy::too_many_arguments)]
    pub fn refresh_layout(
        &mut self,
        window_width: f32,
        top_inset: f32,
        cell_width: f32,
        scale_factor: f32,
        tab_count: usize,
        active_index: usize,
        cursor_pos: Option<(f32, f32)>,
    ) -> bool {
        let old_hovered = self.hovered;
        if top_inset <= 0.0 || window_width <= 0.0 || tab_count == 0 {
            self.layout = TabBarLayout::default();
            self.hovered = None;
            self.scroll_offset = 0;
            return old_hovered.is_some();
        }

        let in_bar_cursor = cursor_pos.filter(|&(x, y)| x >= 0.0 && y >= 0.0 && y < top_inset);
        let preliminary_hover = in_bar_cursor.and(self.hovered);
        let mut layout = TabBarLayout::compute(
            window_width,
            top_inset,
            cell_width,
            scale_factor,
            tab_count,
            active_index,
            preliminary_hover,
            self.scroll_offset,
        );

        let mut new_hovered = in_bar_cursor.and_then(|(x, y)| layout.hit_test(x, y));
        if new_hovered != preliminary_hover {
            layout = TabBarLayout::compute(
                window_width,
                top_inset,
                cell_width,
                scale_factor,
                tab_count,
                active_index,
                new_hovered,
                self.scroll_offset,
            );
            new_hovered = in_bar_cursor.and_then(|(x, y)| layout.hit_test(x, y));
        }

        self.scroll_offset = layout.scroll_offset;
        self.layout = layout;
        self.hovered = new_hovered;
        self.hovered != old_hovered
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_bar_produces_empty_layout_and_no_hits() {
        let layout = TabBarLayout::compute(800.0, 0.0, 8.0, 1.0, 2, 0, None, 0);
        assert!(layout.bar_rect.is_none());
        assert!(layout.tabs.is_empty());
        assert_eq!(layout.hit_test(10.0, 10.0), None);
    }

    #[test]
    fn hit_test_prioritizes_close_then_tab_then_new_tab_then_empty() {
        let layout = TabBarLayout::compute(800.0, 32.0, 8.0, 1.0, 2, 0, None, 0);
        assert_eq!(layout.tabs.len(), 2);

        let tab0 = layout.tabs[0];
        let close0 = tab0.close_rect.expect("close button visible at normal width");
        assert_eq!(layout.hit_test(close0.x + 1.0, close0.y + 1.0), Some(TabBarHit::CloseTab(0)));
        assert_eq!(layout.hit_test(tab0.tab_rect.x + 4.0, 16.0), Some(TabBarHit::Tab(0)));

        let new_btn = layout.new_tab_rect.unwrap();
        assert_eq!(layout.hit_test(new_btn.x + 4.0, 16.0), Some(TabBarHit::NewTab));

        let profile_btn = layout.profile_btn_rect.expect("profile dropdown visible next to '+'");
        assert_eq!(profile_btn.x, new_btn.x + new_btn.width);
        assert_eq!(layout.hit_test(profile_btn.x + 4.0, 16.0), Some(TabBarHit::ProfileDropdown));

        // Settings button at right edge, empty bar between profile dropdown and settings.
        assert_eq!(layout.hit_test(600.0, 16.0), Some(TabBarHit::EmptyBar));
        assert_eq!(layout.hit_test(790.0, 16.0), Some(TabBarHit::Settings));

        // Below tab bar returns None
        assert_eq!(layout.hit_test(10.0, 35.0), None);
    }

    #[test]
    fn settings_button_sits_at_right_edge_and_toggles_settings() {
        let layout = TabBarLayout::compute(800.0, 32.0, 8.0, 1.0, 2, 0, None, 0);
        let settings = layout.settings_rect.expect("settings button visible");
        assert_eq!(settings.x + settings.width, 800.0);
        assert!(layout.settings_icon_rect.is_some());
        assert_eq!(layout.hit_test(settings.x + 4.0, 16.0), Some(TabBarHit::Settings));
        assert!(TabBarHit::Settings.is_interactive());
        assert_eq!(
            TabBarHit::Settings.click_command(MouseButton::Left),
            Some(TabCommand::ToggleSettings)
        );
        assert_eq!(TabBarHit::Settings.click_command(MouseButton::Middle), None);
    }

    #[test]
    fn narrow_window_and_many_tabs_do_not_panic_and_keep_new_tab_button() {
        let layout = TabBarLayout::compute(100.0, 30.0, 8.0, 1.0, 25, 0, None, 0);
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

    #[test]
    fn tab_bar_colors_preserve_contrast_for_dark_black_and_light_themes() {
        let accent = Rgb::new(0x7a, 0xa2, 0xf7);

        let themes = [
            // Pure black background
            (Rgb::new(0x00, 0x00, 0x00), Rgb::new(0xff, 0xff, 0xff)),
            // Dark gray / Catppuccin-like background
            (Rgb::new(0x1e, 0x1e, 0x2e), Rgb::new(0xcd, 0xd6, 0xf4)),
            // Light theme
            (Rgb::new(0xff, 0xff, 0xff), Rgb::new(0x1e, 0x1e, 0x2e)),
        ];

        for (bg, fg) in themes {
            let colors = TabBarColors::from_palette(bg, fg, accent);
            assert_eq!(colors.active_tab_bg, bg);
            assert_eq!(colors.active_fg, fg);
            assert_eq!(colors.accent, accent);
            assert_ne!(colors.bar_bg, colors.active_tab_bg);
            assert_ne!(colors.hover_tab_bg, colors.bar_bg);
            assert_ne!(colors.hover_tab_bg, colors.active_tab_bg);
            assert_ne!(colors.close_hover_bg, colors.active_tab_bg);
            assert_ne!(colors.close_hover_bg, colors.hover_tab_bg);
            assert_ne!(colors.separator, colors.bar_bg);
            assert_ne!(colors.inactive_fg, colors.bar_bg);
            assert_ne!(colors.inactive_fg, colors.active_fg);
        }
    }

    #[test]
    fn refresh_layout_tracks_rapid_tab_create_and_close_under_cursor() {
        let mut state = TabBarState::default();

        // Initial layout with 2 tabs, cursor hovering the '+' (NewTab) button.
        state.refresh_layout(800.0, 32.0, 8.0, 1.0, 2, 0, None);
        let new_tab_rect = state.layout.new_tab_rect.unwrap();
        let click_pos = (new_tab_rect.x + 8.0, 16.0);

        assert!(state.refresh_layout(800.0, 32.0, 8.0, 1.0, 2, 0, Some(click_pos)));
        assert_eq!(state.hovered, Some(TabBarHit::NewTab));
        assert_eq!(
            state.hovered.and_then(|hit| hit.click_command(MouseButton::Left)),
            Some(TabCommand::CreateNewTab)
        );

        // After creating a 3rd tab, '+' shifts right; the old click_pos now lands inside tab 2!
        state.refresh_layout(800.0, 32.0, 8.0, 1.0, 3, 2, Some(click_pos));
        assert_eq!(state.hovered, Some(TabBarHit::Tab(2)));
        assert_eq!(state.layout.tabs.len(), 3);

        // Move cursor onto tab 1 close button and verify consecutive closes stay aligned.
        let close1 = state.layout.tabs[1].close_rect.unwrap();
        let close_pos = (close1.x + 4.0, close1.y + 4.0);
        state.refresh_layout(800.0, 32.0, 8.0, 1.0, 3, 2, Some(close_pos));
        assert_eq!(state.hovered, Some(TabBarHit::CloseTab(1)));
        assert_eq!(
            state.hovered.and_then(|hit| hit.click_command(MouseButton::Left)),
            Some(TabCommand::CloseTab(1))
        );

        // Closing tab 1 shifts tab 2 left into slot 1, so the next click at close_pos hits tab 1's close button.
        state.refresh_layout(800.0, 32.0, 8.0, 1.0, 2, 1, Some(close_pos));
        assert_eq!(state.hovered, Some(TabBarHit::CloseTab(1)));
    }

    #[test]
    fn click_command_maps_left_and_middle_clicks_and_hiding_bar_clears_state() {
        assert_eq!(TabBarHit::Tab(1).click_command(MouseButton::Left), Some(TabCommand::SelectTab(1)));
        assert_eq!(
            TabBarHit::CloseTab(2).click_command(MouseButton::Left),
            Some(TabCommand::CloseTab(2))
        );
        assert_eq!(
            TabBarHit::NewTab.click_command(MouseButton::Left),
            Some(TabCommand::CreateNewTab)
        );
        assert_eq!(TabBarHit::EmptyBar.click_command(MouseButton::Left), None);

        assert_eq!(
            TabBarHit::Tab(1).click_command(MouseButton::Middle),
            Some(TabCommand::CloseTab(1))
        );
        assert_eq!(
            TabBarHit::CloseTab(1).click_command(MouseButton::Middle),
            Some(TabCommand::CloseTab(1))
        );
        assert_eq!(TabBarHit::NewTab.click_command(MouseButton::Middle), None);
        assert_eq!(TabBarHit::Tab(1).click_command(MouseButton::Right), None);

        let mut state = TabBarState::default();
        state.refresh_layout(800.0, 32.0, 8.0, 1.0, 2, 0, Some((20.0, 16.0)));
        assert!(state.hovered.is_some());
        assert!(state.refresh_layout(800.0, 0.0, 8.0, 1.0, 1, 0, Some((20.0, 16.0))));
        assert_eq!(state.hovered, None);
        assert!(state.layout.bar_rect.is_none());
    }

    #[test]
    fn overflow_shows_scroll_buttons_clamps_offset_and_preserves_real_tab_indices() {
        // 800px wide with 10 tabs at min_tab_width=96px overflows cleanly.
        let layout_start = TabBarLayout::compute(800.0, 32.0, 8.0, 1.0, 10, 0, None, 0);
        let left_btn = layout_start.scroll_left_rect.expect("left scroll arrow visible");
        let right_btn = layout_start.scroll_right_rect.expect("right scroll arrow visible");
        assert!(layout_start.scroll_left_icon_rect.is_some());
        assert!(layout_start.scroll_right_icon_rect.is_some());
        assert_eq!(left_btn.x, 0.0);
        assert_eq!(layout_start.scroll_offset, 0);
        assert!(!layout_start.can_scroll_left);
        assert!(layout_start.can_scroll_right);
        assert_eq!(layout_start.visible_count, layout_start.tabs.len());
        assert!(layout_start.visible_count >= 1 && layout_start.visible_count < 10);
        assert_eq!(layout_start.hit_test(left_btn.x + 4.0, 16.0), Some(TabBarHit::ScrollLeft));
        assert_eq!(layout_start.hit_test(right_btn.x + 4.0, 16.0), Some(TabBarHit::ScrollRight));
        assert!(TabBarHit::ScrollLeft.is_interactive());
        assert!(TabBarHit::ScrollRight.is_interactive());

        // Scrolled to middle: real tab indices start at offset 2, NOT 0.
        let layout_mid = TabBarLayout::compute(800.0, 32.0, 8.0, 1.0, 10, 3, None, 2);
        assert_eq!(layout_mid.scroll_offset, 2);
        assert!(layout_mid.can_scroll_left);
        assert!(layout_mid.can_scroll_right);
        let expected_indices: Vec<usize> = (2..2 + layout_mid.visible_count).collect();
        let actual_indices: Vec<usize> = layout_mid.tabs.iter().map(|s| s.index).collect();
        assert_eq!(actual_indices, expected_indices);
        // Hit-testing the first visible slot returns Tab(2), not Tab(0).
        let first_slot = layout_mid.tabs[0];
        assert_eq!(layout_mid.hit_test(first_slot.tab_rect.x + 6.0, 16.0), Some(TabBarHit::Tab(2)));

        // Excessive scroll_offset clamps cleanly to max_offset = tab_count - visible_count.
        let layout_end = TabBarLayout::compute(800.0, 32.0, 8.0, 1.0, 10, 9, None, 999);
        let max_offset = 10 - layout_end.visible_count;
        assert_eq!(layout_end.scroll_offset, max_offset);
        assert!(layout_end.can_scroll_left);
        assert!(!layout_end.can_scroll_right);
        assert_eq!(layout_end.tabs.last().unwrap().index, 9);
    }

    #[test]
    fn ensure_visible_scroll_by_and_drop_target_index_work_across_scrolled_tabs() {
        let mut state = TabBarState::default();

        // scroll_by clamps at both ends and reports whether offset changed.
        assert!(!state.scroll_by(-1, 4, 10));
        assert_eq!(state.scroll_offset, 0);
        assert!(state.scroll_by(2, 4, 10));
        assert_eq!(state.scroll_offset, 2);
        assert!(state.scroll_by(50, 4, 10));
        assert_eq!(state.scroll_offset, 6);
        assert!(!state.scroll_by(1, 4, 10));
        assert!(state.scroll_by(-3, 4, 10));
        assert_eq!(state.scroll_offset, 3);

        // ensure_visible brings off-screen indices into view minimally.
        state.ensure_visible(8, 4, 10); // 8 >= 3 + 4 => offset becomes 5 (shows 5..9)
        assert_eq!(state.scroll_offset, 5);
        state.ensure_visible(6, 4, 10); // already visible => unchanged
        assert_eq!(state.scroll_offset, 5);
        state.ensure_visible(1, 4, 10); // left of window => offset becomes 1
        assert_eq!(state.scroll_offset, 1);

        // drop_target_index maps X coordinates onto visible slot indices and clamps at edges.
        let layout = TabBarLayout::compute(800.0, 32.0, 8.0, 1.0, 10, 3, None, 2);
        let first = layout.tabs.first().unwrap();
        let mid = layout.tabs[2];
        let last = layout.tabs.last().unwrap();
        assert_eq!(layout.drop_target_index(-20.0), Some(first.index));
        assert_eq!(
            layout.drop_target_index(mid.tab_rect.x + mid.tab_rect.width * 0.5),
            Some(mid.index)
        );
        assert_eq!(layout.drop_target_index(9999.0), Some(last.index));
        assert_eq!(TabBarLayout::default().drop_target_index(10.0), None);
    }

    #[test]
    fn profile_dropdown_and_right_click_new_tab_toggle_profile_menu() {
        assert!(TabBarHit::ProfileDropdown.is_interactive());
        assert_eq!(
            TabBarHit::ProfileDropdown.click_command(MouseButton::Left),
            Some(TabCommand::ToggleProfileMenu)
        );
        assert_eq!(
            TabBarHit::NewTab.click_command(MouseButton::Right),
            Some(TabCommand::ToggleProfileMenu)
        );
        assert_eq!(TabBarHit::ProfileDropdown.click_command(MouseButton::Right), None);
    }

    #[test]
    fn profile_menu_layout_clamps_to_window_bounds_and_hit_tests_items() {
        // Anchored near the right edge of an 800x600 window -> expands for 29-col label and clamps.
        let menu = ProfileMenuLayout::compute(760.0, 32.0, 800.0, 600.0, 1.0, 9.0, 18.0, 4, 29);
        assert_eq!(menu.items.len(), 4);
        assert_eq!(menu.item_icon_rects.len(), 4);
        assert!(menu.panel_rect.x >= 0.0);
        assert!(menu.panel_rect.x + menu.panel_rect.width <= 800.0);
        assert!(menu.panel_rect.width >= 300.0, "wide enough for full PowerShell label");
        assert_eq!(menu.panel_rect.y, 32.0);

        // Anchored negatively -> clamped inside left edge.
        let left_clamped =
            ProfileMenuLayout::compute(-50.0, 32.0, 800.0, 600.0, 1.0, 8.0, 16.0, 3, 14);
        assert!(left_clamped.panel_rect.x >= 0.0);

        // Very narrow window still clamps panel width within window bounds.
        let narrow = ProfileMenuLayout::compute(100.0, 32.0, 260.0, 600.0, 1.0, 10.0, 18.0, 3, 40);
        assert!(narrow.panel_rect.x >= 0.0);
        assert!(narrow.panel_rect.x + narrow.panel_rect.width <= 260.0);

        // Hit-testing each item returns its exact index; outside returns None.
        for (idx, item) in menu.items.iter().enumerate() {
            let cx = item.x + item.width * 0.5;
            let cy = item.y + item.height * 0.5;
            assert!(menu.contains(cx, cy));
            assert_eq!(menu.hit_test(cx, cy), Some(idx));
        }
        assert!(!menu.contains(10.0, 10.0));
        assert_eq!(menu.hit_test(10.0, 10.0), None);

        // Empty menu produces non-interactive default layout.
        let empty = ProfileMenuLayout::compute(100.0, 32.0, 800.0, 600.0, 1.0, 8.0, 16.0, 0, 0);
        assert!(!empty.contains(100.0, 40.0));
        assert_eq!(empty.hit_test(100.0, 40.0), None);
    }

    #[test]
    fn very_narrow_window_never_overlaps_new_tab_and_settings_buttons() {
        let layout = TabBarLayout::compute(50.0, 30.0, 8.0, 1.0, 2, 0, None, 0);
        let settings = layout.settings_rect.expect("settings button visible");
        let new_tab = layout.new_tab_rect.expect("new tab button fits left of settings");
        assert!(new_tab.x + new_tab.width <= settings.x + 0.01);
        assert_eq!(layout.hit_test(settings.x + 2.0, 15.0), Some(TabBarHit::Settings));
        assert_eq!(layout.hit_test(new_tab.x + 2.0, 15.0), Some(TabBarHit::NewTab));
        assert_eq!(layout.visible_count, layout.tabs.len());

        // Extreme case where settings fills the entire bar width: new_tab_rect becomes None.
        let tiny = TabBarLayout::compute(30.0, 30.0, 8.0, 1.0, 2, 0, None, 0);
        assert!(tiny.new_tab_rect.is_none());
        assert!(tiny.new_tab_icon_rect.is_none());
        assert_eq!(tiny.visible_count, tiny.tabs.len());
    }

    #[test]
    fn overflow_boundary_window_never_shows_scroll_arrows_with_empty_tab_strip() {
        // 130px wide with top_inset=30px: available_without_scroll == 48px == 2 * scroll_btn_w.
        // Without the +24px minimal-tab requirement, scroll arrows would appear around a 0px tab strip.
        let layout = TabBarLayout::compute(130.0, 30.0, 8.0, 1.0, 2, 0, None, 0);
        assert!(layout.scroll_left_rect.is_none());
        assert!(layout.scroll_right_rect.is_none());
        assert!(!layout.can_scroll_left);
        assert!(!layout.can_scroll_right);
        assert!(!layout.tabs.is_empty());
        assert_eq!(layout.visible_count, layout.tabs.len());
    }
}
