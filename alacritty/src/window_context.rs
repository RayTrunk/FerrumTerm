//! Terminal window context.

use std::error::Error;
use std::fs::File;
use std::io::Write;
use std::mem;
#[cfg(not(windows))]
use std::os::unix::io::AsRawFd;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use glutin::config::Config as GlutinConfig;
use glutin::display::GetGlDisplay;
#[cfg(all(feature = "x11", not(any(target_os = "macos", windows))))]
use glutin::platform::x11::X11GlConfigExt;
use log::{error, info};
use serde_json as json;
use winit::event::{
    ElementState, Event as WinitEvent, Ime, KeyEvent, Modifiers, MouseButton, MouseScrollDelta,
    WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::raw_window_handle::HasDisplayHandle;
use winit::window::{CursorIcon, WindowId};

use alacritty_terminal::event::{Event as TerminalEvent, Notify, OnResize};
use alacritty_terminal::event_loop::{EventLoop as PtyEventLoop, Notifier};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::Direction;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::NamedColor;

use crate::cli::{ParsedOptions, WindowOptions};
use crate::clipboard::Clipboard;
use crate::config::UiConfig;
use crate::config::ui_config::Program;
use crate::display::Display;
use crate::display::window::{ImeInhibitor, Window};
use crate::event::{
    ActionContext, Event, EventProxy, EventType, Mouse, SearchState, TouchPurpose,
};
#[cfg(unix)]
use crate::logging::LOG_TARGET_IPC_CONFIG;
use crate::message_bar::{Message, MessageBuffer, MessageType};
use crate::scheduler::{Scheduler, TimerId, Topic};
use crate::settings::layout::{SettingsHit, SettingsLayout};
use crate::settings::{self, SettingControlKind, SettingsAction, SettingsDraft, SettingsState};
use crate::tabs::bar::{ProfileMenuLayout, TabBarHit, TabBarState};
use crate::tabs::{
    CloseConfirmGuard, CloseOutcome, CloseTarget, LOG_TARGET_CLOSE_CONFIRM, Tab, TabCommand,
    TabDragState, TabId, TabManager, TabRenameState, format_tab_title,
};
use crate::{input, renderer};

/// Event context for one individual Alacritty window.
pub struct WindowContext {
    pub message_buffer: MessageBuffer,
    pub display: Display,
    pub dirty: bool,
    pub tab_bar: TabBarState,
    pub settings: SettingsState,
    pub command_palette: crate::palette::CommandPaletteState,
    tabs: TabManager<Tab>,
    tab_commands: Vec<TabCommand>,
    close_confirm: CloseConfirmGuard,
    last_tab_click: Option<(usize, Instant, f32, f32)>,
    last_cursor_pos: (f32, f32),
    cursor_inside_window: bool,
    suppressed_mouse_releases: Vec<MouseButton>,
    event_queue: Vec<WinitEvent<Event>>,
    prev_bell_cmd: Option<Instant>,
    modifiers: Modifiers,
    mouse: Mouse,
    touch: TouchPurpose,
    occluded: bool,
    preserve_title: bool,
    window_focused: bool,
    window_options: WindowOptions,
    window_config: ParsedOptions,
    config: Rc<UiConfig>,
}

impl WindowContext {
    /// Create initial window context that does bootstrapping the graphics API we're going to use.
    pub fn initial(
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<Event>,
        config: Rc<UiConfig>,
        mut options: WindowOptions,
    ) -> Result<Self, Box<dyn Error>> {
        let raw_display_handle = event_loop.display_handle().unwrap().as_raw();

        let mut identity = config.window.identity.clone();
        options.window_identity.override_identity_config(&mut identity);

        // Windows has different order of GL platform initialization compared to any other platform;
        // it requires the window first.
        #[cfg(windows)]
        let window = Window::new(event_loop, &config, &identity, &mut options)?;
        #[cfg(windows)]
        let raw_window_handle = Some(window.raw_window_handle());

        #[cfg(not(windows))]
        let raw_window_handle = None;

        let gl_display = renderer::platform::create_gl_display(
            raw_display_handle,
            raw_window_handle,
            config.debug.prefer_egl,
        )?;
        let gl_config = renderer::platform::pick_gl_config(&gl_display, raw_window_handle)?;

        #[cfg(not(windows))]
        let window = Window::new(
            event_loop,
            &config,
            &identity,
            &mut options,
            #[cfg(all(feature = "x11", not(any(target_os = "macos", windows))))]
            gl_config.x11_visual(),
        )?;

        // Create context.
        let gl_context =
            renderer::platform::create_gl_context(&gl_display, &gl_config, raw_window_handle)?;

        let display = Display::new(window, gl_context, &config, false)?;

        Self::new(display, config, options, proxy)
    }

    /// Create additional context with the graphics platform other windows are using.
    pub fn additional(
        gl_config: &GlutinConfig,
        event_loop: &ActiveEventLoop,
        proxy: EventLoopProxy<Event>,
        config: Rc<UiConfig>,
        mut options: WindowOptions,
        config_overrides: ParsedOptions,
    ) -> Result<Self, Box<dyn Error>> {
        let gl_display = gl_config.display();

        let mut identity = config.window.identity.clone();
        options.window_identity.override_identity_config(&mut identity);

        // Check if new window will be opened as a tab.
        // This must be done before `Window::new()`, which unsets `window_tabbing_id`.
        #[cfg(target_os = "macos")]
        let tabbed = options.window_tabbing_id.is_some();
        #[cfg(not(target_os = "macos"))]
        let tabbed = false;

        let window = Window::new(
            event_loop,
            &config,
            &identity,
            &mut options,
            #[cfg(all(feature = "x11", not(any(target_os = "macos", windows))))]
            gl_config.x11_visual(),
        )?;

        // Create context.
        let raw_window_handle = window.raw_window_handle();
        let gl_context =
            renderer::platform::create_gl_context(&gl_display, gl_config, Some(raw_window_handle))?;

        let display = Display::new(window, gl_context, &config, tabbed)?;

        let mut window_context = Self::new(display, config, options, proxy)?;

        // Set the config overrides at startup.
        //
        // These are already applied to `config`, so no update is necessary.
        window_context.window_config = config_overrides;

        Ok(window_context)
    }

    /// Create a new terminal window context.
    fn new(
        display: Display,
        config: Rc<UiConfig>,
        options: WindowOptions,
        proxy: EventLoopProxy<Event>,
    ) -> Result<Self, Box<dyn Error>> {
        let preserve_title = options.window_identity.title.is_some();
        let window_focused = true;
        let initial_tab = Self::spawn_tab(
            TabId(0),
            &display,
            &config,
            &options,
            None,
            None,
            proxy,
            window_focused,
        )?;

        // Create context for the Alacritty window.
        Ok(WindowContext {
            preserve_title,
            tabs: TabManager::new(initial_tab),
            tab_bar: TabBarState::default(),
            settings: SettingsState::default(),
            command_palette: crate::palette::CommandPaletteState::default(),
            tab_commands: Vec::new(),
            last_tab_click: None,
            last_cursor_pos: (0.0, 0.0),
            cursor_inside_window: false,
            suppressed_mouse_releases: Vec::new(),
            display,
            config,
            window_options: options,
            window_focused,
            prev_bell_cmd: Default::default(),
            close_confirm: Default::default(),
            message_buffer: Default::default(),
            window_config: Default::default(),
            event_queue: Default::default(),
            modifiers: Default::default(),
            occluded: Default::default(),
            mouse: Default::default(),
            touch: Default::default(),
            dirty: Default::default(),
        })
    }

    /// Spawn a new terminal tab and its backing PTY I/O loop.
    fn spawn_tab(
        id: TabId,
        display: &Display,
        config: &UiConfig,
        options: &WindowOptions,
        shell_override: Option<Program>,
        working_dir_override: Option<std::path::PathBuf>,
        proxy: EventLoopProxy<Event>,
        is_focused: bool,
    ) -> Result<Tab, Box<dyn Error>> {
        let mut pty_config = config.pty_config();
        options.terminal_options.override_pty_config(&mut pty_config);
        let override_label = shell_override.as_ref().map(|prog| prog.program().to_string());
        if let Some(program) = shell_override {
            pty_config.shell = Some(program.into());
        }
        if let Some(dir) = working_dir_override {
            if dir.is_dir() {
                pty_config.working_directory = Some(dir);
            }
        }

        info!(
            "PTY dimensions: {:?} x {:?}",
            display.size_info.screen_lines(),
            display.size_info.columns()
        );

        let event_proxy = EventProxy::new(proxy, display.window.id(), id);

        // Create the terminal.
        //
        // This object contains all of the state about what's being displayed. It's
        // wrapped in a clonable mutex since both the I/O loop and display need to
        // access it.
        let mut terminal = Term::new(config.term_options(), &display.size_info, event_proxy.clone());
        terminal.is_focused = is_focused;
        let terminal = Arc::new(FairMutex::new(terminal));

        // Create the PTY.
        //
        // The PTY forks a process to run the shell on the slave side of the
        // pseudoterminal. A file descriptor for the master side is retained for
        // reading/writing to the shell.
        let pty = tty::new(&pty_config, display.size_info.into(), display.window.id().into())?;

        #[cfg(windows)]
        let shell_pid = pty.child_watcher().pid().map(std::num::NonZeroU32::get);
        #[cfg(not(windows))]
        let master_fd = pty.file().as_raw_fd();
        #[cfg(not(windows))]
        let shell_pid = pty.child().id();

        // Create the pseudoterminal I/O loop.
        //
        // PTY I/O is ran on another thread as to not occupy cycles used by the
        // renderer and input processing. Note that access to the terminal state is
        // synchronized since the I/O loop updates the state, and the display
        // consumes it periodically.
        let event_loop = PtyEventLoop::new(
            Arc::clone(&terminal),
            event_proxy.clone(),
            pty,
            pty_config.drain_on_exit,
            config.debug.ref_test,
        )?;

        // The event loop channel allows write requests from the event processor
        // to be sent to the pty loop and ultimately written to the pty.
        let loop_tx = event_loop.channel();

        // Kick off the I/O thread.
        let _io_thread = event_loop.spawn();

        // Start cursor blinking, in case `Focused` isn't sent on startup.
        if config.cursor.style().blinking {
            event_proxy.send_event(EventType::Terminal(id, TerminalEvent::CursorBlinkingChange));
        }

        let title = override_label
            .as_deref()
            .map(format_tab_title)
            .unwrap_or_else(|| format_tab_title(&config.window.identity.title));

        Ok(Tab {
            id,
            terminal,
            notifier: Notifier(loop_tx),
            title,
            custom_title: None,
            search_state: Default::default(),
            inline_search_state: Default::default(),
            cursor_blink_timed_out: Default::default(),
            ssh_state: Default::default(),
            working_directory: pty_config.working_directory.clone(),
            split: None,
            #[cfg(windows)]
            shell_pid,
            #[cfg(not(windows))]
            master_fd,
            #[cfg(not(windows))]
            shell_pid,
        })
    }

    /// Return whether `tab_id` belongs to the active tab (primary or secondary split pane).
    pub fn is_active_tab(&self, tab_id: TabId) -> bool {
        let active = self.tabs.active();
        active.id == tab_id
            || active.split.as_ref().is_some_and(|split| split.secondary.id == tab_id)
    }

    /// Extract up to `max_lines` non-empty trimmed lines scanning upwards from the viewport bottom.
    fn extract_recent_non_empty_lines(
        term: &Term<EventProxy>,
        max_lines: usize,
    ) -> Vec<String> {
        use alacritty_terminal::grid::Dimensions;
        use alacritty_terminal::index::{Column, Line};

        let grid = term.grid();
        let screen_lines = grid.screen_lines();
        let cols = grid.columns();
        let mut lines = Vec::with_capacity(max_lines);

        for row in (0..screen_lines).rev() {
            let line_idx = Line(row as i32);
            let mut text = String::with_capacity(cols);
            for col in 0..cols {
                text.push(grid[line_idx][Column(col)].c);
            }
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_owned());
                if lines.len() >= max_lines {
                    break;
                }
            }
        }

        lines
    }

    /// Poll tabs for closed/disconnected SSH sessions (Windows process tree + output fallback).
    pub fn poll_ssh_sessions(&mut self, scheduler: &mut Scheduler) {
        let now = std::time::Instant::now();
        #[cfg(windows)]
        let snapshot = crate::ssh::snapshot_processes();

        let mut closed_events = Vec::new();
        let mut ssh_indicator_changed = false;
        for tab in self.tabs.tabs_mut() {
            let was_ssh_active = tab.ssh_state.active_ssh_pid.is_some();
            let mut event = None;

            #[cfg(windows)]
            if let (Some(shell_pid), Some(entries)) = (tab.shell_pid, snapshot.as_deref()) {
                let terminal = Arc::clone(&tab.terminal);
                event = crate::ssh::poll_tab_ssh_process(
                    tab.id,
                    shell_pid,
                    &tab.title,
                    &mut tab.ssh_state,
                    entries,
                    || {
                        let term = terminal.lock();
                        Self::extract_recent_non_empty_lines(&term, 5)
                    },
                    now,
                );
            }

            if tab.ssh_state.active_ssh_pid.is_some() != was_ssh_active {
                ssh_indicator_changed = true;
            }

            // Fallback for WSL / nested SSH where Win32 cannot observe Linux child processes.
            if event.is_none() && tab.ssh_state.active_ssh_pid.is_none() {
                let recent_lines = {
                    let term = tab.terminal.lock();
                    Self::extract_recent_non_empty_lines(&term, 5)
                };
                event = crate::ssh::check_tab_ssh_output_lines(
                    tab.id,
                    &mut tab.ssh_state,
                    &recent_lines,
                    now,
                );
            }

            if let Some(ev) = event {
                closed_events.push(ev);
            }

            // Also monitor SSH sessions inside the tab's secondary split pane when present.
            if let Some(split) = tab.split.as_mut() {
                let sec_was_ssh = split.secondary.ssh_state.active_ssh_pid.is_some();
                let mut sec_event = None;

                #[cfg(windows)]
                if let (Some(shell_pid), Some(entries)) =
                    (split.secondary.shell_pid, snapshot.as_deref())
                {
                    let terminal = Arc::clone(&split.secondary.terminal);
                    sec_event = crate::ssh::poll_tab_ssh_process(
                        split.secondary.id,
                        shell_pid,
                        &tab.title,
                        &mut split.secondary.ssh_state,
                        entries,
                        || {
                            let term = terminal.lock();
                            Self::extract_recent_non_empty_lines(&term, 5)
                        },
                        now,
                    );
                }

                if split.secondary.ssh_state.active_ssh_pid.is_some() != sec_was_ssh {
                    ssh_indicator_changed = true;
                }

                if sec_event.is_none() && split.secondary.ssh_state.active_ssh_pid.is_none() {
                    let recent_lines = {
                        let term = split.secondary.terminal.lock();
                        Self::extract_recent_non_empty_lines(&term, 5)
                    };
                    sec_event = crate::ssh::check_tab_ssh_output_lines(
                        split.secondary.id,
                        &mut split.secondary.ssh_state,
                        &recent_lines,
                        now,
                    );
                }

                if let Some(ev) = sec_event {
                    closed_events.push(ev);
                }
            }
        }

        if ssh_indicator_changed {
            self.dirty = true;
        }

        for event in closed_events {
            self.handle_ssh_session_closed(event, scheduler);
        }
    }

    /// Reset stuck terminal modes, restore pre-SSH tab title, and display the SSH close banner.
    pub fn handle_ssh_session_closed(
        &mut self,
        event: crate::ssh::SshSessionClosed,
        scheduler: &mut Scheduler,
    ) {
        let is_active = self.is_active_tab(event.tab_id);
        let Some(tab) = self.tabs.tabs_mut().iter_mut().find(|t| {
            t.id == event.tab_id || t.split.as_ref().is_some_and(|s| s.secondary.id == event.tab_id)
        }) else {
            return;
        };

        // 1. Cleanly exit alt-screen and reset stuck remote TUI modes without wiping scrollback.
        if let Some(split) = tab.split.as_ref().filter(|s| s.secondary.id == event.tab_id) {
            let mut term = split.secondary.terminal.lock();
            term.reset_ssh_session_modes();
        } else {
            let mut term = tab.terminal.lock();
            term.reset_ssh_session_modes();
        }

        // 2. Restore pre-SSH tab title if the user has not set a custom title.
        if tab.custom_title.is_none() {
            if let Some(prev_title) = tab.ssh_state.pre_ssh_title.take() {
                tab.title = prev_title;
            }
        } else {
            tab.ssh_state.pre_ssh_title = None;
        }

        let background_tab_title = (!is_active).then(|| tab.display_title());

        // 3. Push differentiated Info / Warning banner to MessageBuffer.
        let (text, ty) =
            crate::ssh::format_ssh_notice(&event, background_tab_title.as_deref());
        self.message_buffer.remove_target(crate::ssh::LOG_TARGET_SSH);
        let mut msg = Message::new(text, ty);
        msg.set_target(crate::ssh::LOG_TARGET_SSH.into());
        self.message_buffer.push(msg);

        // 4. Auto-dismiss subtle Info notices after 4s; keep Warning banners until dismissed.
        let window_id = self.id();
        let dismiss_timer = TimerId::new(Topic::SshNoticeDismiss, window_id);
        scheduler.unschedule(dismiss_timer);
        if ty == MessageType::Info {
            scheduler.schedule(
                Event::new(EventType::SshNoticeDismiss, window_id),
                crate::ssh::SSH_INFO_DISMISS_DURATION,
                false,
                dismiss_timer,
            );
        }

        self.display.pending_update.dirty = true;
        self.flush_message_bar_layout();
    }

    /// Remove any SSH close notice banner and immediately reclaim its bottom viewport row.
    pub fn dismiss_ssh_notice(&mut self) {
        if !self.message_buffer.is_empty() {
            self.message_buffer.remove_target(crate::ssh::LOG_TARGET_SSH);
            self.display.pending_update.dirty = true;
            self.flush_message_bar_layout();
        }
    }

    /// Immediately flush pending `DisplayUpdate` so `MessageBuffer` lines reserve/release bottom space.
    pub fn flush_message_bar_layout(&mut self) {
        let old_is_searching = self.tabs.active().search_state.history_index.is_some();
        self.flush_pending_display_update(old_is_searching);
    }

    /// Handle a terminal `Exit` event for `tab_id`.
    ///
    /// Returns `true` when the exiting tab was the last tab and the window should close.
    pub fn handle_tab_exit(&mut self, tab_id: TabId) -> bool {
        if self.display.window.hold {
            return false;
        }

        let Some(idx) = self.tabs.index_by_id(tab_id) else {
            // Check if a secondary split pane exited inside any tab.
            let size_info = self.display.size_info;
            for tab in self.tabs.tabs_mut() {
                if tab.split.as_ref().is_some_and(|split| split.secondary.id == tab_id) {
                    tab.split = None;
                    {
                        let mut term = tab.terminal.lock();
                        term.is_focused = self.window_focused;
                        term.resize(size_info);
                    }
                    tab.notifier.on_resize(size_info.into());
                    self.dirty = true;
                    return false;
                }
            }
            return false;
        };

        // If the primary pane exited while a secondary split pane is alive, promote secondary.
        let size_info = self.display.size_info;
        if let Some(split) = self.tabs.tabs_mut()[idx].split.take() {
            let tab = &mut self.tabs.tabs_mut()[idx];
            split.secondary.promote_into(tab);
            {
                let mut term = tab.terminal.lock();
                term.is_focused = self.window_focused;
                term.resize(size_info);
            }
            tab.notifier.on_resize(size_info.into());
            self.dirty = true;
            return false;
        }

        self.close_tab_at(idx)
    }

    /// Open a native Telnet session in a new tab.
    fn create_telnet_tab(
        &mut self,
        target: crate::connections::TelnetTarget,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        self.commit_tab_rename();
        self.close_profile_menu();
        let id = self.tabs.next_id();
        let title = target.display_title();
        let proxy = EventProxy::new(event_proxy.clone(), self.id(), id);
        let mut terminal = Term::new(self.config.term_options(), &self.display.size_info, proxy.clone());
        terminal.is_focused = self.window_focused;
        let terminal = Arc::new(FairMutex::new(terminal));

        match crate::connections::spawn_telnet_session(
            target,
            self.display.size_info.into(),
            Arc::clone(&terminal),
            proxy,
        ) {
            Ok(notifier) => {
                let tab = Tab {
                    id,
                    terminal,
                    notifier,
                    title,
                    custom_title: None,
                    search_state: Default::default(),
                    inline_search_state: Default::default(),
                    cursor_blink_timed_out: Default::default(),
                    ssh_state: Default::default(),
                    working_directory: None,
                    split: None,
                    #[cfg(windows)]
                    shell_pid: None,
                    #[cfg(not(windows))]
                    master_fd: 0,
                    #[cfg(not(windows))]
                    shell_pid: 0,
                };
                let old_active_id = self.tabs.active().id;
                self.tabs.push_and_activate(tab);
                self.sync_active_tab_state(Some(old_active_id));
            },
            Err(err) => {
                error!("Failed to open Telnet session: {err}");
            },
        }
    }

    /// Open a native Windows Serial COM-port session in a new tab.
    fn create_serial_tab(
        &mut self,
        target: crate::connections::SerialTarget,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        self.commit_tab_rename();
        self.close_profile_menu();
        let id = self.tabs.next_id();
        let title = target.display_title();
        let proxy = EventProxy::new(event_proxy.clone(), self.id(), id);
        let mut terminal = Term::new(self.config.term_options(), &self.display.size_info, proxy.clone());
        terminal.is_focused = self.window_focused;
        let terminal = Arc::new(FairMutex::new(terminal));

        match crate::connections::spawn_serial_session(target, Arc::clone(&terminal), proxy) {
            Ok(notifier) => {
                let tab = Tab {
                    id,
                    terminal,
                    notifier,
                    title,
                    custom_title: None,
                    search_state: Default::default(),
                    inline_search_state: Default::default(),
                    cursor_blink_timed_out: Default::default(),
                    ssh_state: Default::default(),
                    working_directory: None,
                    split: None,
                    #[cfg(windows)]
                    shell_pid: None,
                    #[cfg(not(windows))]
                    master_fd: 0,
                    #[cfg(not(windows))]
                    shell_pid: 0,
                };
                let old_active_id = self.tabs.active().id;
                self.tabs.push_and_activate(tab);
                self.sync_active_tab_state(Some(old_active_id));
            },
            Err(err) => {
                error!("Failed to open Serial session: {err}");
            },
        }
    }

    /// Check GitHub Releases on a background thread; when `install_if_available` is true,
    /// downloads, verifies SHA-256, and launches the Setup installer automatically.
    fn trigger_github_update_check(
        &mut self,
        event_proxy: &EventLoopProxy<Event>,
        install_if_available: bool,
    ) {
        let proxy = event_proxy.clone();
        let window_id = self.id();
        let current = env!("CARGO_PKG_VERSION").to_owned();

        let mut start_msg = Message::new(
            format!("Checking GitHub for FerrumTerm updates (current v{current})..."),
            MessageType::Info,
        );
        start_msg.set_target(crate::updater::LOG_TARGET_UPDATE.into());
        self.message_buffer.remove_target(crate::updater::LOG_TARGET_UPDATE);
        self.message_buffer.push(start_msg);
        self.display.pending_update.dirty = true;
        self.flush_message_bar_layout();

        std::thread::Builder::new()
            .name("ferrumterm-updater".into())
            .spawn(move || {
                let send = |text: String, ty: MessageType| {
                    let mut msg = Message::new(text, ty);
                    msg.set_target(crate::updater::LOG_TARGET_UPDATE.into());
                    let _ = proxy.send_event(Event::new(EventType::Message(msg), window_id));
                };

                match crate::updater::check_latest_release_sync(&current) {
                    Ok(Some(info)) => {
                        if !install_if_available {
                            send(
                                format!(
                                    "FerrumTerm v{} is available! Run 'Check & Install GitHub Update' in Ctrl+Shift+P.",
                                    info.version
                                ),
                                MessageType::Info,
                            );
                            return;
                        }
                        send(
                            format!(
                                "Downloading FerrumTerm v{} installer (verifying SHA-256)...",
                                info.version
                            ),
                            MessageType::Info,
                        );
                        match crate::updater::download_and_verify_installer(&info) {
                            Ok(path) => match crate::updater::launch_installer(&path) {
                                Ok(()) => send(
                                    format!(
                                        "Launched FerrumTerm v{} Setup installer.",
                                        info.version
                                    ),
                                    MessageType::Info,
                                ),
                                Err(err) => send(
                                    format!("Update downloaded, failed to launch: {err}"),
                                    MessageType::Warning,
                                ),
                            },
                            Err(err) => send(
                                format!(
                                    "Auto-download failed ({err}). Visit {}",
                                    info.html_url
                                ),
                                MessageType::Warning,
                            ),
                        }
                    },
                    Ok(None) => send(
                        format!("FerrumTerm v{current} is up to date."),
                        MessageType::Info,
                    ),
                    Err(err) => {
                        send(format!("Update check failed: {err}"), MessageType::Warning);
                    },
                }
            })
            .ok();
    }

    /// Save open tab titles and working directories to `session.json`.
    pub fn save_current_session(&mut self, show_notice: bool) {
        let active_index = self.tabs.active_index();
        let tabs = self
            .tabs
            .tabs_mut()
            .iter()
            .map(|tab| crate::session::SavedTab {
                custom_title: tab.custom_title.clone(),
                working_directory: tab.working_directory.clone(),
            })
            .collect();
        let session = crate::session::SavedSession { tabs, active_index };
        if let Err(err) = crate::session::save_default_session(&session) {
            log::warn!("Failed to save session: {err}");
        } else if show_notice {
            let mut msg = Message::new(
                format!("Saved session ({} tab(s)).", session.tabs.len()),
                MessageType::Info,
            );
            msg.set_target("ferrumterm_session".into());
            self.message_buffer.remove_target("ferrumterm_session");
            self.message_buffer.push(msg);
            self.display.pending_update.dirty = true;
            self.flush_message_bar_layout();
        }
    }

    /// Restore tabs from the last saved `session.json`.
    fn restore_saved_session(&mut self, event_proxy: &EventLoopProxy<Event>) {
        let Some(session) = crate::session::load_default_session() else {
            let mut msg = Message::new("No saved session found.".into(), MessageType::Info);
            msg.set_target("ferrumterm_session".into());
            self.message_buffer.remove_target("ferrumterm_session");
            self.message_buffer.push(msg);
            self.display.pending_update.dirty = true;
            self.flush_message_bar_layout();
            return;
        };

        let old_active_id = self.tabs.active().id;
        let mut restored = 0usize;
        for saved in session.tabs {
            let id = self.tabs.next_id();
            if let Ok(mut tab) = Self::spawn_tab(
                id,
                &self.display,
                &self.config,
                &self.window_options,
                None,
                saved.working_directory,
                event_proxy.clone(),
                self.window_focused,
            ) {
                tab.custom_title = saved.custom_title;
                self.tabs.push_and_activate(tab);
                restored += 1;
            }
        }
        if restored > 0 {
            self.sync_active_tab_state(Some(old_active_id));
            let mut msg = Message::new(
                format!("Restored {restored} tab(s) from saved session."),
                MessageType::Info,
            );
            msg.set_target("ferrumterm_session".into());
            self.message_buffer.remove_target("ferrumterm_session");
            self.message_buffer.push(msg);
            self.display.pending_update.dirty = true;
            self.flush_message_bar_layout();
        }
    }

    /// Guard closing a tab that has an active SSH session; requires a second close within 4s.
    fn confirm_tab_close(&mut self, index: usize) -> bool {
        let Some(tab) = self.tabs.tabs_mut().get(index) else {
            return true;
        };
        let has_ssh = tab.ssh_state.active_ssh_pid.is_some()
            || tab.split.as_ref().is_some_and(|s| s.secondary.ssh_state.active_ssh_pid.is_some());
        if !has_ssh {
            self.close_confirm.clear();
            if !self.message_buffer.is_empty() {
                self.message_buffer.remove_target(LOG_TARGET_CLOSE_CONFIRM);
                self.display.pending_update.dirty = true;
            }
            return true;
        }

        let target = CloseTarget::Tab(tab.id);
        let title = tab.display_title();
        if self.close_confirm.check_or_arm(target, Instant::now()) {
            self.message_buffer.remove_target(LOG_TARGET_CLOSE_CONFIRM);
            self.display.pending_update.dirty = true;
            return true;
        }

        self.message_buffer.remove_target(LOG_TARGET_CLOSE_CONFIRM);
        let mut msg = Message::new(
            format!("Active SSH session in '{title}' - close tab again within 4s to confirm."),
            MessageType::Warning,
        );
        msg.set_target(LOG_TARGET_CLOSE_CONFIRM.into());
        self.message_buffer.push(msg);
        self.display.pending_update.dirty = true;
        self.dirty = true;
        false
    }

    /// Guard closing a window with multiple open tabs or any active SSH session.
    fn confirm_window_close(&mut self) -> bool {
        let tab_count = self.tabs.len();
        let ssh_count = self
            .tabs
            .tabs_mut()
            .iter()
            .filter(|tab| {
                tab.ssh_state.active_ssh_pid.is_some()
                    || tab
                        .split
                        .as_ref()
                        .is_some_and(|s| s.secondary.ssh_state.active_ssh_pid.is_some())
            })
            .count();
        if tab_count <= 1 && ssh_count == 0 {
            self.save_current_session(false);
            self.close_confirm.clear();
            self.message_buffer.remove_target(LOG_TARGET_CLOSE_CONFIRM);
            return true;
        }

        if self.close_confirm.check_or_arm(CloseTarget::Window, Instant::now()) {
            self.save_current_session(false);
            self.message_buffer.remove_target(LOG_TARGET_CLOSE_CONFIRM);
            self.display.pending_update.dirty = true;
            return true;
        }

        let warning = if ssh_count > 0 {
            format!(
                "{ssh_count} active SSH session(s) across {tab_count} tab(s) - close window again within 4s to confirm."
            )
        } else {
            format!("{tab_count} tabs open - close window again within 4s to confirm.")
        };

        self.message_buffer.remove_target(LOG_TARGET_CLOSE_CONFIRM);
        let mut msg = Message::new(warning, MessageType::Warning);
        msg.set_target(LOG_TARGET_CLOSE_CONFIRM.into());
        self.message_buffer.push(msg);
        self.display.pending_update.dirty = true;
        self.dirty = true;
        false
    }

    /// Toggle the Command Palette (`Ctrl+Shift+P`).
    fn toggle_command_palette(&mut self) {
        if self.command_palette.open {
            self.command_palette.close();
            self.dirty = true;
            return;
        }

        if self.settings.open {
            self.toggle_settings();
        }
        self.close_profile_menu();
        self.commit_tab_rename();

        let tab_titles: Vec<String> = self.tabs.tabs_mut().iter().map(Tab::display_title).collect();
        let shells = settings::shells::detect_available_shells();
        let ssh_hosts = crate::ssh::load_ssh_config_hosts();
        let serial_ports = crate::connections::detect_serial_ports();
        let items =
            crate::palette::build_palette_items(&tab_titles, &shells, &ssh_hosts, &serial_ports);
        self.command_palette.open_with(items);
        self.display.window.set_mouse_visible(true);
        self.dirty = true;
    }

    /// Handle keyboard navigation and filtering while the Command Palette is open.
    fn handle_command_palette_key_input(
        &mut self,
        key_event: &winit::event::KeyEvent,
        active_tab_id: &mut TabId,
        old_is_searching: &mut bool,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        use winit::keyboard::{Key, NamedKey};

        if key_event.state != ElementState::Pressed {
            return;
        }

        match &key_event.logical_key {
            Key::Named(NamedKey::Escape) => {
                self.command_palette.close();
                self.dirty = true;
            },
            Key::Named(NamedKey::ArrowUp) => {
                self.command_palette.move_selection(-1);
                self.dirty = true;
            },
            Key::Named(NamedKey::ArrowDown) => {
                self.command_palette.move_selection(1);
                self.dirty = true;
            },
            Key::Named(NamedKey::Backspace) => {
                self.command_palette.backspace();
                self.dirty = true;
            },
            Key::Named(NamedKey::Enter) => {
                let action = self.command_palette.selected_action();
                self.command_palette.close();
                self.dirty = true;
                if let Some(action) = action {
                    self.execute_palette_action(
                        action,
                        active_tab_id,
                        old_is_searching,
                        event_proxy,
                    );
                }
            },
            _ => {
                if !self.modifiers.state().control_key()
                    && !self.modifiers.state().alt_key()
                    && !self.modifiers.state().super_key()
                    && let Some(text) = key_event.text.as_deref()
                {
                    self.command_palette.push_str(text);
                    self.dirty = true;
                }
            },
        }
    }

    /// Execute the action chosen in the Command Palette.
    fn execute_palette_action(
        &mut self,
        action: crate::palette::PaletteAction,
        active_tab_id: &mut TabId,
        old_is_searching: &mut bool,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        use crate::palette::PaletteAction;

        match action {
            PaletteAction::NewTab => {
                self.tab_commands.push(TabCommand::CreateNewTab);
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::CloseTab => {
                self.tab_commands.push(TabCommand::CloseActiveTab);
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::OpenSettings => {
                self.toggle_settings();
            },
            PaletteAction::SwitchTab(idx) => {
                self.tab_commands.push(TabCommand::SelectTab(idx));
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::NewTabWithShell(shell) => {
                self.tab_commands.push(TabCommand::CreateTabWithShell(shell));
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::ConnectSshHost(alias) => {
                self.tab_commands.push(TabCommand::CreateTabWithCommand(
                    "ssh".to_string(),
                    vec![alias],
                ));
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::ConnectTelnet(target) => {
                self.create_telnet_tab(target, event_proxy);
            },
            PaletteAction::ConnectSerial(target) => {
                self.create_serial_tab(target, event_proxy);
            },
            PaletteAction::ApplyTheme(preset_idx) => {
                if let Some(preset) = settings::presets::THEME_PRESETS.get(preset_idx) {
                    let mut updated = (*self.config).clone();
                    preset.apply_to_colors(&mut updated.colors);
                    self.update_config(Rc::new(updated));
                }
            },
            PaletteAction::ApplyFont(family) => {
                let mut updated = (*self.config).clone();
                updated.font.set_normal_family(family.to_owned());
                self.update_config(Rc::new(updated));
            },
            PaletteAction::SplitPaneVertical => {
                self.tab_commands.push(TabCommand::SplitPaneVertical);
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::SplitPaneHorizontal => {
                self.tab_commands.push(TabCommand::SplitPaneHorizontal);
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::TogglePaneZoom => {
                self.tab_commands.push(TabCommand::TogglePaneZoom);
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::ClosePane => {
                self.tab_commands.push(TabCommand::ClosePane);
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::ClearTerminal => {
                self.tab_commands.push(TabCommand::ClearTerminal);
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            PaletteAction::SaveSession => {
                self.save_current_session(true);
            },
            PaletteAction::RestoreSession => {
                self.restore_saved_session(event_proxy);
            },
            PaletteAction::CheckForUpdates => {
                self.trigger_github_update_check(event_proxy, true);
            },
        }
    }

    /// Split the active tab vertically or horizontally (or change split orientation if already split).
    fn split_active_tab(
        &mut self,
        direction: crate::panes::SplitDirection,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        let size_info = self.display.size_info;
        let Some(layout) = crate::panes::SplitLayout::compute(&size_info, direction) else {
            return;
        };

        if let Some(split) = self.tabs.active_mut().split.as_mut() {
            split.direction = direction;
            self.sync_tab_split_sizes(self.tabs.active_index());
            self.dirty = true;
            return;
        }

        let pane_id = self.tabs.next_id();
        let inherited_cwd = self.tabs.active().working_directory.clone();
        let pty_config = {
            let mut cfg = self.config.pty_config();
            self.window_options.terminal_options.override_pty_config(&mut cfg);
            if let Some(dir) = inherited_cwd.filter(|d| d.is_dir()) {
                cfg.working_directory = Some(dir);
            }
            cfg
        };
        let proxy = EventProxy::new(event_proxy.clone(), self.id(), pane_id);
        let mut terminal = Term::new(self.config.term_options(), &layout.secondary_dims, proxy.clone());
        terminal.is_focused = self.window_focused;
        let terminal = Arc::new(FairMutex::new(terminal));

        let Ok(pty) = tty::new(&pty_config, layout.secondary_dims.into(), self.id().into()) else {
            return;
        };
        #[cfg(windows)]
        let shell_pid = pty.child_watcher().pid().map(std::num::NonZeroU32::get);

        let Ok(event_loop) = PtyEventLoop::new(
            Arc::clone(&terminal),
            proxy,
            pty,
            pty_config.drain_on_exit,
            self.config.debug.ref_test,
        ) else {
            return;
        };
        let loop_tx = event_loop.channel();
        let _io_thread = event_loop.spawn();

        let secondary = crate::panes::SecondaryPane {
            id: pane_id,
            terminal,
            notifier: Notifier(loop_tx),
            ssh_state: Default::default(),
            #[cfg(windows)]
            shell_pid,
        };

        let active_tab = self.tabs.active_mut();
        {
            let mut primary_term = active_tab.terminal.lock();
            primary_term.is_focused = false;
            primary_term.resize(layout.primary_dims);
        }
        active_tab.notifier.on_resize(layout.primary_dims.into());
        active_tab.split = Some(crate::panes::TabSplit {
            direction,
            secondary,
            active_secondary: true,
            ratio: 0.5,
            zoomed: false,
            dragging_divider: false,
        });
        self.dirty = true;
    }

    /// Toggle keyboard focus between primary and secondary split panes in the active tab.
    fn focus_next_pane(&mut self) {
        let active_tab = self.tabs.active_mut();
        let Some(split) = active_tab.split.as_mut() else {
            return;
        };
        split.active_secondary = !split.active_secondary;
        active_tab.terminal.lock().is_focused = self.window_focused && !split.active_secondary;
        split.secondary.terminal.lock().is_focused = self.window_focused && split.active_secondary;
        self.dirty = true;
    }

    /// Close the currently focused pane in a split tab and restore the remaining pane to full size.
    fn close_active_pane(&mut self) {
        let size_info = self.display.size_info;
        let active_tab = self.tabs.active_mut();
        let Some(split) = active_tab.split.take() else {
            return;
        };

        if !split.active_secondary {
            // Primary was focused: promote secondary into primary (and shut down old primary).
            split.secondary.promote_into(active_tab);
        }

        {
            let mut term = active_tab.terminal.lock();
            term.is_focused = self.window_focused;
            term.resize(size_info);
        }
        active_tab.notifier.on_resize(size_info.into());
        self.dirty = true;
    }

    /// Toggle zoom mode on the focused pane inside a split tab (`Ctrl+Shift+Z`).
    fn toggle_pane_zoom(&mut self) {
        let active_idx = self.tabs.active_index();
        let Some(split) = self.tabs.active_mut().split.as_mut() else {
            return;
        };
        split.zoomed = !split.zoomed;
        split.dragging_divider = false;
        self.sync_tab_split_sizes(active_idx);
        self.dirty = true;
    }

    /// Synchronize primary and secondary pane grid + PTY sizes for tab `idx` when split.
    fn sync_tab_split_sizes(&mut self, idx: usize) {
        let size_info = self.display.size_info;
        let Some(tab) = self.tabs.tabs_mut().get_mut(idx) else {
            return;
        };
        let Some(split) = tab.split.as_mut() else {
            return;
        };

        if split.zoomed {
            if split.active_secondary {
                let mut secondary = split.secondary.terminal.lock();
                if secondary.columns() != size_info.columns()
                    || secondary.screen_lines() != size_info.screen_lines()
                {
                    secondary.resize(size_info);
                    drop(secondary);
                    split.secondary.notifier.on_resize(size_info.into());
                }
            } else {
                let mut primary = tab.terminal.lock();
                if primary.columns() != size_info.columns()
                    || primary.screen_lines() != size_info.screen_lines()
                {
                    primary.resize(size_info);
                    drop(primary);
                    tab.notifier.on_resize(size_info.into());
                }
            }
            return;
        }

        let Some(layout) = crate::panes::SplitLayout::compute_with_ratio(
            &size_info,
            split.direction,
            split.ratio,
        ) else {
            return;
        };

        {
            let mut primary = tab.terminal.lock();
            if primary.columns() != layout.primary_dims.columns
                || primary.screen_lines() != layout.primary_dims.screen_lines
            {
                primary.resize(layout.primary_dims);
                drop(primary);
                tab.notifier.on_resize(layout.primary_dims.into());
            }
        }
        {
            let mut secondary = split.secondary.terminal.lock();
            if secondary.columns() != layout.secondary_dims.columns
                || secondary.screen_lines() != layout.secondary_dims.screen_lines
            {
                secondary.resize(layout.secondary_dims);
                drop(secondary);
                split.secondary.notifier.on_resize(layout.secondary_dims.into());
            }
        }
    }

    /// Close the tab at `index`, returning `true` when it was the last remaining tab.
    fn close_tab_at(&mut self, index: usize) -> bool {
        if index >= self.tabs.len() {
            return false;
        }

        if self.tabs.len() == 1 {
            // Keep the final tab until `WindowContext` is dropped so ref-test output
            // and any in-flight redraw before `CloseWindow` never observe an empty manager.
            return true;
        }

        let closing_id = self.tabs.tabs_mut()[index].id;
        if self.tab_bar.rename.as_ref().is_some_and(|rename| rename.tab_id == closing_id) {
            self.tab_bar.rename = None;
        }
        self.tab_bar.drag = None;
        self.last_tab_click = None;

        let old_active_id = self.tabs.active().id;
        match self.tabs.close_index(index) {
            CloseOutcome::Closed { .. } => {
                self.sync_active_tab_state(Some(old_active_id));
                false
            },
            CloseOutcome::LastTabClosed(_) => true,
            CloseOutcome::InvalidIndex => false,
        }
    }

    /// Route a [`TerminalEvent`] targeting a non-active background tab.
    fn handle_background_terminal_event(&mut self, tab_id: TabId, term_event: TerminalEvent) {
        let Some(tab) = self.tabs.by_id_mut(tab_id) else {
            return;
        };

        match term_event {
            TerminalEvent::Title(title) => {
                tab.title = format_tab_title(&title);
                self.dirty = true;
            },
            TerminalEvent::ResetTitle => {
                tab.title = format_tab_title(&self.config.window.identity.title);
                self.dirty = true;
            },
            TerminalEvent::PtyWrite(text) => {
                tab.notifier.notify(text.into_bytes());
            },
            TerminalEvent::ColorRequest(index, format) => {
                let term_color = tab.terminal.lock().colors()[index];
                let color = match term_color {
                    Some(color) => color,
                    // Ignore cursor color requests unless it was changed.
                    None if index == NamedColor::Cursor as usize => return,
                    None => self.display.colors[index].0,
                };
                tab.notifier.notify(format(color).into_bytes());
            },
            TerminalEvent::TextAreaSizeRequest(format) => {
                let text = format(self.display.size_info.into());
                tab.notifier.notify(text.into_bytes());
            },
            TerminalEvent::Notification { title, body } => {
                let tab_title = tab.display_title();
                crate::notifications::show_desktop_notification(
                    format!("{title} [{tab_title}]"),
                    body.clone(),
                );
                self.message_buffer.remove_target(crate::notifications::LOG_TARGET_NOTIFICATION);
                let mut msg =
                    Message::new(format!("[{tab_title}] {title}: {body}"), MessageType::Info);
                msg.set_target(crate::notifications::LOG_TARGET_NOTIFICATION.into());
                self.message_buffer.push(msg);
                self.display.pending_update.dirty = true;
                self.dirty = true;
            },
            TerminalEvent::WorkingDirectory(dir) => {
                tab.working_directory = Some(dir);
            },
            TerminalEvent::Wakeup
            | TerminalEvent::Bell
            | TerminalEvent::CursorBlinkingChange
            | TerminalEvent::MouseCursorDirty
            | TerminalEvent::ClipboardStore(..)
            | TerminalEvent::ClipboardLoad(..)
            | TerminalEvent::Exit
            | TerminalEvent::ChildExit(_) => (),
        }
    }

    /// Synchronize window focus, title, tab-bar visibility, and damage with the active tab.
    fn sync_active_tab_state(&mut self, old_active_id: Option<TabId>) {
        let new_active_id = self.tabs.active().id;
        if old_active_id != Some(new_active_id) {
            if let Some(old_tab) = old_active_id.and_then(|id| self.tabs.by_id_mut(id)) {
                old_tab.terminal.lock().is_focused = false;
            }
            self.display.cursor_hidden = false;
            self.display.highlighted_hint = None;
            self.display.vi_highlighted_hint = None;
            self.mouse.hint_highlight_dirty = true;
            // Recompute Display::size_info line reservations for the newly active tab's search state.
            self.display.pending_update.dirty = true;
        }

        let active_vi = {
            let mut terminal = self.tabs.active().terminal.lock();
            terminal.is_focused = self.window_focused;
            terminal.mode().contains(TermMode::VI)
        };
        let search_active = self.tabs.active().search_state.history_index.is_some();
        self.display.window.set_ime_inhibitor(ImeInhibitor::VI, active_vi && !search_active);

        self.display.set_tab_bar_visible(self.config.tabs.is_bar_visible(self.tabs.len()));
        // Re-apply split dimensions for every tab that currently has an open split pane.
        let tab_count = self.tabs.len();
        for idx in 0..tab_count {
            self.sync_tab_split_sizes(idx);
        }

        self.ensure_active_tab_visible();
        self.display.damage_tracker.frame().mark_fully_damaged();
        self.display.damage_tracker.next_frame().mark_fully_damaged();
        self.dirty = true;
    }

    /// Refresh tab bar layout and adjust horizontal scroll offset so the active tab is visible.
    fn ensure_active_tab_visible(&mut self) {
        self.refresh_tab_bar_layout();
        let visible = self.tab_bar.layout.visible_count;
        if visible > 0 {
            let prev_offset = self.tab_bar.scroll_offset;
            self.tab_bar.ensure_visible(self.tabs.active_index(), visible, self.tabs.len());
            if self.tab_bar.scroll_offset != prev_offset {
                self.refresh_tab_bar_layout();
                self.dirty = true;
            }
        }
    }

    /// Commit any active inline tab rename into `Tab::custom_title`.
    fn commit_tab_rename(&mut self) -> bool {
        let Some(rename) = self.tab_bar.rename.take() else {
            return false;
        };
        if let Some(tab) = self.tabs.by_id_mut(rename.tab_id) {
            tab.custom_title = rename.finish_title();
        }
        self.dirty = true;
        true
    }

    /// Cancel any active inline tab rename without modifying `Tab::custom_title`.
    fn cancel_tab_rename(&mut self) -> bool {
        if self.tab_bar.rename.take().is_some() {
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Recompute cached shell profile dropdown menu layout.
    fn refresh_profile_menu_layout(&mut self) {
        if !self.tab_bar.profile_menu.open {
            return;
        }
        if self.tab_bar.layout.bar_rect.is_none() {
            self.refresh_tab_bar_layout();
        }
        let size_info = &self.display.size_info;
        let scale_factor = self.display.window.scale_factor as f32;
        let anchor_x = self
            .tab_bar
            .layout
            .new_tab_rect
            .or(self.tab_bar.layout.profile_btn_rect)
            .map_or(0.0, |rect| rect.x);
        let max_label_cols = self
            .tab_bar
            .profile_menu
            .options
            .iter()
            .map(|opt| unicode_width::UnicodeWidthStr::width(opt.label.as_str()))
            .max()
            .unwrap_or(0);
        self.tab_bar.profile_menu.layout = ProfileMenuLayout::compute(
            anchor_x,
            size_info.top_inset(),
            size_info.width(),
            size_info.height(),
            scale_factor,
            size_info.cell_width(),
            size_info.cell_height(),
            self.tab_bar.profile_menu.options.len(),
            max_label_cols,
        );
    }

    /// Close the shell profile dropdown menu if open and schedule full redraw.
    fn close_profile_menu(&mut self) {
        if !self.tab_bar.profile_menu.open {
            return;
        }
        self.tab_bar.profile_menu.close();
        self.display.damage_tracker.frame().mark_fully_damaged();
        self.display.damage_tracker.next_frame().mark_fully_damaged();
        self.dirty = true;

        let top_inset = self.display.size_info.top_inset();
        let (x, y) = self.last_cursor_pos;
        if self.cursor_inside_window
            && top_inset > 0.0
            && y >= 0.0
            && y < top_inset
            && x >= 0.0
            && x < self.display.size_info.width()
        {
            self.refresh_tab_bar_layout();
            self.update_tab_bar_cursor();
        } else if !self.settings.open {
            self.restore_terminal_mouse_cursor();
        }
    }

    /// Toggle the shell profile dropdown menu open/closed.
    fn toggle_profile_menu(&mut self) {
        if self.tab_bar.profile_menu.open {
            self.close_profile_menu();
            return;
        }
        self.commit_tab_rename();
        self.tab_bar.drag = None;
        if self.settings.open {
            self.cancel_settings();
        }
        let shells = settings::shells::detect_available_shells();
        self.tab_bar.profile_menu.open_with(shells);
        self.refresh_profile_menu_layout();
        self.display.damage_tracker.frame().mark_fully_damaged();
        self.display.damage_tracker.next_frame().mark_fully_damaged();
        self.dirty = true;
    }

    /// Create and activate a new tab using the configured default shell.
    fn create_new_tab(&mut self, event_proxy: &EventLoopProxy<Event>) {
        self.create_new_tab_with_shell(None, event_proxy);
    }

    /// Create and activate a new tab with an optional per-tab shell override.
    fn create_new_tab_with_shell(
        &mut self,
        shell_override: Option<String>,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        self.commit_tab_rename();
        self.close_profile_menu();
        let id = self.tabs.next_id();
        let inherited_cwd = self.tabs.active().working_directory.clone();
        match Self::spawn_tab(
            id,
            &self.display,
            &self.config,
            &self.window_options,
            shell_override.map(Program::Just),
            inherited_cwd,
            event_proxy.clone(),
            self.window_focused,
        ) {
            Ok(tab) => {
                let old_active_id = self.tabs.active().id;
                self.tabs.push_and_activate(tab);
                self.sync_active_tab_state(Some(old_active_id));
            },
            Err(err) => {
                error!("Failed to create new tab: {err}");
            },
        }
    }

    /// Create and activate a new tab running a specific command and argument list (e.g. `ssh host`).
    fn create_new_tab_with_command(
        &mut self,
        program: String,
        args: Vec<String>,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        self.commit_tab_rename();
        self.close_profile_menu();
        let id = self.tabs.next_id();
        let label = if program.eq_ignore_ascii_case("ssh") && !args.is_empty() {
            format!("ssh {}", args.join(" "))
        } else {
            program.clone()
        };
        let command = Program::WithArgs { program, args };
        match Self::spawn_tab(
            id,
            &self.display,
            &self.config,
            &self.window_options,
            Some(command),
            None,
            event_proxy.clone(),
            self.window_focused,
        ) {
            Ok(mut tab) => {
                tab.title = format_tab_title(&label);
                let old_active_id = self.tabs.active().id;
                self.tabs.push_and_activate(tab);
                self.sync_active_tab_state(Some(old_active_id));
            },
            Err(err) => {
                error!("Failed to create command tab: {err}");
            },
        }
    }

    /// Recompute cached tab bar geometry and hover state from current window & cursor state.
    fn refresh_tab_bar_layout(&mut self) {
        let was_hovered = self.tab_bar.hovered.is_some();
        let cursor_pos = self.cursor_inside_window.then_some(self.last_cursor_pos);
        let size_info = &self.display.size_info;
        let hover_changed = self.tab_bar.refresh_layout(
            size_info.width(),
            size_info.top_inset(),
            size_info.cell_width(),
            self.display.window.scale_factor as f32,
            self.tabs.len(),
            self.tabs.active_index(),
            cursor_pos,
        );
        if hover_changed {
            self.dirty = true;
        }

        let top_inset = self.display.size_info.top_inset();
        if top_inset > 0.0 && self.cursor_inside_window {
            let (x, y) = self.last_cursor_pos;
            if y >= 0.0 && y < top_inset && x >= 0.0 && x < self.display.size_info.width() {
                self.update_tab_bar_cursor();
            }
        } else if top_inset <= 0.0 && was_hovered {
            self.restore_terminal_mouse_cursor();
        }
    }

    /// Update mouse cursor icon for the current tab bar hover target.
    fn update_tab_bar_cursor(&mut self) {
        let icon = if self.tab_bar.drag.is_some_and(|drag| drag.active) {
            CursorIcon::Grabbing
        } else if match self.tab_bar.hovered {
            Some(TabBarHit::ScrollLeft) => self.tab_bar.layout.can_scroll_left,
            Some(TabBarHit::ScrollRight) => self.tab_bar.layout.can_scroll_right,
            other => other.is_some_and(TabBarHit::is_interactive),
        } {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        };
        self.display.window.set_mouse_cursor(icon);
    }

    /// Restore the terminal mouse cursor when leaving or hiding the tab bar.
    fn restore_terminal_mouse_cursor(&mut self) {
        let mouse_mode = {
            let terminal = self.tabs.active().terminal.lock();
            let mode = *terminal.mode();
            mode.intersects(TermMode::MOUSE_MODE) && !mode.contains(TermMode::VI)
        };
        let cursor = if !self.modifiers.state().shift_key() && mouse_mode {
            CursorIcon::Default
        } else {
            CursorIcon::Text
        };
        self.display.window.set_mouse_cursor(cursor);
    }

    /// Recompute cached Settings overlay geometry and hover state from current display & cursor.
    fn refresh_settings_layout(&mut self) {
        if !self.settings.open {
            return;
        }

        let size_info = &self.display.size_info;
        let rows = self.settings.rows_for_active_category();
        let row_kinds: Vec<SettingControlKind> = rows.iter().map(|row| row.kind).collect();
        self.settings.layout = SettingsLayout::compute(
            size_info.width(),
            size_info.height(),
            size_info.top_inset(),
            self.display.window.scale_factor as f32,
            &row_kinds,
        );

        let top_inset = size_info.top_inset();
        let next_hovered = if self.cursor_inside_window {
            let (x, y) = self.last_cursor_pos;
            (y >= top_inset && x >= 0.0 && x < size_info.width() && y < size_info.height())
                .then(|| self.settings.layout.hit_test(x, y))
        } else {
            None
        };

        if self.settings.hovered != next_hovered {
            self.settings.hovered = next_hovered;
            self.dirty = true;
        }

        if self.cursor_inside_window && self.last_cursor_pos.1 >= top_inset {
            self.update_settings_cursor();
        }
    }

    /// Update mouse cursor icon for the current Settings overlay hover target.
    fn update_settings_cursor(&mut self) {
        let icon = if self.settings.hovered.is_some_and(SettingsHit::is_interactive) {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        };
        self.display.window.set_mouse_cursor(icon);
    }

    /// Open the Settings overlay (or close & revert unsaved edits if already open).
    fn toggle_settings(&mut self) {
        if self.settings.open {
            self.cancel_settings();
            return;
        }

        self.close_profile_menu();
        self.commit_tab_rename();
        self.tab_bar.drag = None;
        self.settings.open_with_config(&self.config);
        self.suppressed_mouse_releases.clear();
        self.mouse.left_button_state = ElementState::Released;
        self.mouse.middle_button_state = ElementState::Released;
        self.mouse.right_button_state = ElementState::Released;
        self.mouse.inside_text_area = false;
        self.display.highlighted_hint = None;
        self.display.vi_highlighted_hint = None;
        self.display.window.set_mouse_visible(true);
        self.refresh_settings_layout();
        self.display.damage_tracker.frame().mark_fully_damaged();
        self.display.damage_tracker.next_frame().mark_fully_damaged();
        self.dirty = true;
    }

    /// Apply `settings.draft` onto `original_config` for live preview in the window.
    fn apply_settings_preview(&mut self) {
        let prev_font_half_pt =
            SettingsDraft::from_config(&self.config, self.settings.original_explorer_menu)
                .font_size_half_pt;
        let base = self.settings.original_config.as_deref().unwrap_or(&self.config);
        let preview = Rc::new(self.settings.draft.apply_to_config(base));
        self.update_config(preview);

        // Changing font size in Settings must update `display.font_size` even if the user
        // previously zoomed with `Ctrl+`/`Ctrl-`.
        if let Some(new_font_size) = settings_preview_font_size_override(
            prev_font_half_pt,
            self.settings.draft.font_size_half_pt,
            self.display.font_size,
            self.config.font.size(),
            self.display.window.scale_factor as f32,
        ) {
            self.display.font_size = new_font_size;
            let font = self.config.font.clone().with_size(self.display.font_size);
            self.display.pending_update.set_font(font);
        }

        self.refresh_settings_layout();
    }

    /// Persist `settings.draft` to `ferrumterm.toml`, sync Explorer menu on Windows, notify all
    /// windows via `EventType::ConfigSaved`, and close Settings when everything succeeds.
    fn save_settings(&mut self, event_proxy: &EventLoopProxy<Event>) {
        match settings::persistence::save_draft(&self.settings.draft) {
            Ok(path) => {
                let mut explorer_error = None;
                if settings::explorer::is_explorer_menu_supported()
                    && self.settings.draft.explorer_context_menu
                        != self.settings.original_explorer_menu
                {
                    match settings::explorer::set_explorer_context_menu_enabled(
                        self.settings.draft.explorer_context_menu,
                    ) {
                        Ok(()) => {
                            self.settings.original_explorer_menu =
                                self.settings.draft.explorer_context_menu;
                        },
                        Err(err) => {
                            explorer_error = Some(err);
                        },
                    }
                }

                let _ = event_proxy.send_event(Event::new(EventType::ConfigSaved(path), None));

                if let Some(err) = explorer_error {
                    self.settings.original_config = Some(Rc::clone(&self.config));
                    self.settings.dirty = false;
                    self.settings.status_message =
                        Some(format!("Saved config, Explorer failed: {err}"));
                    self.dirty = true;
                } else {
                    self.settings.close_after_save();
                    self.finish_closing_settings();
                }
            },
            Err(err) => {
                self.settings.status_message = Some(format!("Save failed: {err}"));
                self.dirty = true;
            },
        }
    }

    /// Close the Settings overlay and revert any unsaved live preview changes.
    fn cancel_settings(&mut self) {
        if let Some(original) = self.settings.close_and_revert() {
            self.update_config(original);
        }

        self.finish_closing_settings();
    }

    /// Restore cursor state and force a full redraw after closing the Settings overlay.
    fn finish_closing_settings(&mut self) {
        let top_inset = self.display.size_info.top_inset();
        let (x, y) = self.last_cursor_pos;
        if self.cursor_inside_window
            && top_inset > 0.0
            && y >= 0.0
            && y < top_inset
            && x >= 0.0
            && x < self.display.size_info.width()
        {
            self.refresh_tab_bar_layout();
            self.update_tab_bar_cursor();
        } else {
            if self.cursor_inside_window
                && x >= 0.0
                && y >= 0.0
                && self.display.size_info.contains_point(x as usize, y as usize)
            {
                self.mouse.x = x as usize;
                self.mouse.y = y as usize;
                self.mouse.inside_text_area = true;
                self.mouse.hint_highlight_dirty = true;
            }
            self.restore_terminal_mouse_cursor();
        }

        self.display.damage_tracker.frame().mark_fully_damaged();
        self.display.damage_tracker.next_frame().mark_fully_damaged();
        self.dirty = true;
    }

    /// Synchronize this window with a reloaded configuration without clobbering an open Settings
    /// panel's unsaved edits or status message.
    pub fn sync_reloaded_config(&mut self, new_config: Rc<UiConfig>, saved_from_settings: bool) {
        if !self.settings.open {
            self.update_config(new_config);
            return;
        }

        if self.settings.dirty {
            if saved_from_settings {
                let effective = self.window_config.override_config_rc(new_config);
                self.settings.sync_reloaded_while_dirty(effective, &mut self.config);
            }
        } else {
            self.update_config(new_config);
            self.settings.original_config = Some(Rc::clone(&self.config));
            if self.settings.status_message.is_none() {
                self.settings.draft =
                    SettingsDraft::from_config(&self.config, self.settings.original_explorer_menu);
                self.settings.available_working_dirs = settings::detect_working_dir_options(
                    self.settings.draft.working_directory.as_deref(),
                );
                self.refresh_settings_layout();
            }
        }
    }

    fn record_suppressed_mouse_press(&mut self, button: MouseButton) {
        if !self.suppressed_mouse_releases.contains(&button) {
            self.suppressed_mouse_releases.push(button);
        }
    }

    fn take_suppressed_mouse_release(&mut self, button: MouseButton) -> bool {
        if let Some(pos) = self.suppressed_mouse_releases.iter().position(|&b| b == button) {
            self.suppressed_mouse_releases.swap_remove(pos);
            true
        } else {
            false
        }
    }

    fn select_settings_row(&mut self, row: usize) {
        if row < self.settings.category.row_count() && self.settings.selected_row != row {
            self.settings.selected_row = row;
            self.dirty = true;
        }
    }

    fn execute_settings_row_action(
        &mut self,
        row: usize,
        event_proxy: &EventLoopProxy<Event>,
    ) -> bool {
        let Some(action) = self.settings.trigger_row_action(row) else {
            return false;
        };

        let message = match action {
            SettingsAction::OpenConfigFile => {
                let seed_draft = self.settings.persisted_seed_draft(&self.config);
                match settings::open_config_file(&seed_draft) {
                    Ok((path, created)) => {
                        if created {
                            let _ = event_proxy.send_event(Event::new(
                                EventType::ConfigSaved(path),
                                self.display.window.id(),
                            ));
                        }
                        "Opened ferrumterm.toml".to_string()
                    },
                    Err(err) => err,
                }
            },
            SettingsAction::OpenConfigFolder => match settings::open_config_folder() {
                Ok(_) => "Opened config folder".to_string(),
                Err(err) => err,
            },
        };
        self.settings.status_message = Some(message);
        self.dirty = true;
        true
    }

    fn handle_settings_cursor_moved(&mut self, x: f32, y: f32) {
        if self.settings.layout.rows.is_empty() {
            self.refresh_settings_layout();
        }
        let hit = self.settings.layout.hit_test(x, y);
        if self.settings.hovered != Some(hit) {
            self.settings.hovered = Some(hit);
            self.dirty = true;
        }
        self.update_settings_cursor();
    }

    fn handle_settings_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        self.display.window.set_mouse_visible(true);
        match state {
            ElementState::Pressed => self.record_suppressed_mouse_press(button),
            ElementState::Released => {
                self.take_suppressed_mouse_release(button);
                return;
            },
        }

        if button != MouseButton::Left {
            return;
        }

        if self.settings.layout.rows.is_empty() {
            self.refresh_settings_layout();
        }

        let (x, y) = self.last_cursor_pos;
        match self.settings.layout.hit_test(x, y) {
            SettingsHit::OutsideBackdrop | SettingsHit::Close | SettingsHit::Cancel => {
                self.cancel_settings();
            },
            SettingsHit::Category(cat) => {
                self.settings.select_category(cat);
                self.refresh_settings_layout();
                self.dirty = true;
            },
            SettingsHit::RowPrev(row) => {
                self.select_settings_row(row);
                if self.settings.adjust_row(row, -1) {
                    self.apply_settings_preview();
                }
            },
            SettingsHit::RowNext(row) => {
                self.select_settings_row(row);
                if self.settings.adjust_row(row, 1) {
                    self.apply_settings_preview();
                }
            },
            SettingsHit::RowToggle(row) => {
                self.select_settings_row(row);
                if self.settings.toggle_row(row) {
                    self.apply_settings_preview();
                }
            },
            SettingsHit::RowAction(row) => {
                self.select_settings_row(row);
                self.execute_settings_row_action(row, event_proxy);
            },
            SettingsHit::Reset => {
                self.settings.reset_to_defaults();
                self.apply_settings_preview();
            },
            SettingsHit::Save => {
                self.save_settings(event_proxy);
            },
            SettingsHit::PanelBody => (),
        }
    }

    fn handle_settings_key_input(
        &mut self,
        key_event: &KeyEvent,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        if key_event.state != ElementState::Pressed {
            return;
        }

        let Some(action) =
            classify_settings_key(&key_event.logical_key.as_ref(), self.modifiers.state())
        else {
            return;
        };

        match action {
            SettingsKeyAction::Cancel => self.cancel_settings(),
            SettingsKeyAction::Save => self.save_settings(event_proxy),
            SettingsKeyAction::MoveSelection(delta) => {
                self.settings.move_selection(delta);
                self.dirty = true;
            },
            SettingsKeyAction::AdjustRow(delta) => {
                if self.settings.adjust_row(self.settings.selected_row, delta) {
                    self.apply_settings_preview();
                }
            },
            SettingsKeyAction::SwitchCategory(reverse) => {
                let next_category = if reverse {
                    self.settings.category.prev()
                } else {
                    self.settings.category.next()
                };
                self.settings.select_category(next_category);
                self.refresh_settings_layout();
                self.dirty = true;
            },
            SettingsKeyAction::ActivateRow => {
                let row_idx = self.settings.selected_row;
                let rows = self.settings.rows_for_active_category();
                match rows.get(row_idx).map(|row| row.kind) {
                    Some(SettingControlKind::Toggle { .. }) => {
                        if self.settings.toggle_row(row_idx) {
                            self.apply_settings_preview();
                        }
                    },
                    Some(SettingControlKind::Action { .. }) => {
                        self.execute_settings_row_action(row_idx, event_proxy);
                    },
                    Some(SettingControlKind::ReadOnly) => (),
                    _ => {
                        if self.settings.adjust_row(row_idx, 1) {
                            self.apply_settings_preview();
                        }
                    },
                }
            },
        }
    }

    fn handle_tab_rename_key_input(&mut self, key_event: &KeyEvent) {
        if key_event.state != ElementState::Pressed {
            return;
        }

        let key = key_event.logical_key.as_ref();
        let text = key_event.text.as_deref();
        let Some(action) = classify_tab_rename_key(&key, text, self.modifiers.state()) else {
            return;
        };

        match action {
            TabRenameKeyAction::Commit => {
                self.commit_tab_rename();
            },
            TabRenameKeyAction::Cancel => {
                self.cancel_tab_rename();
            },
            TabRenameKeyAction::Backspace => {
                if let Some(rename) = self.tab_bar.rename.as_mut() {
                    rename.backspace();
                    self.dirty = true;
                }
            },
            TabRenameKeyAction::Insert(s) => {
                if let Some(rename) = self.tab_bar.rename.as_mut() {
                    let prev_len = rename.buffer.len();
                    rename.push_str(s);
                    if rename.buffer.len() != prev_len {
                        self.dirty = true;
                    }
                }
            },
        }
    }

    fn handle_profile_menu_key_input(
        &mut self,
        key_event: &KeyEvent,
        active_tab_id: &mut TabId,
        old_is_searching: &mut bool,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        if key_event.state != ElementState::Pressed {
            return;
        }

        let len = self.tab_bar.profile_menu.options.len();
        match key_event.logical_key.as_ref() {
            Key::Named(NamedKey::Escape) => {
                self.close_profile_menu();
            },
            Key::Named(NamedKey::ArrowDown) => {
                let next = profile_menu_step_hover(self.tab_bar.profile_menu.hovered, len, 1);
                if self.tab_bar.profile_menu.hovered != next {
                    self.tab_bar.profile_menu.hovered = next;
                    self.dirty = true;
                }
            },
            Key::Named(NamedKey::ArrowUp) => {
                let next = profile_menu_step_hover(self.tab_bar.profile_menu.hovered, len, -1);
                if self.tab_bar.profile_menu.hovered != next {
                    self.tab_bar.profile_menu.hovered = next;
                    self.dirty = true;
                }
            },
            Key::Named(NamedKey::Enter) => {
                let idx = self.tab_bar.profile_menu.hovered.unwrap_or(0);
                if let Some(option) = self.tab_bar.profile_menu.options.get(idx) {
                    let program = option.program.clone();
                    self.close_profile_menu();
                    self.tab_commands.push(TabCommand::CreateTabWithShell(program));
                    self.flush_tab_and_display_updates(
                        active_tab_id,
                        old_is_searching,
                        event_proxy,
                    );
                } else {
                    self.close_profile_menu();
                }
            },
            _ => (),
        }
    }

    fn handle_tab_bar_mouse_input(
        &mut self,
        state: ElementState,
        button: MouseButton,
        active_tab_id: &mut TabId,
        old_is_searching: &mut bool,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        self.display.window.set_mouse_visible(true);
        if state == ElementState::Released {
            self.take_suppressed_mouse_release(button);
            return;
        }
        self.record_suppressed_mouse_press(button);

        if self.tab_bar.layout.bar_rect.is_none() {
            self.refresh_tab_bar_layout();
        }
        let (x, y) = self.last_cursor_pos;
        let Some(hit) = self.tab_bar.layout.hit_test(x, y) else {
            self.commit_tab_rename();
            self.close_profile_menu();
            return;
        };

        match (button, hit) {
            (MouseButton::Left, TabBarHit::ScrollLeft) => {
                self.last_tab_click = None;
                self.commit_tab_rename();
                self.close_profile_menu();
                let visible = self.tab_bar.layout.visible_count;
                if self.tab_bar.scroll_by(-1, visible, self.tabs.len()) {
                    self.refresh_tab_bar_layout();
                    self.dirty = true;
                }
            },
            (MouseButton::Left, TabBarHit::ScrollRight) => {
                self.last_tab_click = None;
                self.commit_tab_rename();
                self.close_profile_menu();
                let visible = self.tab_bar.layout.visible_count;
                if self.tab_bar.scroll_by(1, visible, self.tabs.len()) {
                    self.refresh_tab_bar_layout();
                    self.dirty = true;
                }
            },
            (MouseButton::Left, TabBarHit::Tab(index)) => {
                self.close_profile_menu();
                if let Some(rename) = self.tab_bar.rename.as_ref() {
                    let clicked_id = self.tabs.tabs_mut().get(index).map(|tab| tab.id);
                    if clicked_id == Some(rename.tab_id) {
                        return;
                    }
                    self.commit_tab_rename();
                }

                let now = Instant::now();
                let scale_factor = self.display.window.scale_factor as f32;
                if is_tab_double_click(self.last_tab_click, index, now, x, y, scale_factor) {
                    self.last_tab_click = None;
                    self.tab_bar.drag = None;
                    if self.settings.open {
                        self.cancel_settings();
                    }
                    if let Some(tab) = self.tabs.tabs_mut().get(index) {
                        self.tab_bar.rename = Some(TabRenameState::new(tab.id, tab.display_title()));
                        self.dirty = true;
                    }
                    return;
                }

                self.last_tab_click = Some((index, now, x, y));
                self.tab_bar.drag = Some(TabDragState::new(index, x));
                self.tab_commands.push(TabCommand::SelectTab(index));
                self.flush_tab_and_display_updates(active_tab_id, old_is_searching, event_proxy);
            },
            _ => {
                self.last_tab_click = None;
                self.commit_tab_rename();
                if let Some(cmd) = hit.click_command(button) {
                    if !matches!(cmd, TabCommand::ToggleProfileMenu) {
                        self.close_profile_menu();
                    }
                    self.tab_commands.push(cmd);
                    self.flush_tab_and_display_updates(
                        active_tab_id,
                        old_is_searching,
                        event_proxy,
                    );
                } else {
                    self.close_profile_menu();
                }
            },
        }
    }

    /// Forward a batch of non-tab-bar events to `input::Processor` under the active terminal lock.
    fn dispatch_to_input_processor(
        &mut self,
        #[cfg(target_os = "macos")] event_loop: &ActiveEventLoop,
        event_proxy: &EventLoopProxy<Event>,
        clipboard: &mut Clipboard,
        scheduler: &mut Scheduler,
        events: Vec<WinitEvent<Event>>,
    ) {
        if events.is_empty() {
            return;
        }

        let active_tab = self.tabs.active_mut();
        let active_secondary = active_tab.split.as_ref().is_some_and(|s| s.active_secondary);
        let (mut terminal, notifier) = if active_secondary {
            let split = active_tab.split.as_mut().expect("checked above");
            (split.secondary.terminal.lock(), &mut split.secondary.notifier)
        } else {
            (active_tab.terminal.lock(), &mut active_tab.notifier)
        };

        let context = ActionContext {
            cursor_blink_timed_out: &mut active_tab.cursor_blink_timed_out,
            prev_bell_cmd: &mut self.prev_bell_cmd,
            message_buffer: &mut self.message_buffer,
            inline_search_state: &mut active_tab.inline_search_state,
            search_state: &mut active_tab.search_state,
            modifiers: &mut self.modifiers,
            notifier,
            display: &mut self.display,
            mouse: &mut self.mouse,
            touch: &mut self.touch,
            dirty: &mut self.dirty,
            occluded: &mut self.occluded,
            window_focused: &mut self.window_focused,
            tab_commands: &mut self.tab_commands,
            active_tab_title: &mut active_tab.title,
            active_tab_cwd: &mut active_tab.working_directory,
            terminal: &mut terminal,
            #[cfg(not(windows))]
            master_fd: active_tab.master_fd,
            #[cfg(not(windows))]
            shell_pid: active_tab.shell_pid,
            preserve_title: self.preserve_title,
            config: &self.config,
            event_proxy,
            #[cfg(target_os = "macos")]
            event_loop,
            clipboard,
            scheduler,
        };
        let mut processor = input::Processor::new(context);

        for queued in events {
            processor.handle_event(queued);
        }
    }

    /// Apply any pending `DisplayUpdate` and synchronize all tabs and tab bar layout.
    fn flush_pending_display_update(&mut self, old_is_searching: bool) {
        if !self.display.pending_update.dirty {
            return;
        }

        {
            let active_tab = self.tabs.active_mut();
            let mut terminal = active_tab.terminal.lock();
            Self::submit_display_update(
                &mut terminal,
                &mut self.display,
                &mut active_tab.notifier,
                &self.message_buffer,
                &mut active_tab.search_state,
                old_is_searching,
                &self.config,
            );
        }
        self.dirty = true;

        // Keep every non-active tab's grid and PTY synchronized with the new layout.
        let active_idx = self.tabs.active_index();
        let size_info = self.display.size_info;
        for (idx, tab) in self.tabs.tabs_mut().iter_mut().enumerate() {
            if idx != active_idx {
                let mut terminal = tab.terminal.lock();
                if terminal.columns() != size_info.columns()
                    || terminal.screen_lines() != size_info.screen_lines()
                {
                    terminal.resize(size_info);
                    drop(terminal);
                    tab.notifier.on_resize(size_info.into());
                }
            }
        }

        // Re-apply split dimensions for every tab that currently has an open split pane.
        let tab_count = self.tabs.len();
        for idx in 0..tab_count {
            self.sync_tab_split_sizes(idx);
        }

        self.ensure_active_tab_visible();
        if self.tab_bar.profile_menu.open {
            self.refresh_profile_menu_layout();
        }
        if self.settings.open {
            self.refresh_settings_layout();
        }
    }

    /// Execute queued tab commands and flush any resulting display layout updates.
    fn flush_tab_and_display_updates(
        &mut self,
        active_tab_id: &mut TabId,
        old_is_searching: &mut bool,
        event_proxy: &EventLoopProxy<Event>,
    ) {
        if !self.tab_commands.is_empty() {
            self.execute_tab_commands(event_proxy);
            if self.tabs.active().id != *active_tab_id {
                *active_tab_id = self.tabs.active().id;
                *old_is_searching = self.tabs.active().search_state.history_index.is_some();
            }
        }
        if self.display.pending_update.dirty {
            self.flush_pending_display_update(*old_is_searching);
            *old_is_searching = self.tabs.active().search_state.history_index.is_some();
        }
    }

    /// Execute queued [`TabCommand`]s after the active terminal lock has been released.
    fn execute_tab_commands(&mut self, event_proxy: &EventLoopProxy<Event>) {
        let commands = mem::take(&mut self.tab_commands);
        for command in commands {
            match command {
                TabCommand::CreateNewTab => {
                    self.create_new_tab(event_proxy);
                },
                TabCommand::CreateTabWithShell(shell_override) => {
                    self.create_new_tab_with_shell(shell_override, event_proxy);
                },
                TabCommand::CreateTabWithCommand(program, args) => {
                    self.create_new_tab_with_command(program, args, event_proxy);
                },
                TabCommand::CloseActiveTab | TabCommand::CloseTab(_) => {
                    if matches!(command, TabCommand::CloseActiveTab)
                        && self.tabs.active().split.is_some()
                    {
                        self.close_active_pane();
                        continue;
                    }
                    let index = match command {
                        TabCommand::CloseActiveTab => self.tabs.active_index(),
                        TabCommand::CloseTab(index) => index,
                        _ => unreachable!(),
                    };
                    if !self.confirm_tab_close(index) {
                        continue;
                    }
                    if self.close_tab_at(index) {
                        let _ = event_proxy
                            .send_event(Event::new(EventType::CloseWindow, self.id()));
                        break;
                    }
                },
                TabCommand::SelectTab(_)
                | TabCommand::SelectNextTab
                | TabCommand::SelectPreviousTab
                | TabCommand::SelectLastTab => {
                    self.commit_tab_rename();
                    let old_active_id = self.tabs.active().id;
                    let changed = match command {
                        TabCommand::SelectTab(index) => self.tabs.select(index),
                        TabCommand::SelectNextTab => self.tabs.select_next(),
                        TabCommand::SelectPreviousTab => self.tabs.select_prev(),
                        TabCommand::SelectLastTab => self.tabs.select_last(),
                        _ => unreachable!(),
                    };
                    if changed {
                        self.sync_active_tab_state(Some(old_active_id));
                    }
                },
                TabCommand::ToggleSettings => self.toggle_settings(),
                TabCommand::ToggleCommandPalette => self.toggle_command_palette(),
                TabCommand::SplitPaneVertical => {
                    self.split_active_tab(crate::panes::SplitDirection::Vertical, event_proxy);
                },
                TabCommand::SplitPaneHorizontal => {
                    self.split_active_tab(crate::panes::SplitDirection::Horizontal, event_proxy);
                },
                TabCommand::FocusNextPane => {
                    self.focus_next_pane();
                    let active_idx = self.tabs.active_index();
                    self.sync_tab_split_sizes(active_idx);
                },
                TabCommand::TogglePaneZoom => self.toggle_pane_zoom(),
                TabCommand::ClosePane => self.close_active_pane(),
                TabCommand::ClearTerminal => {
                    use alacritty_terminal::vte::ansi::{ClearMode, Handler};
                    let active_tab = self.tabs.active_mut();
                    let active_secondary =
                        active_tab.split.as_ref().is_some_and(|s| s.active_secondary);
                    if active_secondary {
                        if let Some(split) = active_tab.split.as_mut() {
                            let mut term = split.secondary.terminal.lock();
                            term.clear_screen(ClearMode::All);
                            term.clear_screen(ClearMode::Saved);
                            term.goto(0, 0);
                        }
                    } else {
                        let mut term = active_tab.terminal.lock();
                        term.clear_screen(ClearMode::All);
                        term.clear_screen(ClearMode::Saved);
                        term.goto(0, 0);
                    }
                    self.dirty = true;
                },
                TabCommand::ToggleProfileMenu => self.toggle_profile_menu(),
            }
        }
    }

    /// Update the terminal window to the latest config.
    pub fn update_config(&mut self, new_config: Rc<UiConfig>) {
        let old_config = mem::replace(&mut self.config, new_config);

        // Apply ipc config if there are overrides.
        self.config = self.window_config.override_config_rc(self.config.clone());

        self.display.update_config(&self.config);
        self.display.set_tab_bar_visible(self.config.tabs.is_bar_visible(self.tabs.len()));
        // Re-apply split dimensions for every tab that currently has an open split pane.
        let tab_count = self.tabs.len();
        for idx in 0..tab_count {
            self.sync_tab_split_sizes(idx);
        }

        self.ensure_active_tab_visible();
        if self.tab_bar.profile_menu.open {
            self.refresh_profile_menu_layout();
        }
        for tab in self.tabs.tabs_mut() {
            tab.terminal.lock().set_options(self.config.term_options());
        }

        // Reload cursor if its thickness has changed.
        if (old_config.cursor.thickness() - self.config.cursor.thickness()).abs() > f32::EPSILON {
            self.display.pending_update.set_cursor_dirty();
        }

        if old_config.font != self.config.font {
            let scale_factor = self.display.window.scale_factor as f32;
            // Do not update font size if it has been changed at runtime.
            if self.display.font_size == old_config.font.size().scale(scale_factor) {
                self.display.font_size = self.config.font.size().scale(scale_factor);
            }

            let font = self.config.font.clone().with_size(self.display.font_size);
            self.display.pending_update.set_font(font);
        }

        // Always reload the theme to account for auto-theme switching.
        self.display.window.set_theme(self.config.window.theme());

        // Update display if either padding options or resize increments were changed.
        let window_config = &old_config.window;
        if window_config.padding(1.) != self.config.window.padding(1.)
            || window_config.dynamic_padding != self.config.window.dynamic_padding
            || window_config.resize_increments != self.config.window.resize_increments
        {
            self.display.pending_update.dirty = true;
        }

        let old_default_tab_title = format_tab_title(&old_config.window.identity.title);
        let new_default_tab_title = format_tab_title(&self.config.window.identity.title);
        for tab in self.tabs.tabs_mut() {
            if tab.title == old_default_tab_title {
                tab.title.clone_from(&new_default_tab_title);
            }
        }

        // Keep the OS window title bar anchored to the FerrumTerm app identity & version
        // unless overridden on the CLI (`preserve_title`).
        if !self.preserve_title {
            self.display.window.set_title(self.config.window.identity.title.clone());
        }

        // Disable shadows for transparent windows on macOS.
        #[cfg(target_os = "macos")]
        self.display.window.set_has_shadow(self.config.window_opacity() >= 1.);

        #[cfg(target_os = "macos")]
        self.display.window.set_option_as_alt(self.config.window.option_as_alt());

        // Change opacity, blur, and Windows DWM appearance state.
        self.display.window.set_transparent(self.config.wants_window_transparency());
        self.display.window.set_blur(self.config.window.blur);
        self.display.window.apply_windows_appearance(
            self.config.prefers_dark_titlebar(),
            self.config.window.backdrop,
        );

        // Update hint keys.
        self.display.hint_state.update_alphabet(self.config.hints.alphabet());

        // Update cursor blinking.
        let event = Event::new(
            EventType::Terminal(self.tabs.active().id, TerminalEvent::CursorBlinkingChange),
            self.id(),
        );
        self.event_queue.push(event.into());

        self.dirty = true;
    }

    /// Get reference to the window's configuration.
    #[cfg(unix)]
    pub fn config(&self) -> &UiConfig {
        &self.config
    }

    /// Clear the window config overrides.
    #[cfg(unix)]
    pub fn reset_window_config(&mut self, config: Rc<UiConfig>) {
        // Clear previous window errors.
        self.message_buffer.remove_target(LOG_TARGET_IPC_CONFIG);

        self.window_config.clear();

        // Reload current config to pull new IPC config.
        self.update_config(config);
    }

    /// Add new window config overrides.
    #[cfg(unix)]
    pub fn add_window_config(&mut self, config: Rc<UiConfig>, options: &ParsedOptions) {
        // Clear previous window errors.
        self.message_buffer.remove_target(LOG_TARGET_IPC_CONFIG);

        self.window_config.extend_from_slice(options);

        // Reload current config to pull new IPC config.
        self.update_config(config);
    }

    /// Draw the window.
    pub fn draw(&mut self, scheduler: &mut Scheduler) {
        self.display.window.requested_redraw = false;

        if self.occluded {
            return;
        }

        self.dirty = false;

        // Force the display to process any pending display update.
        self.display.process_renderer_update();

        // Request immediate re-draw if visual bell animation is not finished yet.
        if !self.display.visual_bell.completed() {
            // We can get an OS redraw which bypasses alacritty's frame throttling, thus
            // marking the window as dirty when we don't have frame yet.
            if self.display.window.has_frame {
                self.display.window.request_redraw();
            } else {
                self.dirty = true;
            }
        }

        // Redraw the window.
        let active_idx = self.tabs.active_index();
        let (before, rest) = self.tabs.tabs_mut().split_at_mut(active_idx);
        let (active_tab, after) =
            rest.split_first_mut().expect("TabManager always has an active tab");
        let tab_titles: Vec<String> = before
            .iter()
            .map(Tab::display_title)
            .chain(std::iter::once(active_tab.display_title()))
            .chain(after.iter().map(Tab::display_title))
            .collect();
        let tab_ids: Vec<TabId> = before
            .iter()
            .map(|tab| tab.id)
            .chain(std::iter::once(active_tab.id))
            .chain(after.iter().map(|tab| tab.id))
            .collect();
        let tab_ssh_active: Vec<bool> = before
            .iter()
            .map(|tab| {
                tab.ssh_state.active_ssh_pid.is_some()
                    || tab
                        .split
                        .as_ref()
                        .is_some_and(|s| s.secondary.ssh_state.active_ssh_pid.is_some())
            })
            .chain(std::iter::once(
                active_tab.ssh_state.active_ssh_pid.is_some()
                    || active_tab
                        .split
                        .as_ref()
                        .is_some_and(|s| s.secondary.ssh_state.active_ssh_pid.is_some()),
            ))
            .chain(after.iter().map(|tab| {
                tab.ssh_state.active_ssh_pid.is_some()
                    || tab
                        .split
                        .as_ref()
                        .is_some_and(|s| s.secondary.ssh_state.active_ssh_pid.is_some())
            }))
            .collect();
        let zoomed_secondary = active_tab
            .split
            .as_ref()
            .is_some_and(|split| split.zoomed && split.active_secondary);
        let terminal = if zoomed_secondary {
            active_tab.split.as_ref().expect("checked above").secondary.terminal.lock()
        } else {
            active_tab.terminal.lock()
        };
        self.display.draw(
            terminal,
            scheduler,
            &self.message_buffer,
            &self.config,
            &mut active_tab.search_state,
            &tab_titles,
            &tab_ids,
            &tab_ssh_active,
            active_idx,
            &mut self.tab_bar,
            &mut self.settings,
            &mut self.command_palette,
            active_tab.split.as_ref(),
        );
    }

    /// Process events for this terminal window.
    pub fn handle_event(
        &mut self,
        #[cfg(target_os = "macos")] event_loop: &ActiveEventLoop,
        event_proxy: &EventLoopProxy<Event>,
        clipboard: &mut Clipboard,
        scheduler: &mut Scheduler,
        event: WinitEvent<Event>,
    ) {
        match event {
            WinitEvent::AboutToWait
            | WinitEvent::WindowEvent { event: WindowEvent::RedrawRequested, .. } => {
                // Skip further event handling with no staged updates.
                if self.event_queue.is_empty()
                    && !self.display.pending_update.dirty
                    && self.tab_commands.is_empty()
                {
                    return;
                }

                // Continue to process all pending events.
            },
            event => {
                self.event_queue.push(event);
                return;
            },
        }

        let mut active_tab_id = self.tabs.active().id;
        let mut old_is_searching = self.tabs.active().search_state.history_index.is_some();

        let mut foreground_events = Vec::with_capacity(self.event_queue.len());
        let mut background_events = Vec::new();
        for queued in self.event_queue.drain(..) {
            match queued {
                WinitEvent::UserEvent(Event {
                    payload: EventType::Terminal(tab_id, term_event),
                    ..
                }) if tab_id != active_tab_id => {
                    background_events.push((tab_id, term_event));
                },
                other => foreground_events.push(other),
            }
        }

        for (tab_id, term_event) in background_events {
            self.handle_background_terminal_event(tab_id, term_event);
        }

        let mut processor_batch = Vec::with_capacity(foreground_events.len());
        for queued in foreground_events {
            if matches!(
                queued,
                WinitEvent::WindowEvent { event: WindowEvent::CloseRequested, .. }
            ) && !self.confirm_window_close()
            {
                continue;
            }
            let overlay_or_rename_active = self.settings.open
                || self.command_palette.open
                || self.tab_bar.profile_menu.open
                || self.tab_bar.rename.is_some();
            let needs_immediate_routing = matches!(
                queued,
                WinitEvent::WindowEvent {
                    event: WindowEvent::CursorMoved { .. }
                        | WindowEvent::MouseInput { .. }
                        | WindowEvent::CursorLeft { .. }
                        | WindowEvent::MouseWheel { .. }
                        | WindowEvent::Focused(false),
                    ..
                }
            ) || (overlay_or_rename_active
                    && matches!(
                        queued,
                        WinitEvent::WindowEvent {
                            event: WindowEvent::KeyboardInput { is_synthetic: false, .. }
                                | WindowEvent::ModifiersChanged(_)
                                | WindowEvent::Touch(_)
                                | WindowEvent::DroppedFile(_)
                                | WindowEvent::Ime(_),
                            ..
                        }
                    ));

            if !needs_immediate_routing {
                processor_batch.push(queued);
                continue;
            }

            // Flush preceding non-mouse events and pending tab/display updates so hit-testing
            // always sees the latest tab count, `top_inset`, and Settings layout.
            if !processor_batch.is_empty() {
                let batch = mem::take(&mut processor_batch);
                self.dispatch_to_input_processor(
                    #[cfg(target_os = "macos")]
                    event_loop,
                    event_proxy,
                    clipboard,
                    scheduler,
                    batch,
                );
            }
            self.flush_tab_and_display_updates(
                &mut active_tab_id,
                &mut old_is_searching,
                event_proxy,
            );

            match queued {
                WinitEvent::WindowEvent {
                    event: WindowEvent::CursorMoved { position, .. },
                    ..
                } => {
                    let (x, y) = (position.x as f32, position.y as f32);
                    self.last_cursor_pos = (x, y);
                    self.cursor_inside_window = true;

                    if let Some(split) = self.tabs.active_mut().split.as_mut()
                        && split.dragging_divider
                        && !split.zoomed
                    {
                        let next_ratio = crate::panes::SplitLayout::ratio_from_cursor(
                            &self.display.size_info,
                            split.direction,
                            x,
                            y,
                        );
                        if (next_ratio - split.ratio).abs() > 0.004 {
                            split.ratio = next_ratio;
                            let active_idx = self.tabs.active_index();
                            self.sync_tab_split_sizes(active_idx);
                            self.dirty = true;
                        }
                        continue;
                    }

                    if let Some(mut drag) = self.tab_bar.drag {
                        let scale_factor = self.display.window.scale_factor as f32;
                        drag.update_x(x, scale_factor);
                        if drag.active {
                            self.last_tab_click = None;
                            if self.tab_bar.layout.bar_rect.is_none() {
                                self.refresh_tab_bar_layout();
                            }
                            if let Some(target) =
                                self.tab_bar.layout.drop_target_index(drag.current_x)
                                && target != drag.from_index
                                && self.tabs.move_tab(drag.from_index, target)
                            {
                                drag.from_index = target;
                                self.tab_bar.drag = Some(drag);
                                let current_active_id = self.tabs.active().id;
                                self.sync_active_tab_state(Some(current_active_id));
                            } else {
                                self.tab_bar.drag = Some(drag);
                                self.dirty = true;
                            }
                            self.display.window.set_mouse_visible(true);
                            self.display.window.set_mouse_cursor(CursorIcon::Grabbing);
                        } else {
                            self.tab_bar.drag = Some(drag);
                            let top_inset = self.display.size_info.top_inset();
                            if top_inset > 0.0 && y >= 0.0 && y < top_inset {
                                self.refresh_tab_bar_layout();
                                self.update_tab_bar_cursor();
                            }
                        }
                        continue;
                    }

                    let top_inset = self.display.size_info.top_inset();
                    if self.settings.open {
                        self.display.window.set_mouse_visible(true);
                        if self.mouse.inside_text_area {
                            self.mouse.inside_text_area = false;
                            self.mouse.hint_highlight_dirty = true;
                        }
                        if top_inset > 0.0 && y >= 0.0 && y < top_inset {
                            if self.settings.hovered.take().is_some() {
                                self.dirty = true;
                            }
                            self.refresh_tab_bar_layout();
                            self.update_tab_bar_cursor();
                        } else {
                            if self.tab_bar.hovered.take().is_some() {
                                self.dirty = true;
                            }
                            self.handle_settings_cursor_moved(x, y);
                        }
                    } else if self.tab_bar.profile_menu.open {
                        self.display.window.set_mouse_visible(true);
                        if self.mouse.inside_text_area {
                            self.mouse.inside_text_area = false;
                            self.mouse.hint_highlight_dirty = true;
                        }
                        if self.tab_bar.profile_menu.layout.panel_rect.width <= 0.0 {
                            self.refresh_profile_menu_layout();
                        }
                        if self.tab_bar.profile_menu.layout.contains(x, y) {
                            if self.tab_bar.hovered.take().is_some() {
                                self.dirty = true;
                            }
                            let hit = self.tab_bar.profile_menu.layout.hit_test(x, y);
                            if self.tab_bar.profile_menu.hovered != hit {
                                self.tab_bar.profile_menu.hovered = hit;
                                self.dirty = true;
                            }
                            let icon = if hit.is_some() {
                                CursorIcon::Pointer
                            } else {
                                CursorIcon::Default
                            };
                            self.display.window.set_mouse_cursor(icon);
                        } else if top_inset > 0.0 && y >= 0.0 && y < top_inset {
                            if self.tab_bar.profile_menu.hovered.take().is_some() {
                                self.dirty = true;
                            }
                            self.refresh_tab_bar_layout();
                            self.update_tab_bar_cursor();
                        } else {
                            if self.tab_bar.profile_menu.hovered.take().is_some() {
                                self.dirty = true;
                            }
                            if self.tab_bar.hovered.take().is_some() {
                                self.dirty = true;
                            }
                            self.display.window.set_mouse_cursor(CursorIcon::Default);
                        }
                    } else {
                        let dragging_terminal = self.mouse.left_button_state
                            == ElementState::Pressed
                            || self.mouse.middle_button_state == ElementState::Pressed
                            || self.mouse.right_button_state == ElementState::Pressed;

                        if !dragging_terminal && top_inset > 0.0 && y >= 0.0 && y < top_inset {
                            self.display.window.set_mouse_visible(true);
                            if self.mouse.inside_text_area {
                                self.mouse.inside_text_area = false;
                                self.mouse.hint_highlight_dirty = true;
                            }
                            self.refresh_tab_bar_layout();
                            self.update_tab_bar_cursor();
                        } else {
                            if self.tab_bar.hovered.take().is_some() {
                                self.dirty = true;
                                self.restore_terminal_mouse_cursor();
                            }
                            processor_batch.push(queued);
                        }
                    }
                },
                WinitEvent::WindowEvent {
                    event: WindowEvent::MouseInput { state, button, .. },
                    ..
                } => {
                    let (x, y) = self.last_cursor_pos;
                    let top_inset = self.display.size_info.top_inset();

                    if state == ElementState::Released
                        && button == MouseButton::Left
                        && let Some(drag) = self.tab_bar.drag.take()
                    {
                        self.take_suppressed_mouse_release(button);
                        if drag.active {
                            self.refresh_tab_bar_layout();
                            self.dirty = true;
                        }
                        if self.cursor_inside_window
                            && top_inset > 0.0
                            && y >= 0.0
                            && y < top_inset
                            && x >= 0.0
                            && x < self.display.size_info.width()
                        {
                            self.update_tab_bar_cursor();
                        } else if !self.settings.open {
                            self.restore_terminal_mouse_cursor();
                        }
                        continue;
                    }

                    if self.command_palette.open {
                        self.display.window.set_mouse_visible(true);
                        if state == ElementState::Released {
                            self.take_suppressed_mouse_release(button);
                            continue;
                        }
                        self.record_suppressed_mouse_press(button);
                        if button == MouseButton::Left {
                            if let Some(action) = self.command_palette.hit_test_action(x, y) {
                                self.command_palette.close();
                                self.dirty = true;
                                self.execute_palette_action(
                                    action,
                                    &mut active_tab_id,
                                    &mut old_is_searching,
                                    event_proxy,
                                );
                            } else if !self.command_palette.panel_rect.contains(x, y) {
                                self.command_palette.close();
                                self.dirty = true;
                            }
                        }
                        continue;
                    }

                    if self.tab_bar.profile_menu.open {
                        self.display.window.set_mouse_visible(true);
                        if state == ElementState::Released {
                            self.take_suppressed_mouse_release(button);
                            continue;
                        }
                        self.record_suppressed_mouse_press(button);
                        if self.tab_bar.profile_menu.layout.panel_rect.width <= 0.0 {
                            self.refresh_profile_menu_layout();
                        }

                        if button == MouseButton::Left {
                            if let Some(idx) = self.tab_bar.profile_menu.layout.hit_test(x, y) {
                                let program = self
                                    .tab_bar
                                    .profile_menu
                                    .options
                                    .get(idx)
                                    .and_then(|option| option.program.clone());
                                self.close_profile_menu();
                                self.tab_commands.push(TabCommand::CreateTabWithShell(program));
                                self.flush_tab_and_display_updates(
                                    &mut active_tab_id,
                                    &mut old_is_searching,
                                    event_proxy,
                                );
                                continue;
                            }
                            if self.tab_bar.profile_menu.layout.contains(x, y) {
                                continue;
                            }
                        }

                        if self.cursor_inside_window && top_inset > 0.0 && y >= 0.0 && y < top_inset
                        {
                            if self.tab_bar.layout.bar_rect.is_none() {
                                self.refresh_tab_bar_layout();
                            }
                            let is_toggle_click = self
                                .tab_bar
                                .layout
                                .hit_test(x, y)
                                .and_then(|hit| hit.click_command(button))
                                == Some(TabCommand::ToggleProfileMenu);
                            self.close_profile_menu();
                            if !is_toggle_click {
                                self.handle_tab_bar_mouse_input(
                                    state,
                                    button,
                                    &mut active_tab_id,
                                    &mut old_is_searching,
                                    event_proxy,
                                );
                            }
                        } else {
                            self.close_profile_menu();
                        }
                        continue;
                    }

                    if self.settings.open {
                        if self.cursor_inside_window && top_inset > 0.0 && y >= 0.0 && y < top_inset
                        {
                            self.handle_tab_bar_mouse_input(
                                state,
                                button,
                                &mut active_tab_id,
                                &mut old_is_searching,
                                event_proxy,
                            );
                        } else {
                            if state == ElementState::Pressed {
                                self.commit_tab_rename();
                            }
                            self.handle_settings_mouse_input(state, button, event_proxy);
                        }
                    } else {
                        let terminal_button_pressed = state == ElementState::Released
                            && match button {
                                MouseButton::Left => {
                                    self.mouse.left_button_state == ElementState::Pressed
                                },
                                MouseButton::Middle => {
                                    self.mouse.middle_button_state == ElementState::Pressed
                                },
                                MouseButton::Right => {
                                    self.mouse.right_button_state == ElementState::Pressed
                                },
                                _ => false,
                            };

                        if !terminal_button_pressed
                            && self.cursor_inside_window
                            && top_inset > 0.0
                            && y >= 0.0
                            && y < top_inset
                        {
                            self.handle_tab_bar_mouse_input(
                                state,
                                button,
                                &mut active_tab_id,
                                &mut old_is_searching,
                                event_proxy,
                            );
                        } else if state == ElementState::Released
                            && !terminal_button_pressed
                            && self.take_suppressed_mouse_release(button)
                        {
                            // Consume the orphan release after an overlay/tab bar press.
                        } else {
                            if state == ElementState::Released
                                && button == MouseButton::Left
                                && let Some(split) = self.tabs.active_mut().split.as_mut()
                                && split.dragging_divider
                            {
                                split.dragging_divider = false;
                                continue;
                            }
                            if state == ElementState::Pressed {
                                self.commit_tab_rename();
                                if button == MouseButton::Left
                                    && let Some(split) = self.tabs.active_mut().split.as_mut()
                                    && !split.zoomed
                                    && let Some(layout) =
                                        crate::panes::SplitLayout::compute_with_ratio(
                                            &self.display.size_info,
                                            split.direction,
                                            split.ratio,
                                        )
                                {
                                    if layout.hit_divider(x, y, 6.0) {
                                        split.dragging_divider = true;
                                        continue;
                                    }
                                    let want_secondary = layout.hit_is_secondary(x, y);
                                    if split.active_secondary != want_secondary {
                                        split.active_secondary = want_secondary;
                                        self.tabs.active_mut().terminal.lock().is_focused =
                                            self.window_focused && !want_secondary;
                                        if let Some(split) = self.tabs.active_mut().split.as_mut() {
                                            split.secondary.terminal.lock().is_focused =
                                                self.window_focused && want_secondary;
                                        }
                                        self.dirty = true;
                                    }
                                }
                            }
                            processor_batch.push(queued);
                        }
                    }
                },
                WinitEvent::WindowEvent { event: WindowEvent::CursorLeft { .. }, .. } => {
                    self.cursor_inside_window = false;
                    if self.tab_bar.hovered.take().is_some() {
                        self.dirty = true;
                    }
                    if self.tab_bar.profile_menu.hovered.take().is_some() {
                        self.dirty = true;
                    }
                    if self.settings.hovered.take().is_some() {
                        self.dirty = true;
                    }
                    if !self.settings.open && !self.tab_bar.profile_menu.open {
                        processor_batch.push(queued);
                    }
                },
                WinitEvent::WindowEvent { event: WindowEvent::MouseWheel { delta, .. }, .. } => {
                    let (_, y) = self.last_cursor_pos;
                    let top_inset = self.display.size_info.top_inset();
                    if self.settings.open || self.tab_bar.profile_menu.open {
                        self.display.window.set_mouse_visible(true);
                    } else if self.cursor_inside_window
                        && top_inset > 0.0
                        && y >= 0.0
                        && y < top_inset
                    {
                        self.display.window.set_mouse_visible(true);
                        let step = tab_bar_scroll_delta(delta);
                        if step != 0 {
                            if self.tab_bar.layout.bar_rect.is_none() {
                                self.refresh_tab_bar_layout();
                            }
                            let visible = self.tab_bar.layout.visible_count;
                            if self.tab_bar.scroll_by(step, visible, self.tabs.len()) {
                                self.refresh_tab_bar_layout();
                                self.dirty = true;
                            }
                        }
                    } else {
                        let (x, y) = self.last_cursor_pos;
                        let mut scrolled_secondary = false;
                        if let Some(split) = self.tabs.active_mut().split.as_mut()
                            && !split.zoomed
                            && let Some(layout) = crate::panes::SplitLayout::compute_with_ratio(
                                &self.display.size_info,
                                split.direction,
                                split.ratio,
                            )
                            && layout.hit_is_secondary(x, y)
                        {
                            let lines = match delta {
                                MouseScrollDelta::LineDelta(_, y) => (y * 3.0).round() as i32,
                                MouseScrollDelta::PixelDelta(pos) => {
                                    (pos.y as f32 / self.display.size_info.cell_height().max(1.0))
                                        .round() as i32
                                },
                            };
                            if lines != 0 {
                                split
                                    .secondary
                                    .terminal
                                    .lock()
                                    .scroll_display(alacritty_terminal::grid::Scroll::Delta(lines));
                                self.dirty = true;
                            }
                            scrolled_secondary = true;
                        }
                        if !scrolled_secondary {
                            processor_batch.push(queued);
                        }
                    }
                },
                WinitEvent::WindowEvent { event: WindowEvent::Focused(false), .. } => {
                    self.suppressed_mouse_releases.clear();
                    if let Some(drag) = self.tab_bar.drag.take()
                        && drag.active
                    {
                        self.display.window.set_mouse_cursor(CursorIcon::Default);
                        self.display.pending_update.dirty = true;
                        self.dirty = true;
                    }
                    processor_batch.push(queued);
                },
                WinitEvent::WindowEvent {
                    event: WindowEvent::KeyboardInput { ref event, is_synthetic: false, .. },
                    ..
                } if self.command_palette.open => {
                    self.handle_command_palette_key_input(
                        event,
                        &mut active_tab_id,
                        &mut old_is_searching,
                        event_proxy,
                    );
                },
                WinitEvent::WindowEvent {
                    event: WindowEvent::KeyboardInput { ref event, is_synthetic: false, .. },
                    ..
                } if self.settings.open => {
                    self.handle_settings_key_input(event, event_proxy);
                },
                WinitEvent::WindowEvent {
                    event: WindowEvent::KeyboardInput { ref event, is_synthetic: false, .. },
                    ..
                } if self.tab_bar.rename.is_some() => {
                    self.handle_tab_rename_key_input(event);
                },
                WinitEvent::WindowEvent {
                    event: WindowEvent::KeyboardInput { ref event, is_synthetic: false, .. },
                    ..
                } if self.tab_bar.profile_menu.open => {
                    self.handle_profile_menu_key_input(
                        event,
                        &mut active_tab_id,
                        &mut old_is_searching,
                        event_proxy,
                    );
                },
                WinitEvent::WindowEvent {
                    event: WindowEvent::ModifiersChanged(modifiers),
                    ..
                } if overlay_or_rename_active => {
                    self.modifiers = modifiers;
                },
                WinitEvent::WindowEvent { event: WindowEvent::Ime(Ime::Commit(text)), .. }
                    if self.command_palette.open =>
                {
                    self.command_palette.push_str(&text);
                    self.dirty = true;
                },
                WinitEvent::WindowEvent { event: WindowEvent::Ime(Ime::Commit(text)), .. }
                    if !self.settings.open && self.tab_bar.rename.is_some() =>
                {
                    if let Some(rename) = self.tab_bar.rename.as_mut() {
                        let prev_len = rename.buffer.len();
                        rename.push_str(&text);
                        if rename.buffer.len() != prev_len {
                            self.dirty = true;
                        }
                    }
                },
                WinitEvent::WindowEvent {
                    event:
                        WindowEvent::Touch(_) | WindowEvent::DroppedFile(_) | WindowEvent::Ime(_),
                    ..
                } if overlay_or_rename_active => (),
                other => processor_batch.push(other),
            }
        }

        if !processor_batch.is_empty() {
            self.dispatch_to_input_processor(
                #[cfg(target_os = "macos")]
                event_loop,
                event_proxy,
                clipboard,
                scheduler,
                processor_batch,
            );
        }

        // Execute deferred tab mutations and any pending DisplayUpdate after the batch finishes.
        self.flush_tab_and_display_updates(
            &mut active_tab_id,
            &mut old_is_searching,
            event_proxy,
        );

        if self.dirty || self.mouse.hint_highlight_dirty {
            let terminal = self.tabs.active().terminal.lock();
            self.dirty |= self.display.update_highlighted_hints(
                &terminal,
                &self.config,
                &self.mouse,
                self.modifiers.state(),
            );
            self.mouse.hint_highlight_dirty = false;
        }

        // Don't call `request_redraw` when event is `RedrawRequested` since the `dirty` flag
        // represents the current frame, but redraw is for the next frame.
        if self.dirty
            && self.display.window.has_frame
            && !self.occluded
            && !matches!(event, WinitEvent::WindowEvent { event: WindowEvent::RedrawRequested, .. })
        {
            self.display.window.request_redraw();
        }
    }

    /// ID of this terminal context.
    pub fn id(&self) -> WindowId {
        self.display.window.id()
    }

    /// Write the ref test results to the disk.
    pub fn write_ref_test_results(&self) {
        // Dump grid state.
        let mut grid = self.tabs.active().terminal.lock().grid().clone();
        grid.initialize_all();
        grid.truncate();

        let serialized_grid = json::to_string(&grid).expect("serialize grid");

        let size_info = &self.display.size_info;
        let size = TermSize::new(size_info.columns(), size_info.screen_lines());
        let serialized_size = json::to_string(&size).expect("serialize size");

        let serialized_config = format!("{{\"history_size\":{}}}", grid.history_size());

        File::create("./grid.json")
            .and_then(|mut f| f.write_all(serialized_grid.as_bytes()))
            .expect("write grid.json");

        File::create("./size.json")
            .and_then(|mut f| f.write_all(serialized_size.as_bytes()))
            .expect("write size.json");

        File::create("./config.json")
            .and_then(|mut f| f.write_all(serialized_config.as_bytes()))
            .expect("write config.json");
    }

    /// Submit the pending changes to the `Display`.
    fn submit_display_update(
        terminal: &mut Term<EventProxy>,
        display: &mut Display,
        notifier: &mut Notifier,
        message_buffer: &MessageBuffer,
        search_state: &mut SearchState,
        old_is_searching: bool,
        config: &UiConfig,
    ) {
        // Compute cursor positions before resize.
        let num_lines = terminal.screen_lines();
        let cursor_at_bottom = terminal.grid().cursor.point.line + 1 == num_lines;
        let origin_at_bottom = if terminal.mode().contains(TermMode::VI) {
            terminal.vi_mode_cursor.point.line == num_lines - 1
        } else {
            search_state.direction == Direction::Left
        };

        display.handle_update(terminal, notifier, message_buffer, search_state, config);

        let new_is_searching = search_state.history_index.is_some();
        if !old_is_searching && new_is_searching {
            // Scroll on search start to make sure origin is visible with minimal viewport motion.
            let display_offset = terminal.grid().display_offset();
            if display_offset == 0 && cursor_at_bottom && !origin_at_bottom {
                terminal.scroll_display(Scroll::Delta(1));
            } else if display_offset != 0 && origin_at_bottom {
                terminal.scroll_display(Scroll::Delta(-1));
            }
        }
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum SettingsKeyAction {
    Cancel,
    Save,
    MoveSelection(isize),
    AdjustRow(isize),
    SwitchCategory(bool),
    ActivateRow,
}

fn classify_settings_key(key: &Key<&str>, mods: ModifiersState) -> Option<SettingsKeyAction> {
    let primary_shortcut = mods.control_key() || (cfg!(target_os = "macos") && mods.super_key());

    match key {
        Key::Named(NamedKey::Escape) => Some(SettingsKeyAction::Cancel),
        Key::Character(c) if *c == "," && primary_shortcut && !mods.alt_key() => {
            Some(SettingsKeyAction::Cancel)
        },
        Key::Character(c)
            if c.eq_ignore_ascii_case("s") && primary_shortcut && !mods.alt_key() =>
        {
            Some(SettingsKeyAction::Save)
        },
        Key::Named(NamedKey::ArrowUp) => Some(SettingsKeyAction::MoveSelection(-1)),
        Key::Named(NamedKey::ArrowDown) => Some(SettingsKeyAction::MoveSelection(1)),
        Key::Named(NamedKey::ArrowLeft) => Some(SettingsKeyAction::AdjustRow(-1)),
        Key::Named(NamedKey::ArrowRight) => Some(SettingsKeyAction::AdjustRow(1)),
        Key::Named(NamedKey::Tab) => Some(SettingsKeyAction::SwitchCategory(mods.shift_key())),
        Key::Named(NamedKey::Enter | NamedKey::Space) | Key::Character(" ") => {
            Some(SettingsKeyAction::ActivateRow)
        },
        _ => None,
    }
}

fn settings_preview_font_size_override(
    prev_font_half_pt: u16,
    draft_font_half_pt: u16,
    current_display_font_size: crossfont::Size,
    config_font_size: crossfont::Size,
    scale_factor: f32,
) -> Option<crossfont::Size> {
    let target_font_size = config_font_size.scale(scale_factor);
    (draft_font_half_pt != prev_font_half_pt && current_display_font_size != target_font_size)
        .then_some(target_font_size)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TabRenameKeyAction<'a> {
    Commit,
    Cancel,
    Backspace,
    Insert(&'a str),
}

fn classify_tab_rename_key<'a>(
    key: &'a Key<&'a str>,
    text: Option<&'a str>,
    mods: ModifiersState,
) -> Option<TabRenameKeyAction<'a>> {
    match key {
        Key::Named(NamedKey::Enter) => Some(TabRenameKeyAction::Commit),
        Key::Named(NamedKey::Escape) => Some(TabRenameKeyAction::Cancel),
        Key::Named(NamedKey::Backspace) => Some(TabRenameKeyAction::Backspace),
        _ if mods.control_key() || mods.alt_key() || mods.super_key() => None,
        Key::Named(NamedKey::Space) => Some(TabRenameKeyAction::Insert(" ")),
        Key::Character(ch) => {
            let printable = text
                .filter(|t| t.chars().any(|c| !c.is_control()))
                .unwrap_or(ch);
            Some(TabRenameKeyAction::Insert(printable))
        },
        _ => text.filter(|t| t.chars().any(|c| !c.is_control())).map(TabRenameKeyAction::Insert),
    }
}

fn is_tab_double_click(
    last_click: Option<(usize, Instant, f32, f32)>,
    index: usize,
    now: Instant,
    x: f32,
    y: f32,
    scale_factor: f32,
) -> bool {
    last_click.is_some_and(|(prev_idx, prev_time, prev_x, prev_y)| {
        prev_idx == index
            && now.saturating_duration_since(prev_time).as_millis() <= 450
            && (x - prev_x).hypot(y - prev_y) <= 6.0 * scale_factor
    })
}

fn tab_bar_scroll_delta(delta: MouseScrollDelta) -> isize {
    let (dx, dy) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (x, y),
        MouseScrollDelta::PixelDelta(pos) => (pos.x as f32, pos.y as f32),
    };
    let primary = if dx.abs() > dy.abs() { dx } else { dy };
    if primary > 0.0 {
        -1
    } else if primary < 0.0 {
        1
    } else {
        0
    }
}

fn profile_menu_step_hover(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let next = match current {
        None => {
            if delta >= 0 {
                0
            } else {
                len - 1
            }
        },
        Some(idx) => {
            let clamped = idx.min(len - 1);
            if delta >= 0 {
                (clamped + delta as usize) % len
            } else {
                let step = delta.unsigned_abs() % len;
                (clamped + len - step) % len
            }
        },
    };
    Some(next)
}

#[cfg(test)]
mod tests {
    use crossfont::Size as FontSize;

    use super::*;

    #[test]
    fn settings_key_classification_covers_navigation_save_and_cancel() {
        let none = ModifiersState::empty();
        let ctrl = ModifiersState::CONTROL;
        let shift = ModifiersState::SHIFT;

        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::Escape), none),
            Some(SettingsKeyAction::Cancel)
        );
        assert_eq!(
            classify_settings_key(&Key::Character(","), ctrl),
            Some(SettingsKeyAction::Cancel)
        );
        assert_eq!(classify_settings_key(&Key::Character(","), none), None);
        assert_eq!(
            classify_settings_key(&Key::Character("s"), ctrl),
            Some(SettingsKeyAction::Save)
        );
        assert_eq!(
            classify_settings_key(&Key::Character("S"), ctrl),
            Some(SettingsKeyAction::Save)
        );
        assert_eq!(classify_settings_key(&Key::Character("s"), none), None);
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::ArrowUp), none),
            Some(SettingsKeyAction::MoveSelection(-1))
        );
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::ArrowDown), none),
            Some(SettingsKeyAction::MoveSelection(1))
        );
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::ArrowLeft), none),
            Some(SettingsKeyAction::AdjustRow(-1))
        );
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::ArrowRight), none),
            Some(SettingsKeyAction::AdjustRow(1))
        );
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::Tab), none),
            Some(SettingsKeyAction::SwitchCategory(false))
        );
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::Tab), shift),
            Some(SettingsKeyAction::SwitchCategory(true))
        );
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::Enter), none),
            Some(SettingsKeyAction::ActivateRow)
        );
        assert_eq!(
            classify_settings_key(&Key::Named(NamedKey::Space), none),
            Some(SettingsKeyAction::ActivateRow)
        );
        assert_eq!(classify_settings_key(&Key::Character("a"), none), None);
    }

    #[test]
    fn settings_preview_font_size_override_applies_even_after_runtime_zoom() {
        // User zoomed via Ctrl+ to 16pt while config had 11.25pt (23 half-pt).
        let zoomed_display = FontSize::new(16.0);

        // Changing a non-font setting keeps the user's runtime zoom intact.
        assert_eq!(
            settings_preview_font_size_override(23, 23, zoomed_display, FontSize::new(11.5), 1.0),
            None
        );

        // Adjusting Font Size in Settings to 12.0pt (24 half-pt) updates display.font_size.
        assert_eq!(
            settings_preview_font_size_override(23, 24, zoomed_display, FontSize::new(12.0), 1.5),
            Some(FontSize::new(12.0).scale(1.5))
        );

        // If display.font_size already matches the scaled target, no override is needed.
        assert_eq!(
            settings_preview_font_size_override(
                23,
                24,
                FontSize::new(12.0).scale(1.5),
                FontSize::new(12.0),
                1.5,
            ),
            None
        );
    }

    #[test]
    fn classify_tab_rename_key_handles_commit_cancel_backspace_and_modifiers() {
        let none = ModifiersState::empty();
        let ctrl = ModifiersState::CONTROL;

        assert_eq!(
            classify_tab_rename_key(&Key::Named(NamedKey::Enter), None, none),
            Some(TabRenameKeyAction::Commit)
        );
        assert_eq!(
            classify_tab_rename_key(&Key::Named(NamedKey::Escape), None, none),
            Some(TabRenameKeyAction::Cancel)
        );
        assert_eq!(
            classify_tab_rename_key(&Key::Named(NamedKey::Backspace), None, none),
            Some(TabRenameKeyAction::Backspace)
        );
        assert_eq!(
            classify_tab_rename_key(&Key::Named(NamedKey::Space), Some(" "), none),
            Some(TabRenameKeyAction::Insert(" "))
        );
        assert_eq!(
            classify_tab_rename_key(&Key::Character("a"), Some("A"), ModifiersState::SHIFT),
            Some(TabRenameKeyAction::Insert("A"))
        );
        assert_eq!(classify_tab_rename_key(&Key::Character("c"), Some("c"), ctrl), None);
        assert_eq!(classify_tab_rename_key(&Key::Named(NamedKey::Tab), Some("\t"), none), None);
    }

    #[test]
    fn tab_double_click_respects_index_time_and_scaled_distance() {
        use std::time::Duration;

        let t0 = Instant::now();
        let last = Some((1, t0, 100.0, 16.0));
        assert!(is_tab_double_click(last, 1, t0 + Duration::from_millis(200), 104.0, 18.0, 1.0));
        assert!(!is_tab_double_click(last, 2, t0 + Duration::from_millis(200), 100.0, 16.0, 1.0));
        assert!(!is_tab_double_click(last, 1, t0 + Duration::from_millis(500), 100.0, 16.0, 1.0));
        assert!(!is_tab_double_click(last, 1, t0 + Duration::from_millis(100), 110.0, 16.0, 1.0));
        // At 2x DPI, 10px movement is within 12px tolerance.
        assert!(is_tab_double_click(last, 1, t0 + Duration::from_millis(100), 110.0, 16.0, 2.0));
    }

    #[test]
    fn tab_bar_scroll_delta_maps_wheel_directions() {
        assert_eq!(tab_bar_scroll_delta(MouseScrollDelta::LineDelta(0.0, 1.0)), -1);
        assert_eq!(tab_bar_scroll_delta(MouseScrollDelta::LineDelta(0.0, -1.0)), 1);
        assert_eq!(tab_bar_scroll_delta(MouseScrollDelta::LineDelta(2.0, 0.0)), -1);
        assert_eq!(tab_bar_scroll_delta(MouseScrollDelta::LineDelta(-2.0, 0.0)), 1);
        assert_eq!(tab_bar_scroll_delta(MouseScrollDelta::LineDelta(0.0, 0.0)), 0);
    }

    #[test]
    fn profile_menu_step_hover_wraps_cleanly() {
        assert_eq!(profile_menu_step_hover(None, 0, 1), None);
        assert_eq!(profile_menu_step_hover(None, 3, 1), Some(0));
        assert_eq!(profile_menu_step_hover(None, 3, -1), Some(2));
        assert_eq!(profile_menu_step_hover(Some(2), 3, 1), Some(0));
        assert_eq!(profile_menu_step_hover(Some(0), 3, -1), Some(2));
    }
}
