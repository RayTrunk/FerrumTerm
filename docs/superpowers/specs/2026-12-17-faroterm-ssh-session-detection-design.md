# FAROTERM SSH Session Close Detection — Design Spec

**Date:** 2026-12-17
**Status:** Approved for planning
**Scope:** Detect when SSH sessions end or disconnect inside FAROTERM tabs, cleanly reset stuck terminal modes and tab title, and display a differentiated status/warning banner.

---

## 1. Problem & Goals

When an SSH session terminates inside a terminal tab—especially on an unexpected network drop (`Broken pipe`, `Connection closed by remote host`, `Connection reset by peer`, or non-zero exit)—two problems occur:

1. **Stuck terminal state:** Remote full-screen apps (`vim`, `htop`, `tmux`, `less`) leave the local terminal stuck in `ALT_SCREEN`, mouse reporting, bracketed paste, focus reporting, application cursor/keypad mode, Kitty keyboard mode, hidden cursor, or an outdated remote window/tab title.
2. **Silent disconnects:** Users working across multiple tabs miss unexpected disconnects or cannot immediately distinguish a clean `exit` from a dropped connection.

### Goals

- Detect both **normal SSH exits** and **unexpected SSH disconnects** for:
  - Native Windows OpenSSH (`ssh.exe`, `sftp.exe`) launched in PowerShell, cmd, or Git Bash.
  - WSL and nested SSH sessions (where Win32 cannot see Linux child processes) via PTY output line matching.
- Perform a **non-destructive terminal mode reset** (preserve scrollback and main-screen output) and restore the pre-SSH tab title when no custom title is set.
- Show a **differentiated banner** in the message bar:
  - Normal exit → subtle `MessageType::Info` banner that auto-dismisses after 4 seconds.
  - Unexpected disconnect → persistent `MessageType::Warning` banner with host/reason/exit code (and tab name for background tabs) until dismissed.

### Non-Goals

- Automatically closing tabs on SSH exit.
- Automatic SSH reconnection or storing SSH credentials/commands.
- Requiring remote shell hooks or server-side OSC integration.

---

## 2. Architecture Overview

```
Windows Process Tree Poll (750 ms)         PTY Output / Grid Line Scanner
  (shell_pid -> ssh.exe -> exit code)        (OpenSSH disconnect patterns)
                 │                                       │
                 └───────────────┬───────────────────────┘
                                 ▼
                   SshTabState (dedup 2s window)
                                 │
                                 ▼
                    SshSessionClosed event
                                 │
        ┌────────────────────────┼────────────────────────┐
        ▼                        ▼                        ▼
Term::reset_ssh_session_modes()  Tab title restore    MessageBuffer banner
(exit alt-screen, clear modes)   (if !custom_title)   (Info 4s / Warning)
```

All SSH detection logic lives in a dedicated, unit-testable module `alacritty/src/ssh.rs`. Terminal mode reset lives in `alacritty_terminal/src/term/mod.rs`. Message bar Info styling lives in `alacritty/src/message_bar.rs` and `alacritty/src/display/mod.rs`. Wiring into the event loop and tabs lives in `alacritty/src/tabs/mod.rs`, `alacritty/src/window_context.rs`, `alacritty/src/scheduler.rs`, and `alacritty/src/event.rs`.

---

## 3. Component Design

### 3.1 `alacritty/src/ssh.rs`

#### Data Types

```rust
pub const LOG_TARGET_SSH: &str = "faroterm_ssh";
pub const SSH_POLL_INTERVAL: Duration = Duration::from_millis(750);
pub const SSH_INFO_DISMISS_DURATION: Duration = Duration::from_secs(4);
pub const SSH_DEDUP_WINDOW: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshCloseReason {
    NormalExit,
    UnexpectedDisconnect {
        exit_code: Option<u32>,
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshSessionClosed {
    pub tab_id: TabId,
    pub host: Option<String>,
    pub reason: SshCloseReason,
}
```

#### Per-Tab State (`SshTabState`)

Stored on `Tab`:
- `active_ssh_pid: Option<u32>`: Currently tracked `ssh.exe`/`sftp.exe` PID (Windows).
- `active_ssh_handle: Option<OwnedProcessHandle>` (Windows only): RAII wrapper around Win32 `HANDLE` opened with `PROCESS_QUERY_LIMITED_INFORMATION` so `GetExitCodeProcess` succeeds even after process termination. Automatically calls `CloseHandle` on drop.
- `pre_ssh_title: Option<String>`: Snapshot of `tab.title` captured when an SSH process starts (or when SSH output is first detected).
- `last_notice_at: Option<Instant>`: Deduplication timestamp so process-exit detection and PTY output matching never emit duplicate notifications within `SSH_DEDUP_WINDOW` (2 seconds).
- `last_scanned_line_hash: Option<u64>`: Prevents re-matching the same static terminal line on repeated polls.

