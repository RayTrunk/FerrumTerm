use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crossfont::Size as FontSize;

use crate::config::UiConfig;
use crate::config::cursor::{ConfigCursorStyle, CursorBlinking, CursorShape};
use crate::config::tabs::TabBarVisibility;
use crate::config::ui_config::{Percentage, Program};
use crate::config::window::WindowBackdrop;
use crate::fonts::BUNDLED_FONT_FAMILIES;
use crate::settings::layout::{SettingsHit, SettingsLayout};
use crate::settings::shells::ShellOption;

pub mod explorer;
pub mod layout;
pub mod persistence;
pub mod presets;
pub mod shells;

const OPACITY_MIN: u8 = 50;
const OPACITY_MAX: u8 = 100;
const OPACITY_STEP: i32 = 5;

const PADDING_MIN: u16 = 0;
const PADDING_MAX: u16 = 24;
const PADDING_STEP: i32 = 2;

const FONT_SIZE_HALF_PT_MIN: u16 = 16;
const FONT_SIZE_HALF_PT_MAX: u16 = 56;
const FONT_OFFSET_Y_MIN: i8 = -4;
const FONT_OFFSET_Y_MAX: i8 = 12;

const SCROLLBACK_PRESETS: &[u32] = &[1_000, 5_000, 10_000, 50_000, 100_000];

const CURSOR_SHAPES: &[CursorShape] =
    &[CursorShape::Block, CursorShape::Underline, CursorShape::Beam];
const CURSOR_BLINKINGS: &[CursorBlinking] =
    &[CursorBlinking::Never, CursorBlinking::Off, CursorBlinking::On, CursorBlinking::Always];
const TAB_BAR_MODES: &[TabBarVisibility] =
    &[TabBarVisibility::Always, TabBarVisibility::Auto, TabBarVisibility::Never];
const WINDOW_BACKDROPS: &[WindowBackdrop] =
    &[WindowBackdrop::Auto, WindowBackdrop::None, WindowBackdrop::Mica, WindowBackdrop::Acrylic];

/// Top-level category tabs displayed in the Settings sidebar.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SettingsCategory {
    Appearance,
    Font,
    Cursor,
    TabsAndWindow,
    ShellAndScroll,
    Shortcuts,
    About,
}

impl SettingsCategory {
    /// Ordered list of all categories shown in the Settings sidebar.
    pub const ALL: [Self; 7] = [
        Self::Appearance,
        Self::Font,
        Self::Cursor,
        Self::TabsAndWindow,
        Self::ShellAndScroll,
        Self::Shortcuts,
        Self::About,
    ];

    /// Human-readable sidebar label for this category.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Font => "Font",
            Self::Cursor => "Cursor",
            Self::TabsAndWindow => "Tabs & Window",
            Self::ShellAndScroll => "Shell & Scroll",
            Self::Shortcuts => "Shortcuts",
            Self::About => "About",
        }
    }

    /// Lucide sidebar icon corresponding to this category.
    pub fn icon_id(self) -> crate::renderer::icons::IconId {
        use crate::renderer::icons::IconId;

        match self {
            Self::Appearance => IconId::Palette,
            Self::Font => IconId::TypeFace,
            Self::Cursor => IconId::TextCursor,
            Self::TabsAndWindow => IconId::AppWindow,
            Self::ShellAndScroll => IconId::Terminal,
            Self::Shortcuts => IconId::Keyboard,
            Self::About => IconId::Info,
        }
    }

    /// Return the next category, wrapping around to the first.
    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&cat| cat == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    /// Return the previous category, wrapping around to the last.
    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|&cat| cat == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    /// Number of setting rows displayed for this category on the current platform.
    pub fn row_count(self) -> usize {
        match self {
            Self::Appearance => 5,
            Self::Font => 3,
            Self::Cursor | Self::TabsAndWindow => 2,
            Self::ShellAndScroll => {
                if explorer::is_explorer_menu_supported() {
                    4
                } else {
                    3
                }
            },
            Self::Shortcuts => 6,
            Self::About => 4,
        }
    }
}

/// Visual widget style for a row inside the Settings content pane.
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum SettingControlKind {
    Stepper,
    Slider { fraction: f32 },
    Toggle { enabled: bool },
    Action { button_label: &'static str },
    ReadOnly,
}

/// One-shot side-effect action triggered by an `Action` row in Settings.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum SettingsAction {
    OpenConfigFile,
    OpenConfigFolder,
}

/// A selectable startup working directory entry shown in Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingDirOption {
    pub label: String,
    pub path: Option<PathBuf>,
}

/// Pure view model for one row in the active settings category.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingRowView {
    pub label: &'static str,
    pub value: String,
    pub kind: SettingControlKind,
}

/// Editable snapshot of all user-configurable settings in the FerrumTerm Settings Panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsDraft {
    pub theme_preset: Option<usize>,
    pub backdrop: WindowBackdrop,
    pub opacity_percent: u8,
    pub padding_x: u16,
    pub padding_y: u16,
    pub font_family: String,
    pub font_size_half_pt: u16,
    pub font_offset_y: i8,
    pub cursor_shape: CursorShape,
    pub cursor_blinking: CursorBlinking,
    pub tab_bar_visibility: TabBarVisibility,
    pub copy_on_select: bool,
    pub scrolling_history: u32,
    pub shell_program: Option<String>,
    pub working_directory: Option<PathBuf>,
    pub explorer_context_menu: bool,
}

impl SettingsDraft {
    /// Construct a draft reflecting the current [`UiConfig`] and Explorer registry state.
    pub fn from_config(config: &UiConfig, explorer_menu_enabled: bool) -> Self {
        let opacity_percent = (config.window.opacity.as_f32() * 100.0)
            .round()
            .clamp(f32::from(OPACITY_MIN), f32::from(OPACITY_MAX))
            as u8;
        let (raw_px, raw_py) = config.window.raw_padding();
        let font_size_half_pt = (config.font.size().as_pt() * 2.0)
            .round()
            .clamp(f32::from(FONT_SIZE_HALF_PT_MIN), f32::from(FONT_SIZE_HALF_PT_MAX))
            as u16;

        let (cursor_shape, cursor_blinking) = match config.cursor.style {
            ConfigCursorStyle::Shape(shape) => (shape, CursorBlinking::Off),
            ConfigCursorStyle::WithBlinking { shape, blinking } => (shape, blinking),
        };

        Self {
            theme_preset: presets::match_preset(&config.colors),
            backdrop: config.window.backdrop,
            opacity_percent,
            padding_x: raw_px.clamp(PADDING_MIN, PADDING_MAX),
            padding_y: raw_py.clamp(PADDING_MIN, PADDING_MAX),
            font_family: config.font.normal().family.clone(),
            font_size_half_pt,
            font_offset_y: config.font.offset.y.clamp(FONT_OFFSET_Y_MIN, FONT_OFFSET_Y_MAX),
            cursor_shape,
            cursor_blinking,
            tab_bar_visibility: config.tabs.visibility,
            copy_on_select: config.selection.save_to_clipboard,
            scrolling_history: config.scrolling.history(),
            shell_program: config.terminal.shell.as_ref().map(|prog| prog.program().to_string()),
            working_directory: config.general.working_directory.clone(),
            explorer_context_menu: explorer_menu_enabled,
        }
    }

