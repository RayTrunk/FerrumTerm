//! Pure geometry layout and hit-testing for the in-app Settings overlay.

use crate::settings::{SettingControlKind, SettingsCategory};
use crate::tabs::bar::TabBarRect;

/// Interactive element hit inside or outside the Settings overlay.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SettingsHit {
    OutsideBackdrop,
    Close,
    Category(SettingsCategory),
    RowPrev(usize),
    RowNext(usize),
    RowToggle(usize),
    RowAction(usize),
    Reset,
    Cancel,
    Save,
    PanelBody,
}

impl SettingsHit {
    /// Whether hovering this target should display a pointer hand cursor.
    #[inline]
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            Self::Close
                | Self::Category(_)
                | Self::RowPrev(_)
                | Self::RowNext(_)
                | Self::RowToggle(_)
                | Self::RowAction(_)
                | Self::Reset
                | Self::Cancel
                | Self::Save
        )
    }
}

/// Computed layout for a single setting row inside the content pane.
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct SettingRowLayout {
    pub index: usize,
    pub row_rect: TabBarRect,
    pub label_x: f32,
    pub label_width: f32,
    pub control_rect: TabBarRect,
    pub prev_rect: Option<TabBarRect>,
    pub next_rect: Option<TabBarRect>,
    pub action_rect: Option<TabBarRect>,
    pub value_rect: TabBarRect,
    pub slider_track_rect: Option<TabBarRect>,
    pub switch_track_rect: Option<TabBarRect>,
    pub switch_thumb_off_rect: Option<TabBarRect>,
    pub switch_thumb_on_rect: Option<TabBarRect>,
    pub is_toggle: bool,
}

/// Full computed pixel-space geometry of the Settings modal overlay for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsLayout {
    pub backdrop_rect: TabBarRect,
    pub panel_rect: TabBarRect,
    pub sidebar_header_rect: TabBarRect,
    pub sidebar_title_x: f32,
    pub sidebar_title_width: f32,
    pub header_rect: TabBarRect,
    pub header_icon_rect: TabBarRect,
    pub header_title_x: f32,
    pub header_title_width: f32,
    pub close_rect: TabBarRect,
    pub close_icon_rect: TabBarRect,
    pub sidebar_rect: TabBarRect,
    pub category_rects: [(SettingsCategory, TabBarRect); SettingsCategory::ALL.len()],
    pub category_icon_rects: [(SettingsCategory, TabBarRect); SettingsCategory::ALL.len()],
    pub content_rect: TabBarRect,
    pub card_rect: TabBarRect,
    pub rows: Vec<SettingRowLayout>,
    pub footer_rect: TabBarRect,
    pub status_x: f32,
    pub status_width: f32,
    pub reset_rect: TabBarRect,
    pub cancel_rect: TabBarRect,
    pub save_rect: TabBarRect,
}

impl Default for SettingsLayout {
    fn default() -> Self {
        let zero = TabBarRect::new(0.0, 0.0, 0.0, 0.0);
        Self {
            backdrop_rect: zero,
            panel_rect: zero,
            sidebar_header_rect: zero,
            sidebar_title_x: 0.0,
            sidebar_title_width: 0.0,
            header_rect: zero,
            header_icon_rect: zero,
            header_title_x: 0.0,
            header_title_width: 0.0,
            close_rect: zero,
            close_icon_rect: zero,
            sidebar_rect: zero,
            category_rects: SettingsCategory::ALL.map(|category| (category, zero)),
            category_icon_rects: SettingsCategory::ALL.map(|category| (category, zero)),
            content_rect: zero,
            card_rect: zero,
            rows: Vec::new(),
            footer_rect: zero,
            status_x: 0.0,
            status_width: 0.0,
            reset_rect: zero,
            cancel_rect: zero,
            save_rect: zero,
        }
    }
}

impl SettingsLayout {
    /// Compute the Settings overlay geometry in physical pixels.
    pub fn compute(
        window_width: f32,
        window_height: f32,
        top_inset: f32,
        scale_factor: f32,
        row_kinds: &[SettingControlKind],
    ) -> Self {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 1.0 };
        let top_inset = top_inset.max(0.0);
        let backdrop_rect = TabBarRect::new(
            0.0,
            top_inset,
            window_width.max(0.0),
            (window_height - top_inset).max(0.0),
        );

