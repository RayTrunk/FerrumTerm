# FAROTERM SSH Session Close Detection Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Detect when SSH sessions exit or disconnect inside FAROTERM tabs (native Windows `ssh.exe`/`sftp.exe` + WSL/nested fallback), cleanly reset stuck terminal modes and tab title, and show a differentiated status/warning banner.

**Architecture:** Hybrid detection in a dedicated `alacritty/src/ssh.rs` module combines Win32 process-tree monitoring (`CreateToolhelp32Snapshot` + `OwnedProcessHandle` / `GetExitCodeProcess` on each tab's `shell_pid`) with a strict line-start OpenSSH output matcher for WSL/nested SSH, deduplicated per tab over a 2-second window. On session close, `Term::reset_ssh_session_modes()` exits alt-screen and clears stuck TUI modes without losing scrollback, pre-SSH tab titles are restored when no custom title is set, and `MessageBuffer` displays either an auto-dismissing 4s `MessageType::Info` banner (normal exit) or a persistent `MessageType::Warning` banner (unexpected disconnect).

**Tech Stack:** Rust (`alacritty`, `alacritty_terminal`), `windows-sys` (`Win32_System_Diagnostics_ToolHelp`, `Win32_System_Threading`, `Win32_Foundation`), `winit` / `Scheduler`.

**Spec:** `docs/superpowers/specs/2026-12-17-faroterm-ssh-session-detection-design.md`

## Global Constraints

- Target platform is Windows (with cross-platform compilation preserved via `#[cfg(windows)]` guards where Win32 APIs are used).
- `Term::reset_ssh_session_modes()` MUST NOT clear main-screen content or scrollback.
- Custom tab titles (`tab.custom_title.is_some()`) MUST NOT be overwritten on SSH exit.
- Win32 `HANDLE`s MUST be closed via RAII (`Drop`) with zero handle leaks; Win32 API failures MUST be non-fatal and fall back silently to output matching.
- Constants from spec: `LOG_TARGET_SSH = "faroterm_ssh"`, `SSH_POLL_INTERVAL = 750ms`, `SSH_INFO_DISMISS_DURATION = 4s`, `SSH_DEDUP_WINDOW = 2s`.

---

### Task 1: Add `Term::reset_ssh_session_modes` in `alacritty_terminal`

**Files:**
- Modify: `alacritty_terminal/src/term/mod.rs`

**Interfaces:**
- Produces: `pub fn Term<T>::reset_ssh_session_modes(&mut self)` in `alacritty_terminal/src/term/mod.rs`

- [ ] **Step 1: Write the failing unit test**

Add the following test at the end of `mod tests` in `alacritty_terminal/src/term/mod.rs`:

```rust
#[test]
fn reset_ssh_session_modes_exits_alt_screen_and_preserves_main_grid() {
    let size = TermSize::new(20, 5);
    let mut term = Term::new(Config::default(), &size, Mock);

    // Write content on the main screen.
    for ch in "hello".chars() {
        term.input(ch);
    }

    // Simulate a remote TUI app enabling alt screen, mouse, paste, focus, kitty, app cursor, hidden cursor.
    term.swap_alt();
    term.mode.insert(
        TermMode::MOUSE_REPORT_CLICK
            | TermMode::MOUSE_MOTION
            | TermMode::MOUSE_DRAG
            | TermMode::SGR_MOUSE
            | TermMode::UTF8_MOUSE
            | TermMode::BRACKETED_PASTE
            | TermMode::FOCUS_IN_OUT
            | TermMode::APP_CURSOR
            | TermMode::APP_KEYPAD
            | TermMode::DISAMBIGUATE_ESC_CODES,
    );
    term.mode.remove(TermMode::SHOW_CURSOR);

    term.reset_ssh_session_modes();

    assert!(!term.mode.contains(TermMode::ALT_SCREEN));
    assert!(!term.mode.intersects(TermMode::MOUSE_MODE));
    assert!(!term.mode.contains(TermMode::SGR_MOUSE));
    assert!(!term.mode.contains(TermMode::UTF8_MOUSE));
    assert!(!term.mode.contains(TermMode::BRACKETED_PASTE));
    assert!(!term.mode.contains(TermMode::FOCUS_IN_OUT));
    assert!(!term.mode.contains(TermMode::APP_CURSOR));
    assert!(!term.mode.contains(TermMode::APP_KEYPAD));
    assert!(!term.mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL));
    assert!(term.mode.contains(TermMode::SHOW_CURSOR));

    // Main screen content is preserved.
    let line0: String = (0..5).map(|c| term.grid()[Line(0)][Column(c)].c).collect();
    assert_eq!(line0, "hello");
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p alacritty_terminal reset_ssh_session_modes_exits_alt_screen_and_preserves_main_grid`
Expected: FAIL with `no method named reset_ssh_session_modes found for struct Term`

- [ ] **Step 3: Implement `Term::reset_ssh_session_modes`**

In `alacritty_terminal/src/term/mod.rs`, add on `impl<T> Term<T>`:

```rust
/// Reset terminal modes commonly left stuck when an SSH session drops mid-TUI,
/// without clearing the main screen or scrollback buffer.
pub fn reset_ssh_session_modes(&mut self) {
    if self.mode.contains(TermMode::ALT_SCREEN) {
        self.swap_alt();
    }

    self.mode.remove(
        TermMode::MOUSE_MODE
            | TermMode::SGR_MOUSE
            | TermMode::UTF8_MOUSE
            | TermMode::BRACKETED_PASTE
            | TermMode::FOCUS_IN_OUT
            | TermMode::APP_CURSOR
            | TermMode::APP_KEYPAD
            | TermMode::KITTY_KEYBOARD_PROTOCOL
            | TermMode::ALT_SCREEN,
    );
    self.mode.insert(TermMode::SHOW_CURSOR);
    self.mark_fully_damaged();
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p alacritty_terminal reset_ssh_session_modes_exits_alt_screen_and_preserves_main_grid`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add alacritty_terminal/src/term/mod.rs
git commit -m "feat(terminal): add Term::reset_ssh_session_modes for clean SSH disconnect recovery"
```

---

### Task 2: Add `MessageType::Info` and SSH Scheduler Topics

**Files:**
- Modify: `alacritty/src/message_bar.rs`
- Modify: `alacritty/src/display/mod.rs:1065-1069`
- Modify: `alacritty/src/scheduler.rs:24-33`

**Interfaces:**
- Produces:
  - `MessageType::Info` in `alacritty/src/message_bar.rs`
  - `Topic::SshProcessPoll` and `Topic::SshNoticeDismiss` in `alacritty/src/scheduler.rs`

- [ ] **Step 1: Write failing unit test in `alacritty/src/message_bar.rs`**

Add a test in `mod tests` of `alacritty/src/message_bar.rs`:

```rust
#[test]
fn info_message_type_roundtrip_and_target_removal() {
    let mut buffer = MessageBuffer::new();
    let mut msg = Message::new("SSH session closed (prod)".into(), MessageType::Info);
    msg.set_target("faroterm_ssh".into());
    buffer.push(msg);

    assert_eq!(buffer.message().unwrap().ty(), MessageType::Info);
    buffer.remove_target("faroterm_ssh");
    assert!(buffer.is_empty());
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p alacritty info_message_type_roundtrip_and_target_removal`
Expected: FAIL with `no variant or associated item named Info found for enum MessageType`

- [ ] **Step 3: Add `MessageType::Info`, display color mapping, and scheduler topics**

1. In `alacritty/src/message_bar.rs`:
```rust
#[derive(Debug, Eq, PartialEq, Clone, Copy)]
pub enum MessageType {
    /// A message represents an error.
    Error,

    /// A message represents a warning.
    Warning,

    /// A message represents a transient informational notice.
    Info,
}
```

2. In `alacritty/src/display/mod.rs` around line 1065:
```rust
let bg = match message.ty() {
    MessageType::Error => config.colors.normal.red,
    MessageType::Warning => config.colors.normal.yellow,
    MessageType::Info => config.colors.normal.blue,
};
```

3. In `alacritty/src/scheduler.rs`:
```rust
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Topic {
    SelectionScrolling,
    DelayedSearch,
    BlinkCursor,
    BlinkTimeout,
    Frame,
    SshProcessPoll,
    SshNoticeDismiss,
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p alacritty info_message_type_roundtrip_and_target_removal`
Expected: PASS

- [ ] **Step 5: Commit**

```powershell
git add alacritty/src/message_bar.rs alacritty/src/display/mod.rs alacritty/src/scheduler.rs
git commit -m "feat(ui): add MessageType::Info and SSH scheduler topics"
```

---

### Task 3: Implement `alacritty/src/ssh.rs` (Detection Engine & Win32 Process Tree)

**Files:**
- Modify: `alacritty/Cargo.toml:85-97`
- Create: `alacritty/src/ssh.rs`
- Modify: `alacritty/src/main.rs` (declare `mod ssh;`)

**Interfaces:**
- Consumes: `crate::message_bar::MessageType`, `crate::tabs::TabId`
- Produces:
  - `LOG_TARGET_SSH`, `SSH_POLL_INTERVAL`, `SSH_INFO_DISMISS_DURATION`, `SSH_DEDUP_WINDOW`
  - `SshCloseReason`, `SshSessionClosed`, `SshTabState`, `ProcessEntry`
  - `match_ssh_disconnect_line(raw_line: &str) -> Option<(Option<String>, SshCloseReason)>`
  - `find_ssh_descendant(root_pid: u32, entries: &[ProcessEntry]) -> Option<u32>`
  - `format_ssh_notice(event: &SshSessionClosed, background_tab_title: Option<&str>) -> (String, MessageType)`
  - `#[cfg(windows)] pub fn snapshot_processes() -> Option<Vec<ProcessEntry>>`
  - `#[cfg(windows)] pub fn open_process_query_handle(pid: u32) -> Option<OwnedProcessHandle>`
  - `#[cfg(windows)] pub fn poll_tab_ssh_process(...) -> Option<SshSessionClosed>`
  - `pub fn check_tab_ssh_output_lines(...) -> Option<SshSessionClosed>`

- [ ] **Step 1: Add `Win32_System_Diagnostics_ToolHelp` to `alacritty/Cargo.toml`**

In `alacritty/Cargo.toml` under `[target.'cfg(windows)'.dependencies]` `windows-sys` features, add:
```toml
    "Win32_System_Diagnostics_ToolHelp",
```

- [ ] **Step 2: Create `alacritty/src/ssh.rs` with full implementation and unit tests, and add `mod ssh;` to `alacritty/src/main.rs`**

Implement in `alacritty/src/ssh.rs`:
- Constants: `LOG_TARGET_SSH = "faroterm_ssh"`, `SSH_POLL_INTERVAL = 750ms`, `SSH_INFO_DISMISS_DURATION = 4s`, `SSH_DEDUP_WINDOW = 2s`.
- Types: `SshCloseReason`, `SshSessionClosed`, `ProcessEntry`, `SshTabState` (with `Default`), and `#[cfg(windows)] pub struct OwnedProcessHandle(HANDLE)` with `Drop` calling `CloseHandle` and `exit_code(&self) -> Option<u32>` using `GetExitCodeProcess` (returning `None` while `STILL_ACTIVE`).
- Pure functions:
  - `strip_ansi(input: &str) -> String` (strips CSI `\x1b[...` and OSC `\x1b]...(\x07|\x1b\\)`).
  - `match_ssh_disconnect_line(raw_line: &str) -> Option<(Option<String>, SshCloseReason)>` matching all strict OpenSSH line-start patterns:
    1. `"Connection to <host> closed by remote host."` → UnexpectedDisconnect
    2. `"Connection to <host> closed."` → NormalExit
    3. `"client_loop: send disconnect: <detail>"` → UnexpectedDisconnect
    4. `"Read from remote host <host>: <detail>"` → UnexpectedDisconnect
    5. `"packet_write_wait: Connection to <host> ...: <detail>"` → UnexpectedDisconnect
    6. `"ssh: connect to host <host> port <port>: <detail>"` → UnexpectedDisconnect
  - `find_ssh_descendant(root_pid: u32, entries: &[ProcessEntry]) -> Option<u32>` using BFS with a `HashSet<u32>` visited guard (cycle-safe), matching case-insensitive `"ssh.exe"` or `"sftp.exe"`.
  - `format_ssh_notice(event: &SshSessionClosed, background_tab_title: Option<&str>) -> (String, MessageType)`.
  - `SshTabState::should_suppress_dedup(&self, now: Instant) -> bool` and `SshTabState::record_notice(&mut self, now: Instant)`.
  - `check_tab_ssh_output_lines(tab_id: TabId, state: &mut SshTabState, recent_lines: &[String], now: Instant) -> Option<SshSessionClosed>` using a lightweight `DefaultHasher` hash of the matched line so static screen lines don't re-trigger.
- Windows helpers (`#[cfg(windows)]`):
  - `snapshot_processes() -> Option<Vec<ProcessEntry>>` using `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)`, `Process32FirstW`, `Process32NextW`, closing snapshot handle unconditionally.
  - `poll_tab_ssh_process(tab_id: TabId, shell_pid: u32, current_title: &str, state: &mut SshTabState, entries: &[ProcessEntry], recent_lines: &[String], now: Instant) -> Option<SshSessionClosed>`.
- Comprehensive unit tests covering:
  - All 6 OpenSSH disconnect patterns + ANSI-wrapped lines + false-positive lines (timestamped logs, grep output, empty string).
  - `find_ssh_descendant`: direct child, grandchild (`pwsh -> cmd -> ssh.exe`), uppercase `SSH.EXE`, `sftp.exe`, sibling isolation, cycle safety.
  - Dedup window (within 2s suppressed, after 2s allowed) and static-line hash suppression.
  - `format_ssh_notice`: normal with/without host, unexpected with host/detail/exit code/background tab title.

- [ ] **Step 3: Run tests to verify they pass**

Run: `cargo test -p alacritty ssh::`
Expected: All `ssh::tests::*` PASS

- [ ] **Step 4: Commit**

```powershell
git add alacritty/Cargo.toml alacritty/src/ssh.rs alacritty/src/main.rs
git commit -m "feat(ssh): add hybrid SSH session close detector and Win32 process tree watcher"
```

---

### Task 4: Wire SSH Polling, Terminal Reset, Title Restore, and Banner into `Tab`, `WindowContext`, and `Event` Loop

**Files:**
- Modify: `alacritty/src/tabs/mod.rs`
- Modify: `alacritty/src/window_context.rs`
- Modify: `alacritty/src/event.rs`

**Interfaces:**
- Consumes:
  - `Term::reset_ssh_session_modes` (Task 1)
  - `MessageType::Info`, `Topic::SshProcessPoll`, `Topic::SshNoticeDismiss` (Task 2)
  - `crate::ssh::*` (Task 3)
- Produces:
  - `EventType::SshProcessPoll` and `EventType::SshNoticeDismiss` in `alacritty/src/event.rs`
  - `WindowContext::poll_ssh_sessions(&mut self, scheduler: &mut Scheduler)` and `WindowContext::handle_ssh_session_closed(&mut self, event: SshSessionClosed, scheduler: &mut Scheduler)` in `alacritty/src/window_context.rs`

- [ ] **Step 1: Extend `Tab` in `alacritty/src/tabs/mod.rs` and `WindowContext::create_tab` in `alacritty/src/window_context.rs`**

1. In `alacritty/src/tabs/mod.rs`, add to `pub struct Tab`:
```rust
    pub ssh_state: crate::ssh::SshTabState,
    #[cfg(windows)]
    pub shell_pid: Option<u32>,
```
2. In `alacritty/src/window_context.rs` inside `create_tab`:
```rust
    #[cfg(windows)]
    let shell_pid = pty.child_watcher().pid().map(std::num::NonZeroU32::get);
```
and initialize `ssh_state: Default::default()` and `#[cfg(windows)] shell_pid`.

- [ ] **Step 2: Add `poll_ssh_sessions` and `handle_ssh_session_closed` to `WindowContext`**

In `alacritty/src/window_context.rs`:
- Helper `extract_recent_non_empty_lines(term: &Term<EventProxy>, max_lines: usize) -> Vec<String>` reading from the bottom of the visible viewport upwards (up to `max_lines` non-empty trimmed lines).
- `pub fn poll_ssh_sessions(&mut self, scheduler: &mut Scheduler)`:
  - Takes a single `#[cfg(windows)] let snapshot = crate::ssh::snapshot_processes();`.
  - Iterates over `self.tabs.tabs_mut()` collecting any `SshSessionClosed` events:
    - On Windows, if `tab.shell_pid` and `snapshot` are available, calls `poll_tab_ssh_process(...)` (extracting recent lines only when an active SSH process just exited).
    - If no event was produced and `tab.ssh_state.active_ssh_pid.is_none()`, extracts the last 5 non-empty lines and calls `check_tab_ssh_output_lines(...)` for WSL / nested SSH fallback.
  - For each emitted `SshSessionClosed`, calls `self.handle_ssh_session_closed(event, scheduler)`.
- `pub fn handle_ssh_session_closed(&mut self, event: SshSessionClosed, scheduler: &mut Scheduler)`:
  - Finds the tab by `event.tab_id`.
  - Locks `tab.terminal` and calls `term.reset_ssh_session_modes()`.
  - If `tab.custom_title.is_none()`, restores `tab.title` from `tab.ssh_state.pre_ssh_title.take()` (if present) and updates window title if active tab.
  - Determines `background_tab_title = (!is_active).then(|| tab.display_title())`.
  - Formats `(text, ty) = format_ssh_notice(&event, background_tab_title.as_deref())`.
  - Calls `self.message_buffer.remove_target(LOG_TARGET_SSH)`, creates `Message::new(text, ty)` with `.set_target(LOG_TARGET_SSH.into())`, and pushes it to `self.message_buffer`.
  - Schedules or unschedules `TimerId::new(Topic::SshNoticeDismiss, self.id())`:
    - If `ty == MessageType::Info`: unschedule existing + schedule `Event::new(EventType::SshNoticeDismiss, self.id())` for `SSH_INFO_DISMISS_DURATION` (`repeat = false`).
    - Otherwise (`Warning`): unschedule any pending `SshNoticeDismiss`.
  - Sets `self.dirty = true`.

- [ ] **Step 3: Wire `EventType::SshProcessPoll` and `EventType::SshNoticeDismiss` in `alacritty/src/event.rs`**

1. Add `SshProcessPoll` and `SshNoticeDismiss` to `pub enum EventType`.
2. In `Processor::create_initial_window` and `Processor::create_window`, schedule the repeating poll timer:
```rust
let window_id = window_context.id();
self.scheduler.schedule(
    Event::new(EventType::SshProcessPoll, window_id),
    crate::ssh::SSH_POLL_INTERVAL,
    true,
    TimerId::new(Topic::SshProcessPoll, window_id),
);
```
3. In `Processor::user_event`:
```rust
(EventType::SshProcessPoll, Some(window_id)) => {
    if let Some(window_context) = self.windows.get_mut(window_id) {
        window_context.poll_ssh_sessions(&mut self.scheduler);
        if window_context.dirty && window_context.display.window.has_frame {
            window_context.display.window.request_redraw();
        }
    }
},
(EventType::SshNoticeDismiss, Some(window_id)) => {
    if let Some(window_context) = self.windows.get_mut(window_id) {
        window_context.message_buffer.remove_target(crate::ssh::LOG_TARGET_SSH);
        window_context.dirty = true;
        if window_context.display.window.has_frame {
            window_context.display.window.request_redraw();
        }
    }
},
```
4. Handle exhaustiveness in `WindowContext::handle_event` if needed (since `SshProcessPoll` and `SshNoticeDismiss` are intercepted in `Processor::user_event`, add an unreachable/no-op arm in `ActionContext` match if `EventType` is matched exhaustively there).

- [ ] **Step 4: Run full workspace tests and build**

Run: `cargo test --workspace`
Expected: All tests PASS with 0 warnings/errors.

- [ ] **Step 5: Commit**

```powershell
git add alacritty/src/tabs/mod.rs alacritty/src/window_context.rs alacritty/src/event.rs
git commit -m "feat(ssh): wire SSH session close detection, mode reset, and status banner"
```