    /// Apply this draft onto `base`, returning an updated [`UiConfig`] for live preview.
    pub fn apply_to_config(&self, base: &UiConfig) -> UiConfig {
        let mut updated = base.clone();

        if let Some(preset) = self.theme_preset.and_then(|idx| presets::THEME_PRESETS.get(idx)) {
            preset.apply_to_colors(&mut updated.colors);
        }

        updated.window.backdrop = self.backdrop;
        updated.window.opacity = Percentage::new(f32::from(self.opacity_percent) / 100.0);
        updated.window.set_padding(self.padding_x, self.padding_y);
        updated.selection.save_to_clipboard = self.copy_on_select;

        updated.font.set_normal_family(self.font_family.clone());
        updated.font.set_size(FontSize::new(f32::from(self.font_size_half_pt) / 2.0));
        updated.font.offset.y = self.font_offset_y.clamp(FONT_OFFSET_Y_MIN, FONT_OFFSET_Y_MAX);

        updated.cursor.style = ConfigCursorStyle::WithBlinking {
            shape: self.cursor_shape,
            blinking: self.cursor_blinking,
        };

        updated.tabs.visibility = self.tab_bar_visibility;
        updated.scrolling.set_history(self.scrolling_history);
        updated.general.working_directory = self.working_directory.clone();

        updated.terminal.shell =
            self.shell_program.as_ref().map(|program| match base.terminal.shell.as_ref() {
                Some(Program::WithArgs { program: existing, args }) if existing == program => {
                    Program::WithArgs { program: program.clone(), args: args.clone() }
                },
                _ => Program::Just(program.clone()),
            });

        updated
    }

    /// Return FerrumTerm factory defaults for all settings.
    pub fn defaults_draft(explorer_menu_enabled: bool) -> Self {
        let mut draft = Self::from_config(&UiConfig::default(), explorer_menu_enabled);
        // Default theme preset for Reset / fresh overlay is FerrumTerm Dark (preset 0)
        // so Reset also restores theme colors rather than leaving prior `[colors]` intact.
        draft.theme_preset = Some(0);
        draft
    }
}

/// Interactive state for the in-app Settings overlay.
#[derive(Debug, Clone)]
pub struct SettingsState {
    pub open: bool,
    pub category: SettingsCategory,
    pub selected_row: usize,
    pub draft: SettingsDraft,
    pub original_config: Option<Rc<UiConfig>>,
    pub original_explorer_menu: bool,
    pub available_shells: Vec<ShellOption>,
    pub available_working_dirs: Vec<WorkingDirOption>,
    pub available_fonts: Vec<String>,
    pub dirty: bool,
    pub status_message: Option<String>,
    pub hovered: Option<SettingsHit>,
    pub layout: SettingsLayout,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            open: false,
            category: SettingsCategory::Appearance,
            selected_row: 0,
            draft: SettingsDraft::defaults_draft(false),
            original_config: None,
            original_explorer_menu: false,
            available_shells: vec![ShellOption {
                label: "Auto (Default)".to_string(),
                program: None,
            }],
            available_working_dirs: vec![WorkingDirOption {
                label: "Auto (Default)".to_string(),
                path: None,
            }],
            available_fonts: collect_available_fonts(None),
            dirty: false,
            status_message: None,
            hovered: None,
            layout: SettingsLayout::default(),
        }
    }
}

impl SettingsState {
    /// Open the settings panel and snapshot `config` + system state for live editing and undo.
    pub fn open_with_config(&mut self, config: &Rc<UiConfig>) {
        let explorer_enabled = explorer::is_explorer_context_menu_enabled();
        let draft = SettingsDraft::from_config(config, explorer_enabled);

        let mut available_shells = shells::detect_available_shells();
        if let Some(ref configured) = draft.shell_program
            && !available_shells.iter().any(|opt| opt.program.as_deref() == Some(configured))
        {
            available_shells.push(ShellOption {
                label: format!("Custom ({configured})"),
                program: Some(configured.clone()),
            });
        }

        self.available_fonts = collect_available_fonts(Some(draft.font_family.as_str()));
        self.available_shells = available_shells;
        self.available_working_dirs = detect_working_dir_options(draft.working_directory.as_deref());
        self.draft = draft;
        self.original_config = Some(Rc::clone(config));
        self.original_explorer_menu = explorer_enabled;
        // Per Apple macOS Settings HIG, remember the most recently viewed pane across opens.
        self.selected_row = 0;
        self.dirty = false;
        self.status_message = None;
        self.hovered = None;
        self.open = true;
    }

    /// Close the overlay after saving changes, clearing transient UI state without reverting config.
    pub fn close_after_save(&mut self) {
        self.open = false;
        self.dirty = false;
        self.hovered = None;
        self.original_config = None;
        self.status_message = None;
    }

    /// Close the overlay, restore the draft to the snapshot, and return the original `Rc<UiConfig>`
    /// when unsaved changes were present.
    pub fn close_and_revert(&mut self) -> Option<Rc<UiConfig>> {
        let was_dirty = self.dirty;
        self.open = false;
        self.dirty = false;
        self.status_message = None;
        self.hovered = None;

        let original = self.original_config.take();
        if let Some(ref orig) = original {
            self.draft = SettingsDraft::from_config(orig, self.original_explorer_menu);
        }

        if was_dirty { original } else { None }
    }

    /// Reset the active draft to FerrumTerm factory defaults while keeping live preview dirty.
    pub fn reset_to_defaults(&mut self) {
        self.draft = SettingsDraft::defaults_draft(false);
        self.dirty = true;
        self.status_message = None;
    }

    /// Switch the active category and reset row selection to the first row.
    pub fn select_category(&mut self, category: SettingsCategory) {
        if self.category != category {
            self.category = category;
            self.selected_row = 0;
        }
    }

    /// Move keyboard row selection within the active category, wrapping at bounds.
    pub fn move_selection(&mut self, delta: isize) {
        let count = self.category.row_count();
        if count == 0 {
            self.selected_row = 0;
            return;
        }

        self.selected_row = step_wrapped_index(count, self.selected_row, delta);
    }