        // Apple macOS Settings panel proportions.
        let avail_w = backdrop_rect.width;
        let avail_h = backdrop_rect.height;
        let panel_w =
            (avail_w - 48.0 * scale).clamp(320.0 * scale, 700.0 * scale).min(avail_w).max(0.0);
        let panel_h =
            (avail_h - 36.0 * scale).clamp(280.0 * scale, 490.0 * scale).min(avail_h).max(0.0);
        let panel_x = ((avail_w - panel_w) / 2.0).floor().max(0.0);
        let panel_y = (top_inset + (avail_h - panel_h) / 2.0).floor().max(top_inset);
        let panel_rect = TabBarRect::new(panel_x, panel_y, panel_w, panel_h);

        // Split-pane macOS header + sidebar column width.
        let header_h = (44.0 * scale).round().min(panel_h);
        let footer_h = (52.0 * scale).round().min((panel_h - header_h).max(0.0));
        let footer_y = panel_y + panel_h - footer_h;
        let body_y = panel_y + header_h;
        let body_h = (footer_y - body_y).max(0.0);

        let sidebar_w = (176.0 * scale).round().min((panel_w * 0.34).floor()).max(0.0);
        let content_x = panel_x + sidebar_w;
        let content_w = (panel_w - sidebar_w).max(0.0);

        // Left sidebar header ("Settings" + gear icon) & right pane header (active category + X).
        let sidebar_header_rect = TabBarRect::new(panel_x, panel_y, sidebar_w, header_h);
        let header_rect = TabBarRect::new(content_x, panel_y, content_w, header_h);

        let side_header_pad_x = (14.0 * scale).round().min((sidebar_w * 0.12).floor());
        let header_icon_size = (16.0 * scale).round().min(header_h).min(sidebar_w);
        let header_icon_x =
            sidebar_header_rect.x + side_header_pad_x.min((sidebar_w - header_icon_size).max(0.0));
        let header_icon_y = panel_y + ((header_h - header_icon_size) / 2.0).floor().max(0.0);
        let header_icon_rect =
            TabBarRect::new(header_icon_x, header_icon_y, header_icon_size, header_icon_size);

        let title_gap = (8.0 * scale).round();
        let sidebar_title_x = header_icon_rect.x + header_icon_rect.width + title_gap;
        let sidebar_title_width =
            (sidebar_header_rect.x + sidebar_header_rect.width - side_header_pad_x - sidebar_title_x)
                .max(0.0);

        let close_size = (28.0 * scale).round().min(header_h).min(content_w);
        let close_pad = (10.0 * scale).round().min(((content_w - close_size) / 2.0).max(0.0));
        let close_x = (header_rect.x + header_rect.width - close_pad - close_size).max(header_rect.x);
        let close_y = panel_y + ((header_h - close_size) / 2.0).floor().max(0.0);
        let close_rect = TabBarRect::new(
            close_x,
            close_y,
            close_size.min((header_rect.x + header_rect.width - close_x).max(0.0)),
            close_size,
        );
        let close_icon_size = (14.0 * scale).round().min(close_rect.width).min(close_rect.height);
        let close_icon_rect = TabBarRect::new(
            close_rect.x + ((close_rect.width - close_icon_size) / 2.0).floor().max(0.0),
            close_rect.y + ((close_rect.height - close_icon_size) / 2.0).floor().max(0.0),
            close_icon_size,
            close_icon_size,
        );

        let content_rect = TabBarRect::new(content_x, body_y, content_w, body_h);
        let content_pad_x = (20.0 * scale).round().min((content_rect.width * 0.1).floor());
        let content_pad_y = (14.0 * scale).round().min((content_rect.height * 0.05).floor());

        let header_title_x = content_rect.x + content_pad_x;
        let header_title_width = (close_rect.x - title_gap - header_title_x).max(0.0);

        // macOS Footer bar: left-aligned Reset, right-aligned equal-width Cancel & Save pair.
        let footer_rect = TabBarRect::new(panel_x, footer_y, panel_w, footer_h);
        let footer_pad_x = (16.0 * scale).round().min((panel_w * 0.08).floor());
        let btn_h = (28.0 * scale).round().min(footer_h);
        let btn_y = footer_y + ((footer_h - btn_h) / 2.0).floor().max(0.0);
        let nominal_gap = (10.0 * scale).round();
        let nominal_reset_w = (80.0 * scale).round();
        let nominal_pair_w = (84.0 * scale).round();
        let nominal_total_w = nominal_reset_w + nominal_pair_w * 2.0 + nominal_gap * 2.0;