#### Path 1: Windows Process Tree Monitor

- `Tab` stores `#[cfg(windows)] pub shell_pid: Option<u32>`, populated from `pty.child_watcher().pid().map(NonZeroU32::get)` when a tab is created.
- A pure helper `find_ssh_descendant(root_pid: u32, entries: &[ProcessEntry]) -> Option<u32>` walks parent→child links in a flat snapshot (`ProcessEntry { pid, parent_pid, exe_name }`) to find any descendant whose lowercase executable name is `"ssh.exe"` or `"sftp.exe"`. Walking descendants handles both direct (`powershell.exe -> ssh.exe`) and nested (`powershell.exe -> cmd.exe -> ssh.exe`) launches.
- On Windows, `snapshot_processes() -> Option<Vec<ProcessEntry>>` wraps `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` + `Process32FirstW`/`Process32NextW`. On failure, it logs at `debug!` and returns `None` without affecting the terminal.
- On each `Topic::SshProcessPoll` tick (every 750 ms while a window exists):
  1. Take one process snapshot for the window (shared across all tabs).
  2. For each tab with `shell_pid`:
     - If `active_ssh_pid` is `None`: look for a descendant `ssh.exe`/`sftp.exe`. If found, store `active_ssh_pid`, open `OwnedProcessHandle`, and save `pre_ssh_title = Some(tab.title.clone())`.
     - If `active_ssh_pid` is `Some(pid)`: check if `pid` is still present in the snapshot (or if handle reports `STILL_ACTIVE`). When it is no longer running:
       - Query `GetExitCodeProcess` on the stored handle (if available) and drop the handle.
       - Scan the last 5 non-empty lines of the tab's terminal grid using `match_ssh_disconnect_line` to enrich `host` and `detail` (e.g., `"Broken pipe"`, `"Connection closed by remote host"`).
       - Classify:
         - Exit code `Some(0)` and no unexpected disconnect line → `SshCloseReason::NormalExit`.
         - Exit code `Some(code)` where `code != 0`, or an unexpected disconnect line → `SshCloseReason::UnexpectedDisconnect { exit_code, detail }`.
         - Exit code `None` (handle unavailable) → use line match if present, else `NormalExit`.
       - Record `last_notice_at = Some(now)` and emit `SshSessionClosed`.

#### Path 2: PTY Output / Grid Line Fallback (WSL & Nested SSH)

- Pure function `match_ssh_disconnect_line(raw_line: &str) -> Option<(Option<String>, SshCloseReason)>`:
  - Strips leading/trailing whitespace and any ANSI CSI/OSC sequences if present.
  - Matches **only** strict OpenSSH line-start formats (never arbitrary substrings inside timestamped logs):
    - `"Connection to <host> closed."` → `(Some(host), NormalExit)`
    - `"Connection to <host> closed by remote host."` → `(Some(host), UnexpectedDisconnect { exit_code: None, detail: Some("Connection closed by remote host") })`
    - `"client_loop: send disconnect: <reason>"` → `(None, UnexpectedDisconnect { exit_code: None, detail: Some(reason) })`
    - `"Read from remote host <host>: <reason>"` → `(Some(host), UnexpectedDisconnect { exit_code: None, detail: Some(reason) })`
    - `"packet_write_wait: Connection to <host> ...: <reason>"` → `(Some(host), UnexpectedDisconnect { exit_code: None, detail: Some(reason) })`
    - `"ssh: connect to host <host> port <port>: <reason>"` → `(Some(host), UnexpectedDisconnect { exit_code: None, detail: Some(reason) })`
- Checked on the active/updated tab's recent bottom terminal lines when `active_ssh_pid` is `None` (e.g., WSL or nested SSH) and `last_notice_at` is outside `SSH_DEDUP_WINDOW`, deduplicated by `last_scanned_line_hash` so the same line on screen never re-triggers.

#### Banner Formatting

Pure function `format_ssh_notice(event: &SshSessionClosed, background_tab_title: Option<&str>) -> (String, MessageType)`:
- `NormalExit`:
  - With host: `"SSH session closed (<host>)"`
  - Without host: `"SSH session closed"`
  - Type: `MessageType::Info`
- `UnexpectedDisconnect { exit_code, detail }`:
  - Base: `"SSH disconnected"` + optional `" (<host>)"` + optional `" [Tab: <title>]"` (when triggered in a non-active tab) + optional `": <detail>"` + optional `" [exit <code>]"`
  - Type: `MessageType::Warning`

---

### 3.2 `alacritty_terminal/src/term/mod.rs`