    /// Adjust the value of `row` in the active category by `delta`. Returns `true` if changed.
    pub fn adjust_row(&mut self, row: usize, delta: isize) -> bool {
        if delta == 0 {
            return false;
        }

        let changed = match (self.category, row) {
            (SettingsCategory::Appearance, 0) => {
                let len = presets::THEME_PRESETS.len();
                let next = match self.draft.theme_preset {
                    Some(idx) => Some(step_wrapped_index(len, idx, delta)),
                    None if delta < 0 => Some(len.saturating_sub(1)),
                    None => Some(0),
                };
                assign_if_changed(&mut self.draft.theme_preset, next)
            },
            (SettingsCategory::Appearance, 1) => {
                let next = step_slice(WINDOW_BACKDROPS, self.draft.backdrop, delta);
                assign_if_changed(&mut self.draft.backdrop, next)
            },
            (SettingsCategory::Appearance, 2) => {
                let next = step_clamped_i32(
                    i32::from(self.draft.opacity_percent),
                    delta,
                    OPACITY_STEP,
                    i32::from(OPACITY_MIN),
                    i32::from(OPACITY_MAX),
                ) as u8;
                assign_if_changed(&mut self.draft.opacity_percent, next)
            },
            (SettingsCategory::Appearance, 3) => {
                let next = step_clamped_i32(
                    i32::from(self.draft.padding_x),
                    delta,
                    PADDING_STEP,
                    i32::from(PADDING_MIN),
                    i32::from(PADDING_MAX),
                ) as u16;
                assign_if_changed(&mut self.draft.padding_x, next)
            },
            (SettingsCategory::Appearance, 4) => {
                let next = step_clamped_i32(
                    i32::from(self.draft.padding_y),
                    delta,
                    PADDING_STEP,
                    i32::from(PADDING_MIN),
                    i32::from(PADDING_MAX),
                ) as u16;
                assign_if_changed(&mut self.draft.padding_y, next)
            },
            (SettingsCategory::Font, 0) => self.step_font_family(delta),
            (SettingsCategory::Font, 1) => {
                let next = step_clamped_i32(
                    i32::from(self.draft.font_size_half_pt),
                    delta,
                    1,
                    i32::from(FONT_SIZE_HALF_PT_MIN),
                    i32::from(FONT_SIZE_HALF_PT_MAX),
                ) as u16;
                assign_if_changed(&mut self.draft.font_size_half_pt, next)
            },
            (SettingsCategory::Font, 2) => {
                let next = step_clamped_i32(
                    i32::from(self.draft.font_offset_y),
                    delta,
                    1,
                    i32::from(FONT_OFFSET_Y_MIN),
                    i32::from(FONT_OFFSET_Y_MAX),
                ) as i8;
                assign_if_changed(&mut self.draft.font_offset_y, next)
            },
            (SettingsCategory::Cursor, 0) => {
                let next = step_slice(CURSOR_SHAPES, self.draft.cursor_shape, delta);
                assign_if_changed(&mut self.draft.cursor_shape, next)
            },
            (SettingsCategory::Cursor, 1) => {
                let next = step_slice(CURSOR_BLINKINGS, self.draft.cursor_blinking, delta);
                assign_if_changed(&mut self.draft.cursor_blinking, next)
            },
            (SettingsCategory::TabsAndWindow, 0) => {
                let next = step_slice(TAB_BAR_MODES, self.draft.tab_bar_visibility, delta);
                assign_if_changed(&mut self.draft.tab_bar_visibility, next)
            },
            (SettingsCategory::TabsAndWindow, 1) => {
                assign_if_changed(&mut self.draft.copy_on_select, delta > 0)
            },
            (SettingsCategory::ShellAndScroll, 0) => self.step_shell_program(delta),
            (SettingsCategory::ShellAndScroll, 1) => self.step_working_directory(delta),
            (SettingsCategory::ShellAndScroll, 2) => {
                let next = step_scrollback(self.draft.scrolling_history, delta);
                assign_if_changed(&mut self.draft.scrolling_history, next)
            },
            (SettingsCategory::ShellAndScroll, 3) if explorer::is_explorer_menu_supported() => {
                assign_if_changed(&mut self.draft.explorer_context_menu, delta > 0)
            },
            _ => false,
        };

        if changed {
            self.dirty = true;
            self.status_message = None;
        }
        changed
    }

    /// Flip a boolean toggle row in the active category. Returns `true` if `row` is a toggle.
    pub fn toggle_row(&mut self, row: usize) -> bool {
        let toggled = match (self.category, row) {
            (SettingsCategory::TabsAndWindow, 1) => {
                self.draft.copy_on_select = !self.draft.copy_on_select;
                true
            },
            (SettingsCategory::ShellAndScroll, 3) if explorer::is_explorer_menu_supported() => {
                self.draft.explorer_context_menu = !self.draft.explorer_context_menu;
                true
            },
            _ => false,
        };

        if toggled {
            self.dirty = true;
            self.status_message = None;
        }
        toggled
    }

    /// Return the side-effect action for `row` in the active category, if it is an `Action` row.
    pub fn trigger_row_action(&self, row: usize) -> Option<SettingsAction> {
        match (self.category, row) {
            (SettingsCategory::About, 2) => Some(SettingsAction::OpenConfigFile),
            (SettingsCategory::About, 3) => Some(SettingsAction::OpenConfigFolder),
            _ => None,
        }
    }

    /// Build the persisted baseline draft used to seed a missing `ferrumterm.toml` on "Open File",
    /// excluding any unsaved live-preview edits in `self.draft`.
    pub fn persisted_seed_draft(&self, fallback_config: &UiConfig) -> SettingsDraft {
        let base_config = self.original_config.as_deref().unwrap_or(fallback_config);
        SettingsDraft::from_config(base_config, self.original_explorer_menu)
    }

    /// Update `original_config` and `active_config.config_paths` when a config reload arrives
    /// while the Settings overlay is open with unsaved edits, preserving `draft` and
    /// `status_message`.
    pub fn sync_reloaded_while_dirty(
        &mut self,
        effective: Rc<UiConfig>,
        active_config: &mut Rc<UiConfig>,
    ) {
        if active_config.config_paths != effective.config_paths {
            let mut updated = (**active_config).clone();
            updated.config_paths.clone_from(&effective.config_paths);
            *active_config = Rc::new(updated);
        }
        self.original_config = Some(effective);
    }