        let max_buttons_w = (panel_w - footer_pad_x * 2.0).max(0.0);
        let btn_scale = if nominal_total_w > 0.0 && nominal_total_w > max_buttons_w {
            max_buttons_w / nominal_total_w
        } else {
            1.0
        };
        let btn_gap = (nominal_gap * btn_scale).floor();
        let reset_w = (nominal_reset_w * btn_scale).floor();
        let pair_w = (nominal_pair_w * btn_scale).floor();

        let reset_x = panel_x + footer_pad_x;
        let right_edge = panel_x + panel_w - footer_pad_x;
        let save_x = (right_edge - pair_w).max(panel_x);
        let cancel_x = (save_x - btn_gap - pair_w).max(reset_x + reset_w);

        let reset_rect = TabBarRect::new(reset_x, btn_y, reset_w, btn_h);
        let cancel_rect = TabBarRect::new(cancel_x, btn_y, pair_w, btn_h);
        let save_rect = TabBarRect::new(save_x, btn_y, pair_w, btn_h);

        let status_x = reset_rect.x + reset_rect.width + btn_gap;
        let status_width = (cancel_rect.x - btn_gap - status_x).max(0.0);

        // Left sidebar categories + 14px Lucide icons.
        let sidebar_rect = TabBarRect::new(panel_x, body_y, sidebar_w, body_h);
        let side_pad_x = (10.0 * scale).round().min((sidebar_w * 0.1).floor());
        let side_pad_y = (10.0 * scale).round().min((body_h * 0.05).floor());
        let cat_count = SettingsCategory::ALL.len();
        let nominal_cat_h = (32.0 * scale).round();
        let nominal_cat_gap = (4.0 * scale).round();
        let (cat_h, cat_gap) = fit_vertical_stack(
            cat_count,
            nominal_cat_h,
            nominal_cat_gap,
            (body_h - side_pad_y * 2.0).max(0.0),
        );
        let cat_x = sidebar_rect.x + side_pad_x;
        let cat_w = (sidebar_w - side_pad_x * 2.0).max(0.0);
        let cat_icon_pad_x = (10.0 * scale).round().min((cat_w * 0.15).floor());
        let cat_icon_size =
            (14.0 * scale).round().min(cat_h).min((cat_w - cat_icon_pad_x).max(0.0));

        let mut category_rects = [(
            SettingsCategory::Appearance,
            TabBarRect::new(0.0, 0.0, 0.0, 0.0),
        ); SettingsCategory::ALL.len()];
        let mut category_icon_rects = [(
            SettingsCategory::Appearance,
            TabBarRect::new(0.0, 0.0, 0.0, 0.0),
        ); SettingsCategory::ALL.len()];
        for (idx, category) in SettingsCategory::ALL.into_iter().enumerate() {
            let y = sidebar_rect.y + side_pad_y + idx as f32 * (cat_h + cat_gap);
            category_rects[idx] = (category, TabBarRect::new(cat_x, y, cat_w, cat_h));

            let icon_x = cat_x + cat_icon_pad_x;
            let icon_y = y + ((cat_h - cat_icon_size) / 2.0).floor().max(0.0);
            category_icon_rects[idx] =
                (category, TabBarRect::new(icon_x, icon_y, cat_icon_size, cat_icon_size));
        }

        // Right content pane: Grouped Form Card with zero gap between rows.
        let inner_x = content_rect.x + content_pad_x;
        let inner_w = (content_rect.width - content_pad_x * 2.0).max(0.0);

        let nominal_row_h = (44.0 * scale).round();
        let (row_h, _row_gap) = fit_vertical_stack(
            row_kinds.len(),
            nominal_row_h,
            0.0,
            (content_rect.height - content_pad_y * 2.0).max(0.0),
        );
        let rows_total_h = if row_kinds.is_empty() { 0.0 } else { row_kinds.len() as f32 * row_h };
        let card_rect = TabBarRect::new(
            inner_x,
            content_rect.y + content_pad_y,
            if row_kinds.is_empty() { 0.0 } else { inner_w },
            rows_total_h,
        );

        let row_pad_x = (14.0 * scale).round().min((inner_w * 0.08).floor());
        let row_inner_w = (inner_w - row_pad_x * 2.0).max(0.0);
        let control_right = inner_x + inner_w - row_pad_x;
        let control_w = (210.0 * scale).round().min((row_inner_w * 0.55).floor()).max(0.0);
        let control_h = (30.0 * scale).round().min(row_h).max(0.0);
        let label_gap = (12.0 * scale).round().min((row_inner_w * 0.05).floor());