Add `pub fn reset_ssh_session_modes(&mut self)`:
- If `self.mode.contains(TermMode::ALT_SCREEN)`: call `self.swap_alt()` to return to the main screen without clearing main-screen content or scrollback.
- Remove modes that remote TUI apps commonly leave behind:
  - `TermMode::MOUSE_MODE` (`MOUSE_REPORT_CLICK | MOUSE_MOTION | MOUSE_DRAG`)
  - `TermMode::SGR_MOUSE`
  - `TermMode::UTF8_MOUSE`
  - `TermMode::BRACKETED_PASTE`
  - `TermMode::FOCUS_IN_OUT`
  - `TermMode::APP_CURSOR`
  - `TermMode::APP_KEYPAD`
  - `TermMode::KITTY_KEYBOARD_PROTOCOL`
  - `TermMode::ALT_SCREEN`
- Re-enable `TermMode::SHOW_CURSOR`.
- Mark terminal damage full (`self.mark_fully_damaged()`).

---

### 3.3 `alacritty/src/message_bar.rs` & `alacritty/src/display/mod.rs`

- Add `MessageType::Info` variant to `MessageType`.
- In `Display::draw_message_bar`: map `MessageType::Info => config.colors.normal.blue` (keeping `Error => red`, `Warning => yellow`).
- In `WindowContext::handle_ssh_session_closed(&mut self, event: SshSessionClosed, scheduler: &mut Scheduler)`:
  1. Look up the tab by `event.tab_id`.
  2. Lock `tab.terminal` and call `term.reset_ssh_session_modes()`.
  3. If `tab.custom_title.is_none()`, restore `tab.title` from `tab.ssh_state.pre_ssh_title.take()` (if present) and sync window title if this is the active tab.
  4. Replace any existing `LOG_TARGET_SSH` message in `self.message_buffer` (`remove_target(LOG_TARGET_SSH)`), push the new `Message` with `.set_target(LOG_TARGET_SSH.into())`.
  5. If `MessageType::Info`: schedule `TimerId::new(Topic::SshNoticeDismiss, window_id)` for `SSH_INFO_DISMISS_DURATION` (4s). If `MessageType::Warning`: unschedule any pending `Topic::SshNoticeDismiss` so the warning stays visible until manually dismissed.
  6. Mark `self.dirty = true`.

---

### 3.4 `alacritty/src/scheduler.rs` & `alacritty/src/event.rs`

- Add two `Topic` variants:
  - `Topic::SshProcessPoll`: repeating timer (`SSH_POLL_INTERVAL`) scheduled per window on window creation and cleaned up on window close (`unschedule_window`).
  - `Topic::SshNoticeDismiss`: one-shot timer (4s) that removes `LOG_TARGET_SSH` messages from `window_context.message_buffer` and marks `dirty = true`.
- Add `EventType::SshProcessPoll` and `EventType::SshNoticeDismiss` handled in `Processor::user_event`.

---

## 4. Error Handling & Edge Cases

- **Win32 API failures:** `CreateToolhelp32Snapshot` or `OpenProcess` failures are non-fatal; they log at `debug!` and gracefully fall back to the output line matcher.
- **Process handle leaks:** `OwnedProcessHandle` implements `Drop` calling `CloseHandle`; handles are closed immediately when the SSH process exits or when a tab closes.
- **Duplicate detection:** `SSH_DEDUP_WINDOW` (2s) ensures a single SSH disconnect never shows two notices even when both Win32 process exit and OpenSSH stderr text occur together.
- **Background tabs:** Mode reset and title restoration happen immediately on the affected tab; the warning banner includes the tab title so the user knows which tab disconnected.
- **Custom tab titles:** If the user manually renamed a tab (`custom_title.is_some()`), SSH exit will not overwrite it.
- **Multiple SSH sessions in sequence:** Once an SSH session exits, `active_ssh_pid` and `active_ssh_handle` reset to `None`, ready to track the next SSH session in the same tab.

---

## 5. Testing Plan

1. **Unit tests in `alacritty/src/ssh.rs`:**
   - `match_ssh_disconnect_line`: normal close, remote host close, broken pipe, connection reset, connect timeout/refused, ANSI-wrapped lines, and negative false-positive cases (timestamped logs, grep output, empty lines).
   - `find_ssh_descendant`: direct child `ssh.exe`, nested grandchild `powershell -> cmd -> ssh.exe`, case-insensitive `.EXE`, `sftp.exe`, unrelated sibling tabs, and cycle safety.
   - Deduplication: process exit + line match within 2s yields one event; after 2s yields a new event.
   - `format_ssh_notice`: normal vs. unexpected, with/without host, with/without exit code, active vs. background tab.
2. **Unit tests in `alacritty_terminal/src/term/mod.rs`:**
   - `reset_ssh_session_modes`: verifies `ALT_SCREEN` exits back to main screen without clearing main-screen text, clears mouse/paste/focus/app-cursor/app-keypad/kitty modes, restores `SHOW_CURSOR`.
3. **Full verification:** `cargo test --workspace`.