    /// Build pure row view descriptors for the currently selected category.
    pub fn rows_for_active_category(&self) -> Vec<SettingRowView> {
        match self.category {
            SettingsCategory::Appearance => vec![
                SettingRowView {
                    label: "Theme",
                    value: self
                        .draft
                        .theme_preset
                        .and_then(|idx| presets::THEME_PRESETS.get(idx))
                        .map_or_else(|| "Custom".to_string(), |preset| preset.name.to_string()),
                    kind: SettingControlKind::Stepper,
                },
                SettingRowView {
                    label: "Backdrop",
                    value: window_backdrop_label(self.draft.backdrop).to_string(),
                    kind: SettingControlKind::Stepper,
                },
                SettingRowView {
                    label: "Opacity",
                    value: format!("{}%", self.draft.opacity_percent),
                    kind: SettingControlKind::Slider {
                        fraction: f32::from(self.draft.opacity_percent.saturating_sub(OPACITY_MIN))
                            / f32::from(OPACITY_MAX - OPACITY_MIN),
                    },
                },
                SettingRowView {
                    label: "Padding X",
                    value: format!("{} px", self.draft.padding_x),
                    kind: SettingControlKind::Stepper,
                },
                SettingRowView {
                    label: "Padding Y",
                    value: format!("{} px", self.draft.padding_y),
                    kind: SettingControlKind::Stepper,
                },
            ],
            SettingsCategory::Font => vec![
                SettingRowView {
                    label: "Font Family",
                    value: self.draft.font_family.clone(),
                    kind: SettingControlKind::Stepper,
                },
                SettingRowView {
                    label: "Font Size",
                    value: format!("{:.1} pt", f32::from(self.draft.font_size_half_pt) / 2.0),
                    kind: SettingControlKind::Stepper,
                },
                SettingRowView {
                    label: "Line Spacing",
                    value: format!("{:+} px", self.draft.font_offset_y),
                    kind: SettingControlKind::Stepper,
                },
            ],
            SettingsCategory::Cursor => vec![
                SettingRowView {
                    label: "Cursor Shape",
                    value: cursor_shape_label(self.draft.cursor_shape).to_string(),
                    kind: SettingControlKind::Stepper,
                },
                SettingRowView {
                    label: "Cursor Blinking",
                    value: cursor_blinking_label(self.draft.cursor_blinking).to_string(),
                    kind: SettingControlKind::Stepper,
                },
            ],
            SettingsCategory::TabsAndWindow => vec![
                SettingRowView {
                    label: "Tab Bar",
                    value: tab_bar_visibility_label(self.draft.tab_bar_visibility).to_string(),
                    kind: SettingControlKind::Stepper,
                },
                SettingRowView {
                    label: "Copy on Select",
                    value: toggle_label(self.draft.copy_on_select).to_string(),
                    kind: SettingControlKind::Toggle { enabled: self.draft.copy_on_select },
                },
            ],
            SettingsCategory::ShellAndScroll => {
                let shell_label = self
                    .available_shells
                    .iter()
                    .find(|opt| opt.program == self.draft.shell_program)
                    .map(|opt| opt.label.clone())
                    .unwrap_or_else(|| {
                        self.draft
                            .shell_program
                            .clone()
                            .unwrap_or_else(|| "Auto (Default)".to_string())
                    });

                let working_dir_label = self
                    .available_working_dirs
                    .iter()
                    .find(|opt| opt.path == self.draft.working_directory)
                    .map(|opt| opt.label.clone())
                    .unwrap_or_else(|| {
                        self.draft
                            .working_directory
                            .as_deref()
                            .map(shorten_path_for_display)
                            .unwrap_or_else(|| "Auto (Default)".to_string())
                    });

                let mut rows = vec![
                    SettingRowView {
                        label: "Default Shell",
                        value: shell_label,
                        kind: SettingControlKind::Stepper,
                    },
                    SettingRowView {
                        label: "Start Directory",
                        value: working_dir_label,
                        kind: SettingControlKind::Stepper,
                    },
                    SettingRowView {
                        label: "Scrollback Lines",
                        value: self.draft.scrolling_history.to_string(),
                        kind: SettingControlKind::Stepper,
                    },
                ];

                if explorer::is_explorer_menu_supported() {
                    rows.push(SettingRowView {
                        label: "Explorer Context Menu",
                        value: toggle_label(self.draft.explorer_context_menu).to_string(),
                        kind: SettingControlKind::Toggle {
                            enabled: self.draft.explorer_context_menu,
                        },
                    });
                }

                rows
            },
            SettingsCategory::Shortcuts => vec![
                SettingRowView {
                    label: "New / Close Tab",
                    value: "Ctrl+Shift+T / W".to_string(),
                    kind: SettingControlKind::ReadOnly,
                },
                SettingRowView {
                    label: "Switch Tabs",
                    value: "Ctrl+Tab / Ctrl+1..9".to_string(),
                    kind: SettingControlKind::ReadOnly,
                },
                SettingRowView {
                    label: "Split / Close Pane",
                    value: "Ctrl+Shift+D/E / X".to_string(),
                    kind: SettingControlKind::ReadOnly,
                },
                SettingRowView {
                    label: "Command Palette",
                    value: "Ctrl+Shift+P".to_string(),
                    kind: SettingControlKind::ReadOnly,
                },
                SettingRowView {
                    label: "Search / Clear Screen",
                    value: "Ctrl+Shift+F / L".to_string(),
                    kind: SettingControlKind::ReadOnly,
                },
                SettingRowView {
                    label: "Settings / Zoom",
                    value: "Ctrl+, / Ctrl+Plus/Minus".to_string(),
                    kind: SettingControlKind::ReadOnly,
                },
            ],
            SettingsCategory::About => {
                let config_path = crate::config::default_config_path();
                let config_file_display = config_path
                    .as_deref()
                    .map(shorten_path_for_display)
                    .unwrap_or_else(|| "ferrumterm.toml".to_string());
                let config_dir_display = config_path
                    .as_deref()
                    .and_then(Path::parent)
                    .map(shorten_path_for_display)
                    .unwrap_or_else(|| "Unavailable".to_string());

                vec![
                    SettingRowView {
                        label: "Version",
                        value: format!("FerrumTerm v{}", env!("CARGO_PKG_VERSION")),
                        kind: SettingControlKind::ReadOnly,
                    },
                    SettingRowView {
                        label: "License",
                        value: "Apache-2.0 / MIT".to_string(),
                        kind: SettingControlKind::ReadOnly,
                    },
                    SettingRowView {
                        label: "Config File",
                        value: config_file_display,
                        kind: SettingControlKind::Action { button_label: "Open File..." },
                    },
                    SettingRowView {
                        label: "Config Folder",
                        value: config_dir_display,
                        kind: SettingControlKind::Action { button_label: "Open Folder..." },
                    },
                ]
            },
        }
    }

    fn step_font_family(&mut self, delta: isize) -> bool {
        if self.available_fonts.is_empty() {
            return false;
        }

        let len = self.available_fonts.len();
        let next_idx = match self.available_fonts.iter().position(|f| f == &self.draft.font_family)
        {
            Some(idx) => step_wrapped_index(len, idx, delta),
            None if delta < 0 => len - 1,
            None => 0,
        };
        let next = self.available_fonts[next_idx].clone();
        assign_if_changed(&mut self.draft.font_family, next)
    }

    fn step_shell_program(&mut self, delta: isize) -> bool {
        if self.available_shells.is_empty() {
            return false;
        }

        let len = self.available_shells.len();
        let next_idx = match self
            .available_shells
            .iter()
            .position(|opt| opt.program == self.draft.shell_program)
        {
            Some(idx) => step_wrapped_index(len, idx, delta),
            None if delta < 0 => len - 1,
            None => 0,
        };
        let next = self.available_shells[next_idx].program.clone();
        assign_if_changed(&mut self.draft.shell_program, next)
    }

    fn step_working_directory(&mut self, delta: isize) -> bool {
        if self.available_working_dirs.is_empty() {
            return false;
        }

        let len = self.available_working_dirs.len();
        let next_idx = match self
            .available_working_dirs
            .iter()
            .position(|opt| opt.path == self.draft.working_directory)
        {
            Some(idx) => step_wrapped_index(len, idx, delta),
            None if delta < 0 => len - 1,
            None => 0,
        };
        let next = self.available_working_dirs[next_idx].path.clone();
        assign_if_changed(&mut self.draft.working_directory, next)
    }
}

