//! The display subsystem including window management, font rasterization, and
//! GPU drawing.

use std::cmp;
use std::fmt::{self, Formatter};
use std::mem::{self, ManuallyDrop};
use std::num::NonZeroU32;
use std::ops::{Add, Deref};
use std::time::{Duration, Instant};

use glutin::config::GetGlConfig;
use glutin::context::{NotCurrentContext, PossiblyCurrentContext};
use glutin::display::GetGlDisplay;
use glutin::error::ErrorKind;
use glutin::prelude::*;
use glutin::surface::{Surface, SwapInterval, WindowSurface};

use log::{debug, info};
use parking_lot::MutexGuard;
use serde::{Deserialize, Serialize};
use winit::dpi::PhysicalSize;
use winit::keyboard::ModifiersState;
use winit::raw_window_handle::RawWindowHandle;
use winit::window::CursorIcon;

use crossfont::{Rasterize, Rasterizer, Size as FontSize};
use unicode_width::UnicodeWidthChar;

use alacritty_terminal::event::{EventListener, OnResize, WindowSize};
use alacritty_terminal::grid::Dimensions as TermDimensions;
use alacritty_terminal::index::{Column, Direction, Line, Point};
use alacritty_terminal::selection::Selection;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{
    self, LineDamageBounds, MIN_COLUMNS, MIN_SCREEN_LINES, Term, TermDamage, TermMode,
};
use alacritty_terminal::vte::ansi::{CursorShape, NamedColor};

use crate::config::UiConfig;
use crate::config::debug::RendererPreference;
use crate::config::font::Font;
use crate::config::window::{Dimensions, is_dark_background};
#[cfg(not(windows))]
use crate::config::window::StartupMode;
use crate::display::bell::VisualBell;
use crate::display::color::{List, Rgb};
use crate::display::content::{RenderableContent, RenderableCursor};
use crate::display::cursor::IntoRects;
use crate::display::damage::{DamageTracker, damage_y_to_viewport_y};
use crate::display::hint::{HintMatch, HintState};
use crate::display::meter::Meter;
use crate::display::window::Window;
use crate::event::{Event, EventType, Mouse, SearchState};
use crate::message_bar::{MessageBuffer, MessageType};
use crate::renderer::icons::IconId;
use crate::renderer::rects::{RenderLine, RenderLines, RenderRect};
use crate::renderer::{self, GlyphCache, Renderer, platform};
use crate::scheduler::{Scheduler, TimerId, Topic};
use crate::settings::layout::{SettingsHit, SettingsLayout};
use crate::settings::{SettingControlKind, SettingRowView, SettingsState};
use crate::string::{ShortenDirection, StrShortener};
use crate::tabs::bar::{
    ProfileMenuLayout, TabBarColors, TabBarHit, TabBarLayout, TabBarRect, TabBarState,
    TabSlotLayout,
};
use crate::tabs::{ProfileMenuState, TabId};

pub mod color;
pub mod content;
pub mod cursor;
pub mod hint;
pub mod window;

mod bell;
mod damage;
mod meter;

/// Label for the forward terminal search bar.
const FORWARD_SEARCH_LABEL: &str = "Search: ";

/// Label for the backward terminal search bar.
const BACKWARD_SEARCH_LABEL: &str = "Backward Search: ";

/// The character used to shorten the visible text like uri preview or search regex.
const SHORTENER: char = '…';

/// Color which is used to highlight damaged rects when debugging.
const DAMAGE_RECT_COLOR: Rgb = Rgb::new(255, 0, 255);

#[derive(Debug)]
pub enum Error {
    /// Error with window management.
    Window(window::Error),

    /// Error dealing with fonts.
    Font(crossfont::Error),

    /// Error in renderer.
    Render(renderer::Error),

    /// Error during context operations.
    Context(glutin::error::Error),
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Window(err) => err.source(),
            Error::Font(err) => err.source(),
            Error::Render(err) => err.source(),
            Error::Context(err) => err.source(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Error::Window(err) => err.fmt(f),
            Error::Font(err) => err.fmt(f),
            Error::Render(err) => err.fmt(f),
            Error::Context(err) => err.fmt(f),
        }
    }
}

impl From<window::Error> for Error {
    fn from(val: window::Error) -> Self {
        Error::Window(val)
    }
}

impl From<crossfont::Error> for Error {
    fn from(val: crossfont::Error) -> Self {
        Error::Font(val)
    }
}

impl From<renderer::Error> for Error {
    fn from(val: renderer::Error) -> Self {
        Error::Render(val)
    }
}

impl From<glutin::error::Error> for Error {
    fn from(val: glutin::error::Error) -> Self {
        Error::Context(val)
    }
}

/// Terminal size info.
#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub struct SizeInfo<T = f32> {
    /// Terminal window width.
    width: T,

    /// Terminal window height.
    height: T,

    /// Width of individual cell.
    cell_width: T,

    /// Height of individual cell.
    cell_height: T,

    /// Horizontal window padding.
    padding_x: T,

    /// Vertical window padding.
    padding_y: T,

    /// Top inset reserved for UI elements such as the tab bar.
    top_inset: T,

    /// Number of lines in the viewport.
    screen_lines: usize,

    /// Number of columns in the viewport.
    columns: usize,
}

impl From<SizeInfo<f32>> for SizeInfo<u32> {
    fn from(size_info: SizeInfo<f32>) -> Self {
        Self {
            width: size_info.width as u32,
            height: size_info.height as u32,
            cell_width: size_info.cell_width as u32,
            cell_height: size_info.cell_height as u32,
            padding_x: size_info.padding_x as u32,
            padding_y: size_info.padding_y as u32,
            top_inset: size_info.top_inset as u32,
            screen_lines: size_info.screen_lines,
            columns: size_info.columns,
        }
    }
}

impl From<SizeInfo<f32>> for WindowSize {
    fn from(size_info: SizeInfo<f32>) -> Self {
        Self {
            num_cols: size_info.columns() as u16,
            num_lines: size_info.screen_lines() as u16,
            cell_width: size_info.cell_width() as u16,
            cell_height: size_info.cell_height() as u16,
        }
    }
}

impl<T: Clone + Copy> SizeInfo<T> {
    #[inline]
    pub fn width(&self) -> T {
        self.width
    }

    #[inline]
    pub fn height(&self) -> T {
        self.height
    }

    #[inline]
    pub fn cell_width(&self) -> T {
        self.cell_width
    }

    #[inline]
    pub fn cell_height(&self) -> T {
        self.cell_height
    }

    #[inline]
    pub fn padding_x(&self) -> T {
        self.padding_x
    }

    #[inline]
    pub fn padding_y(&self) -> T {
        self.padding_y
    }

    #[inline]
    pub fn top_inset(&self) -> T {
        self.top_inset
    }

    #[inline]
    pub fn padding_top(&self) -> T
    where
        T: Add<Output = T>,
    {
        self.padding_y + self.top_inset
    }

    #[inline]
    pub fn padding_bottom(&self) -> T {
        self.padding_y
    }
}