        let mut rows = Vec::with_capacity(row_kinds.len());
        for (index, kind) in row_kinds.iter().enumerate() {
            let row_y = card_rect.y + index as f32 * row_h;
            let row_rect = TabBarRect::new(inner_x, row_y, inner_w, row_h);

            let label_x = inner_x + row_pad_x;
            let control_x = (control_right - control_w).max(label_x);
            let control_y = row_y + ((row_h - control_h) / 2.0).floor().max(0.0);
            let control_rect = TabBarRect::new(control_x, control_y, control_w, control_h);
            let label_width = (control_x - label_gap - label_x).max(0.0);

            let row_layout = match kind {
                SettingControlKind::Toggle { .. } => {
                    // Comfortable hit target (>= 44x28 scaled) housing the 38x20 macOS switch.
                    let toggle_w = (48.0 * scale).round().min(row_inner_w).max(0.0);
                    let toggle_h = (28.0 * scale).round().max(control_h).min(row_h).max(0.0);
                    let toggle_x = (control_right - toggle_w).max(label_x);
                    let toggle_y = row_y + ((row_h - toggle_h) / 2.0).floor().max(0.0);
                    let toggle_control_rect = TabBarRect::new(toggle_x, toggle_y, toggle_w, toggle_h);
                    let toggle_label_width = (toggle_x - label_gap - label_x).max(0.0);

                    let track_w = (38.0 * scale).round().min(toggle_control_rect.width).max(0.0);
                    let track_h = (20.0 * scale).round().min(toggle_control_rect.height).max(0.0);
                    let track_x =
                        toggle_control_rect.x + (toggle_control_rect.width - track_w).max(0.0);
                    let track_y = toggle_control_rect.y
                        + ((toggle_control_rect.height - track_h) / 2.0).floor().max(0.0);
                    let switch_track_rect = TabBarRect::new(track_x, track_y, track_w, track_h);

                    let thumb_inset =
                        (2.0 * scale).round().min((track_h * 0.2).floor()).min((track_w * 0.2).floor());
                    let thumb_size = (16.0 * scale)
                        .round()
                        .min((track_h - thumb_inset * 2.0).max(0.0))
                        .min((track_w - thumb_inset * 2.0).max(0.0));
                    let thumb_y = track_y + ((track_h - thumb_size) / 2.0).floor().max(0.0);
                    let switch_thumb_off_rect =
                        TabBarRect::new(track_x + thumb_inset, thumb_y, thumb_size, thumb_size);
                    let switch_thumb_on_rect = TabBarRect::new(
                        (track_x + track_w - thumb_inset - thumb_size).max(track_x),
                        thumb_y,
                        thumb_size,
                        thumb_size,
                    );

                    SettingRowLayout {
                        index,
                        row_rect,
                        label_x,
                        label_width: toggle_label_width,
                        control_rect: toggle_control_rect,
                        prev_rect: None,
                        next_rect: None,
                        action_rect: None,
                        value_rect: toggle_control_rect,
                        slider_track_rect: None,
                        switch_track_rect: Some(switch_track_rect),
                        switch_thumb_off_rect: Some(switch_thumb_off_rect),
                        switch_thumb_on_rect: Some(switch_thumb_on_rect),
                        is_toggle: true,
                    }
                },
                SettingControlKind::Action { .. } => {
                    let action_control_w = (320.0 * scale)
                        .round()
                        .min((row_inner_w * 0.68).floor())
                        .max(control_w)
                        .min(row_inner_w)
                        .max(0.0);
                    let action_control_x = (control_right - action_control_w).max(label_x);
                    let action_control_rect =
                        TabBarRect::new(action_control_x, control_y, action_control_w, control_h);
                    let action_label_width = (action_control_x - label_gap - label_x).max(0.0);

                    let btn_w = (124.0 * scale).round().min(action_control_w).max(0.0);
                    let btn_gap = (8.0 * scale).round();
                    let action_x = action_control_x + (action_control_w - btn_w).max(0.0);
                    let action_rect = TabBarRect::new(action_x, control_y, btn_w, control_h);
                    let value_w = (action_x - btn_gap - action_control_x).max(0.0);
                    let value_rect = TabBarRect::new(action_control_x, control_y, value_w, control_h);

                    SettingRowLayout {
                        index,
                        row_rect,
                        label_x,
                        label_width: action_label_width,
                        control_rect: action_control_rect,
                        prev_rect: None,
                        next_rect: None,
                        action_rect: Some(action_rect),
                        value_rect,
                        slider_track_rect: None,
                        switch_track_rect: None,
                        switch_thumb_off_rect: None,
                        switch_thumb_on_rect: None,
                        is_toggle: false,
                    }
                },
                SettingControlKind::ReadOnly => SettingRowLayout {
                    index,
                    row_rect,
                    label_x,
                    label_width,
                    control_rect,
                    prev_rect: None,
                    next_rect: None,
                    action_rect: None,
                    value_rect: control_rect,
                    slider_track_rect: None,
                    switch_track_rect: None,
                    switch_thumb_off_rect: None,
                    switch_thumb_on_rect: None,
                    is_toggle: false,
                },
                SettingControlKind::Stepper | SettingControlKind::Slider { .. } => {
                    let btn_w = (26.0 * scale).round().min((control_w / 3.0).floor()).max(0.0);
                    let prev_rect = TabBarRect::new(control_x, control_y, btn_w, control_h);
                    let next_rect = TabBarRect::new(
                        control_x + (control_w - btn_w).max(0.0),
                        control_y,
                        btn_w,
                        control_h,
                    );
                    let value_rect = TabBarRect::new(
                        control_x + btn_w,
                        control_y,
                        (control_w - btn_w * 2.0).max(0.0),
                        control_h,
                    );
                    let slider_track_rect =
                        matches!(kind, SettingControlKind::Slider { .. }).then(|| {
                            let track_h = (4.0 * scale).round().max(1.0).min(value_rect.height);
                            let track_pad = (6.0 * scale).round().min(value_rect.width * 0.1);
                            TabBarRect::new(
                                value_rect.x + track_pad,
                                value_rect.y + (value_rect.height - track_h).max(0.0),
                                (value_rect.width - track_pad * 2.0).max(0.0),
                                track_h,
                            )
                        });

                    SettingRowLayout {
                        index,
                        row_rect,
                        label_x,
                        label_width,
                        control_rect,
                        prev_rect: Some(prev_rect),
                        next_rect: Some(next_rect),
                        action_rect: None,
                        value_rect,
                        slider_track_rect,
                        switch_track_rect: None,
                        switch_thumb_off_rect: None,
                        switch_thumb_on_rect: None,
                        is_toggle: false,
                    }
                },
            };

            rows.push(row_layout);
        }