/// Discover preset startup working directory choices for the host platform, always keeping
/// `Auto (Default)` first and preserving any custom `current` path configured in `ferrumterm.toml`.
pub fn detect_working_dir_options(current: Option<&Path>) -> Vec<WorkingDirOption> {
    let mut options = vec![WorkingDirOption { label: "Auto (Default)".to_string(), path: None }];

    let mut push_preset = |label: &str, candidate: Option<PathBuf>| {
        if let Some(dir) = candidate
            && dir.is_dir()
            && !options.iter().any(|opt| opt.path.as_deref() == Some(dir.as_path()))
        {
            options.push(WorkingDirOption { label: label.to_string(), path: Some(dir) });
        }
    };

    #[cfg(windows)]
    {
        push_preset("Home (~)", dirs::home_dir());
        push_preset("Desktop", dirs::desktop_dir());
        push_preset("Documents", dirs::document_dir());
        push_preset(r"C:\", Some(PathBuf::from(r"C:\")));
    }

    #[cfg(not(windows))]
    {
        push_preset("Home (~)", home::home_dir());
    }

    if let Some(custom_path) = current
        && !custom_path.as_os_str().is_empty()
        && !options.iter().any(|opt| opt.path.as_deref() == Some(custom_path))
    {
        options.push(WorkingDirOption {
            label: format!("Custom ({})", custom_path.display()),
            path: Some(custom_path.to_path_buf()),
        });
    }

    options
}

/// Ensure `path` exists on disk by writing `draft` when absent.
///
/// Returns `Ok(true)` if the file was created, or `Ok(false)` if it already existed.
fn ensure_config_file_exists(path: &Path, draft: &SettingsDraft) -> Result<bool, String> {
    if path.exists() {
        Ok(false)
    } else {
        persistence::save_draft_to_path(path, draft)?;
        Ok(true)
    }
}

/// Open the canonical FerrumTerm config file in the OS default editor, creating it first if missing.
///
/// Returns `(path, created)` where `created` is `true` when `ferrumterm.toml` was newly written.
pub fn open_config_file(draft: &SettingsDraft) -> Result<(PathBuf, bool), String> {
    let path = crate::config::default_config_path()
        .ok_or_else(|| "Failed to resolve default FerrumTerm config path".to_string())?;
    let created = ensure_config_file_exists(&path, draft)?;
    open_path_in_os(&path)?;
    Ok((path, created))
}

/// Open the FerrumTerm configuration folder in the OS file manager, creating it first if missing.
pub fn open_config_folder() -> Result<PathBuf, String> {
    let path = crate::config::default_config_path()
        .ok_or_else(|| "Failed to resolve default FerrumTerm config path".to_string())?;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "Failed to resolve FerrumTerm config folder".to_string())?
        .to_path_buf();
    fs::create_dir_all(&dir)
        .map_err(|err| format!("Failed to create config directory {}: {err}", dir.display()))?;
    open_path_in_os(&dir)?;
    Ok(dir)
}

#[cfg(windows)]
fn open_path_in_os(path: &Path) -> Result<(), String> {
    use std::ptr;

    use alacritty_terminal::tty::windows::win32_string;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb = win32_string("open");
    let file = win32_string(path);
    // SAFETY: `verb` and `file` are NUL-terminated UTF-16 strings alive for the duration of the
    // call; null pointers for hwnd/parameters/directory are permitted by `ShellExecuteW`.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = result as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!("Failed to open {} (error {code})", path.display()))
    }
}

#[cfg(target_os = "macos")]
fn open_path_in_os(path: &Path) -> Result<(), String> {
    std::process::Command::new("open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to open {}: {err}", path.display()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_path_in_os(path: &Path) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|err| format!("Failed to open {}: {err}", path.display()))
}

fn shorten_path_for_display(path: &Path) -> String {
    #[cfg(windows)]
    {
        if let Some(appdata) = dirs::config_dir()
            && let Ok(rel) = path.strip_prefix(&appdata)
        {
            return if rel.as_os_str().is_empty() {
                "%APPDATA%".to_string()
            } else {
                format!(r"%APPDATA%\{}", rel.display())
            };
        }
        if let Some(home) = dirs::home_dir()
            && let Ok(rel) = path.strip_prefix(&home)
        {
            return if rel.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!(r"~\{}", rel.display())
            };
        }
    }

    #[cfg(not(windows))]
    {
        if let Some(home) = home::home_dir()
            && let Ok(rel) = path.strip_prefix(&home)
        {
            return if rel.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", rel.display())
            };
        }
    }

    path.display().to_string()
}

fn collect_available_fonts(current_family: Option<&str>) -> Vec<String> {
    let mut fonts: Vec<String> =
        BUNDLED_FONT_FAMILIES.iter().map(|family| (*family).to_string()).collect();

    if !fonts.iter().any(|family| family == "Consolas") {
        fonts.push("Consolas".to_string());
    }

    if let Some(custom) = current_family
        && !custom.is_empty()
        && !fonts.iter().any(|family| family == custom)
    {
        fonts.push(custom.to_string());
    }

    fonts
}

fn assign_if_changed<T: PartialEq>(slot: &mut T, next: T) -> bool {
    if *slot == next {
        false
    } else {
        *slot = next;
        true
    }
}

fn step_wrapped_index(len: usize, current: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let len_i = len as isize;
    ((current as isize + delta).rem_euclid(len_i)) as usize
}

fn step_clamped_i32(current: i32, delta: isize, step: i32, min: i32, max: i32) -> i32 {
    let clamped_delta = delta.clamp(-1000, 1000) as i32;
    (current + clamped_delta * step).clamp(min, max)
}

fn step_slice<T: Copy + PartialEq>(options: &[T], current: T, delta: isize) -> T {
    let idx = options.iter().position(|&item| item == current).unwrap_or(0);
    options[step_wrapped_index(options.len(), idx, delta)]
}

fn step_scrollback(current: u32, delta: isize) -> u32 {
    if let Some(idx) = SCROLLBACK_PRESETS.iter().position(|&preset| preset == current) {
        return SCROLLBACK_PRESETS[step_wrapped_index(SCROLLBACK_PRESETS.len(), idx, delta)];
    }

    if delta > 0 {
        SCROLLBACK_PRESETS
            .iter()
            .copied()
            .find(|&preset| preset > current)
            .unwrap_or(SCROLLBACK_PRESETS[0])
    } else {
        SCROLLBACK_PRESETS
            .iter()
            .copied()
            .rev()
            .find(|&preset| preset < current)
            .unwrap_or(*SCROLLBACK_PRESETS.last().unwrap_or(&10_000))
    }
}

fn cursor_shape_label(shape: CursorShape) -> &'static str {
    match shape {
        CursorShape::Block => "Block",
        CursorShape::Underline => "Underline",
        CursorShape::Beam => "Beam",
    }
}