impl SizeInfo<f32> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        width: f32,
        height: f32,
        cell_width: f32,
        cell_height: f32,
        padding_x: f32,
        padding_y: f32,
        dynamic_padding: bool,
    ) -> SizeInfo {
        Self::with_top_inset(
            width,
            height,
            cell_width,
            cell_height,
            padding_x,
            padding_y,
            0.0,
            dynamic_padding,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_top_inset(
        width: f32,
        height: f32,
        cell_width: f32,
        cell_height: f32,
        mut padding_x: f32,
        mut padding_y: f32,
        top_inset: f32,
        dynamic_padding: bool,
    ) -> SizeInfo {
        let top_inset = top_inset.max(0.0).floor();
        let available_height = (height - top_inset).max(0.0);
        if dynamic_padding {
            padding_x = Self::dynamic_padding(padding_x.floor(), width, cell_width);
            padding_y = Self::dynamic_padding(padding_y.floor(), available_height, cell_height);
        }

        let lines = (available_height - 2. * padding_y) / cell_height;
        let screen_lines = cmp::max(lines as usize, MIN_SCREEN_LINES);

        let columns = (width - 2. * padding_x) / cell_width;
        let columns = cmp::max(columns as usize, MIN_COLUMNS);

        SizeInfo {
            width,
            height,
            cell_width,
            cell_height,
            padding_x: padding_x.floor(),
            padding_y: padding_y.floor(),
            top_inset,
            screen_lines,
            columns,
        }
    }

    #[inline]
    pub fn reserve_lines(&mut self, count: usize) {
        self.screen_lines = cmp::max(self.screen_lines.saturating_sub(count), MIN_SCREEN_LINES);
    }

    /// Check if coordinates are inside the terminal grid.
    ///
    /// The padding, message bar or search are not counted as part of the grid.
    #[inline]
    pub fn contains_point(&self, x: usize, y: usize) -> bool {
        x <= (self.padding_x + self.columns as f32 * self.cell_width) as usize
            && x > self.padding_x as usize
            && y <= (self.padding_top() + self.screen_lines as f32 * self.cell_height) as usize
            && y > self.padding_top() as usize
    }

    /// Calculate padding to spread it evenly around the terminal content.
    #[inline]
    fn dynamic_padding(padding: f32, dimension: f32, cell_dimension: f32) -> f32 {
        padding + ((dimension - 2. * padding) % cell_dimension) / 2.
    }
}

impl TermDimensions for SizeInfo {
    #[inline]
    fn columns(&self) -> usize {
        self.columns
    }

    #[inline]
    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    #[inline]
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct DisplayUpdate {
    pub dirty: bool,

    dimensions: Option<PhysicalSize<u32>>,
    cursor_dirty: bool,
    font: Option<Font>,
}

impl DisplayUpdate {
    pub fn dimensions(&self) -> Option<PhysicalSize<u32>> {
        self.dimensions
    }

    pub fn font(&self) -> Option<&Font> {
        self.font.as_ref()
    }

    pub fn cursor_dirty(&self) -> bool {
        self.cursor_dirty
    }

    pub fn set_dimensions(&mut self, dimensions: PhysicalSize<u32>) {
        self.dimensions = Some(dimensions);
        self.dirty = true;
    }

    pub fn set_font(&mut self, font: Font) {
        self.font = Some(font);
        self.dirty = true;
    }

    pub fn set_cursor_dirty(&mut self) {
        self.cursor_dirty = true;
        self.dirty = true;
    }
}

/// The display wraps a window, font rasterizer, and GPU renderer.
pub struct Display {
    pub window: Window,

    pub size_info: SizeInfo,

    /// Hint highlighted by the mouse.
    pub highlighted_hint: Option<HintMatch>,
    /// Frames since hint highlight was created.
    highlighted_hint_age: usize,

    /// Hint highlighted by the vi mode cursor.
    pub vi_highlighted_hint: Option<HintMatch>,
    /// Frames since hint highlight was created.
    vi_highlighted_hint_age: usize,

    pub raw_window_handle: RawWindowHandle,

    /// UI cursor visibility for blinking.
    pub cursor_hidden: bool,

    pub visual_bell: VisualBell,

    /// Mapped RGB values for each terminal color.
    pub colors: List,

    /// State of the keyboard hints.
    pub hint_state: HintState,

    /// Unprocessed display updates.
    pub pending_update: DisplayUpdate,

    /// The renderer update that takes place only once before the actual rendering.
    pub pending_renderer_update: Option<RendererUpdate>,

    /// The ime on the given display.
    pub ime: Ime,

    /// The state of the timer for frame scheduling.
    pub frame_timer: FrameTimer,

    /// Damage tracker for the given display.
    pub damage_tracker: DamageTracker,

    /// Font size used by the window.
    pub font_size: FontSize,

    /// Whether the top tab bar currently reserves vertical inset space.
    tab_bar_visible: bool,

    // Mouse point position when highlighting hints.
    hint_mouse_point: Option<Point>,

    renderer: ManuallyDrop<Renderer>,
    renderer_preference: Option<RendererPreference>,

    surface: ManuallyDrop<Surface<WindowSurface>>,

    context: ManuallyDrop<PossiblyCurrentContext>,

    glyph_cache: GlyphCache,
    meter: Meter,
}

impl Display {
    pub fn new(
        window: Window,
        gl_context: NotCurrentContext,
        config: &UiConfig,
        _tabbed: bool,
    ) -> Result<Display, Error> {
        let raw_window_handle = window.raw_window_handle();

        let scale_factor = window.scale_factor as f32;
        let rasterizer = Rasterizer::new()?;

        let font_size = config.font.size().scale(scale_factor);
        debug!("Loading \"{}\" font", config.font.normal().family);
        let font = config.font.clone().with_size(font_size);
        let mut glyph_cache = GlyphCache::new(rasterizer, &font)?;

        let metrics = glyph_cache.font_metrics();
        let (cell_width, cell_height) = compute_cell_size(config, &metrics);

        let tab_bar_visible = config.tabs.is_bar_visible(1);
        let top_inset = if tab_bar_visible {
            TabBarLayout::bar_height(cell_height, scale_factor)
        } else {
            0.0
        };

        // Resize the window to account for the user configured size.
        if let Some(dimensions) = config.window.dimensions() {
            let size =
                window_size(config, dimensions, cell_width, cell_height, scale_factor, top_inset);
            window.request_inner_size(size);
        }

        // Create the GL surface to draw into.
        let surface = platform::create_gl_surface(
            &gl_context,
            window.inner_size(),
            window.raw_window_handle(),
        )?;

        // Make the context current.
        let context = gl_context.make_current(&surface)?;

        // Create renderer.
        let mut renderer = Renderer::new(&context, config.debug.renderer)?;

        // Load font common glyphs to accelerate rendering.
        debug!("Filling glyph cache with common glyphs");
        renderer.with_loader(|mut api| {
            glyph_cache.reset_glyph_cache(&mut api);
        });

        let padding = config.window.padding(window.scale_factor as f32);
        let viewport_size = window.inner_size();

        // Create new size with at least one column and row.
        let size_info = SizeInfo::with_top_inset(
            viewport_size.width as f32,
            viewport_size.height as f32,
            cell_width,
            cell_height,
            padding.0,
            padding.1,
            top_inset,
            config.window.dynamic_padding && config.window.dimensions().is_none(),
        );

        info!("Cell size: {cell_width} x {cell_height}");
        info!("Padding: {} x {}", size_info.padding_x(), size_info.padding_y());
        info!("Width: {}, Height: {}", size_info.width(), size_info.height());

        // Update OpenGL projection.
        renderer.resize(&size_info);

        // Clear screen.
        let background_color = config.colors.primary.background;
        renderer.clear(background_color, config.window_opacity());

        // Disable shadows for transparent windows on macOS.
        #[cfg(target_os = "macos")]
        window.set_has_shadow(config.window_opacity() >= 1.0);

        let is_wayland = matches!(raw_window_handle, RawWindowHandle::Wayland(_));

        // On Wayland we can safely ignore this call, since the window isn't visible until you
        // actually draw something into it and commit those changes.
        if !is_wayland {
            surface.swap_buffers(&context).expect("failed to swap buffers.");
            renderer.finish();
        }

        // Set resize increments for the newly created window.
        if config.window.resize_increments {
            window.set_resize_increments(PhysicalSize::new(cell_width, cell_height));
        }

        window.set_visible(true);

        // Always focus new windows, even if no Alacritty window is currently focused.
        #[cfg(target_os = "macos")]
        window.focus_window();

        #[allow(clippy::single_match)]
        #[cfg(not(windows))]
        if !_tabbed {
            match config.window.startup_mode {
                #[cfg(target_os = "macos")]
                StartupMode::SimpleFullscreen => window.set_simple_fullscreen(true),
                StartupMode::Maximized if !is_wayland => window.set_maximized(true),
                _ => (),
            }
        }

        let hint_state = HintState::new(config.hints.alphabet());

        let mut damage_tracker = DamageTracker::new(size_info.screen_lines(), size_info.columns());
        damage_tracker.debug = config.debug.highlight_damage;

        // Disable vsync.
        if let Err(err) = surface.set_swap_interval(&context, SwapInterval::DontWait) {
            info!("Failed to disable vsync: {err}");
        }

        Ok(Self {
            context: ManuallyDrop::new(context),
            visual_bell: VisualBell::from(&config.bell),
            renderer: ManuallyDrop::new(renderer),
            renderer_preference: config.debug.renderer,
            surface: ManuallyDrop::new(surface),
            colors: List::from(&config.colors),
            frame_timer: FrameTimer::new(),
            raw_window_handle,
            damage_tracker,
            glyph_cache,
            hint_state,
            size_info,
            font_size,
            tab_bar_visible,
            window,
            pending_renderer_update: Default::default(),
            vi_highlighted_hint_age: Default::default(),
            highlighted_hint_age: Default::default(),
            vi_highlighted_hint: Default::default(),
            highlighted_hint: Default::default(),
            hint_mouse_point: Default::default(),
            pending_update: Default::default(),
            cursor_hidden: Default::default(),
            meter: Default::default(),
            ime: Default::default(),
        })
    }

    #[inline]
    pub fn gl_context(&self) -> &PossiblyCurrentContext {
        &self.context
    }

    pub fn make_not_current(&mut self) {
        if self.context.is_current() {
            self.context.make_not_current_in_place().expect("failed to disable context");
        }
    }

    pub fn make_current(&mut self) {
        let is_current = self.context.is_current();

        // Attempt to make the context current if it's not.
        let context_loss = if is_current {
            self.renderer.was_context_reset()
        } else {
            match self.context.make_current(&self.surface) {
                Err(err) if err.error_kind() == ErrorKind::ContextLost => {
                    info!("Context lost for window {:?}", self.window.id());
                    true
                },
                _ => false,
            }
        };

        if !context_loss {
            return;
        }

        let gl_display = self.context.display();
        let gl_config = self.context.config();
        let raw_window_handle = Some(self.window.raw_window_handle());
        let context = platform::create_gl_context(&gl_display, &gl_config, raw_window_handle)
            .expect("failed to recreate context.");

        // Drop the old context and renderer.
        unsafe {
            ManuallyDrop::drop(&mut self.renderer);
            ManuallyDrop::drop(&mut self.context);
        }

        // Activate new context.
        let context = context.treat_as_possibly_current();
        self.context = ManuallyDrop::new(context);
        self.context.make_current(&self.surface).expect("failed to reativate context after reset.");

        // Recreate renderer.
        let renderer = Renderer::new(&self.context, self.renderer_preference)
            .expect("failed to recreate renderer after reset");
        self.renderer = ManuallyDrop::new(renderer);

        // Resize the renderer.
        self.renderer.resize(&self.size_info);

        self.reset_glyph_cache();
        self.damage_tracker.frame().mark_fully_damaged();

        debug!("Recovered window {:?} from gpu reset", self.window.id());
    }

    fn swap_buffers(&self) {
        #[allow(clippy::single_match)]
        let res = match (self.surface.deref(), &self.context.deref()) {
            #[cfg(not(any(target_os = "macos", windows)))]
            (Surface::Egl(surface), PossiblyCurrentContext::Egl(context))
                if matches!(self.raw_window_handle, RawWindowHandle::Wayland(_))
                    && !self.damage_tracker.debug =>
            {
                let damage = self.damage_tracker.shape_frame_damage(self.size_info.into());
                surface.swap_buffers_with_damage(context, &damage)
            },
            (surface, context) => surface.swap_buffers(context),
        };
        if let Err(err) = res {
            debug!("error calling swap_buffers: {err}");
        }
    }

    /// Update font size and cell dimensions.
    ///
    /// This will return a tuple of the cell width and height.
    fn update_font_size(
        glyph_cache: &mut GlyphCache,
        config: &UiConfig,
        font: &Font,
    ) -> (f32, f32) {
        let _ = glyph_cache.update_font_size(font);

        // Compute new cell sizes.
        compute_cell_size(config, &glyph_cache.font_metrics())
    }

    /// Reset glyph cache.
    fn reset_glyph_cache(&mut self) {
        let cache = &mut self.glyph_cache;
        self.renderer.with_loader(|mut api| {
            cache.reset_glyph_cache(&mut api);
        });
    }

    /// Update tab bar visibility and schedule a display layout recalculation if it changed.
    pub fn set_tab_bar_visible(&mut self, visible: bool) {
        if self.tab_bar_visible != visible {
            self.tab_bar_visible = visible;
            self.pending_update.dirty = true;
        }
    }

    // XXX: this function must not call to any `OpenGL` related tasks. Renderer updates are
    // performed in [`Self::process_renderer_update`] right before drawing.
    //
    /// Process update events.
    pub fn handle_update<T>(
        &mut self,
        terminal: &mut Term<T>,
        pty_resize_handle: &mut dyn OnResize,
        message_buffer: &MessageBuffer,
        search_state: &mut SearchState,
        config: &UiConfig,
    ) where
        T: EventListener,
    {
        let pending_update = mem::take(&mut self.pending_update);

        let (mut cell_width, mut cell_height) =
            (self.size_info.cell_width(), self.size_info.cell_height());

        if pending_update.font().is_some() || pending_update.cursor_dirty() {
            let renderer_update = self.pending_renderer_update.get_or_insert(Default::default());
            renderer_update.clear_font_cache = true
        }

        // Update font size and cell dimensions.
        if let Some(font) = pending_update.font() {
            let cell_dimensions = Self::update_font_size(&mut self.glyph_cache, config, font);
            cell_width = cell_dimensions.0;
            cell_height = cell_dimensions.1;

            info!("Cell size: {cell_width} x {cell_height}");

            // Mark entire terminal as damaged since glyph size could change without cell size
            // changes.
            self.damage_tracker.frame().mark_fully_damaged();
        }

        let (mut width, mut height) = (self.size_info.width(), self.size_info.height());
        if let Some(dimensions) = pending_update.dimensions() {
            width = dimensions.width as f32;
            height = dimensions.height as f32;
        }

        let padding = config.window.padding(self.window.scale_factor as f32);
        let top_inset = if self.tab_bar_visible {
            TabBarLayout::bar_height(cell_height, self.window.scale_factor as f32)
        } else {
            0.0
        };

        let mut new_size = SizeInfo::with_top_inset(
            width,
            height,
            cell_width,
            cell_height,
            padding.0,
            padding.1,
            top_inset,
            config.window.dynamic_padding,
        );

        // Update number of column/lines in the viewport.
        let search_active = search_state.history_index.is_some();
        let message_bar_lines = message_buffer.message().map_or(0, |m| m.text(&new_size).len());
        let search_lines = usize::from(search_active);
        new_size.reserve_lines(message_bar_lines + search_lines);

        // Update resize increments.
        if config.window.resize_increments {
            self.window.set_resize_increments(PhysicalSize::new(cell_width, cell_height));
        }

        // Resize when terminal when its dimensions have changed.
        if self.size_info.screen_lines() != new_size.screen_lines
            || self.size_info.columns() != new_size.columns()
        {
            // Resize PTY.
            pty_resize_handle.on_resize(new_size.into());

            // Resize terminal.
            terminal.resize(new_size);

            // Resize damage tracking.
            self.damage_tracker.resize(new_size.screen_lines(), new_size.columns());
        }

        // Check if dimensions have changed.
        if new_size != self.size_info {
            if new_size.top_inset() != self.size_info.top_inset() {
                self.damage_tracker.frame().mark_fully_damaged();
            }

            // Queue renderer update.
            let renderer_update = self.pending_renderer_update.get_or_insert(Default::default());
            renderer_update.resize = true;

            // Clear focused search match.
            search_state.clear_focused_match();
        }
        self.size_info = new_size;
    }

    // NOTE: Renderer updates are split off, since platforms like Wayland require resize and other
    // OpenGL operations to be performed right before rendering. Otherwise they could lock the
    // back buffer and render with the previous state. This also solves flickering during resizes.
    //
    /// Update the state of the renderer.
    pub fn process_renderer_update(&mut self) {
        let renderer_update = match self.pending_renderer_update.take() {
            Some(renderer_update) => renderer_update,
            _ => return,
        };

        // Resize renderer.
        if renderer_update.resize {
            let width = NonZeroU32::new(self.size_info.width() as u32).unwrap();
            let height = NonZeroU32::new(self.size_info.height() as u32).unwrap();
            self.surface.resize(&self.context, width, height);
        }

        // Ensure we're modifying the correct OpenGL context.
        self.make_current();

        if renderer_update.clear_font_cache {
            self.reset_glyph_cache();
        }

        self.renderer.resize(&self.size_info);

        info!("Padding: {} x {}", self.size_info.padding_x(), self.size_info.padding_y());
        info!("Width: {}, Height: {}", self.size_info.width(), self.size_info.height());
    }

    /// Draw the screen.
    ///
    /// A reference to Term whose state is being drawn must be provided.
    ///
    /// This call may block if vsync is enabled.
    #[allow(clippy::too_many_arguments)]
    pub fn draw<T: EventListener>(
        &mut self,
        mut terminal: MutexGuard<'_, Term<T>>,
        scheduler: &mut Scheduler,
        message_buffer: &MessageBuffer,
        config: &UiConfig,
        search_state: &mut SearchState,
        tab_titles: &[String],
        tab_ids: &[TabId],
        tab_ssh_active: &[bool],
        active_tab: usize,
        tab_bar: &mut TabBarState,
        settings: &mut SettingsState,
        command_palette: &mut crate::palette::CommandPaletteState,
        active_split: Option<&crate::panes::TabSplit>,
    ) {
        // Collect renderable content before the terminal is dropped.
        let mut content = RenderableContent::new(config, self, &terminal, search_state);
        let mut grid_cells = Vec::new();
        for cell in &mut content {
            grid_cells.push(cell);
        }
        let selection_range = content.selection_range();
        let foreground_color = content.color(NamedColor::Foreground as usize);
        let background_color = content.color(NamedColor::Background as usize);
        let display_offset = content.display_offset();
        let cursor = content.cursor();

        let cursor_point = terminal.grid().cursor.point;
        let total_lines = terminal.grid().total_lines();
        let metrics = self.glyph_cache.font_metrics();
        let size_info = self.size_info;

        let vi_mode = terminal.mode().contains(TermMode::VI);
        let vi_cursor_point = if vi_mode { Some(terminal.vi_mode_cursor.point) } else { None };

        // Add damage from the terminal.
        match terminal.damage() {
            TermDamage::Full => self.damage_tracker.frame().mark_fully_damaged(),
            TermDamage::Partial(damaged_lines) => {
                for damage in damaged_lines {
                    self.damage_tracker.frame().damage_line(damage);
                }
            },
        }
        terminal.reset_damage();

        // Drop terminal as early as possible to free lock.
        drop(terminal);

        // Invalidate highlighted hints if grid has changed.
        self.validate_hint_highlights(display_offset);

        // Add damage from alacritty's UI elements overlapping terminal.

        let requires_full_damage = self.visual_bell.intensity() != 0.
            || self.hint_state.active()
            || search_state.regex().is_some();
        if requires_full_damage {
            self.damage_tracker.frame().mark_fully_damaged();
            self.damage_tracker.next_frame().mark_fully_damaged();
        }

        let vi_cursor_viewport_point =
            vi_cursor_point.and_then(|cursor| term::point_to_viewport(display_offset, cursor));
        self.damage_tracker.damage_vi_cursor(vi_cursor_viewport_point);
        self.damage_tracker.damage_selection(selection_range, display_offset);

        // Make sure this window's OpenGL context is active.
        self.make_current();

        self.renderer.clear(background_color, config.window_opacity());
        let mut lines = RenderLines::new();

        // Optimize loop hint comparator.
        let has_highlighted_hint =
            self.highlighted_hint.is_some() || self.vi_highlighted_hint.is_some();

        // Draw grid.
        {
            let _sampler = self.meter.sampler();

            // Ensure macOS hasn't reset our viewport.
            #[cfg(target_os = "macos")]
            self.renderer.set_viewport(&size_info);

            let glyph_cache = &mut self.glyph_cache;
            let highlighted_hint = &self.highlighted_hint;
            let vi_highlighted_hint = &self.vi_highlighted_hint;
            let damage_tracker = &mut self.damage_tracker;

            let cells = grid_cells.into_iter().map(|mut cell| {
                // Underline hints hovered by mouse or vi mode cursor.
                if has_highlighted_hint {
                    let point = term::viewport_to_point(display_offset, cell.point);
                    let hyperlink = cell.extra.as_ref().and_then(|extra| extra.hyperlink.as_ref());

                    let should_highlight = |hint: &Option<HintMatch>| {
                        hint.as_ref().is_some_and(|hint| hint.should_highlight(point, hyperlink))
                    };
                    if should_highlight(highlighted_hint) || should_highlight(vi_highlighted_hint) {
                        damage_tracker.frame().damage_point(cell.point);
                        cell.flags.insert(Flags::UNDERLINE);
                    }
                }

                // Update underline/strikeout.
                lines.update(&cell);

                cell
            });
            self.renderer.draw_cells(&size_info, glyph_cache, cells);
        }

        let mut rects = lines.rects(&metrics, &size_info);

        if let Some(vi_cursor_point) = vi_cursor_point {
            // Indicate vi mode by showing the cursor's position in the top right corner.
            let line = (-vi_cursor_point.line.0 + size_info.bottommost_line().0) as usize;
            let obstructed_column = Some(vi_cursor_point)
                .filter(|point| point.line == -(display_offset as i32))
                .map(|point| point.column);
            self.draw_line_indicator(config, total_lines, obstructed_column, line);
        } else if search_state.regex().is_some() {
            // Show current display offset in vi-less search to indicate match position.
            self.draw_line_indicator(config, total_lines, None, display_offset);
        };

        // Draw cursor.
        rects.extend(cursor.rects(&size_info, config.cursor.thickness()));

        // Push visual bell after url/underline/strikeout rects.
        let visual_bell_intensity = self.visual_bell.intensity();
        if visual_bell_intensity != 0. {
            let visual_bell_rect = RenderRect::new(
                0.,
                0.,
                size_info.width(),
                size_info.height(),
                config.bell.color,
                visual_bell_intensity as f32,
            );
            rects.push(visual_bell_rect);
        }

        // Handle IME positioning and search bar rendering.
        let ime_position = match search_state.regex() {
            Some(regex) => {
                let search_label = match search_state.direction() {
                    Direction::Right => FORWARD_SEARCH_LABEL,
                    Direction::Left => BACKWARD_SEARCH_LABEL,
                };

                let search_text = Self::format_search(regex, search_label, size_info.columns());

                // Render the search bar.
                self.draw_search(config, &search_text);

                // Draw search bar cursor.
                let line = size_info.screen_lines();
                let column = Column(search_text.chars().count() - 1);

                // Add cursor to search bar if IME is not active.
                if self.ime.preedit().is_none() {
                    let fg = config.colors.footer_bar_foreground();
                    let shape = CursorShape::Underline;
                    let cursor_width = NonZeroU32::new(1).unwrap();
                    let cursor =
                        RenderableCursor::new(Point::new(line, column), shape, fg, cursor_width);
                    rects.extend(cursor.rects(&size_info, config.cursor.thickness()));
                }

                Some(Point::new(line, column))
            },
            None => {
                let num_lines = self.size_info.screen_lines();
                match vi_cursor_viewport_point {
                    None => term::point_to_viewport(display_offset, cursor_point)
                        .filter(|point| point.line < num_lines),
                    point => point,
                }
            },
        };

        // Handle IME.
        if self.ime.is_enabled() {
            if let Some(point) = ime_position {
                let (fg, bg) = if search_state.regex().is_some() {
                    (config.colors.footer_bar_foreground(), config.colors.footer_bar_background())
                } else {
                    (foreground_color, background_color)
                };

                self.draw_ime_preview(point, fg, bg, &mut rects, config);
            }
        }

        if let Some(message) = message_buffer.message() {
            let search_offset = usize::from(search_state.regex().is_some());
            let text = message.text(&size_info);

            // Create a new rectangle for the background.
            let start_line = size_info.screen_lines() + search_offset;
            let y = size_info.cell_height().mul_add(start_line as f32, size_info.padding_top());

            let bg = match message.ty() {
                MessageType::Error => config.colors.normal.red,
                MessageType::Warning => config.colors.normal.yellow,
                MessageType::Info => config.colors.normal.blue,
            };

            let x = 0;
            let width = size_info.width() as i32;
            let height = (size_info.height() - y) as i32;
            let message_bar_rect =
                RenderRect::new(x as f32, y, width as f32, height as f32, bg, 1.);

            // Push message_bar in the end, so it'll be above all other content.
            rects.push(message_bar_rect);

            // Always damage message bar, since it could have messages of the same size in it.
            self.damage_tracker.frame().add_viewport_rect(&size_info, x, y as i32, width, height);

            // Draw rectangles.
            self.renderer.draw_rects(&size_info, &metrics, rects);

            // Relay messages to the user.
            let glyph_cache = &mut self.glyph_cache;
            let fg = config.colors.primary.background;
            for (i, message_text) in text.iter().enumerate() {
                let point = Point::new(start_line + i, Column(0));
                self.renderer.draw_string(
                    point,
                    fg,
                    bg,
                    message_text.chars(),
                    &size_info,
                    glyph_cache,
                );
            }
        } else {
            // Draw rectangles.
            self.renderer.draw_rects(&size_info, &metrics, rects);
        }

        self.draw_render_timer(config);

        // Draw hyperlink uri preview.
        if has_highlighted_hint {
            let cursor_point = vi_cursor_point.or(Some(cursor_point));
            self.draw_hyperlink_preview(config, cursor_point, display_offset);
        }

        if let Some(split) = active_split {
            if !split.zoomed {
                if let Some(layout) = crate::panes::SplitLayout::compute_with_ratio(
                    &size_info,
                    split.direction,
                    split.ratio,
                ) {
                    self.damage_tracker.frame().mark_fully_damaged();
                    self.damage_tracker.next_frame().mark_fully_damaged();
                    self.draw_split_pane(config, &metrics, split, &layout);
                }
            }
        }

        if size_info.top_inset() > 0.0 {
            self.draw_tab_bar(
                config,
                &metrics,
                tab_titles,
                tab_ids,
                tab_ssh_active,
                active_tab,
                tab_bar,
                settings.open,
            );
            if tab_bar.profile_menu.open && !settings.open {
                self.damage_tracker.frame().mark_fully_damaged();
                self.damage_tracker.next_frame().mark_fully_damaged();
                self.draw_profile_menu(config, &metrics, tab_bar);
            }
        } else {
            tab_bar.layout = TabBarLayout::default();
            tab_bar.hovered = None;
            if tab_bar.profile_menu.open {
                tab_bar.profile_menu.close();
            }
        }

        if settings.open {
            self.damage_tracker.frame().mark_fully_damaged();
            self.damage_tracker.next_frame().mark_fully_damaged();
            self.draw_settings_overlay(config, &metrics, settings);
        }

        if command_palette.open {
            self.damage_tracker.frame().mark_fully_damaged();
            self.damage_tracker.next_frame().mark_fully_damaged();
            self.draw_command_palette(config, &metrics, command_palette);
        }

        // Notify winit that we're about to present.
        self.window.pre_present_notify();

        // Highlight damage for debugging.
        if self.damage_tracker.debug {
            let damage = self.damage_tracker.shape_frame_damage(self.size_info.into());
            let mut rects = Vec::with_capacity(damage.len());
            self.highlight_damage(&mut rects);
            self.renderer.draw_rects(&self.size_info, &metrics, rects);
        }

        // Clearing debug highlights from the previous frame requires full redraw.
        self.swap_buffers();

        if matches!(self.raw_window_handle, RawWindowHandle::Xcb(_) | RawWindowHandle::Xlib(_)) {
            // On X11 `swap_buffers` does not block for vsync. However the next OpenGl command
            // will block to synchronize (this is `glClear` in Alacritty), which causes a
            // permanent one frame delay.
            self.renderer.finish();
        }

        // XXX: Request the new frame after swapping buffers, so the
        // time to finish OpenGL operations is accounted for in the timeout.
        if !matches!(self.raw_window_handle, RawWindowHandle::Wayland(_)) {
            self.request_frame(scheduler);
        }

        self.damage_tracker.swap_damage();
    }

    /// Render the secondary split pane and divider bar inside the active tab.
    fn draw_split_pane(
        &mut self,
        config: &UiConfig,
        metrics: &crossfont::Metrics,
        split: &crate::panes::TabSplit,
        layout: &crate::panes::SplitLayout,
    ) {
        use alacritty_terminal::grid::Dimensions;
        use alacritty_terminal::index::{Column, Line};
        use alacritty_terminal::vte::ansi::{Color, NamedColor};

        let size_info = self.size_info;
        let colors = TabBarColors::from_palette(
            config.colors.primary.background,
            config.colors.primary.foreground,
            config.colors.normal.blue,
        );

        let resolve_color = |color: Color, default: Rgb| -> Rgb {
            match color {
                Color::Spec(rgb) => Rgb(rgb),
                Color::Named(named) => match named {
                    NamedColor::Foreground | NamedColor::BrightForeground => {
                        config.colors.primary.foreground
                    },
                    NamedColor::Background => config.colors.primary.background,
                    NamedColor::Black => config.colors.normal.black,
                    NamedColor::Red => config.colors.normal.red,
                    NamedColor::Green => config.colors.normal.green,
                    NamedColor::Yellow => config.colors.normal.yellow,
                    NamedColor::Blue => config.colors.normal.blue,
                    NamedColor::Magenta => config.colors.normal.magenta,
                    NamedColor::Cyan => config.colors.normal.cyan,
                    NamedColor::White => config.colors.normal.white,
                    NamedColor::BrightBlack => config.colors.bright.black,
                    NamedColor::BrightRed => config.colors.bright.red,
                    NamedColor::BrightGreen => config.colors.bright.green,
                    NamedColor::BrightYellow => config.colors.bright.yellow,
                    NamedColor::BrightBlue => config.colors.bright.blue,
                    NamedColor::BrightMagenta => config.colors.bright.magenta,
                    NamedColor::BrightCyan => config.colors.bright.cyan,
                    NamedColor::BrightWhite => config.colors.bright.white,
                    _ => default,
                },
                Color::Indexed(idx) => self.colors[idx as usize],
            }
        };

        let default_bg = config.colors.primary.background;
        let default_fg = config.colors.primary.foreground;
        let cell_w = size_info.cell_width();
        let cell_h = size_info.cell_height();

        let term = split.secondary.terminal.lock();
        let grid = term.grid();
        let rows = grid.screen_lines().min(layout.secondary_dims.screen_lines);
        let cols = grid.columns().min(layout.secondary_dims.columns);
        let display_offset = grid.display_offset() as i32;
        let cursor_point = grid.cursor.point;

        let mut rects = Vec::with_capacity(rows * 2 + 6);
        // Clear secondary pane background.
        rects.push(RenderRect::new(
            layout.secondary_rect.x,
            layout.secondary_rect.y,
            layout.secondary_rect.width,
            layout.secondary_rect.height,
            default_bg,
            1.0,
        ));
        // Draw divider bar.
        rects.push(RenderRect::new(
            layout.divider_rect.x,
            layout.divider_rect.y,
            layout.divider_rect.width,
            layout.divider_rect.height,
            colors.separator,
            1.0,
        ));
        // Subtle 2px top accent bar over whichever pane currently has focus.
        let focus_rect =
            if split.active_secondary { layout.secondary_rect } else { layout.primary_rect };
        rects.push(RenderRect::new(
            focus_rect.x,
            focus_rect.y,
            focus_rect.width,
            2.0,
            colors.accent,
            0.85,
        ));

        // Collect per-cell non-default backgrounds and text runs.
        let mut row_runs: Vec<(f32, f32, f32, Rgb, Rgb, String)> = Vec::new();
        for row in 0..rows {
            let line = Line(row as i32 - display_offset);
            let y = layout.secondary_rect.y + row as f32 * cell_h;

            let mut run_start_col = 0usize;
            let mut run_fg = default_fg;
            let mut run_bg = default_bg;
            let mut run_text = String::new();

            for col in 0..cols {
                let cell = &grid[line][Column(col)];
                let fg = resolve_color(cell.fg, default_fg);
                let bg = resolve_color(cell.bg, default_bg);
                if bg != default_bg {
                    rects.push(RenderRect::new(
                        layout.secondary_rect.x + col as f32 * cell_w,
                        y,
                        cell_w,
                        cell_h,
                        bg,
                        1.0,
                    ));
                }

                if cell.c == ' ' && run_text.is_empty() {
                    continue;
                }

                if run_text.is_empty() {
                    run_start_col = col;
                    run_fg = fg;
                    run_bg = bg;
                    run_text.push(cell.c);
                } else if fg == run_fg && bg == run_bg {
                    run_text.push(cell.c);
                } else {
                    let trimmed = run_text.trim_end();
                    if !trimmed.is_empty() {
                        row_runs.push((
                            layout.secondary_rect.x + run_start_col as f32 * cell_w,
                            y,
                            (cols - run_start_col) as f32 * cell_w,
                            run_fg,
                            run_bg,
                            trimmed.to_owned(),
                        ));
                    }
                    run_text.clear();
                    if cell.c != ' ' {
                        run_start_col = col;
                        run_fg = fg;
                        run_bg = bg;
                        run_text.push(cell.c);
                    }
                }
            }

            let trimmed = run_text.trim_end();
            if !trimmed.is_empty() {
                row_runs.push((
                    layout.secondary_rect.x + run_start_col as f32 * cell_w,
                    y,
                    (cols - run_start_col) as f32 * cell_w,
                    run_fg,
                    run_bg,
                    trimmed.to_owned(),
                ));
            }
        }

        // Draw cursor block in the secondary pane when inside bounds and not scrolled back.
        let cursor_row = cursor_point.line.0 + display_offset;
        let cursor_col = cursor_point.column.0;
        if display_offset == 0
            && cursor_row >= 0
            && (cursor_row as usize) < rows
            && cursor_col < cols
        {
            let cx = layout.secondary_rect.x + cursor_col as f32 * cell_w;
            let cy = layout.secondary_rect.y + cursor_row as f32 * cell_h;
            let cursor_alpha = if split.active_secondary { 0.85 } else { 0.25 };
            rects.push(RenderRect::new(cx, cy, cell_w, cell_h, default_fg, cursor_alpha));
        }

        drop(term);

        self.renderer.draw_rects(&size_info, metrics, rects);
        for (x, y, max_w, fg, bg, text) in row_runs {
            self.renderer.draw_string_at_pixel(
                x,
                y,
                max_w,
                fg,
                bg,
                &text,
                &size_info,
                &mut self.glyph_cache,
            );
        }
    }

    /// Render the GPU Command Palette / Quick Switcher modal (`Ctrl+Shift+P`).
    fn draw_command_palette(
        &mut self,
        config: &UiConfig,
        metrics: &crossfont::Metrics,
        palette: &mut crate::palette::CommandPaletteState,
    ) {
        let size_info = self.size_info;
        let scale = self.window.scale_factor as f32;
        let colors = TabBarColors::from_palette(
            config.colors.primary.background,
            config.colors.primary.foreground,
            config.colors.normal.blue,
        );

        let panel_w = (540.0 * scale).min((size_info.width() - 32.0 * scale).max(200.0));
        let panel_x = ((size_info.width() - panel_w) / 2.0).floor().max(8.0);
        let panel_y = (size_info.top_inset() + 36.0 * scale).floor();
        let pad = (12.0 * scale).round();
        let input_h = (size_info.cell_height() + 14.0 * scale).round();
        let row_h = (size_info.cell_height() + 10.0 * scale).round();

        let visible = palette.visible_items();
        let list_rows = visible.len().max(1);
        let panel_h = (pad + input_h + pad * 0.5 + row_h * list_rows as f32 + pad)
            .min((size_info.height() - panel_y - 16.0 * scale).max(input_h + pad * 2.0));

        let panel_bg = blend_rgb(colors.bar_bg, colors.active_tab_bg, 0.55);
        let input_bg = colors.bar_bg;
        let selected_bg = blend_rgb(panel_bg, colors.accent, 0.24);
        let border_w = (1.0 * scale).round().max(1.0);

        let mut rects = Vec::with_capacity(list_rows + 8);
        // Subtle dim backdrop.
        rects.push(RenderRect::new(
            0.0,
            size_info.top_inset(),
            size_info.width(),
            (size_info.height() - size_info.top_inset()).max(0.0),
            Rgb::new(0, 0, 0),
            0.35,
        ));
        // Card body & outline.
        let panel_rect = TabBarRect::new(panel_x, panel_y, panel_w, panel_h);
        let mut row_rects = Vec::with_capacity(visible.len());
        rects.push(RenderRect::new(panel_x, panel_y, panel_w, panel_h, panel_bg, 1.0));
        push_rect_outline(&mut rects, panel_rect, border_w, colors.separator);

        // Search input box.
        let input_rect = TabBarRect::new(panel_x + pad, panel_y + pad, panel_w - pad * 2.0, input_h);
        rects.push(RenderRect::new(
            input_rect.x,
            input_rect.y,
            input_rect.width,
            input_rect.height,
            input_bg,
            1.0,
        ));
        push_rect_outline(&mut rects, input_rect, border_w, colors.accent);

        // Record row hit-test rects & highlight selected row.
        let list_start_y = input_rect.y + input_rect.height + (pad * 0.5).floor();
        for (vis_idx, (filtered_pos, _)) in visible.iter().enumerate() {
            let row_y = list_start_y + vis_idx as f32 * row_h;
            if row_y + row_h <= panel_y + panel_h {
                let row_rect = TabBarRect::new(panel_x + pad, row_y, panel_w - pad * 2.0, row_h);
                row_rects.push((*filtered_pos, row_rect));
                if *filtered_pos == palette.selected {
                    rects.push(RenderRect::new(
                        row_rect.x,
                        row_rect.y,
                        row_rect.width,
                        row_rect.height,
                        selected_bg,
                        1.0,
                    ));
                }
            }
        }

        self.renderer.draw_rects(&size_info, metrics, rects);

        // Render search prompt text.
        let prompt = if palette.query.is_empty() {
            "> Type a command, tab, theme, or font...".to_string()
        } else {
            format!("> {}_", palette.query)
        };
        let prompt_fg = if palette.query.is_empty() { colors.inactive_fg } else { colors.active_fg };
        let prompt_y = input_rect.y + ((input_h - size_info.cell_height()) / 2.0).floor().max(0.0);
        let text_pad = (8.0 * scale).round();
        let prompt_w = (input_rect.width - text_pad * 2.0).max(0.0);
        self.renderer.draw_string_at_pixel(
            input_rect.x + text_pad,
            prompt_y,
            prompt_w,
            prompt_fg,
            input_bg,
            &prompt,
            &size_info,
            &mut self.glyph_cache,
        );

        // Render filtered items.
        if visible.is_empty() {
            let row_y = list_start_y + ((row_h - size_info.cell_height()) / 2.0).floor().max(0.0);
            self.renderer.draw_string_at_pixel(
                panel_x + pad + text_pad,
                row_y,
                prompt_w,
                colors.inactive_fg,
                panel_bg,
                "No matching commands",
                &size_info,
                &mut self.glyph_cache,
            );
        } else {
            for (vis_idx, (filtered_pos, item)) in visible.iter().enumerate() {
                let row_top = list_start_y + vis_idx as f32 * row_h;
                if row_top + row_h > panel_y + panel_h {
                    break;
                }
                let is_selected = *filtered_pos == palette.selected;
                let row_bg = if is_selected { selected_bg } else { panel_bg };
                let fg = if is_selected { colors.active_fg } else { colors.inactive_fg };
                let text_y = row_top + ((row_h - size_info.cell_height()) / 2.0).floor().max(0.0);
                let label_text = match item.shortcut {
                    Some(sc) => format!("[{}] {}  ({})", item.category, item.label, sc),
                    None => format!("[{}] {}", item.category, item.label),
                };
                self.renderer.draw_string_at_pixel(
                    panel_x + pad + text_pad,
                    text_y,
                    prompt_w,
                    fg,
                    row_bg,
                    &label_text,
                    &size_info,
                    &mut self.glyph_cache,
                );
            }
        }

        palette.panel_rect = panel_rect;
        palette.row_rects = row_rects;
    }

    /// Render the GPU top tab bar (backgrounds, active accent, titles, and Lucide icons).
    #[allow(clippy::too_many_arguments)]
    fn draw_tab_bar(
        &mut self,
        config: &UiConfig,
        metrics: &crossfont::Metrics,
        tab_titles: &[String],
        tab_ids: &[TabId],
        tab_ssh_active: &[bool],
        active_tab: usize,
        tab_bar: &mut TabBarState,
        settings_open: bool,
    ) {
        let size_info = self.size_info;
        let scale_factor = self.window.scale_factor as f32;
        self.renderer.ensure_icon_scale(scale_factor);

        tab_bar.layout = TabBarLayout::compute(
            size_info.width(),
            size_info.top_inset(),
            size_info.cell_width(),
            scale_factor,
            tab_titles.len(),
            active_tab,
            tab_bar.hovered,
            tab_bar.scroll_offset,
        );
        tab_bar.scroll_offset = tab_bar.layout.scroll_offset;

        let colors = TabBarColors::from_palette(
            config.colors.primary.background,
            config.colors.primary.foreground,
            config.colors.normal.blue,
        );
        let drag_bg = blend_rgb(colors.active_tab_bg, colors.accent, 0.16);
        let rename_fill = blend_rgb(colors.active_tab_bg, colors.accent, 0.10);

        let dragging_index = tab_bar.drag.filter(|drag| drag.active).map(|drag| drag.from_index);
        let renaming_index = tab_bar
            .rename
            .as_ref()
            .and_then(|rename| tab_ids.iter().position(|&id| id == rename.tab_id));

        let mut bar_rects = Vec::with_capacity(tab_bar.layout.tabs.len() * 4 + 12);
        if let Some(bar_rect) = tab_bar.layout.bar_rect {
            bar_rects.push(RenderRect::new(
                bar_rect.x,
                bar_rect.y,
                bar_rect.width,
                bar_rect.height,
                colors.bar_bg,
                1.0,
            ));
        }

        let accent_height = (2.0 * scale_factor).round().max(1.0);
        let border_w = (1.0 * scale_factor).round().max(1.0);
        let divider_pad = (6.0 * scale_factor).round();

        let slot_bg = |slot_index: usize| {
            if dragging_index == Some(slot_index) {
                drag_bg
            } else if slot_index == active_tab {
                colors.active_tab_bg
            } else if tab_bar.hovered.is_some_and(|hit| hit.targets_tab(slot_index)) {
                colors.hover_tab_bg
            } else {
                colors.bar_bg
            }
        };

        let ssh_dot_size = (6.0 * scale_factor).round().max(4.0);
        let ssh_dot_stride = ssh_dot_size + (6.0 * scale_factor).round();

        for (pos, slot) in tab_bar.layout.tabs.iter().enumerate() {
            let is_active = slot.index == active_tab;
            let is_dragging = dragging_index == Some(slot.index);
            let is_renaming = renaming_index == Some(slot.index);
            let is_hovered = tab_bar.hovered.is_some_and(|hit| hit.targets_tab(slot.index));
            let is_ssh_active = tab_ssh_active.get(slot.index).copied().unwrap_or(false);
            let tab_bg = slot_bg(slot.index);

            if tab_bg != colors.bar_bg {
                bar_rects.push(RenderRect::new(
                    slot.tab_rect.x,
                    slot.tab_rect.y,
                    slot.tab_rect.width,
                    slot.tab_rect.height,
                    tab_bg,
                    1.0,
                ));
            }

            if is_dragging {
                let bar_h = accent_height.min(slot.tab_rect.height);
                bar_rects.push(RenderRect::new(
                    slot.tab_rect.x,
                    slot.tab_rect.y,
                    slot.tab_rect.width,
                    bar_h,
                    colors.accent,
                    1.0,
                ));
                bar_rects.push(RenderRect::new(
                    slot.tab_rect.x,
                    (slot.tab_rect.y + slot.tab_rect.height - bar_h).max(slot.tab_rect.y),
                    slot.tab_rect.width,
                    bar_h,
                    colors.accent,
                    1.0,
                ));
            } else if is_active {
                bar_rects.push(RenderRect::new(
                    slot.tab_rect.x,
                    0.0,
                    slot.tab_rect.width,
                    accent_height.min(slot.tab_rect.height),
                    colors.accent,
                    1.0,
                ));
            }

            if is_renaming
                && let Some(box_rect) =
                    tab_rename_box_rect(slot, size_info.cell_height(), scale_factor)
            {
                bar_rects.push(RenderRect::new(
                    box_rect.x,
                    box_rect.y,
                    box_rect.width,
                    box_rect.height,
                    rename_fill,
                    1.0,
                ));
                push_rect_outline(&mut bar_rects, box_rect, border_w, colors.accent);
            }

            if is_ssh_active && !is_renaming && slot.title_width > ssh_dot_stride {
                let dot_y = ((slot.tab_rect.height - ssh_dot_size) / 2.0).floor().max(0.0);
                bar_rects.push(RenderRect::new(
                    slot.title_x,
                    dot_y,
                    ssh_dot_size,
                    ssh_dot_size,
                    config.colors.normal.green,
                    1.0,
                ));
            }

            if tab_bar.hovered == Some(TabBarHit::CloseTab(slot.index))
                && let Some(close_rect) = slot.close_rect
            {
                bar_rects.push(RenderRect::new(
                    close_rect.x,
                    close_rect.y,
                    close_rect.width,
                    close_rect.height,
                    colors.close_hover_bg,
                    1.0,
                ));
            }

            // Subtle 1px divider between adjacent inactive, unhovered tabs.
            if pos + 1 < tab_bar.layout.tabs.len() {
                let next_index = tab_bar.layout.tabs[pos + 1].index;
                let next_active = next_index == active_tab;
                let next_dragging = dragging_index == Some(next_index);
                let next_hovered = tab_bar.hovered.is_some_and(|hit| hit.targets_tab(next_index));
                if !is_active
                    && !is_dragging
                    && !is_hovered
                    && !next_active
                    && !next_dragging
                    && !next_hovered
                {
                    let div_height = (slot.tab_rect.height - divider_pad * 2.0).max(1.0);
                    let div_y = ((slot.tab_rect.height - div_height) / 2.0).floor();
                    bar_rects.push(RenderRect::new(
                        (slot.tab_rect.x + slot.tab_rect.width - 1.0).max(slot.tab_rect.x),
                        div_y,
                        1.0,
                        div_height,
                        colors.separator,
                        1.0,
                    ));
                }
            }
        }

        if tab_bar.layout.can_scroll_left
            && tab_bar.hovered == Some(TabBarHit::ScrollLeft)
            && let Some(scroll_left_rect) = tab_bar.layout.scroll_left_rect
        {
            bar_rects.push(RenderRect::new(
                scroll_left_rect.x,
                scroll_left_rect.y,
                scroll_left_rect.width,
                scroll_left_rect.height,
                colors.hover_tab_bg,
                1.0,
            ));
        }

        if tab_bar.layout.can_scroll_right
            && tab_bar.hovered == Some(TabBarHit::ScrollRight)
            && let Some(scroll_right_rect) = tab_bar.layout.scroll_right_rect
        {
            bar_rects.push(RenderRect::new(
                scroll_right_rect.x,
                scroll_right_rect.y,
                scroll_right_rect.width,
                scroll_right_rect.height,
                colors.hover_tab_bg,
                1.0,
            ));
        }

        if tab_bar.hovered == Some(TabBarHit::NewTab)
            && let Some(new_tab_rect) = tab_bar.layout.new_tab_rect
        {
            bar_rects.push(RenderRect::new(
                new_tab_rect.x,
                new_tab_rect.y,
                new_tab_rect.width,
                new_tab_rect.height,
                colors.hover_tab_bg,
                1.0,
            ));
        }

        if let Some(profile_rect) = tab_bar.layout.profile_btn_rect {
            let profile_open = tab_bar.profile_menu.open && !settings_open;
            let profile_hovered = tab_bar.hovered == Some(TabBarHit::ProfileDropdown);
            if profile_open {
                bar_rects.push(RenderRect::new(
                    profile_rect.x,
                    profile_rect.y,
                    profile_rect.width,
                    profile_rect.height,
                    colors.active_tab_bg,
                    1.0,
                ));
            } else if profile_hovered {
                bar_rects.push(RenderRect::new(
                    profile_rect.x,
                    profile_rect.y,
                    profile_rect.width,
                    profile_rect.height,
                    colors.hover_tab_bg,
                    1.0,
                ));
            }
        }

        if let Some(settings_rect) = tab_bar.layout.settings_rect {
            let settings_hovered = tab_bar.hovered == Some(TabBarHit::Settings);
            if settings_open {
                bar_rects.push(RenderRect::new(
                    settings_rect.x,
                    settings_rect.y,
                    settings_rect.width,
                    settings_rect.height,
                    colors.active_tab_bg,
                    1.0,
                ));
            } else if settings_hovered {
                bar_rects.push(RenderRect::new(
                    settings_rect.x,
                    settings_rect.y,
                    settings_rect.width,
                    settings_rect.height,
                    colors.hover_tab_bg,
                    1.0,
                ));
            }
        }

        if let Some(separator_rect) = tab_bar.layout.separator_rect {
            bar_rects.push(RenderRect::new(
                separator_rect.x,
                separator_rect.y,
                separator_rect.width,
                separator_rect.height,
                colors.separator,
                1.0,
            ));
        }

        self.renderer.draw_rects(&size_info, metrics, bar_rects);

        let title_y = ((size_info.top_inset() - 1.0 - size_info.cell_height()) / 2.0)
            .floor()
            .max(0.0);
        let mut drew_text = false;
        let mut rename_cursor_rect = None;

        for slot in &tab_bar.layout.tabs {
            if renaming_index == Some(slot.index)
                && let Some(rename) = tab_bar.rename.as_ref()
            {
                let cursor_w = (2.0 * scale_factor).round().max(1.0);
                let text_avail_w = (slot.title_width - cursor_w - 1.0).max(0.0);
                let max_edit_chars = if size_info.cell_width() > 0.0 {
                    (text_avail_w / size_info.cell_width()).floor() as usize
                } else {
                    0
                };
                let visible_text = tail_clip_chars(&rename.buffer, max_edit_chars);
                let visible_chars = visible_text.chars().count();
                if !visible_text.is_empty() && text_avail_w > 0.0 {
                    self.renderer.draw_string_at_pixel(
                        slot.title_x,
                        title_y,
                        text_avail_w,
                        colors.active_fg,
                        rename_fill,
                        &visible_text,
                        &size_info,
                        &mut self.glyph_cache,
                    );
                    drew_text = true;
                }

                if slot.title_width >= cursor_w {
                    let max_cursor_x = (slot.title_x + slot.title_width - cursor_w).max(slot.title_x);
                    let cursor_x = (slot.title_x + visible_chars as f32 * size_info.cell_width())
                        .min(max_cursor_x);
                    let cursor_h =
                        size_info.cell_height().min((slot.tab_rect.height - 4.0).max(1.0));
                    let cursor_y = ((slot.tab_rect.height - cursor_h) / 2.0).floor().max(0.0);
                    rename_cursor_rect = Some(RenderRect::new(
                        cursor_x,
                        cursor_y,
                        cursor_w,
                        cursor_h,
                        colors.accent,
                        1.0,
                    ));
                }
                continue;
            }

            let is_ssh_active = tab_ssh_active.get(slot.index).copied().unwrap_or(false);
            let (title_x, title_width, title_max_chars) =
                if is_ssh_active && slot.title_width > ssh_dot_stride {
                    let avail_w = (slot.title_width - ssh_dot_stride).max(0.0);
                    let max_chars = (avail_w / size_info.cell_width().max(1.0)).floor() as usize;
                    (slot.title_x + ssh_dot_stride, avail_w, max_chars)
                } else {
                    (slot.title_x, slot.title_width, slot.title_max_chars)
                };

            if title_max_chars == 0 {
                continue;
            }
            let Some(raw_title) = tab_titles.get(slot.index) else {
                continue;
            };
            if raw_title.is_empty() {
                continue;
            }
            let fg = if slot.index == active_tab || dragging_index == Some(slot.index) {
                colors.active_fg
            } else {
                colors.inactive_fg
            };
            let tab_bg = slot_bg(slot.index);

            let shortened: String = StrShortener::new(
                raw_title,
                title_max_chars,
                ShortenDirection::Right,
                Some(SHORTENER),
            )
            .collect();

            self.renderer.draw_string_at_pixel(
                title_x,
                title_y,
                title_width,
                fg,
                tab_bg,
                &shortened,
                &size_info,
                &mut self.glyph_cache,
            );
            drew_text = true;
        }
        if drew_text {
            self.renderer.resize(&size_info);
        }

        if let Some(cursor_rect) = rename_cursor_rect {
            self.renderer.draw_rects(&size_info, metrics, vec![cursor_rect]);
        }

        if let Some(left_icon_rect) = tab_bar.layout.scroll_left_icon_rect {
            let enabled = tab_bar.layout.can_scroll_left;
            let left_fg = if enabled { colors.active_fg } else { colors.inactive_fg };
            let alpha = if enabled { 1.0 } else { 0.35 };
            self.renderer.draw_icon(
                IconId::ChevronLeft,
                left_icon_rect.x,
                left_icon_rect.y,
                left_icon_rect.width,
                left_icon_rect.height,
                left_fg,
                alpha,
                &size_info,
            );
        }

        if let Some(right_icon_rect) = tab_bar.layout.scroll_right_icon_rect {
            let enabled = tab_bar.layout.can_scroll_right;
            let right_fg = if enabled { colors.active_fg } else { colors.inactive_fg };
            let alpha = if enabled { 1.0 } else { 0.35 };
            self.renderer.draw_icon(
                IconId::ChevronRight,
                right_icon_rect.x,
                right_icon_rect.y,
                right_icon_rect.width,
                right_icon_rect.height,
                right_fg,
                alpha,
                &size_info,
            );
        }

        for slot in &tab_bar.layout.tabs {
            let is_active = slot.index == active_tab || dragging_index == Some(slot.index);
            let fg = if is_active { colors.active_fg } else { colors.inactive_fg };
            if let Some(icon_rect) = slot.icon_rect {
                self.renderer.draw_icon(
                    IconId::Terminal,
                    icon_rect.x,
                    icon_rect.y,
                    icon_rect.width,
                    icon_rect.height,
                    fg,
                    1.0,
                    &size_info,
                );
            }
            if let Some(close_rect) = slot.close_icon_rect {
                let close_hovered = tab_bar.hovered == Some(TabBarHit::CloseTab(slot.index));
                let close_fg =
                    if close_hovered || is_active { colors.active_fg } else { colors.inactive_fg };
                self.renderer.draw_icon(
                    IconId::Close,
                    close_rect.x,
                    close_rect.y,
                    close_rect.width,
                    close_rect.height,
                    close_fg,
                    1.0,
                    &size_info,
                );
            }
        }

        if let Some(new_icon_rect) = tab_bar.layout.new_tab_icon_rect {
            let new_hovered = tab_bar.hovered == Some(TabBarHit::NewTab);
            let new_fg = if new_hovered { colors.active_fg } else { colors.inactive_fg };
            self.renderer.draw_icon(
                IconId::Plus,
                new_icon_rect.x,
                new_icon_rect.y,
                new_icon_rect.width,
                new_icon_rect.height,
                new_fg,
                1.0,
                &size_info,
            );
        }

        if let Some(profile_icon_rect) = tab_bar.layout.profile_icon_rect {
            let profile_open = tab_bar.profile_menu.open && !settings_open;
            let profile_hovered = tab_bar.hovered == Some(TabBarHit::ProfileDropdown);
            let profile_fg = if profile_open {
                colors.accent
            } else if profile_hovered {
                colors.active_fg
            } else {
                colors.inactive_fg
            };
            self.renderer.draw_icon(
                IconId::ChevronDown,
                profile_icon_rect.x,
                profile_icon_rect.y,
                profile_icon_rect.width,
                profile_icon_rect.height,
                profile_fg,
                1.0,
                &size_info,
            );
        }

        if let Some(settings_icon_rect) = tab_bar.layout.settings_icon_rect {
            let settings_hovered = tab_bar.hovered == Some(TabBarHit::Settings);
            let settings_fg = if settings_open {
                colors.accent
            } else if settings_hovered {
                colors.active_fg
            } else {
                colors.inactive_fg
            };
            self.renderer.draw_icon(
                IconId::Settings,
                settings_icon_rect.x,
                settings_icon_rect.y,
                settings_icon_rect.width,
                settings_icon_rect.height,
                settings_fg,
                1.0,
                &size_info,
            );
        }

        self.damage_tracker.frame().add_viewport_rect(
            &size_info,
            0,
            0,
            size_info.width() as i32,
            size_info.top_inset() as i32,
        );
    }

    /// Render the shell profile dropdown menu anchored under the tab bar.
    fn draw_profile_menu(
        &mut self,
        config: &UiConfig,
        metrics: &crossfont::Metrics,
        tab_bar: &mut TabBarState,
    ) {
        let size_info = self.size_info;
        let scale_factor = self.window.scale_factor as f32;
        self.renderer.ensure_icon_scale(scale_factor);

        let anchor_x = tab_bar
            .layout
            .new_tab_rect
            .or(tab_bar.layout.profile_btn_rect)
            .map_or(0.0, |rect| rect.x);

        let max_label_cols = tab_bar
            .profile_menu
            .options
            .iter()
            .map(|opt| unicode_width::UnicodeWidthStr::width(opt.label.as_str()))
            .max()
            .unwrap_or(0);

        tab_bar.profile_menu.layout = ProfileMenuLayout::compute(
            anchor_x,
            size_info.top_inset(),
            size_info.width(),
            size_info.height(),
            scale_factor,
            size_info.cell_width(),
            size_info.cell_height(),
            tab_bar.profile_menu.options.len(),
            max_label_cols,
        );

        let panel = tab_bar.profile_menu.layout.panel_rect;
        if panel.width <= 0.0 || panel.height <= 0.0 {
            return;
        }

        let colors = TabBarColors::from_palette(
            config.colors.primary.background,
            config.colors.primary.foreground,
            config.colors.normal.blue,
        );

        let rects = build_profile_menu_rects(
            &tab_bar.profile_menu,
            &colors,
            size_info.width(),
            size_info.height(),
            scale_factor,
        );
        self.renderer.draw_rects(&size_info, metrics, rects);

        let layout = tab_bar.profile_menu.layout.clone();
        let text_gap = (8.0 * scale_factor).round();
        let mut drew_text = false;
        for (idx, (&item_rect, &icon_rect)) in
            layout.items.iter().zip(&layout.item_icon_rects).enumerate()
        {
            let Some(option) = tab_bar.profile_menu.options.get(idx) else {
                continue;
            };
            let is_hovered = tab_bar.profile_menu.hovered == Some(idx);
            let row_bg = if is_hovered { colors.hover_tab_bg } else { colors.bar_bg };
            let text_x = icon_rect.x + icon_rect.width + text_gap;
            let text_w = (item_rect.x + item_rect.width - text_x - text_gap).max(0.0);
            if text_w > 0.0 {
                self.draw_overlay_text(
                    TabBarRect::new(text_x, item_rect.y, text_w, item_rect.height),
                    OverlayTextAlign::Left,
                    0.0,
                    colors.active_fg,
                    row_bg,
                    &option.label,
                );
                drew_text = true;
            }
        }

        if drew_text {
            self.renderer.resize(&size_info);
        }

        for (idx, &icon_rect) in layout.item_icon_rects.iter().enumerate() {
            if icon_rect.width <= 0.0 || icon_rect.height <= 0.0 {
                continue;
            }
            let is_hovered = tab_bar.profile_menu.hovered == Some(idx);
            let icon_fg = if is_hovered { colors.accent } else { colors.inactive_fg };
            self.renderer.draw_icon(
                IconId::Terminal,
                icon_rect.x,
                icon_rect.y,
                icon_rect.width,
                icon_rect.height,
                icon_fg,
                1.0,
                &size_info,
            );
        }
    }

    /// Render the GPU Settings modal overlay on top of the terminal and tab bar.
    fn draw_settings_overlay(
        &mut self,
        config: &UiConfig,
        metrics: &crossfont::Metrics,
        settings: &mut SettingsState,
    ) {
        let size_info = self.size_info;
        let scale_factor = self.window.scale_factor as f32;
        self.renderer.ensure_icon_scale(scale_factor);

        let rows = settings.rows_for_active_category();
        let row_kinds: Vec<SettingControlKind> = rows.iter().map(|row| row.kind).collect();
        settings.layout = SettingsLayout::compute(
            size_info.width(),
            size_info.height(),
            size_info.top_inset(),
            scale_factor,
            &row_kinds,
        );

        let colors = TabBarColors::from_palette(
            config.colors.primary.background,
            config.colors.primary.foreground,
            config.colors.normal.blue,
        );
        let palette = SettingsPalette::from_colors(&colors);

        let rects = build_settings_overlay_rects(settings, &rows, &palette, scale_factor);
        self.renderer.draw_rects(&size_info, metrics, rects);

        let layout = settings.layout.clone();
        if layout.panel_rect.width <= 0.0 || layout.panel_rect.height <= 0.0 {
            return;
        }

        // Split-pane header: left sidebar "Settings" title + right dynamic active pane title.
        self.draw_overlay_text(
            TabBarRect::new(
                layout.sidebar_title_x,
                layout.sidebar_header_rect.y,
                layout.sidebar_title_width,
                layout.sidebar_header_rect.height,
            ),
            OverlayTextAlign::Left,
            0.0,
            palette.active_fg,
            palette.sidebar_bg,
            "Settings",
        );
        self.draw_overlay_text(
            TabBarRect::new(
                layout.header_title_x,
                layout.header_rect.y,
                layout.header_title_width,
                layout.header_rect.height,
            ),
            OverlayTextAlign::Left,
            0.0,
            palette.active_fg,
            palette.panel_bg,
            settings.category.label(),
        );

        // Sidebar category labels (aligned to the right of each category's Lucide icon).
        let icon_label_gap = (8.0 * scale_factor).round();
        let cat_pad_right = (8.0 * scale_factor).round();
        for (&(category, cat_rect), &(_icon_cat, icon_rect)) in
            layout.category_rects.iter().zip(&layout.category_icon_rects)
        {
            let is_active = category == settings.category;
            let is_hovered = settings.hovered == Some(SettingsHit::Category(category));
            let cat_bg = if is_active {
                palette.active_sidebar_bg
            } else if is_hovered {
                palette.sidebar_hover_bg
            } else {
                palette.sidebar_bg
            };
            let cat_fg = if is_active {
                palette.active_sidebar_fg
            } else if is_hovered {
                palette.active_fg
            } else {
                palette.secondary_fg
            };
            let text_x = icon_rect.x + icon_rect.width + icon_label_gap;
            let text_rect = TabBarRect::new(
                text_x,
                cat_rect.y,
                (cat_rect.x + cat_rect.width - cat_pad_right - text_x).max(0.0),
                cat_rect.height,
            );
            self.draw_overlay_text(
                text_rect,
                OverlayTextAlign::Left,
                0.0,
                cat_fg,
                cat_bg,
                category.label(),
            );
        }

        // Setting rows: labels, values, and push buttons (switches and chevrons render graphically).
        let value_pad_x = (6.0 * scale_factor).round();
        for (row_view, row_layout) in rows.iter().zip(&layout.rows) {
            let is_selected = row_layout.index == settings.selected_row
                && row_view.kind != SettingControlKind::ReadOnly;
            let row_bg = if is_selected { palette.focus_bg } else { palette.card_bg };
            let label_rect = TabBarRect::new(
                row_layout.label_x,
                row_layout.row_rect.y,
                row_layout.label_width,
                row_layout.row_rect.height,
            );
            self.draw_overlay_text(
                label_rect,
                OverlayTextAlign::Left,
                0.0,
                palette.active_fg,
                row_bg,
                row_view.label,
            );

            match row_view.kind {
                SettingControlKind::Toggle { .. } => {},
                SettingControlKind::Action { button_label } => {
                    if row_layout.value_rect.width > 0.0 && !row_view.value.is_empty() {
                        self.draw_overlay_text(
                            row_layout.value_rect,
                            OverlayTextAlign::Left,
                            value_pad_x,
                            palette.secondary_fg,
                            row_bg,
                            &row_view.value,
                        );
                    }
                    if let Some(action_rect) = row_layout.action_rect {
                        let hovered =
                            settings.hovered == Some(SettingsHit::RowAction(row_layout.index));
                        let btn_bg =
                            if hovered { palette.control_hover_bg } else { palette.control_bg };
                        self.draw_overlay_text(
                            action_rect,
                            OverlayTextAlign::Center,
                            value_pad_x,
                            palette.active_fg,
                            btn_bg,
                            button_label,
                        );
                    }
                },
                SettingControlKind::ReadOnly => {
                    self.draw_overlay_text(
                        row_layout.value_rect,
                        OverlayTextAlign::Right,
                        value_pad_x,
                        palette.active_fg,
                        row_bg,
                        &row_view.value,
                    );
                },
                SettingControlKind::Stepper | SettingControlKind::Slider { .. } => {
                    let value_text_box = match row_layout.slider_track_rect {
                        Some(track_rect) => TabBarRect::new(
                            row_layout.value_rect.x,
                            row_layout.value_rect.y,
                            row_layout.value_rect.width,
                            (track_rect.y - row_layout.value_rect.y).max(0.0),
                        ),
                        None => row_layout.value_rect,
                    };
                    self.draw_overlay_text(
                        value_text_box,
                        OverlayTextAlign::Center,
                        value_pad_x,
                        palette.active_fg,
                        palette.control_bg,
                        &row_view.value,
                    );
                },
            }
        }

        // Footer status text & macOS action buttons.
        let status_entry = if let Some(msg) = settings.status_message.as_deref() {
            Some((msg, palette.active_fg))
        } else if settings.dirty {
            Some(("Unsaved changes", palette.secondary_fg))
        } else {
            None
        };
        if let Some((status, status_fg)) = status_entry {
            self.draw_overlay_text(
                TabBarRect::new(
                    layout.status_x,
                    layout.footer_rect.y,
                    layout.status_width,
                    layout.footer_rect.height,
                ),
                OverlayTextAlign::Left,
                0.0,
                status_fg,
                palette.panel_bg,
                status,
            );
        }

        let reset_bg = if settings.hovered == Some(SettingsHit::Reset) {
            palette.control_hover_bg
        } else {
            palette.control_bg
        };
        self.draw_overlay_text(
            layout.reset_rect,
            OverlayTextAlign::Center,
            value_pad_x,
            palette.active_fg,
            reset_bg,
            "Reset",
        );

        let cancel_bg = if settings.hovered == Some(SettingsHit::Cancel) {
            palette.control_hover_bg
        } else {
            palette.control_bg
        };
        self.draw_overlay_text(
            layout.cancel_rect,
            OverlayTextAlign::Center,
            value_pad_x,
            palette.active_fg,
            cancel_bg,
            "Cancel",
        );

        let save_hovered = settings.hovered == Some(SettingsHit::Save);
        let (save_bg, save_fg) = if settings.dirty {
            if save_hovered {
                (palette.save_hover_bg, palette.save_hover_fg)
            } else {
                (palette.save_bg, palette.save_fg)
            }
        } else if save_hovered {
            (palette.control_hover_bg, palette.active_fg)
        } else {
            (palette.control_bg, palette.secondary_fg)
        };
        self.draw_overlay_text(
            layout.save_rect,
            OverlayTextAlign::Center,
            value_pad_x,
            save_fg,
            save_bg,
            "Save",
        );

        // Restore terminal viewport and projection matrix after pixel-positioned text draws.
        self.renderer.resize(&size_info);

        // Header icons (Settings gear & Close X).
        let header_icon = layout.header_icon_rect;
        if header_icon.width > 0.0 && header_icon.height > 0.0 {
            self.renderer.draw_icon(
                IconId::Settings,
                header_icon.x,
                header_icon.y,
                header_icon.width,
                header_icon.height,
                palette.accent,
                1.0,
                &size_info,
            );
        }

        let close_icon = layout.close_icon_rect;
        if close_icon.width > 0.0 && close_icon.height > 0.0 {
            let close_fg = if settings.hovered == Some(SettingsHit::Close) {
                palette.active_fg
            } else {
                palette.secondary_fg
            };
            self.renderer.draw_icon(
                IconId::Close,
                close_icon.x,
                close_icon.y,
                close_icon.width,
                close_icon.height,
                close_fg,
                1.0,
                &size_info,
            );
        }

        // Sidebar category Lucide icons (accent color by default, contrasting color on active pill).
        for &(category, icon_rect) in &layout.category_icon_rects {
            if icon_rect.width <= 0.0 || icon_rect.height <= 0.0 {
                continue;
            }
            let icon_fg = if category == settings.category {
                palette.active_sidebar_fg
            } else {
                palette.accent
            };
            self.renderer.draw_icon(
                category.icon_id(),
                icon_rect.x,
                icon_rect.y,
                icon_rect.width,
                icon_rect.height,
                icon_fg,
                1.0,
                &size_info,
            );
        }

        // Stepper & Slider chevron icons.
        let chevron_nominal = (12.0 * scale_factor).round().max(6.0);
        for (row_view, row_layout) in rows.iter().zip(&layout.rows) {
            if !matches!(
                row_view.kind,
                SettingControlKind::Stepper | SettingControlKind::Slider { .. }
            ) {
                continue;
            }
            if let Some(prev_rect) = row_layout.prev_rect {
                let icon_s = chevron_nominal.min(prev_rect.width).min(prev_rect.height);
                if icon_s > 0.0 {
                    let ix = prev_rect.x + ((prev_rect.width - icon_s) * 0.5).floor().max(0.0);
                    let iy = prev_rect.y + ((prev_rect.height - icon_s) * 0.5).floor().max(0.0);
                    let fg = if settings.hovered == Some(SettingsHit::RowPrev(row_layout.index)) {
                        palette.active_fg
                    } else {
                        palette.secondary_fg
                    };
                    self.renderer.draw_icon(
                        IconId::ChevronLeft,
                        ix,
                        iy,
                        icon_s,
                        icon_s,
                        fg,
                        1.0,
                        &size_info,
                    );
                }
            }
            if let Some(next_rect) = row_layout.next_rect {
                let icon_s = chevron_nominal.min(next_rect.width).min(next_rect.height);
                if icon_s > 0.0 {
                    let ix = next_rect.x + ((next_rect.width - icon_s) * 0.5).floor().max(0.0);
                    let iy = next_rect.y + ((next_rect.height - icon_s) * 0.5).floor().max(0.0);
                    let fg = if settings.hovered == Some(SettingsHit::RowNext(row_layout.index)) {
                        palette.active_fg
                    } else {
                        palette.secondary_fg
                    };
                    self.renderer.draw_icon(
                        IconId::ChevronRight,
                        ix,
                        iy,
                        icon_s,
                        icon_s,
                        fg,
                        1.0,
                        &size_info,
                    );
                }
            }
        }
    }

    /// Draw a single line of pixel-positioned text shortened to fit inside `rect`.
    #[allow(clippy::too_many_arguments)]
    fn draw_overlay_text(
        &mut self,
        rect: TabBarRect,
        align: OverlayTextAlign,
        pad_x: f32,
        fg: Rgb,
        bg: Rgb,
        text: &str,
    ) {
        let size_info = self.size_info;
        let cell_w = size_info.cell_width();
        let cell_h = size_info.cell_height();
        if text.is_empty()
            || cell_w <= 0.0
            || cell_h <= 0.0
            || rect.width <= 0.0
            || rect.height <= 0.0
        {
            return;
        }

        let effective_pad = pad_x.max(0.0).min((rect.width - cell_w).max(0.0) * 0.5);
        let avail_w = (rect.width - effective_pad * 2.0).max(0.0);
        let max_chars = (avail_w / cell_w).floor() as usize;
        if max_chars == 0 {
            return;
        }

        let shortened: String =
            StrShortener::new(text, max_chars, ShortenDirection::Right, Some(SHORTENER)).collect();
        if shortened.is_empty() {
            return;
        }

        let text_x = match align {
            OverlayTextAlign::Left => rect.x + effective_pad,
            OverlayTextAlign::Center => {
                let text_w = shortened.chars().count() as f32 * cell_w;
                rect.x + ((rect.width - text_w) / 2.0).floor().max(0.0)
            },
            OverlayTextAlign::Right => {
                let text_w = shortened.chars().count() as f32 * cell_w;
                (rect.x + rect.width - effective_pad - text_w).floor().max(rect.x)
            },
        };
        let max_draw_w = (rect.x + rect.width - text_x).max(0.0);
        let text_y = rect.y + ((rect.height - cell_h) / 2.0).floor().max(0.0);

        self.renderer.draw_string_at_pixel(
            text_x,
            text_y,
            max_draw_w,
            fg,
            bg,
            &shortened,
            &size_info,
            &mut self.glyph_cache,
        );
    }

    /// Update to a new configuration.
    pub fn update_config(&mut self, config: &UiConfig) {
        self.damage_tracker.debug = config.debug.highlight_damage;
        self.visual_bell.update_config(&config.bell);
        self.colors = List::from(&config.colors);
    }

    /// Update the mouse/vi mode cursor hint highlighting.
    ///
    /// This will return whether the highlighted hints changed.
    pub fn update_highlighted_hints<T>(
        &mut self,
        term: &Term<T>,
        config: &UiConfig,
        mouse: &Mouse,
        modifiers: ModifiersState,
    ) -> bool {
        // Update vi mode cursor hint.
        let vi_highlighted_hint = if term.mode().contains(TermMode::VI) {
            let mods = ModifiersState::all();
            let point = term.vi_mode_cursor.point;
            hint::highlighted_at(term, config, point, mods)
        } else {
            None
        };
        let mut dirty = vi_highlighted_hint != self.vi_highlighted_hint;
        self.vi_highlighted_hint = vi_highlighted_hint;
        self.vi_highlighted_hint_age = 0;

        // Force full redraw if the vi mode highlight was cleared.
        if dirty {
            self.damage_tracker.frame().mark_fully_damaged();
        }

        // Abort if mouse highlighting conditions are not met.
        if !self.window.mouse_visible()
            || !mouse.inside_text_area
            || !term.selection.as_ref().is_none_or(Selection::is_empty)
        {
            if self.highlighted_hint.take().is_some() {
                self.damage_tracker.frame().mark_fully_damaged();
                dirty = true;
            }
            return dirty;
        }

        // Find highlighted hint at mouse position.
        let point = mouse.point(&self.size_info, term.grid().display_offset());
        let highlighted_hint = hint::highlighted_at(term, config, point, modifiers);

        // Update cursor shape.
        if highlighted_hint.is_some() {
            // If mouse changed the line, we should update the hyperlink preview, since the
            // highlighted hint could be disrupted by the old preview.
            dirty = self.hint_mouse_point.is_some_and(|p| p.line != point.line);
            self.hint_mouse_point = Some(point);
            self.window.set_mouse_cursor(CursorIcon::Pointer);
        } else if self.highlighted_hint.is_some() {
            self.hint_mouse_point = None;
            if term.mode().intersects(TermMode::MOUSE_MODE) && !term.mode().contains(TermMode::VI) {
                self.window.set_mouse_cursor(CursorIcon::Default);
            } else {
                self.window.set_mouse_cursor(CursorIcon::Text);
            }
        }

        let mouse_highlight_dirty = self.highlighted_hint != highlighted_hint;
        dirty |= mouse_highlight_dirty;
        self.highlighted_hint = highlighted_hint;
        self.highlighted_hint_age = 0;

        // Force full redraw if the mouse cursor highlight was changed.
        if mouse_highlight_dirty {
            self.damage_tracker.frame().mark_fully_damaged();
        }

        dirty
    }

    #[inline(never)]
    fn draw_ime_preview(
        &mut self,
        point: Point<usize>,
        fg: Rgb,
        bg: Rgb,
        rects: &mut Vec<RenderRect>,
        config: &UiConfig,
    ) {
        let preedit = match self.ime.preedit() {
            Some(preedit) => preedit,
            None => {
                // In case we don't have preedit, just set the popup point.
                self.window.update_ime_position(point, &self.size_info);
                return;
            },
        };

        let num_cols = self.size_info.columns();

        // Get the visible preedit.
        let visible_text: String = match (preedit.cursor_byte_offset, preedit.cursor_end_offset) {
            (Some(byte_offset), Some(end_offset)) if end_offset.0 > num_cols => StrShortener::new(
                &preedit.text[byte_offset.0..],
                num_cols,
                ShortenDirection::Right,
                Some(SHORTENER),
            ),
            _ => {
                StrShortener::new(&preedit.text, num_cols, ShortenDirection::Left, Some(SHORTENER))
            },
        }
        .collect();

        let visible_len = visible_text.chars().count();

        let end = cmp::min(point.column.0 + visible_len, num_cols);
        let start = end.saturating_sub(visible_len);

        let start = Point::new(point.line, Column(start));
        let end = Point::new(point.line, Column(end - 1));

        let glyph_cache = &mut self.glyph_cache;
        let metrics = glyph_cache.font_metrics();

        self.renderer.draw_string(
            start,
            fg,
            bg,
            visible_text.chars(),
            &self.size_info,
            glyph_cache,
        );

        // Damage preedit inside the terminal viewport.
        if point.line < self.size_info.screen_lines() {
            let damage = LineDamageBounds::new(start.line, 0, num_cols);
            self.damage_tracker.frame().damage_line(damage);
            self.damage_tracker.next_frame().damage_line(damage);
        }

        // Add underline for preedit text.
        let underline = RenderLine { start, end, color: fg };
        rects.extend(underline.rects(Flags::UNDERLINE, &metrics, &self.size_info));

        let ime_popup_point = match preedit.cursor_end_offset {
            Some(cursor_end_offset) => {
                // Use hollow block when multiple characters are changed at once.
                let (shape, width) = if let Some(width) =
                    NonZeroU32::new((cursor_end_offset.0 - cursor_end_offset.1) as u32)
                {
                    (CursorShape::HollowBlock, width)
                } else {
                    (CursorShape::Beam, NonZeroU32::new(1).unwrap())
                };

                let cursor_column = Column(
                    (end.column.0 as isize - cursor_end_offset.0 as isize + 1).max(0) as usize,
                );
                let cursor_point = Point::new(point.line, cursor_column);
                let cursor = RenderableCursor::new(cursor_point, shape, fg, width);
                rects.extend(cursor.rects(&self.size_info, config.cursor.thickness()));
                cursor_point
            },
            _ => end,
        };

        self.window.update_ime_position(ime_popup_point, &self.size_info);
    }

    /// Format search regex to account for the cursor and fullwidth characters.
    fn format_search(search_regex: &str, search_label: &str, max_width: usize) -> String {
        let label_len = search_label.len();

        // Skip `search_regex` formatting if only label is visible.
        if label_len > max_width {
            return search_label[..max_width].to_owned();
        }

        // The search string consists of `search_label` + `search_regex` + `cursor`.
        let mut bar_text = String::from(search_label);
        bar_text.extend(StrShortener::new(
            search_regex,
            max_width.wrapping_sub(label_len + 1),
            ShortenDirection::Left,
            Some(SHORTENER),
        ));

        // Add place for cursor.
        bar_text.push(' ');

        bar_text
    }

    /// Draw preview for the currently highlighted `Hyperlink`.
    #[inline(never)]
    fn draw_hyperlink_preview(
        &mut self,
        config: &UiConfig,
        cursor_point: Option<Point>,
        display_offset: usize,
    ) {
        let num_cols = self.size_info.columns();
        let uris: Vec<_> = self
            .highlighted_hint
            .iter()
            .chain(&self.vi_highlighted_hint)
            .filter_map(|hint| hint.hyperlink().map(|hyperlink| hyperlink.uri()))
            .map(|uri| StrShortener::new(uri, num_cols, ShortenDirection::Right, Some(SHORTENER)))
            .collect();

        if uris.is_empty() {
            return;
        }

        // The maximum amount of protected lines including the ones we'll show preview on.
        let max_protected_lines = uris.len() * 2;

        // Lines we shouldn't show preview on, because it'll obscure the highlighted hint.
        let mut protected_lines = Vec::with_capacity(max_protected_lines);
        if self.size_info.screen_lines() > max_protected_lines {
            // Prefer to show preview even when it'll likely obscure the highlighted hint, when
            // there's no place left for it.
            protected_lines.push(self.hint_mouse_point.map(|point| point.line));
            protected_lines.push(cursor_point.map(|point| point.line));
        }

        // Find the line in viewport we can draw preview on without obscuring protected lines.
        let viewport_bottom = self.size_info.bottommost_line() - Line(display_offset as i32);
        let viewport_top = viewport_bottom - (self.size_info.screen_lines() - 1);
        let uri_lines = (viewport_top.0..=viewport_bottom.0)
            .rev()
            .map(|line| Some(Line(line)))
            .filter_map(|line| {
                if protected_lines.contains(&line) {
                    None
                } else {
                    protected_lines.push(line);
                    line
                }
            })
            .take(uris.len())
            .flat_map(|line| term::point_to_viewport(display_offset, Point::new(line, Column(0))));

        let fg = config.colors.footer_bar_foreground();
        let bg = config.colors.footer_bar_background();
        for (uri, point) in uris.into_iter().zip(uri_lines) {
            // Damage the uri preview.
            let damage = LineDamageBounds::new(point.line, point.column.0, num_cols);
            self.damage_tracker.frame().damage_line(damage);

            // Damage the uri preview for the next frame as well.
            self.damage_tracker.next_frame().damage_line(damage);

            self.renderer.draw_string(point, fg, bg, uri, &self.size_info, &mut self.glyph_cache);
        }
    }

    /// Draw current search regex.
    #[inline(never)]
    fn draw_search(&mut self, config: &UiConfig, text: &str) {
        // Assure text length is at least num_cols.
        let num_cols = self.size_info.columns();
        let text = format!("{text:<num_cols$}");

        let point = Point::new(self.size_info.screen_lines(), Column(0));

        let fg = config.colors.footer_bar_foreground();
        let bg = config.colors.footer_bar_background();

        self.renderer.draw_string(
            point,
            fg,
            bg,
            text.chars(),
            &self.size_info,
            &mut self.glyph_cache,
        );
    }

    /// Draw render timer.
    #[inline(never)]
    fn draw_render_timer(&mut self, config: &UiConfig) {
        if !config.debug.render_timer {
            return;
        }

        let timing = format!("{:.3} usec", self.meter.average());
        let point = Point::new(self.size_info.screen_lines().saturating_sub(2), Column(0));
        let fg = config.colors.primary.background;
        let bg = config.colors.normal.red;

        // Damage render timer for current and next frame.
        let damage = LineDamageBounds::new(point.line, point.column.0, timing.len());
        self.damage_tracker.frame().damage_line(damage);
        self.damage_tracker.next_frame().damage_line(damage);

        let glyph_cache = &mut self.glyph_cache;
        self.renderer.draw_string(point, fg, bg, timing.chars(), &self.size_info, glyph_cache);
    }

    /// Draw an indicator for the position of a line in history.
    #[inline(never)]
    fn draw_line_indicator(
        &mut self,
        config: &UiConfig,
        total_lines: usize,
        obstructed_column: Option<Column>,
        line: usize,
    ) {
        let columns = self.size_info.columns();
        let text = format!("[{}/{}]", line, total_lines - 1);
        let column = Column(self.size_info.columns().saturating_sub(text.len()));
        let point = Point::new(0, column);

        // Damage the line indicator for current and next frame.
        let damage = LineDamageBounds::new(point.line, point.column.0, columns - 1);
        self.damage_tracker.frame().damage_line(damage);
        self.damage_tracker.next_frame().damage_line(damage);

        let colors = &config.colors;
        let fg = colors.line_indicator.foreground.unwrap_or(colors.primary.background);
        let bg = colors.line_indicator.background.unwrap_or(colors.primary.foreground);

        // Do not render anything if it would obscure the vi mode cursor.
        if obstructed_column.is_none_or(|obstructed_column| obstructed_column < column) {
            let glyph_cache = &mut self.glyph_cache;
            self.renderer.draw_string(point, fg, bg, text.chars(), &self.size_info, glyph_cache);
        }
    }

    /// Highlight damaged rects.
    ///
    /// This function is for debug purposes only.
    fn highlight_damage(&self, render_rects: &mut Vec<RenderRect>) {
        for damage_rect in &self.damage_tracker.shape_frame_damage(self.size_info.into()) {
            let x = damage_rect.x as f32;
            let height = damage_rect.height as f32;
            let width = damage_rect.width as f32;
            let y = damage_y_to_viewport_y(&self.size_info, damage_rect) as f32;
            let render_rect = RenderRect::new(x, y, width, height, DAMAGE_RECT_COLOR, 0.5);

            render_rects.push(render_rect);
        }
    }

    /// Check whether a hint highlight needs to be cleared.
    fn validate_hint_highlights(&mut self, display_offset: usize) {
        let frame = self.damage_tracker.frame();
        let hints = [
            (&mut self.highlighted_hint, &mut self.highlighted_hint_age, true),
            (&mut self.vi_highlighted_hint, &mut self.vi_highlighted_hint_age, false),
        ];

        let num_lines = self.size_info.screen_lines();
        for (hint, hint_age, reset_mouse) in hints {
            let (start, end) = match hint {
                Some(hint) => (*hint.bounds().start(), *hint.bounds().end()),
                None => continue,
            };

            // Ignore hints that were created this frame.
            *hint_age += 1;
            if *hint_age == 1 {
                continue;
            }

            // Convert hint bounds to viewport coordinates.
            let start = term::point_to_viewport(display_offset, start)
                .filter(|point| point.line < num_lines)
                .unwrap_or_default();
            let end = term::point_to_viewport(display_offset, end)
                .filter(|point| point.line < num_lines)
                .unwrap_or_else(|| Point::new(num_lines - 1, self.size_info.last_column()));

            // Clear invalidated hints.
            if frame.intersects(start, end) {
                if reset_mouse {
                    self.window.set_mouse_cursor(CursorIcon::Default);
                }
                frame.mark_fully_damaged();
                *hint = None;
            }
        }
    }

    /// Request a new frame for a window on Wayland.
    fn request_frame(&mut self, scheduler: &mut Scheduler) {
        // Mark that we've used a frame.
        self.window.has_frame = false;

        // Get the display vblank interval.
        let monitor_vblank_interval = 1_000_000.
            / self
                .window
                .current_monitor()
                .and_then(|monitor| monitor.refresh_rate_millihertz())
                .unwrap_or(60_000) as f64;

        // Now convert it to micro seconds.
        let monitor_vblank_interval =
            Duration::from_micros((1000. * monitor_vblank_interval) as u64);

        let swap_timeout = self.frame_timer.compute_timeout(monitor_vblank_interval);

        let window_id = self.window.id();
        let timer_id = TimerId::new(Topic::Frame, window_id);
        let event = Event::new(EventType::Frame, window_id);

        scheduler.schedule(event, swap_timeout, false, timer_id);
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        // Switch OpenGL context before dropping, otherwise objects (like programs) from other
        // contexts might be deleted when dropping renderer.
        self.make_current();
        unsafe {
            ManuallyDrop::drop(&mut self.renderer);
            ManuallyDrop::drop(&mut self.context);
            ManuallyDrop::drop(&mut self.surface);
        }
    }
}

/// Input method state.
#[derive(Debug, Default)]
pub struct Ime {
    /// Whether the IME is enabled.
    enabled: bool,

    /// Current IME preedit.
    preedit: Option<Preedit>,
}

impl Ime {
    #[inline]
    pub fn set_enabled(&mut self, is_enabled: bool) {
        if is_enabled {
            self.enabled = is_enabled
        } else {
            // Clear state when disabling IME.
            *self = Default::default();
        }
    }

    #[inline]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    #[inline]
    pub fn set_preedit(&mut self, preedit: Option<Preedit>) {
        self.preedit = preedit;
    }

    #[inline]
    pub fn preedit(&self) -> Option<&Preedit> {
        self.preedit.as_ref()
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Preedit {
    /// The preedit text.
    text: String,

    /// Byte offset for cursor start into the preedit text.
    ///
    /// `None` means that the cursor is invisible.
    cursor_byte_offset: Option<(usize, usize)>,

    /// The cursor offset from the end of the start of the preedit in char width.
    cursor_end_offset: Option<(usize, usize)>,
}

impl Preedit {
    pub fn new(text: String, cursor_byte_offset: Option<(usize, usize)>) -> Self {
        let cursor_end_offset = if let Some(byte_offset) = cursor_byte_offset {
            // Convert byte offset into char offset.
            let start_to_end_offset =
                text[byte_offset.0..].chars().fold(0, |acc, ch| acc + ch.width().unwrap_or(1));
            let end_to_end_offset =
                text[byte_offset.1..].chars().fold(0, |acc, ch| acc + ch.width().unwrap_or(1));

            Some((start_to_end_offset, end_to_end_offset))
        } else {
            None
        };

        Self { text, cursor_byte_offset, cursor_end_offset }
    }
}

/// Pending renderer updates.
///
/// All renderer updates are cached to be applied just before rendering, to avoid platform-specific
/// rendering issues.
#[derive(Debug, Default, Copy, Clone)]
pub struct RendererUpdate {
    /// Should resize the window.
    resize: bool,

    /// Clear font caches.
    clear_font_cache: bool,
}

/// The frame timer state.
pub struct FrameTimer {
    /// Base timestamp used to compute sync points.
    base: Instant,

    /// The last timestamp we synced to.
    last_synced_timestamp: Instant,

    /// The refresh rate we've used to compute sync timestamps.
    refresh_interval: Duration,
}

impl FrameTimer {
    pub fn new() -> Self {
        let now = Instant::now();
        Self { base: now, last_synced_timestamp: now, refresh_interval: Duration::ZERO }
    }

    /// Compute the delay that we should use to achieve the target frame
    /// rate.
    pub fn compute_timeout(&mut self, refresh_interval: Duration) -> Duration {
        let now = Instant::now();

        // Handle refresh rate change.
        if self.refresh_interval != refresh_interval {
            self.base = now;
            self.last_synced_timestamp = now;
            self.refresh_interval = refresh_interval;
            return refresh_interval;
        }

        let next_frame = self.last_synced_timestamp + self.refresh_interval;

        if next_frame < now {
            // Redraw immediately if we haven't drawn in over `refresh_interval` microseconds.
            let elapsed_micros = (now - self.base).as_micros() as u64;
            let refresh_micros = self.refresh_interval.as_micros() as u64;
            self.last_synced_timestamp =
                now - Duration::from_micros(elapsed_micros % refresh_micros);
            Duration::ZERO
        } else {
            // Redraw on the next `refresh_interval` clock tick.
            self.last_synced_timestamp = next_frame;
            next_frame - now
        }
    }
}

/// Calculate the cell dimensions based on font metrics.
///
/// This will return a tuple of the cell width and height.
#[inline]
fn compute_cell_size(config: &UiConfig, metrics: &crossfont::Metrics) -> (f32, f32) {
    let offset_x = f64::from(config.font.offset.x);
    let offset_y = f64::from(config.font.offset.y);
    (
        (metrics.average_advance + offset_x).floor().max(1.) as f32,
        (metrics.line_height + offset_y).floor().max(1.) as f32,
    )
}

/// Calculate the size of the window given padding, terminal dimensions and cell size.
fn window_size(
    config: &UiConfig,
    dimensions: Dimensions,
    cell_width: f32,
    cell_height: f32,
    scale_factor: f32,
    top_inset: f32,
) -> PhysicalSize<u32> {
    let padding = config.window.padding(scale_factor);

    let grid_width = cell_width * dimensions.columns.max(MIN_COLUMNS) as f32;
    let grid_height = cell_height * dimensions.lines.max(MIN_SCREEN_LINES) as f32;

    let width = (padding.0).mul_add(2., grid_width).floor();
    let height = (padding.1).mul_add(2., grid_height + top_inset.max(0.0).floor()).floor();

    PhysicalSize::new(width as u32, height as u32)
}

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

    #[test]
    fn size_info_new_defaults_top_inset_to_zero() {
        let size = SizeInfo::new(800.0, 600.0, 10.0, 20.0, 4.0, 4.0, false);
        assert_eq!(size.top_inset(), 0.0);
        assert_eq!(size.padding_top(), 4.0);
        assert_eq!(size.padding_bottom(), 4.0);
    }

    #[test]
    fn size_info_dynamic_padding_and_u32_conversion_respect_top_inset() {
        // Height 600 - top_inset 32 = 568 available.
        // Base padding_y = 4 -> 568 - 8 = 560, remainder with cell_height 20 is 0?
        // Use height 610: 610 - 32 = 578 available, 578 - 8 = 570 -> remainder 10 -> +5 padding_y = 9.
        let size = SizeInfo::with_top_inset(800.0, 610.0, 10.0, 20.0, 4.0, 4.0, 32.0, true);
        assert_eq!(size.top_inset(), 32.0);
        assert_eq!(size.padding_bottom(), 9.0);
        assert_eq!(size.padding_top(), 41.0);
        assert_eq!(size.screen_lines(), 28);

        let size_u32: SizeInfo<u32> = size.into();
        assert_eq!(size_u32.top_inset(), 32);
        assert_eq!(size_u32.padding_bottom(), 9);
        assert_eq!(size_u32.padding_top(), 41);
    }

    #[test]
    fn window_size_includes_top_inset() {
        let cfg = UiConfig::default();
        let dims = Dimensions { columns: 80, lines: 24 };
        let without_inset = window_size(&cfg, dims, 10.0, 20.0, 1.0, 0.0);
        let with_inset = window_size(&cfg, dims, 10.0, 20.0, 1.0, 32.0);

        assert_eq!(with_inset.width, without_inset.width);
        assert_eq!(with_inset.height, without_inset.height + 32);

        let padding = cfg.window.padding(1.0);
        let size = SizeInfo::with_top_inset(
            with_inset.width as f32,
            with_inset.height as f32,
            10.0,
            20.0,
            padding.0,
            padding.1,
            32.0,
            false,
        );
        assert_eq!(size.columns(), 80);
        assert_eq!(size.screen_lines(), 24);
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum OverlayTextAlign {
    Left,
    Center,
    Right,
}

#[inline]
fn rgb_luminance(color: Rgb) -> f32 {
    0.2126 * f32::from(color.r) + 0.7152 * f32::from(color.g) + 0.0722 * f32::from(color.b)
}

/// WCAG 2.1 relative luminance in `[0.0, 1.0]` for an sRGB color.
#[inline]
fn relative_luminance(color: Rgb) -> f32 {
    let linearize = |c: u8| -> f32 {
        let s = f32::from(c) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linearize(color.r) + 0.7152 * linearize(color.g) + 0.0722 * linearize(color.b)
}

/// WCAG 2.1 contrast ratio in `[1.0, 21.0]` between two sRGB colors.
#[inline]
fn contrast_ratio(a: Rgb, b: Rgb) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (lighter, darker) = if la >= lb { (la, lb) } else { (lb, la) };
    (lighter + 0.05) / (darker + 0.05)
}

#[inline]
fn blend_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let mix = |ca: u8, cb: u8| -> u8 {
        ((1.0 - t) * f32::from(ca) + t * f32::from(cb)).round().clamp(0.0, 255.0) as u8
    };
    Rgb::new(mix(a.r, b.r), mix(a.g, b.g), mix(a.b, b.b))
}

#[inline]
fn hover_accent_color(accent: Rgb) -> Rgb {
    if rgb_luminance(accent) < 192.0 {
        blend_rgb(accent, Rgb::new(255, 255, 255), 0.15)
    } else {
        blend_rgb(accent, Rgb::new(0, 0, 0), 0.12)
    }
}

/// Pick the highest-contrast foreground candidate for `fill` using WCAG 2.1 relative luminance.
#[inline]
fn contrasting_fg_for_fill(fill: Rgb, colors: &TabBarColors) -> Rgb {
    let candidates =
        [Rgb::new(255, 255, 255), Rgb::new(17, 17, 17), colors.active_fg, colors.active_tab_bg];
    candidates
        .into_iter()
        .max_by(|&a, &b| {
            contrast_ratio(fill, a)
                .partial_cmp(&contrast_ratio(fill, b))
                .unwrap_or(cmp::Ordering::Equal)
        })
        .unwrap_or(Rgb::new(255, 255, 255))
}

/// Gently adjust a mid-luminance accent fill only if needed so its best contrasting text reaches
/// at least `min_ratio` WCAG 2.1 contrast.
fn ensure_accessible_fill(fill: Rgb, colors: &TabBarColors, min_ratio: f32) -> Rgb {
    if contrast_ratio(fill, contrasting_fg_for_fill(fill, colors)) >= min_ratio {
        return fill;
    }

    for step in 1..=20 {
        let t = (step as f32) * 0.04;
        let lighter = blend_rgb(fill, Rgb::new(255, 255, 255), t);
        let darker = blend_rgb(fill, Rgb::new(0, 0, 0), t);
        let light_ratio = contrast_ratio(lighter, contrasting_fg_for_fill(lighter, colors));
        let dark_ratio = contrast_ratio(darker, contrasting_fg_for_fill(darker, colors));
        if light_ratio >= min_ratio || dark_ratio >= min_ratio {
            return if dark_ratio >= light_ratio { darker } else { lighter };
        }
    }

    fill
}

/// Gently nudge primary text toward white (dark mode) or near-black (light mode) only if needed
/// so it reaches at least `min_ratio` WCAG 2.1 contrast across all `surfaces`.
fn ensure_accessible_fg(fg: Rgb, surfaces: &[Rgb], is_dark: bool, min_ratio: f32) -> Rgb {
    let meets_all = |candidate: Rgb| surfaces.iter().all(|&bg| contrast_ratio(candidate, bg) >= min_ratio);
    if meets_all(fg) {
        return fg;
    }

    let target = if is_dark { Rgb::new(255, 255, 255) } else { Rgb::new(17, 17, 17) };
    for step in 1..=20 {
        let candidate = blend_rgb(fg, target, (step as f32) * 0.05);
        if meets_all(candidate) {
            return candidate;
        }
    }

    target
}

/// Semantic tonal surface palette for the Apple HIG Settings overlay, derived from the active
/// terminal theme for both Dark and Light appearances.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
struct SettingsPalette {
    panel_bg: Rgb,
    sidebar_bg: Rgb,
    sidebar_hover_bg: Rgb,
    card_bg: Rgb,
    control_bg: Rgb,
    control_hover_bg: Rgb,
    active_sidebar_bg: Rgb,
    active_sidebar_fg: Rgb,
    save_bg: Rgb,
    save_hover_bg: Rgb,
    save_fg: Rgb,
    save_hover_fg: Rgb,
    focus_bg: Rgb,
    focus_border: Rgb,
    active_fg: Rgb,
    secondary_fg: Rgb,
    accent: Rgb,
    separator: Rgb,
    card_border: Rgb,
    row_divider: Rgb,
    switch_off_bg: Rgb,
    switch_off_hover_bg: Rgb,
    switch_on_bg: Rgb,
    switch_on_hover_bg: Rgb,
    switch_thumb: Rgb,
    switch_thumb_border: Rgb,
}

impl SettingsPalette {
    fn from_colors(colors: &TabBarColors) -> Self {
        let base = colors.active_tab_bg;
        let fg = colors.active_fg;
        let accent = colors.accent;
        let is_dark = is_dark_background(base);

        let (
            panel_bg,
            sidebar_bg,
            sidebar_hover_bg,
            card_bg,
            control_bg,
            control_hover_bg,
            focus_bg,
            focus_border,
            separator,
            card_border,
            row_divider,
            switch_off_bg,
            switch_off_hover_bg,
            switch_thumb_border,
        ) = if is_dark {
            let panel_bg = blend_rgb(base, fg, 0.06);
            let sidebar_bg = blend_rgb(base, fg, 0.02);
            let card_bg = blend_rgb(base, fg, 0.10);
            (
                panel_bg,
                sidebar_bg,
                blend_rgb(sidebar_bg, fg, 0.09),
                card_bg,
                blend_rgb(card_bg, fg, 0.07),
                blend_rgb(card_bg, fg, 0.16),
                blend_rgb(card_bg, accent, 0.10),
                blend_rgb(card_bg, accent, 0.45),
                blend_rgb(panel_bg, fg, 0.14),
                blend_rgb(card_bg, fg, 0.14),
                blend_rgb(card_bg, fg, 0.11),
                blend_rgb(card_bg, fg, 0.16),
                blend_rgb(card_bg, fg, 0.24),
                blend_rgb(card_bg, Rgb::new(0, 0, 0), 0.35),
            )
        } else {
            let panel_bg = blend_rgb(base, fg, 0.04);
            let sidebar_bg = blend_rgb(base, fg, 0.09);
            let card_bg = blend_rgb(base, Rgb::new(255, 255, 255), 0.65);
            (
                panel_bg,
                sidebar_bg,
                blend_rgb(sidebar_bg, fg, 0.08),
                card_bg,
                blend_rgb(card_bg, fg, 0.06),
                blend_rgb(card_bg, fg, 0.14),
                blend_rgb(card_bg, accent, 0.08),
                blend_rgb(card_bg, accent, 0.45),
                blend_rgb(panel_bg, fg, 0.16),
                blend_rgb(card_bg, fg, 0.16),
                blend_rgb(card_bg, fg, 0.12),
                blend_rgb(card_bg, fg, 0.20),
                blend_rgb(card_bg, fg, 0.28),
                blend_rgb(card_bg, fg, 0.30),
            )
        };

        let active_fg = ensure_accessible_fg(
            fg,
            &[panel_bg, card_bg, sidebar_bg, control_bg, focus_bg],
            is_dark,
            4.5,
        );
        let secondary_fg = blend_rgb(panel_bg, active_fg, 0.68);

        let active_sidebar_bg = ensure_accessible_fill(accent, colors, 4.5);
        let active_sidebar_fg = contrasting_fg_for_fill(active_sidebar_bg, colors);

        let save_bg = ensure_accessible_fill(accent, colors, 4.5);
        let save_fg = contrasting_fg_for_fill(save_bg, colors);
        let save_hover_bg = ensure_accessible_fill(hover_accent_color(save_bg), colors, 4.5);
        let save_hover_fg = contrasting_fg_for_fill(save_hover_bg, colors);

        Self {
            panel_bg,
            sidebar_bg,
            sidebar_hover_bg,
            card_bg,
            control_bg,
            control_hover_bg,
            active_sidebar_bg,
            active_sidebar_fg,
            save_bg,
            save_hover_bg,
            save_fg,
            save_hover_fg,
            focus_bg,
            focus_border,
            active_fg,
            secondary_fg,
            accent,
            separator,
            card_border,
            row_divider,
            switch_off_bg,
            switch_off_hover_bg,
            switch_on_bg: accent,
            switch_on_hover_bg: hover_accent_color(accent),
            switch_thumb: Rgb::new(255, 255, 255),
            switch_thumb_border,
        }
    }
}

/// Tail-clip `text` so at most `max_chars` Unicode scalar values remain, keeping the end visible
/// while typing in an inline text box.
fn tail_clip_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = text.chars().count();
    if count <= max_chars {
        text.to_string()
    } else {
        text.chars().skip(count - max_chars).collect()
    }
}

/// Compute the inline rename input box bounds inside a tab slot.
fn tab_rename_box_rect(
    slot: &TabSlotLayout,
    cell_height: f32,
    scale_factor: f32,
) -> Option<TabBarRect> {
    if slot.title_width <= 0.0 || slot.tab_rect.height <= 0.0 {
        return None;
    }
    let pad_x = (3.0 * scale_factor).round();
    let pad_y = (4.0 * scale_factor).round();
    let min_x = slot.tab_rect.x + 2.0;
    let max_right = slot
        .close_rect
        .map_or(slot.tab_rect.x + slot.tab_rect.width - 2.0, |close| close.x - 2.0);
    let x = (slot.title_x - pad_x).max(min_x);
    let right = (slot.title_x + slot.title_width + pad_x).min(max_right);
    let width = (right - x).max(0.0);
    if width <= 0.0 {
        return None;
    }
    let height = (slot.tab_rect.height - pad_y * 2.0)
        .max(cell_height + 2.0)
        .min((slot.tab_rect.height - 2.0).max(1.0));
    let y = slot.tab_rect.y + ((slot.tab_rect.height - height) / 2.0).floor().max(0.0);
    Some(TabBarRect::new(x, y, width, height))
}

fn push_rect_outline(rects: &mut Vec<RenderRect>, rect: TabBarRect, thickness: f32, color: Rgb) {
    if rect.width <= 0.0 || rect.height <= 0.0 || thickness <= 0.0 {
        return;
    }
    let t = thickness.min(rect.width).min(rect.height);
    rects.push(RenderRect::new(rect.x, rect.y, rect.width, t, color, 1.0));
    rects.push(RenderRect::new(
        rect.x,
        (rect.y + rect.height - t).max(rect.y),
        rect.width,
        t,
        color,
        1.0,
    ));
    rects.push(RenderRect::new(rect.x, rect.y, t, rect.height, color, 1.0));
    rects.push(RenderRect::new(
        (rect.x + rect.width - t).max(rect.x),
        rect.y,
        t,
        rect.height,
        color,
        1.0,
    ));
}

fn build_profile_menu_rects(
    menu: &ProfileMenuState,
    colors: &TabBarColors,
    window_width: f32,
    window_height: f32,
    scale_factor: f32,
) -> Vec<RenderRect> {
    let panel = menu.layout.panel_rect;
    if panel.width <= 0.0 || panel.height <= 0.0 {
        return Vec::new();
    }

    let mut rects = Vec::with_capacity(8);

    // Subtle drop shadow offset down-right behind the dropdown panel.
    let shadow_offset = (3.0 * scale_factor).round().max(1.0);
    let shadow_x = panel.x + shadow_offset;
    let shadow_y = panel.y + shadow_offset;
    let shadow_w = panel.width.min((window_width - shadow_x).max(0.0));
    let shadow_h = panel.height.min((window_height - shadow_y).max(0.0));
    if shadow_w > 0.0 && shadow_h > 0.0 {
        rects.push(RenderRect::new(
            shadow_x,
            shadow_y,
            shadow_w,
            shadow_h,
            Rgb::new(0, 0, 0),
            0.35,
        ));
    }

    // Opaque themed panel background.
    rects.push(RenderRect::new(panel.x, panel.y, panel.width, panel.height, colors.bar_bg, 1.0));

    // Hovered row highlight + crisp 2px left accent bar.
    if let Some(hovered_idx) = menu.hovered
        && let Some(&item_rect) = menu.layout.items.get(hovered_idx)
        && item_rect.width > 0.0
        && item_rect.height > 0.0
    {
        rects.push(RenderRect::new(
            item_rect.x,
            item_rect.y,
            item_rect.width,
            item_rect.height,
            colors.hover_tab_bg,
            1.0,
        ));
        let accent_w = (2.0 * scale_factor).round().max(1.0).min(item_rect.width);
        rects.push(RenderRect::new(
            item_rect.x,
            item_rect.y,
            accent_w,
            item_rect.height,
            colors.accent,
            1.0,
        ));
    }

    // 1px outer separator border around the popup panel.
    push_rect_outline(&mut rects, panel, 1.0, colors.separator);

    rects
}

#[inline]
fn push_render_rect(rects: &mut Vec<RenderRect>, rect: TabBarRect, color: Rgb, alpha: f32) {
    if rect.width > 0.0 && rect.height > 0.0 {
        rects.push(RenderRect::new(rect.x, rect.y, rect.width, rect.height, color, alpha));
    }
}

fn build_settings_overlay_rects(
    settings: &SettingsState,
    rows: &[SettingRowView],
    palette: &SettingsPalette,
    scale_factor: f32,
) -> Vec<RenderRect> {
    let layout = &settings.layout;
    let mut rects = Vec::with_capacity(48 + rows.len() * 10);

    // Translucent backdrop over the terminal area (below the tab bar).
    push_render_rect(&mut rects, layout.backdrop_rect, Rgb::new(0, 0, 0), 0.48);

    let panel = layout.panel_rect;
    if panel.width <= 0.0 || panel.height <= 0.0 {
        return rects;
    }

    // Soft two-layer macOS floating sheet drop shadow behind the panel.
    let backdrop_right = layout.backdrop_rect.x + layout.backdrop_rect.width;
    let backdrop_bottom = layout.backdrop_rect.y + layout.backdrop_rect.height;
    let shadow_layers = [
        ((2.0 * scale_factor).round(), (6.0 * scale_factor).round().max(2.0), 0.24_f32),
        (0.0, (2.0 * scale_factor).round().max(1.0), 0.18_f32),
    ];
    for (dx, dy, alpha) in shadow_layers {
        let sx = panel.x + dx;
        let sy = panel.y + dy;
        let sw = panel.width.min((backdrop_right - sx).max(0.0));
        let sh = panel.height.min((backdrop_bottom - sy).max(0.0));
        push_render_rect(&mut rects, TabBarRect::new(sx, sy, sw, sh), Rgb::new(0, 0, 0), alpha);
    }

    // Elevated panel base and continuous split-pane sidebar column (header + list down to footer).
    push_render_rect(&mut rects, panel, palette.panel_bg, 1.0);
    let sidebar_col_h = (layout.footer_rect.y - panel.y).max(0.0);
    push_render_rect(
        &mut rects,
        TabBarRect::new(panel.x, panel.y, layout.sidebar_rect.width, sidebar_col_h),
        palette.sidebar_bg,
        1.0,
    );

    // Sidebar category selection pills (macOS full-row accent selection pill, no left accent bar).
    for &(category, cat_rect) in &layout.category_rects {
        let is_active = category == settings.category;
        let is_hovered = settings.hovered == Some(SettingsHit::Category(category));
        if is_active {
            push_render_rect(&mut rects, cat_rect, palette.active_sidebar_bg, 1.0);
        } else if is_hovered {
            push_render_rect(&mut rects, cat_rect, palette.sidebar_hover_bg, 1.0);
        }
    }

    // Header close button subtle hover highlight.
    if settings.hovered == Some(SettingsHit::Close) {
        push_render_rect(&mut rects, layout.close_rect, palette.control_hover_bg, 1.0);
    }

    // Grouped Form Card surface inside the detail pane.
    let card = layout.card_rect;
    if card.width > 0.0 && card.height > 0.0 {
        push_render_rect(&mut rects, card, palette.card_bg, 1.0);

        // Selected row quiet highlight & hairline focus outline (skip ReadOnly info rows).
        for (row_view, row_layout) in rows.iter().zip(&layout.rows) {
            if row_layout.index == settings.selected_row
                && row_view.kind != SettingControlKind::ReadOnly
            {
                push_render_rect(&mut rects, row_layout.row_rect, palette.focus_bg, 1.0);
                push_rect_outline(&mut rects, row_layout.row_rect, 1.0, palette.focus_border);
            }
        }

        // Inset horizontal 1px hairline dividers between consecutive rows (macOS GroupedFormStyle).
        let divider_inset = (14.0 * scale_factor).round().min((card.width * 0.25).floor());
        let divider_w = (card.width - divider_inset * 2.0).max(0.0);
        for row_layout in layout.rows.iter().skip(1) {
            push_render_rect(
                &mut rects,
                TabBarRect::new(card.x + divider_inset, row_layout.row_rect.y, divider_w, 1.0),
                palette.row_divider,
                1.0,
            );
        }

        // Interactive controls inside each setting row.
        for (row_view, row_layout) in rows.iter().zip(&layout.rows) {
            match row_view.kind {
                SettingControlKind::Toggle { enabled } => {
                    if let Some(track_rect) = row_layout.switch_track_rect {
                        let hovered =
                            settings.hovered == Some(SettingsHit::RowToggle(row_layout.index));
                        let track_color = if enabled {
                            if hovered { palette.switch_on_hover_bg } else { palette.switch_on_bg }
                        } else if hovered {
                            palette.switch_off_hover_bg
                        } else {
                            palette.switch_off_bg
                        };
                        push_render_rect(&mut rects, track_rect, track_color, 1.0);
                        if !enabled {
                            push_rect_outline(&mut rects, track_rect, 1.0, palette.card_border);
                        }
                        let thumb_rect = if enabled {
                            row_layout.switch_thumb_on_rect
                        } else {
                            row_layout.switch_thumb_off_rect
                        };
                        if let Some(thumb) = thumb_rect {
                            push_render_rect(&mut rects, thumb, palette.switch_thumb, 1.0);
                            if thumb.width >= 4.0 && thumb.height >= 4.0 {
                                push_rect_outline(
                                    &mut rects,
                                    thumb,
                                    1.0,
                                    palette.switch_thumb_border,
                                );
                            }
                        }
                    }
                },
                SettingControlKind::Action { .. } => {
                    if let Some(action_rect) = row_layout.action_rect {
                        let hovered =
                            settings.hovered == Some(SettingsHit::RowAction(row_layout.index));
                        let fill =
                            if hovered { palette.control_hover_bg } else { palette.control_bg };
                        let border = if hovered { palette.accent } else { palette.card_border };
                        push_render_rect(&mut rects, action_rect, fill, 1.0);
                        push_rect_outline(&mut rects, action_rect, 1.0, border);
                    }
                },
                SettingControlKind::ReadOnly => (),
                SettingControlKind::Stepper | SettingControlKind::Slider { .. } => {
                    push_render_rect(&mut rects, row_layout.control_rect, palette.control_bg, 1.0);
                    if let Some(prev_rect) = row_layout.prev_rect
                        && settings.hovered == Some(SettingsHit::RowPrev(row_layout.index))
                    {
                        push_render_rect(&mut rects, prev_rect, palette.control_hover_bg, 1.0);
                    }
                    if let Some(next_rect) = row_layout.next_rect
                        && settings.hovered == Some(SettingsHit::RowNext(row_layout.index))
                    {
                        push_render_rect(&mut rects, next_rect, palette.control_hover_bg, 1.0);
                    }

                    // Internal 1px dividers separating prev / value / next segments.
                    if row_layout.value_rect.width > 2.0 {
                        push_render_rect(
                            &mut rects,
                            TabBarRect::new(
                                row_layout.value_rect.x,
                                row_layout.control_rect.y,
                                1.0,
                                row_layout.control_rect.height,
                            ),
                            palette.card_border,
                            1.0,
                        );
                        push_render_rect(
                            &mut rects,
                            TabBarRect::new(
                                (row_layout.value_rect.x + row_layout.value_rect.width - 1.0)
                                    .max(row_layout.value_rect.x),
                                row_layout.control_rect.y,
                                1.0,
                                row_layout.control_rect.height,
                            ),
                            palette.card_border,
                            1.0,
                        );
                    }

                    // Crisp 1px outer bezel border around the segmented control.
                    push_rect_outline(&mut rects, row_layout.control_rect, 1.0, palette.card_border);

                    if let SettingControlKind::Slider { fraction } = row_view.kind
                        && let Some(track_rect) = row_layout.slider_track_rect
                    {
                        let clamped = fraction.clamp(0.0, 1.0);
                        push_render_rect(&mut rects, track_rect, palette.separator, 1.0);
                        let fill_w = (track_rect.width * clamped).min(track_rect.width);
                        push_render_rect(
                            &mut rects,
                            TabBarRect::new(track_rect.x, track_rect.y, fill_w, track_rect.height),
                            palette.accent,
                            1.0,
                        );

                        // 8x8 (scaled) slider thumb indicator centered at current fraction.
                        let thumb_size =
                            (8.0 * scale_factor).round().max(4.0).min(row_layout.value_rect.height);
                        let thumb_center_x = track_rect.x + track_rect.width * clamped;
                        let thumb_x = (thumb_center_x - thumb_size * 0.5)
                            .clamp(
                                track_rect.x,
                                (track_rect.x + track_rect.width - thumb_size).max(track_rect.x),
                            )
                            .round();
                        let thumb_y = (track_rect.y + (track_rect.height - thumb_size) * 0.5)
                            .clamp(
                                row_layout.value_rect.y,
                                (row_layout.value_rect.y + row_layout.value_rect.height
                                    - thumb_size)
                                    .max(row_layout.value_rect.y),
                            )
                            .round();
                        let thumb_rect = TabBarRect::new(thumb_x, thumb_y, thumb_size, thumb_size);
                        push_render_rect(&mut rects, thumb_rect, palette.switch_thumb, 1.0);
                        if thumb_rect.width >= 4.0 && thumb_rect.height >= 4.0 {
                            push_rect_outline(&mut rects, thumb_rect, 1.0, palette.accent);
                        }
                    }
                },
            }
        }

        // Crisp 1px outer hairline border around the grouped form card.
        push_rect_outline(&mut rects, card, 1.0, palette.card_border);
    }

    // macOS Footer buttons: neutral bordered Reset & Cancel, prominent accent Save.
    let reset_hovered = settings.hovered == Some(SettingsHit::Reset);
    push_render_rect(
        &mut rects,
        layout.reset_rect,
        if reset_hovered { palette.control_hover_bg } else { palette.control_bg },
        1.0,
    );
    push_rect_outline(
        &mut rects,
        layout.reset_rect,
        1.0,
        if reset_hovered { palette.accent } else { palette.card_border },
    );

    let cancel_hovered = settings.hovered == Some(SettingsHit::Cancel);
    push_render_rect(
        &mut rects,
        layout.cancel_rect,
        if cancel_hovered { palette.control_hover_bg } else { palette.control_bg },
        1.0,
    );
    push_rect_outline(
        &mut rects,
        layout.cancel_rect,
        1.0,
        if cancel_hovered { palette.accent } else { palette.card_border },
    );

    let save_hovered = settings.hovered == Some(SettingsHit::Save);
    if settings.dirty {
        push_render_rect(
            &mut rects,
            layout.save_rect,
            if save_hovered { palette.save_hover_bg } else { palette.save_bg },
            1.0,
        );
    } else {
        push_render_rect(
            &mut rects,
            layout.save_rect,
            if save_hovered { palette.control_hover_bg } else { palette.control_bg },
            1.0,
        );
        push_rect_outline(
            &mut rects,
            layout.save_rect,
            1.0,
            if save_hovered { palette.accent } else { palette.card_border },
        );
    }

    // Structural 1px internal dividers and panel outer border.
    if layout.header_rect.height > 1.0 {
        push_render_rect(
            &mut rects,
            TabBarRect::new(
                layout.header_rect.x,
                (layout.header_rect.y + layout.header_rect.height - 1.0).max(panel.y),
                layout.header_rect.width,
                1.0,
            ),
            palette.separator,
            1.0,
        );
    }
    if layout.footer_rect.height > 1.0 {
        push_render_rect(
            &mut rects,
            TabBarRect::new(panel.x, layout.footer_rect.y, panel.width, 1.0),
            palette.separator,
            1.0,
        );
    }
    if layout.sidebar_rect.width > 1.0 && sidebar_col_h > 0.0 {
        push_render_rect(
            &mut rects,
            TabBarRect::new(
                (layout.sidebar_rect.x + layout.sidebar_rect.width - 1.0)
                    .max(layout.sidebar_rect.x),
                panel.y,
                1.0,
                sidebar_col_h,
            ),
            palette.separator,
            1.0,
        );
    }
    push_rect_outline(&mut rects, panel, 1.0, palette.separator);

    rects
}

#[cfg(test)]
mod settings_overlay_tests {
    use super::*;
    use crate::settings::SettingsCategory;
    use crate::settings::presets::THEME_PRESETS;

    #[test]
    fn wcag_contrast_passes_aa_across_all_built_in_theme_presets() {
        assert_eq!(THEME_PRESETS.len(), 7);
        // Sanity check WCAG 2.1 extremes.
        assert!((contrast_ratio(Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)) - 21.0).abs() < 0.05);
        assert!((contrast_ratio(Rgb::new(128, 128, 128), Rgb::new(128, 128, 128)) - 1.0).abs() < 0.001);

        for preset in THEME_PRESETS {
            let colors =
                TabBarColors::from_palette(preset.background, preset.foreground, preset.normal[4]);
            let palette = SettingsPalette::from_colors(&colors);

            let card_ratio = contrast_ratio(palette.active_fg, palette.card_bg);
            assert!(
                card_ratio >= 4.5,
                "preset '{}': active_fg on card_bg contrast {card_ratio:.2} < 4.5",
                preset.name,
            );

            let panel_ratio = contrast_ratio(palette.active_fg, palette.panel_bg);
            assert!(
                panel_ratio >= 4.5,
                "preset '{}': active_fg on panel_bg contrast {panel_ratio:.2} < 4.5",
                preset.name,
            );

            let save_ratio = contrast_ratio(palette.save_fg, palette.save_bg);
            assert!(
                save_ratio >= 4.5,
                "preset '{}': save_fg on save_bg contrast {save_ratio:.2} < 4.5",
                preset.name,
            );

            let save_hover_ratio = contrast_ratio(palette.save_hover_fg, palette.save_hover_bg);
            assert!(
                save_hover_ratio >= 4.5,
                "preset '{}': save_hover_fg on save_hover_bg contrast {save_hover_ratio:.2} < 4.5",
                preset.name,
            );

            let sidebar_ratio =
                contrast_ratio(palette.active_sidebar_fg, palette.active_sidebar_bg);
            assert!(
                sidebar_ratio >= 4.5,
                "preset '{}': active_sidebar_fg on active_sidebar_bg contrast {sidebar_ratio:.2} < 4.5",
                preset.name,
            );
        }
    }

    #[test]
    fn build_overlay_rects_batches_hig_surfaces_card_dividers_switch_slider_and_footer() {
        let mut settings = SettingsState {
            open: true,
            hovered: Some(SettingsHit::Close),
            ..SettingsState::default()
        };
        let rows = settings.rows_for_active_category();
        let kinds: Vec<SettingControlKind> = rows.iter().map(|r| r.kind).collect();
        settings.layout = SettingsLayout::compute(1000.0, 700.0, 32.0, 1.0, &kinds);

        let preset = &THEME_PRESETS[0];
        let colors =
            TabBarColors::from_palette(preset.background, preset.foreground, preset.normal[4]);
        let palette = SettingsPalette::from_colors(&colors);
        let rects = build_settings_overlay_rects(&settings, &rows, &palette, 1.0);

        // Backdrop starts below tab bar at 0.48 alpha.
        let backdrop = &rects[0];
        assert_eq!(backdrop.x, 0.0);
        assert_eq!(backdrop.y, 32.0);
        assert_eq!(backdrop.width, 1000.0);
        assert_eq!(backdrop.height, 668.0);
        assert!((backdrop.alpha - 0.48).abs() < f32::EPSILON);

        // Two-layer drop shadow behind panel_rect.
        assert!(rects.iter().any(|r| {
            r.x == settings.layout.panel_rect.x + 2.0
                && r.y == settings.layout.panel_rect.y + 6.0
                && (r.alpha - 0.24).abs() < f32::EPSILON
        }));
        assert!(rects.iter().any(|r| {
            r.x == settings.layout.panel_rect.x
                && r.y == settings.layout.panel_rect.y + 2.0
                && (r.alpha - 0.18).abs() < f32::EPSILON
        }));

        // Active category draws full-row accent selection pill (no 3px vertical bar).
        let active_cat_rect = settings.layout.category_rects[0].1;
        assert!(rects.iter().any(|r| {
            r.x == active_cat_rect.x
                && r.y == active_cat_rect.y
                && r.width == active_cat_rect.width
                && r.height == active_cat_rect.height
                && r.color == palette.active_sidebar_bg
        }));
        assert!(!rects.iter().any(|r| {
            r.x == active_cat_rect.x
                && r.y == active_cat_rect.y
                && r.width == 3.0
                && r.height == active_cat_rect.height
        }));

        // Grouped form card fill & inset horizontal row dividers (row_idx > 0).
        let card = settings.layout.card_rect;
        assert!(rects.iter().any(|r| {
            r.x == card.x
                && r.y == card.y
                && r.width == card.width
                && r.height == card.height
                && r.color == palette.card_bg
        }));
        let row1 = settings.layout.rows[1].row_rect;
        assert!(rects.iter().any(|r| {
            r.x == card.x + 14.0
                && r.y == row1.y
                && r.width == card.width - 28.0
                && r.height == 1.0
                && r.color == palette.row_divider
        }));

        // Selected row 0 uses quiet focus_bg fill (no heavy 2px left accent bar).
        let row0 = settings.layout.rows[0].row_rect;
        assert!(rects.iter().any(|r| {
            r.x == row0.x
                && r.y == row0.y
                && r.width == row0.width
                && r.height == row0.height
                && r.color == palette.focus_bg
        }));
        assert!(!rects.iter().any(|r| {
            r.x == row0.x
                && r.y == row0.y
                && r.width == 2.0
                && r.height == row0.height
                && r.color == palette.accent
        }));

        // Close hover highlight is present.
        assert!(rects.iter().any(|r| {
            r.x == settings.layout.close_rect.x
                && r.y == settings.layout.close_rect.y
                && r.color == palette.control_hover_bg
        }));

        // Footer buttons (Reset, Cancel, Save) are rendered cleanly.
        assert!(rects.iter().any(|r| {
            r.x == settings.layout.reset_rect.x
                && r.y == settings.layout.reset_rect.y
                && r.width == settings.layout.reset_rect.width
                && r.height == settings.layout.reset_rect.height
                && r.color == palette.control_bg
        }));
        assert!(rects.iter().any(|r| {
            r.x == settings.layout.cancel_rect.x
                && r.y == settings.layout.cancel_rect.y
                && r.width == settings.layout.cancel_rect.width
                && r.height == settings.layout.cancel_rect.height
                && r.color == palette.control_bg
        }));
        // Clean Save button uses neutral control_bg; dirty Save uses prominent accent save_bg.
        assert!(rects.iter().any(|r| {
            r.x == settings.layout.save_rect.x
                && r.y == settings.layout.save_rect.y
                && r.width == settings.layout.save_rect.width
                && r.height == settings.layout.save_rect.height
                && r.color == palette.control_bg
        }));
        settings.dirty = true;
        let dirty_rects = build_settings_overlay_rects(&settings, &rows, &palette, 1.0);
        assert!(dirty_rects.iter().any(|r| {
            r.x == settings.layout.save_rect.x
                && r.y == settings.layout.save_rect.y
                && r.width == settings.layout.save_rect.width
                && r.height == settings.layout.save_rect.height
                && r.color == palette.save_bg
        }));
        settings.dirty = false;

        // Slider row (Opacity at index 2 in Appearance) draws track, filled bar, and 8x8 thumb.
        assert_eq!(settings.category, SettingsCategory::Appearance);
        let track = settings.layout.rows[2].slider_track_rect.expect("opacity slider track");
        assert!(rects.iter().any(|r| {
            r.x == track.x
                && r.y == track.y
                && r.width == track.width
                && r.height == track.height
                && r.color == palette.separator
        }));
        assert!(rects.iter().any(|r| {
            r.x == track.x
                && r.y == track.y
                && (r.width - track.width).abs() < 0.01
                && r.height == track.height
                && r.color == palette.accent
        }));
        assert!(rects.iter().any(|r| {
            r.width == 8.0 && r.height == 8.0 && r.color == palette.switch_thumb
        }));

        // Toggle row in TabsAndWindow renders macOS switch track + sliding thumb (on vs off).
        settings.select_category(SettingsCategory::TabsAndWindow);
        settings.draft.copy_on_select = true;
        let tab_rows = settings.rows_for_active_category();
        let tab_kinds: Vec<SettingControlKind> = tab_rows.iter().map(|r| r.kind).collect();
        settings.layout = SettingsLayout::compute(1000.0, 700.0, 32.0, 1.0, &tab_kinds);
        let on_rects = build_settings_overlay_rects(&settings, &tab_rows, &palette, 1.0);
        let switch_track = settings.layout.rows[1].switch_track_rect.expect("switch track");
        let thumb_on = settings.layout.rows[1].switch_thumb_on_rect.expect("thumb on");
        let thumb_off = settings.layout.rows[1].switch_thumb_off_rect.expect("thumb off");
        assert!(on_rects.iter().any(|r| {
            r.x == switch_track.x
                && r.y == switch_track.y
                && r.width == switch_track.width
                && r.height == switch_track.height
                && r.color == palette.switch_on_bg
        }));
        assert!(on_rects.iter().any(|r| {
            r.x == thumb_on.x
                && r.y == thumb_on.y
                && r.width == thumb_on.width
                && r.height == thumb_on.height
                && r.color == palette.switch_thumb
        }));

        settings.draft.copy_on_select = false;
        let tab_rows_off = settings.rows_for_active_category();
        let off_rects = build_settings_overlay_rects(&settings, &tab_rows_off, &palette, 1.0);
        assert!(off_rects.iter().any(|r| {
            r.x == switch_track.x
                && r.y == switch_track.y
                && r.width == switch_track.width
                && r.height == switch_track.height
                && r.color == palette.switch_off_bg
        }));
        assert!(off_rects.iter().any(|r| {
            r.x == thumb_off.x
                && r.y == thumb_off.y
                && r.width == thumb_off.width
                && r.height == thumb_off.height
                && r.color == palette.switch_thumb
        }));

        // About category: Action button draws control_hover_bg fill + accent border when hovered.
        settings.select_category(SettingsCategory::About);
        settings.hovered = Some(SettingsHit::RowAction(2));
        let about_rows = settings.rows_for_active_category();
        let about_kinds: Vec<SettingControlKind> = about_rows.iter().map(|r| r.kind).collect();
        settings.layout = SettingsLayout::compute(1000.0, 700.0, 32.0, 1.0, &about_kinds);
        let about_rects = build_settings_overlay_rects(&settings, &about_rows, &palette, 1.0);
        let open_file_rect = settings.layout.rows[2].action_rect.expect("open file action rect");
        assert!(about_rects.iter().any(|r| {
            r.x == open_file_rect.x
                && r.y == open_file_rect.y
                && r.width == open_file_rect.width
                && r.height == open_file_rect.height
                && r.color == palette.control_hover_bg
        }));
        assert!(about_rects.iter().any(|r| {
            r.x == open_file_rect.x
                && r.y == open_file_rect.y
                && r.width == open_file_rect.width
                && r.height == 1.0
                && r.color == palette.accent
        }));

        // Degenerate zero-size window emits zero rects without panicking.
        settings.layout = SettingsLayout::compute(0.0, 0.0, 0.0, 1.0, &kinds);
        let empty_rects = build_settings_overlay_rects(&settings, &rows, &palette, 1.0);
        assert!(empty_rects.is_empty());
    }

    #[test]
    fn tail_clip_chars_preserves_unicode_tail_and_handles_zero_cap() {
        assert_eq!(tail_clip_chars("hello", 0), "");
        assert_eq!(tail_clip_chars("hello", 10), "hello");
        assert_eq!(tail_clip_chars("hello world", 5), "world");
        assert_eq!(tail_clip_chars("αβγδεζ", 3), "δεζ");
    }

    #[test]
    fn build_profile_menu_rects_draws_shadow_panel_hover_and_border() {
        use crate::settings::shells::ShellOption;

        let mut menu = ProfileMenuState::default();
        menu.open_with(vec![
            ShellOption { label: "Auto (Default)".to_string(), program: None },
            ShellOption {
                label: "PowerShell 7 (pwsh.exe)".to_string(),
                program: Some("pwsh.exe".to_string()),
            },
        ]);
        menu.hovered = Some(1);
        menu.layout = ProfileMenuLayout::compute(300.0, 32.0, 900.0, 600.0, 1.0, 8.0, 16.0, 2, 16);

        let preset = &THEME_PRESETS[0];
        let colors =
            TabBarColors::from_palette(preset.background, preset.foreground, preset.normal[4]);
        let rects = build_profile_menu_rects(&menu, &colors, 900.0, 600.0, 1.0);

        // Panel background rect matches panel_rect.
        assert!(rects.iter().any(|r| {
            r.x == menu.layout.panel_rect.x
                && r.y == menu.layout.panel_rect.y
                && r.width == menu.layout.panel_rect.width
                && r.height == menu.layout.panel_rect.height
                && r.color == colors.bar_bg
        }));

        // Hovered row highlight + 2px left accent bar are present.
        let item1 = menu.layout.items[1];
        assert!(rects.iter().any(|r| {
            r.x == item1.x
                && r.y == item1.y
                && r.width == item1.width
                && r.height == item1.height
                && r.color == colors.hover_tab_bg
        }));
        assert!(rects.iter().any(|r| {
            r.x == item1.x
                && r.y == item1.y
                && r.width == 2.0
                && r.height == item1.height
                && r.color == colors.accent
        }));
    }
}