        Self {
            backdrop_rect,
            panel_rect,
            sidebar_header_rect,
            sidebar_title_x,
            sidebar_title_width,
            header_rect,
            header_icon_rect,
            header_title_x,
            header_title_width,
            close_rect,
            close_icon_rect,
            sidebar_rect,
            category_rects,
            category_icon_rects,
            content_rect,
            card_rect,
            rows,
            footer_rect,
            status_x,
            status_width,
            reset_rect,
            cancel_rect,
            save_rect,
        }
    }

    /// Hit-test pixel coordinates `(x, y)` against the Settings overlay.
    pub fn hit_test(&self, x: f32, y: f32) -> SettingsHit {
        if !self.panel_rect.contains(x, y) {
            return SettingsHit::OutsideBackdrop;
        }

        if self.close_rect.contains(x, y) {
            return SettingsHit::Close;
        }

        for &(category, rect) in &self.category_rects {
            if rect.contains(x, y) {
                return SettingsHit::Category(category);
            }
        }

        for row in &self.rows {
            if row.is_toggle && row.control_rect.contains(x, y) {
                return SettingsHit::RowToggle(row.index);
            }
            if row.action_rect.is_some_and(|rect| rect.contains(x, y)) {
                return SettingsHit::RowAction(row.index);
            }
            if row.prev_rect.is_some_and(|rect| rect.contains(x, y)) {
                return SettingsHit::RowPrev(row.index);
            }
            if row.next_rect.is_some_and(|rect| rect.contains(x, y)) {
                return SettingsHit::RowNext(row.index);
            }
        }

        if self.save_rect.contains(x, y) {
            return SettingsHit::Save;
        }
        if self.cancel_rect.contains(x, y) {
            return SettingsHit::Cancel;
        }
        if self.reset_rect.contains(x, y) {
            return SettingsHit::Reset;
        }

        SettingsHit::PanelBody
    }
}