fn cursor_blinking_label(blinking: CursorBlinking) -> &'static str {
    match blinking {
        CursorBlinking::Never => "Never",
        CursorBlinking::Off => "Off",
        CursorBlinking::On => "On",
        CursorBlinking::Always => "Always",
    }
}

fn tab_bar_visibility_label(visibility: TabBarVisibility) -> &'static str {
    match visibility {
        TabBarVisibility::Always => "Always",
        TabBarVisibility::Auto => "Auto",
        TabBarVisibility::Never => "Never",
    }
}

fn window_backdrop_label(backdrop: WindowBackdrop) -> &'static str {
    match backdrop {
        WindowBackdrop::Auto => "Auto",
        WindowBackdrop::None => "None",
        WindowBackdrop::Mica => "Mica",
        WindowBackdrop::Acrylic => "Acrylic",
    }
}

fn toggle_label(enabled: bool) -> &'static str {
    if enabled { "On" } else { "Off" }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::rc::Rc;

    use crate::config::UiConfig;
    use crate::config::cursor::{ConfigCursorStyle, CursorBlinking, CursorShape};
    use crate::config::tabs::TabBarVisibility;
    use crate::config::ui_config::Program;
    use crate::config::window::WindowBackdrop;
    use crate::display::color::Rgb;
    use crate::fonts::BUNDLED_FONT_FAMILIES;
    use crate::settings::shells::ShellOption;

    use super::*;

    #[test]
    fn draft_roundtrips_through_ui_config() {
        let mut base: UiConfig = toml::from_str(
            r#"
            [[keyboard.bindings]]
            key = "F12"
            action = "ToggleFullscreen"

            [terminal]
            shell = { program = "pwsh.exe", args = ["-NoLogo"] }
            "#,
        )
        .expect("parse base config");
        base.colors.primary.background = Rgb::new(0x11, 0x22, 0x33);

        let draft = SettingsDraft {
            theme_preset: Some(1),
            backdrop: WindowBackdrop::Mica,
            opacity_percent: 85,
            padding_x: 12,
            padding_y: 8,
            font_family: "Fira Code".to_string(),
            font_size_half_pt: 28,
            font_offset_y: 2,
            cursor_shape: CursorShape::Beam,
            cursor_blinking: CursorBlinking::On,
            tab_bar_visibility: TabBarVisibility::Auto,
            copy_on_select: true,
            scrolling_history: 50_000,
            shell_program: Some("pwsh.exe".to_string()),
            working_directory: Some(PathBuf::from(r"C:\Projects\Demo")),
            explorer_context_menu: true,
        };

        let applied = draft.apply_to_config(&base);
        assert_eq!(applied.key_bindings(), base.key_bindings());
        assert_eq!(applied.window.backdrop, WindowBackdrop::Mica);
        assert_eq!(applied.general.working_directory, Some(PathBuf::from(r"C:\Projects\Demo")));
        assert_eq!(
            applied.terminal.shell,
            Some(Program::WithArgs {
                program: "pwsh.exe".to_string(),
                args: vec!["-NoLogo".to_string()],
            })
        );
        assert_eq!(SettingsDraft::from_config(&applied, true), draft);

        // Changing shell to a different program replaces WithArgs with Program::Just,
        // and theme_preset: None preserves base custom colors.
        let custom_theme_draft = SettingsDraft {
            theme_preset: None,
            backdrop: WindowBackdrop::Acrylic,
            shell_program: Some("powershell.exe".to_string()),
            working_directory: None,
            ..draft
        };
        let applied_custom = custom_theme_draft.apply_to_config(&base);
        assert_eq!(applied_custom.colors.primary.background, Rgb::new(0x11, 0x22, 0x33));
        assert_eq!(applied_custom.window.backdrop, WindowBackdrop::Acrylic);
        assert_eq!(applied_custom.general.working_directory, None);
        assert_eq!(
            applied_custom.terminal.shell,
            Some(Program::Just("powershell.exe".to_string()))
        );
        assert_eq!(SettingsDraft::from_config(&applied_custom, true), custom_theme_draft);
    }

    #[test]
    fn settings_state_adjust_toggle_reset_and_cancel_revert() {
        let mut initial = UiConfig::default();
        presets::THEME_PRESETS[2].apply_to_colors(&mut initial.colors);
        initial.window.set_padding(10, 6);
        initial.cursor.style = ConfigCursorStyle::WithBlinking {
            shape: CursorShape::Underline,
            blinking: CursorBlinking::Always,
        };
        let original = Rc::new(initial);

        let mut state = SettingsState::default();
        assert!(!state.open);
        state.hovered = Some(SettingsHit::Close);

        state.open_with_config(&original);
        assert!(state.open);
        assert!(!state.dirty);
        assert!(state.hovered.is_none());
        assert_eq!(state.category, SettingsCategory::Appearance);
        assert_eq!(state.selected_row, 0);
        assert_eq!(state.draft.theme_preset, Some(2));
        assert_eq!(state.draft.backdrop, WindowBackdrop::Auto);

        for family in BUNDLED_FONT_FAMILIES {
            assert!(state.available_fonts.iter().any(|f| f == family));
        }
        assert!(state.available_fonts.iter().any(|f| f == "Consolas"));

        // Category wrapping via next / prev across all 7 categories.
        assert_eq!(SettingsCategory::ALL.len(), 7);
        assert_eq!(SettingsCategory::ShellAndScroll.next(), SettingsCategory::Shortcuts);
        assert_eq!(SettingsCategory::Shortcuts.next(), SettingsCategory::About);
        assert_eq!(SettingsCategory::About.next(), SettingsCategory::Appearance);
        assert_eq!(SettingsCategory::Appearance.prev(), SettingsCategory::About);

        // Row selection wrapping in Appearance (5 rows).
        state.move_selection(-1);
        assert_eq!(state.selected_row, 4);
        state.move_selection(1);
        assert_eq!(state.selected_row, 0);

        // Stepper wrapping & numeric clamping in Appearance.
        assert!(state.adjust_row(0, -1));
        assert_eq!(state.draft.theme_preset, Some(1));
        assert!(state.dirty);

        // Backdrop cycles Auto -> None -> Mica -> Acrylic -> Auto and applies live to UiConfig.
        assert!(state.adjust_row(1, 1));
        assert_eq!(state.draft.backdrop, WindowBackdrop::None);
        assert!(state.adjust_row(1, 1));
        assert_eq!(state.draft.backdrop, WindowBackdrop::Mica);
        assert!(state.adjust_row(1, 1));
        assert_eq!(state.draft.backdrop, WindowBackdrop::Acrylic);
        assert_eq!(state.draft.apply_to_config(&original).window.backdrop, WindowBackdrop::Acrylic);
        assert!(state.adjust_row(1, 1));
        assert_eq!(state.draft.backdrop, WindowBackdrop::Auto);

        // Opacity clamps at 50..=100 (row 2).
        assert!(!state.adjust_row(2, 1));
        assert!(state.adjust_row(2, -1));
        assert_eq!(state.draft.opacity_percent, 95);
        for _ in 0..12 {
            state.adjust_row(2, -1);
        }
        assert_eq!(state.draft.opacity_percent, 50);
        assert!(!state.adjust_row(2, -1));

        // Padding X / Y step by 2 in 0..=24 (rows 3 & 4).
        assert!(state.adjust_row(3, 1));
        assert_eq!(state.draft.padding_x, 12);
        assert!(state.adjust_row(4, -1));
        assert_eq!(state.draft.padding_y, 4);

        // Font category
        state.select_category(SettingsCategory::Font);
        assert_eq!(state.selected_row, 0);
        assert!(state.adjust_row(0, 1));
        assert!(state.adjust_row(1, 1));
        assert_eq!(state.draft.font_size_half_pt, 24);

        // Cursor category
        state.select_category(SettingsCategory::Cursor);
        assert!(state.adjust_row(0, 1));
        assert_eq!(state.draft.cursor_shape, CursorShape::Beam);
        assert!(state.adjust_row(1, 1));
        assert_eq!(state.draft.cursor_blinking, CursorBlinking::Never);

        // TabsAndWindow category
        state.select_category(SettingsCategory::TabsAndWindow);
        assert!(state.adjust_row(0, 1));
        assert_eq!(state.draft.tab_bar_visibility, TabBarVisibility::Auto);
        assert!(!state.draft.copy_on_select);
        assert!(state.toggle_row(1));
        assert!(state.draft.copy_on_select);
        assert!(!state.toggle_row(0));

        // ShellAndScroll category
        state.select_category(SettingsCategory::ShellAndScroll);
        state.available_shells = vec![
            ShellOption { label: "Auto (Default)".to_string(), program: None },
            ShellOption {
                label: "PowerShell 7 (pwsh.exe)".to_string(),
                program: Some("pwsh.exe".to_string()),
            },
        ];
        state.available_working_dirs = vec![
            WorkingDirOption { label: "Auto (Default)".to_string(), path: None },
            WorkingDirOption { label: "Home (~)".to_string(), path: Some(PathBuf::from("/home")) },
        ];
        assert!(state.adjust_row(0, 1));
        assert_eq!(state.draft.shell_program.as_deref(), Some("pwsh.exe"));
        assert!(state.adjust_row(1, 1));
        assert_eq!(state.draft.working_directory.as_deref(), Some(Path::new("/home")));
        assert!(state.adjust_row(2, 1));
        assert_eq!(state.draft.scrolling_history, 50_000);

        if explorer::is_explorer_menu_supported() {
            let before = state.draft.explorer_context_menu;
            assert!(state.toggle_row(3));
            assert_eq!(state.draft.explorer_context_menu, !before);
        }

        // About category: read-only & action rows never mutate draft via adjust/toggle.
        state.select_category(SettingsCategory::Shortcuts);
        let shortcuts = state.rows_for_active_category();
        assert_eq!(shortcuts.len(), 6);
        assert_eq!(shortcuts[3].label, "Command Palette");
        assert_eq!(shortcuts[3].kind, SettingControlKind::ReadOnly);

        state.select_category(SettingsCategory::About);
        assert!(!state.adjust_row(0, 1));
        assert!(!state.toggle_row(2));
        assert_eq!(state.trigger_row_action(0), None);
        assert_eq!(state.trigger_row_action(1), None);
        assert_eq!(state.trigger_row_action(2), Some(SettingsAction::OpenConfigFile));
        assert_eq!(state.trigger_row_action(3), Some(SettingsAction::OpenConfigFolder));

        // Reset to defaults
        state.reset_to_defaults();
        assert_eq!(state.draft, SettingsDraft::defaults_draft(false));
        assert!(state.dirty);

        // Cancel & revert returns exact original Rc<UiConfig>
        state.hovered = Some(SettingsHit::Cancel);
        let reverted = state.close_and_revert().expect("dirty state should return original config");
        assert!(Rc::ptr_eq(&reverted, &original));
        assert!(!state.open);
        assert!(!state.dirty);
        assert!(state.hovered.is_none());
        assert_eq!(state.draft.theme_preset, Some(2));
    }

    #[test]
    fn detect_working_dir_options_includes_default_and_preserves_custom_path() {
        let custom = PathBuf::from("/nonexistent/ferrumterm/custom-dir");
        let options = detect_working_dir_options(Some(&custom));
        assert_eq!(options[0], WorkingDirOption { label: "Auto (Default)".to_string(), path: None });
        assert_eq!(
            options.last(),
            Some(&WorkingDirOption {
                label: format!("Custom ({})", custom.display()),
                path: Some(custom.clone()),
            })
        );

        // Opening settings with a custom working_directory preserves it without clobbering.
        let mut cfg = UiConfig::default();
        cfg.general.working_directory = Some(custom.clone());
        let mut state = SettingsState::default();
        state.open_with_config(&Rc::new(cfg));
        assert_eq!(state.draft.working_directory.as_ref(), Some(&custom));
        assert!(state.available_working_dirs.iter().any(|opt| opt.path.as_ref() == Some(&custom)));
    }

    #[test]
    fn ensure_config_file_exists_creates_missing_file_without_overwriting_existing() {
        let temp_dir = tempfile::tempdir().expect("create tempdir");
        let path = temp_dir.path().join("ferrumterm").join("ferrumterm.toml");
        let draft = SettingsDraft::defaults_draft(false);

        let created = ensure_config_file_exists(&path, &draft).expect("create missing config");
        assert!(created);
        assert!(path.exists());
        let written = fs::read_to_string(&path).expect("read created config");
        let parsed: UiConfig = toml::from_str(&written).expect("parse created config");
        assert_eq!(parsed.window.backdrop, WindowBackdrop::Auto);

        // Existing file must return Ok(false) and remain untouched.
        let sentinel = "# custom user config\n";
        fs::write(&path, sentinel).expect("write sentinel");
        let created_again = ensure_config_file_exists(&path, &draft).expect("keep existing config");
        assert!(!created_again);
        assert_eq!(fs::read_to_string(&path).expect("read sentinel"), sentinel);
    }

    #[test]
    fn open_file_seed_and_reload_while_dirty_preserve_unsaved_edits_and_status() {
        let mut initial = UiConfig::default();
        initial.window.backdrop = WindowBackdrop::None;
        initial.window.set_padding(8, 6);
        let original = Rc::new(initial);

        let mut state = SettingsState::default();
        state.open_with_config(&original);

        // Make unsaved live-preview edits in the draft.
        state.draft.backdrop = WindowBackdrop::Acrylic;
        state.draft.opacity_percent = 70;
        state.dirty = true;
        state.status_message = Some("Opened ferrumterm.toml".to_string());
        let mut active_config = Rc::new(state.draft.apply_to_config(&original));

        // Seed draft for creating a missing config must reflect persisted original_config,
        // NOT the unsaved live-preview draft edits.
        let seed = state.persisted_seed_draft(&active_config);
        assert_eq!(seed.backdrop, WindowBackdrop::None);
        assert_eq!(seed.opacity_percent, 100);
        assert_eq!(seed.padding_x, 8);
        assert_eq!(seed.padding_y, 6);

        // Reloading the newly created file while dirty updates original_config and config_paths
        // without clobbering the user's unsaved draft or status_message.
        let new_path = PathBuf::from("/tmp/ferrumterm/ferrumterm.toml");
        let mut reloaded_cfg = (*original).clone();
        reloaded_cfg.config_paths = vec![new_path.clone()];
        let reloaded = Rc::new(reloaded_cfg);

        state.sync_reloaded_while_dirty(Rc::clone(&reloaded), &mut active_config);

        assert!(Rc::ptr_eq(state.original_config.as_ref().expect("original_config"), &reloaded));
        assert_eq!(active_config.config_paths, vec![new_path]);
        assert_eq!(state.draft.backdrop, WindowBackdrop::Acrylic);
        assert_eq!(state.draft.opacity_percent, 70);
        assert!(state.dirty);
        assert_eq!(state.status_message.as_deref(), Some("Opened ferrumterm.toml"));
    }

    #[test]
    fn rows_for_active_category_match_labels_and_controls() {
        let mut state = SettingsState::default();
        state.draft.backdrop = WindowBackdrop::Mica;
        state.draft.opacity_percent = 75;
        state.draft.font_size_half_pt = 23;

        state.select_category(SettingsCategory::Appearance);
        let appearance = state.rows_for_active_category();
        assert_eq!(appearance.len(), 5);
        assert_eq!(appearance[0].label, "Theme");
        assert_eq!(appearance[0].value, "FerrumTerm Dark");
        assert_eq!(appearance[0].kind, SettingControlKind::Stepper);
        assert_eq!(appearance[1].label, "Backdrop");
        assert_eq!(appearance[1].value, "Mica");
        assert_eq!(appearance[1].kind, SettingControlKind::Stepper);
        assert_eq!(appearance[2].label, "Opacity");
        assert_eq!(appearance[2].value, "75%");
        assert_eq!(appearance[2].kind, SettingControlKind::Slider { fraction: 0.5 });
        assert_eq!(appearance[3].label, "Padding X");
        assert_eq!(appearance[3].value, "6 px");
        assert_eq!(appearance[4].label, "Padding Y");
        assert_eq!(appearance[4].value, "4 px");

        state.select_category(SettingsCategory::Font);
        let font = state.rows_for_active_category();
        assert_eq!(font.len(), 3);
        assert_eq!(font[0].label, "Font Family");
        assert_eq!(font[1].label, "Font Size");
        assert_eq!(font[1].value, "11.5 pt");
        assert_eq!(font[2].label, "Line Spacing");

        state.select_category(SettingsCategory::Cursor);
        let cursor = state.rows_for_active_category();
        assert_eq!(cursor.len(), 2);
        assert_eq!(cursor[0].label, "Cursor Shape");
        assert_eq!(cursor[1].label, "Cursor Blinking");

        state.select_category(SettingsCategory::TabsAndWindow);
        let tabs = state.rows_for_active_category();
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].label, "Tab Bar");
        assert_eq!(tabs[1].label, "Copy on Select");
        assert_eq!(tabs[1].kind, SettingControlKind::Toggle { enabled: false });

        state.select_category(SettingsCategory::ShellAndScroll);
        let shell = state.rows_for_active_category();
        let expected_len = if explorer::is_explorer_menu_supported() { 4 } else { 3 };
        assert_eq!(shell.len(), expected_len);
        assert_eq!(shell[0].label, "Default Shell");
        assert_eq!(shell[1].label, "Start Directory");
        assert_eq!(shell[1].value, "Auto (Default)");
        assert_eq!(shell[2].label, "Scrollback Lines");
        if explorer::is_explorer_menu_supported() {
            assert_eq!(shell[3].label, "Explorer Context Menu");
        }

        state.select_category(SettingsCategory::Shortcuts);
        let shortcuts = state.rows_for_active_category();
        assert_eq!(shortcuts.len(), 6);
        assert_eq!(shortcuts[3].label, "Command Palette");
        assert_eq!(shortcuts[3].kind, SettingControlKind::ReadOnly);

        state.select_category(SettingsCategory::About);
        let about = state.rows_for_active_category();
        assert_eq!(about.len(), 4);
        assert_eq!(about[0].label, "Version");
        assert_eq!(about[0].value, format!("FerrumTerm v{}", env!("CARGO_PKG_VERSION")));
        assert_eq!(about[0].kind, SettingControlKind::ReadOnly);
        assert_eq!(about[1].label, "License");
        assert_eq!(about[1].value, "Apache-2.0 / MIT");
        assert_eq!(about[1].kind, SettingControlKind::ReadOnly);
        assert_eq!(about[2].label, "Config File");
        assert_eq!(about[2].kind, SettingControlKind::Action { button_label: "Open File..." });
        assert_eq!(about[3].label, "Config Folder");
        assert_eq!(about[3].kind, SettingControlKind::Action { button_label: "Open Folder..." });
    }

    #[test]
    fn category_icon_ids_map_to_lucide_icons() {
        use crate::renderer::icons::IconId;

        assert_eq!(SettingsCategory::Appearance.icon_id(), IconId::Palette);
        assert_eq!(SettingsCategory::Font.icon_id(), IconId::TypeFace);
        assert_eq!(SettingsCategory::Cursor.icon_id(), IconId::TextCursor);
        assert_eq!(SettingsCategory::TabsAndWindow.icon_id(), IconId::AppWindow);
        assert_eq!(SettingsCategory::ShellAndScroll.icon_id(), IconId::Terminal);
        assert_eq!(SettingsCategory::About.icon_id(), IconId::Info);
    }

    #[test]
    fn open_with_config_restores_last_viewed_category_and_close_after_save_keeps_draft() {
        let config = Rc::new(UiConfig::default());
        let mut state = SettingsState::default();

        state.open_with_config(&config);
        assert_eq!(state.category, SettingsCategory::Appearance);

        // Navigate to Font, select row 1, make an edit, then close via close_after_save.
        state.select_category(SettingsCategory::Font);
        state.move_selection(1);
        assert_eq!(state.selected_row, 1);
        assert!(state.adjust_row(1, 2));
        let edited_size = state.draft.font_size_half_pt;
        state.hovered = Some(SettingsHit::Save);
        state.status_message = Some("Saved".to_string());

        state.close_after_save();
        assert!(!state.open);
        assert!(!state.dirty);
        assert!(state.hovered.is_none());
        assert!(state.original_config.is_none());
        assert!(state.status_message.is_none());
        // Draft was not reverted by close_after_save.
        assert_eq!(state.draft.font_size_half_pt, edited_size);

        // Reopening restores the most recently viewed category (Font) with row 0 focused.
        state.open_with_config(&config);
        assert!(state.open);
        assert_eq!(state.category, SettingsCategory::Font);
        assert_eq!(state.selected_row, 0);
    }
}