/// Scale item height and gap proportionally when `count` items exceed `avail_h`.
fn fit_vertical_stack(count: usize, nominal_h: f32, nominal_gap: f32, avail_h: f32) -> (f32, f32) {
    if count == 0 {
        return (nominal_h, nominal_gap);
    }

    let total_nominal = count as f32 * nominal_h + count.saturating_sub(1) as f32 * nominal_gap;
    if total_nominal > avail_h && total_nominal > 0.0 {
        let ratio = (avail_h / total_nominal).max(0.0);
        ((nominal_h * ratio).floor(), (nominal_gap * ratio).floor())
    } else {
        (nominal_h, nominal_gap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_center(rect: TabBarRect) -> (f32, f32) {
        (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5)
    }

    fn rect_contained_in(inner: TabBarRect, outer: TabBarRect) -> bool {
        inner.width >= 0.0
            && inner.height >= 0.0
            && inner.x >= outer.x
            && inner.y >= outer.y
            && inner.x + inner.width <= outer.x + outer.width
            && inner.y + inner.height <= outer.y + outer.height
    }

    #[test]
    fn normal_window_layout_hits_all_interactive_zones() {
        let kinds = [
            SettingControlKind::Stepper,
            SettingControlKind::Slider { fraction: 0.5 },
            SettingControlKind::Toggle { enabled: true },
            SettingControlKind::Action { button_label: "Open File" },
            SettingControlKind::ReadOnly,
        ];
        let layout = SettingsLayout::compute(1000.0, 700.0, 32.0, 1.0, &kinds);

        assert_eq!(layout.backdrop_rect, TabBarRect::new(0.0, 32.0, 1000.0, 668.0));
        assert_eq!(layout.panel_rect, TabBarRect::new(150.0, 121.0, 700.0, 490.0));
        assert!(rect_contained_in(layout.sidebar_header_rect, layout.panel_rect));
        assert!(rect_contained_in(layout.header_rect, layout.panel_rect));
        assert!(rect_contained_in(layout.header_icon_rect, layout.sidebar_header_rect));
        assert_eq!(layout.header_title_x, layout.card_rect.x);
        assert!(layout.sidebar_title_width > 0.0);

        // Outside panel -> OutsideBackdrop (non-interactive).
        let outside = layout.hit_test(10.0, 100.0);
        assert_eq!(outside, SettingsHit::OutsideBackdrop);
        assert!(!outside.is_interactive());

        // Header close button.
        let (cx, cy) = rect_center(layout.close_rect);
        let close_hit = layout.hit_test(cx, cy);
        assert_eq!(close_hit, SettingsHit::Close);
        assert!(close_hit.is_interactive());

        // All 7 sidebar categories & Lucide icon rects with zero vertical overlap.
        assert_eq!(layout.category_rects.len(), SettingsCategory::ALL.len());
        assert_eq!(layout.category_icon_rects.len(), SettingsCategory::ALL.len());
        for (idx, expected_cat) in SettingsCategory::ALL.into_iter().enumerate() {
            let (cat, rect) = layout.category_rects[idx];
            let (icon_cat, icon_rect) = layout.category_icon_rects[idx];
            assert_eq!(cat, expected_cat);
            assert_eq!(icon_cat, expected_cat);
            assert!(rect_contained_in(rect, layout.sidebar_rect));
            assert!(rect_contained_in(icon_rect, rect));
            assert_eq!(icon_rect.width, 14.0);
            assert_eq!(icon_rect.height, 14.0);
            if idx > 0 {
                let prev = layout.category_rects[idx - 1].1;
                assert!(prev.y + prev.height <= rect.y);
            }
            let (x, y) = rect_center(rect);
            let hit = layout.hit_test(x, y);
            assert_eq!(hit, SettingsHit::Category(expected_cat));
            assert!(hit.is_interactive());
        }

        // Grouped Form Card tightly encloses all 5 rows inside content_rect with zero gap.
        assert!(rect_contained_in(layout.card_rect, layout.content_rect));
        let total_rows_h: f32 = layout.rows.iter().map(|r| r.row_rect.height).sum();
        assert_eq!(layout.card_rect.height, total_rows_h);
        for (idx, row) in layout.rows.iter().enumerate() {
            assert!(rect_contained_in(row.row_rect, layout.card_rect));
            assert!(rect_contained_in(row.control_rect, row.row_rect));
            if idx > 0 {
                let prev = layout.rows[idx - 1].row_rect;
                assert_eq!(prev.y + prev.height, row.row_rect.y);
            }
        }

        // Row 0: Stepper.
        let row0 = &layout.rows[0];
        assert!(!row0.is_toggle);
        assert!(row0.action_rect.is_none());
        assert!(row0.slider_track_rect.is_none());
        assert!(row0.switch_track_rect.is_none());
        assert!(row0.switch_thumb_off_rect.is_none());
        assert!(row0.switch_thumb_on_rect.is_none());
        let (p0x, p0y) = rect_center(row0.prev_rect.expect("stepper prev"));
        let (n0x, n0y) = rect_center(row0.next_rect.expect("stepper next"));
        assert_eq!(layout.hit_test(p0x, p0y), SettingsHit::RowPrev(0));
        assert_eq!(layout.hit_test(n0x, n0y), SettingsHit::RowNext(0));
        let (v0x, v0y) = rect_center(row0.value_rect);
        assert_eq!(layout.hit_test(v0x, v0y), SettingsHit::PanelBody);

        // Row 1: Slider.
        let row1 = &layout.rows[1];
        assert!(!row1.is_toggle);
        let track = row1.slider_track_rect.expect("slider track");
        assert!(rect_contained_in(track, row1.value_rect));
        let (p1x, p1y) = rect_center(row1.prev_rect.expect("slider prev"));
        let (n1x, n1y) = rect_center(row1.next_rect.expect("slider next"));
        assert_eq!(layout.hit_test(p1x, p1y), SettingsHit::RowPrev(1));
        assert_eq!(layout.hit_test(n1x, n1y), SettingsHit::RowNext(1));

        // Row 2: macOS Switch Toggle.
        let row2 = &layout.rows[2];
        assert!(row2.is_toggle);
        assert!(row2.prev_rect.is_none());
        assert!(row2.next_rect.is_none());
        assert!(row2.action_rect.is_none());
        assert!(row2.slider_track_rect.is_none());
        assert!(row2.control_rect.width >= 44.0);
        assert!(row2.control_rect.height >= 28.0);
        let switch_track = row2.switch_track_rect.expect("switch track");
        let thumb_off = row2.switch_thumb_off_rect.expect("switch thumb off");
        let thumb_on = row2.switch_thumb_on_rect.expect("switch thumb on");
        assert_eq!(switch_track.width, 38.0);
        assert_eq!(switch_track.height, 20.0);
        assert_eq!(thumb_off.width, 16.0);
        assert_eq!(thumb_off.height, 16.0);
        assert_eq!(thumb_on.width, 16.0);
        assert_eq!(thumb_on.height, 16.0);
        assert!(rect_contained_in(switch_track, row2.control_rect));
        assert!(rect_contained_in(thumb_off, switch_track));
        assert!(rect_contained_in(thumb_on, switch_track));
        assert!(thumb_off.x + thumb_off.width < thumb_on.x);
        let (t2x, t2y) = rect_center(row2.control_rect);
        let toggle_hit = layout.hit_test(t2x, t2y);
        assert_eq!(toggle_hit, SettingsHit::RowToggle(2));
        assert!(toggle_hit.is_interactive());

        // Row 3: Action button.
        let row3 = &layout.rows[3];
        assert!(!row3.is_toggle);
        assert!(row3.prev_rect.is_none());
        assert!(row3.next_rect.is_none());
        let action_rect = row3.action_rect.expect("action button rect");
        assert!(rect_contained_in(action_rect, row3.control_rect));
        assert!(rect_contained_in(row3.value_rect, row3.control_rect));
        assert!(row3.value_rect.x + row3.value_rect.width <= action_rect.x);
        let (a3x, a3y) = rect_center(action_rect);
        let action_hit = layout.hit_test(a3x, a3y);
        assert_eq!(action_hit, SettingsHit::RowAction(3));
        assert!(action_hit.is_interactive());
        let (v3x, v3y) = rect_center(row3.value_rect);
        assert_eq!(layout.hit_test(v3x, v3y), SettingsHit::PanelBody);

        // Row 4: ReadOnly (non-interactive).
        let row4 = &layout.rows[4];
        assert!(!row4.is_toggle);
        assert!(row4.prev_rect.is_none());
        assert!(row4.next_rect.is_none());
        assert!(row4.action_rect.is_none());
        let (r4x, r4y) = rect_center(row4.value_rect);
        let ro_hit = layout.hit_test(r4x, r4y);
        assert_eq!(ro_hit, SettingsHit::PanelBody);
        assert!(!ro_hit.is_interactive());

        // macOS Footer buttons: left-aligned Reset, right-aligned equal-width Cancel & Save.
        assert!(layout.reset_rect.x + layout.reset_rect.width < layout.cancel_rect.x);
        assert!(layout.cancel_rect.x + layout.cancel_rect.width < layout.save_rect.x);
        assert_eq!(layout.cancel_rect.width, layout.save_rect.width);
        assert!(layout.status_x > layout.reset_rect.x + layout.reset_rect.width);
        assert!(layout.status_x + layout.status_width <= layout.cancel_rect.x);
        let (rx, ry) = rect_center(layout.reset_rect);
        let (cax, cay) = rect_center(layout.cancel_rect);
        let (sx, sy) = rect_center(layout.save_rect);
        assert_eq!(layout.hit_test(rx, ry), SettingsHit::Reset);
        assert_eq!(layout.hit_test(cax, cay), SettingsHit::Cancel);
        assert_eq!(layout.hit_test(sx, sy), SettingsHit::Save);

        // Non-interactive panel body inside header title area.
        let body_hit = layout.hit_test(layout.header_title_x + 4.0, layout.header_rect.y + 8.0);
        assert_eq!(body_hit, SettingsHit::PanelBody);
        assert!(!body_hit.is_interactive());
    }

    #[test]
    fn narrow_window_keeps_all_buttons_inside_panel_without_panic() {
        let kinds = [
            SettingControlKind::Stepper,
            SettingControlKind::Toggle { enabled: false },
            SettingControlKind::Slider { fraction: 0.75 },
            SettingControlKind::Action { button_label: "Open Folder..." },
            SettingControlKind::ReadOnly,
        ];
        let layout = SettingsLayout::compute(360.0, 300.0, 30.0, 1.0, &kinds);

        assert!(rect_contained_in(layout.panel_rect, layout.backdrop_rect));
        assert!(rect_contained_in(layout.close_rect, layout.panel_rect));
        assert!(rect_contained_in(layout.reset_rect, layout.panel_rect));
        assert!(rect_contained_in(layout.cancel_rect, layout.panel_rect));
        assert!(rect_contained_in(layout.save_rect, layout.panel_rect));

        // Footer buttons remain strictly ordered left-to-right with equal-width Cancel & Save.
        assert!(layout.reset_rect.x + layout.reset_rect.width <= layout.cancel_rect.x);
        assert!(layout.cancel_rect.x + layout.cancel_rect.width <= layout.save_rect.x);
        assert_eq!(layout.cancel_rect.width, layout.save_rect.width);

        // Sidebar categories (6) and icons stay inside sidebar without overlap.
        for (idx, &(_, cat_rect)) in layout.category_rects.iter().enumerate() {
            let icon_rect = layout.category_icon_rects[idx].1;
            assert!(rect_contained_in(cat_rect, layout.sidebar_rect));
            assert!(rect_contained_in(icon_rect, cat_rect));
            if idx > 0 {
                let prev = layout.category_rects[idx - 1].1;
                assert!(prev.y + prev.height <= cat_rect.y);
            }
            let (x, y) = rect_center(cat_rect);
            assert!(matches!(layout.hit_test(x, y), SettingsHit::Category(_)));
        }

        // Grouped card & rows stay inside content_rect with zero overlap.
        assert!(rect_contained_in(layout.card_rect, layout.content_rect));
        for (idx, row) in layout.rows.iter().enumerate() {
            assert!(rect_contained_in(row.row_rect, layout.card_rect));
            assert!(rect_contained_in(row.control_rect, row.row_rect));
            if let Some(action_rect) = row.action_rect {
                assert!(rect_contained_in(action_rect, row.control_rect));
                assert!(row.value_rect.x + row.value_rect.width <= action_rect.x);
            }
            if let Some(switch_track) = row.switch_track_rect {
                assert!(rect_contained_in(switch_track, row.control_rect));
                assert!(rect_contained_in(
                    row.switch_thumb_off_rect.expect("compact thumb off"),
                    switch_track
                ));
                assert!(rect_contained_in(
                    row.switch_thumb_on_rect.expect("compact thumb on"),
                    switch_track
                ));
            }
            if idx > 0 {
                let prev = layout.rows[idx - 1].row_rect;
                assert!(prev.y + prev.height <= row.row_rect.y);
            }
        }

        // Footer buttons hit-test cleanly.
        let (rx, ry) = rect_center(layout.reset_rect);
        let (cx, cy) = rect_center(layout.cancel_rect);
        let (sx, sy) = rect_center(layout.save_rect);
        assert_eq!(layout.hit_test(rx, ry), SettingsHit::Reset);
        assert_eq!(layout.hit_test(cx, cy), SettingsHit::Cancel);
        assert_eq!(layout.hit_test(sx, sy), SettingsHit::Save);

        // Empty rows produce a zero-height grouped card.
        let empty = SettingsLayout::compute(1000.0, 700.0, 32.0, 1.0, &[]);
        assert_eq!(empty.card_rect.height, 0.0);

        // Zero-sized degenerate window should not panic.
        let degenerate = SettingsLayout::compute(0.0, 0.0, 0.0, 0.0, &kinds);
        assert_eq!(degenerate.hit_test(0.0, 0.0), SettingsHit::OutsideBackdrop);
    }
}
