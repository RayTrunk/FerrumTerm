# FAROTERM Milestone 1: Fork Foundation & Rebranding Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Establish the local `FAROTERM` fork in `E:\gemmini\FAROTERM` with user-facing FAROTERM branding (`faroterm.exe`, window title/class, logging, Windows panic dialog, standalone `%APPDATA%\faroterm\faroterm.toml` config path) while keeping internal workspace crate names upstream-compatible.

**Architecture:** We keep the 4 existing workspace crates (`alacritty`, `alacritty_terminal`, `alacritty_config`, `alacritty_config_derive`) untouched structurally to minimize future upstream merge conflicts. We expose a `faroterm` binary target from `alacritty/Cargo.toml`, update user-facing identity/logging/panic/CLI strings, and introduce a pure, testable config-path resolver (`default_config_path` + `config_path_in`) that Milestone 3's Settings UI will reuse.

**Tech Stack:** Rust 2024 edition (`rustc 1.100.0`, `cargo 1.100.0`), `clap 4.2`, `dirs 6.0`, `tempfile 3.12`, `windows-sys 0.59`, local Git.

**Spec:** `docs/superpowers/specs/2026-12-12-faroterm-fork-foundation-design.md`

## Global Constraints

- Repository path: `E:\gemmini\FAROTERM` (local Git only; `upstream` points to `https://github.com/alacritty/alacritty.git`, development on branch `main`).
- Target platform priority: Windows-first, while keeping non-Windows `#[cfg(...)]` branches clean and compilable.
- Internal workspace crate names (`alacritty`, `alacritty_terminal`, `alacritty_config`, `alacritty_config_derive`) MUST NOT be renamed.
- Config path MUST be standalone (`%APPDATA%\faroterm\faroterm.toml` on Windows) with NO fallback to `alacritty.toml`.
- Strict lints in `alacritty/src/main.rs` (`#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]`, `#![cfg_attr(clippy, deny(warnings))]`) MUST pass without warnings.
- Future in-app icons (M2/M3 and custom app icon) come from Iconify (`https://icon-sets.iconify.design/`); Windows `.ico`/`.rc` stay unchanged in M1.

---

### Task 1: Local Git Fork Setup (`upstream` Remote & `main` Branch)

**Files:**
- Git configuration in `E:\gemmini\FAROTERM\.git\config` (managed via `git` CLI)

**Interfaces:**
- Consumes: Existing cloned repository at `E:\gemmini\FAROTERM` with the M1 design spec committed on `master`.
- Produces: Local Git remote `upstream` (`https://github.com/alacritty/alacritty.git`), active local branch `main` containing the spec commit, and `master` aligned with `upstream/master`.

- [ ] **Step 1: Rename `origin` remote to `upstream` and create `main` branch**

Run in `E:\gemmini\FAROTERM`:
```powershell
git -C E:\gemmini\FAROTERM remote rename origin upstream
git -C E:\gemmini\FAROTERM checkout -b main
git -C E:\gemmini\FAROTERM branch -f master upstream/master
```

- [ ] **Step 2: Verify remotes and branches**

Run:
```powershell
git -C E:\gemmini\FAROTERM remote -v
git -C E:\gemmini\FAROTERM branch -vv
```
Expected:
- `upstream https://github.com/alacritty/alacritty.git (fetch)` and `(push)` (no `origin` remote).
- `* main` is active and ahead of `master` by the spec commit.
- `master` points to `upstream/master`.

---

### Task 2: Configure `faroterm` Binary Target in Cargo

**Files:**
- Modify: `alacritty/Cargo.toml:1-12`

**Interfaces:**
- Consumes: Existing `alacritty/src/main.rs` entrypoint.
- Produces: Cargo binary target `faroterm` (`target/debug/faroterm.exe`) set as `default-run = "faroterm"`, while keeping `package.name = "alacritty"`.

- [ ] **Step 1: Verify `faroterm` binary target does not exist yet**

Run:
```powershell
cargo check --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
```
Expected: FAIL with `error: no bin target named 'faroterm'`.

- [ ] **Step 2: Update `alacritty/Cargo.toml` to declare the `faroterm` binary and description**

Modify `alacritty/Cargo.toml` lines 1–12 to:
```toml
[package]
name = "alacritty"
version = "0.18.0-dev"
authors = ["Christian Duerr <contact@christianduerr.com>", "Joe Wilm <joe@jwilm.com>"]
license = "Apache-2.0"
description = "FAROTERM - GPU-accelerated terminal emulator based on Alacritty"
readme = "README.md"
homepage = "https://alacritty.org"
repository = "https://github.com/alacritty/alacritty"
edition.workspace = true
rust-version.workspace = true
default-run = "faroterm"

[[bin]]
name = "faroterm"
path = "src/main.rs"
```

- [ ] **Step 3: Verify `cargo check --bin faroterm` succeeds**

Run:
```powershell
cargo check --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
```
Expected: PASS (compiles with 0 errors and 0 warnings).

- [ ] **Step 4: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/Cargo.toml
git -C E:\gemmini\FAROTERM commit -m "build: configure faroterm binary target and description"
```

---

### Task 3: App Identity, CLI Help Strings, and Windows Panic Dialog

**Files:**
- Modify: `alacritty/src/config/window.rs:16-18` and append `#[cfg(test)] mod tests` at end of file (`alacritty/src/config/window.rs:326`)
- Modify: `alacritty/src/cli.rs:20-51`, `alacritty/src/cli.rs:210-220`, `alacritty/src/cli.rs:436-441`, `alacritty/src/cli.rs:536`
- Modify: `alacritty/src/panic.rs:17-23`

**Interfaces:**
- Consumes: `faroterm` binary target from Task 2.
- Produces: `crate::config::window::DEFAULT_NAME == "FAROTERM"`, `Identity::default()` / `Class::default()` returning `"FAROTERM"`, `Options::command().get_name() == "faroterm"`, updated CLI `--help` descriptions, and Windows panic dialog title `"FAROTERM: Runtime Error"`.

- [ ] **Step 1: Write failing unit tests for FAROTERM default window identity and CLI command name**

1. Append to the end of `alacritty/src/config/window.rs`:
```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_identity_uses_faroterm_name() {
        assert_eq!(DEFAULT_NAME, "FAROTERM");

        let identity = Identity::default();
        assert_eq!(identity.title, "FAROTERM");
        assert_eq!(identity.class.general, "FAROTERM");
        assert_eq!(identity.class.instance, "FAROTERM");
    }
}
```

2. In `alacritty/src/cli.rs` `mod tests`, make `use clap::CommandFactory;` unconditional (remove `#[cfg(target_os = "linux")]` above it) and add:
```rust
    #[test]
    fn cli_command_name_is_faroterm() {
        assert_eq!(Options::command().get_name(), "faroterm");
    }
```

- [ ] **Step 2: Run the tests to verify they fail**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm default_identity_uses_faroterm_name
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm cli_command_name_is_faroterm
```
Expected: Both FAIL (`"Alacritty" != "FAROTERM"` and `"alacritty" != "faroterm"`).

- [ ] **Step 3: Update `DEFAULT_NAME`, CLI command name & help docstrings, and Windows panic title**

1. In `alacritty/src/config/window.rs`:
```rust
/// Default FAROTERM name, used for window title and class.
pub const DEFAULT_NAME: &str = "FAROTERM";
```

2. In `alacritty/src/cli.rs` lines 20–51:
```rust
/// CLI options for the main FAROTERM executable.
#[derive(Parser, Default, Debug)]
#[clap(name = "faroterm", author, about, version = env!("VERSION"))]
pub struct Options {
    /// Print all events to STDOUT.
    #[clap(long)]
    pub print_events: bool,

    /// Generates ref test.
    #[clap(long, conflicts_with("daemon"))]
    pub ref_test: bool,

    /// X11 window ID to embed FAROTERM within (decimal or hexadecimal with "0x" prefix).
    #[clap(long)]
    pub embed: Option<String>,

    /// Specify alternative configuration file [default:
    /// $XDG_CONFIG_HOME/faroterm/faroterm.toml].
    #[cfg(not(any(target_os = "macos", windows)))]
    #[clap(long, value_hint = ValueHint::FilePath)]
    pub config_file: Option<PathBuf>,

    /// Specify alternative configuration file [default: %APPDATA%\faroterm\faroterm.toml].
    #[cfg(windows)]
    #[clap(long, value_hint = ValueHint::FilePath)]
    pub config_file: Option<PathBuf>,

    /// Specify alternative configuration file [default: $HOME/.config/faroterm/faroterm.toml].
    #[cfg(target_os = "macos")]
    #[clap(long, value_hint = ValueHint::FilePath)]
    pub config_file: Option<PathBuf>,
```
And in `alacritty/src/cli.rs` lines 211–219:
```rust
pub struct WindowIdentity {
    /// Defines the window title [default: FAROTERM].
    #[clap(short = 'T', short_alias('t'), long)]
    pub title: Option<String>,

    /// Defines window class/app_id on X11/Wayland [default: FAROTERM].
    #[clap(long, value_name = "general> | <general>,<instance", value_parser = parse_class)]
    pub class: Option<Class>,
}
```

3. In `alacritty/src/panic.rs` line 20:
```rust
                win32_string("FAROTERM: Runtime Error").as_ptr(),
```

- [ ] **Step 4: Run tests to verify they pass**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm default_identity_uses_faroterm_name
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm cli_command_name_is_faroterm
```
Expected: Both PASS.

- [ ] **Step 5: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/config/window.rs alacritty/src/cli.rs alacritty/src/panic.rs
git -C E:\gemmini\FAROTERM commit -m "feat: rebrand window identity, CLI help, and Windows panic dialog to FAROTERM"
```

---

### Task 4: Logging Target & Logfile Branding (`faroterm`)

**Files:**
- Modify: `alacritty/src/logging.rs:25-60`, `alacritty/src/logging.rs:107-111`, `alacritty/src/logging.rs:198-207`, and append `#[cfg(test)] mod tests` at end of file (`alacritty/src/logging.rs:249`)

**Interfaces:**
- Consumes: Binary crate name `faroterm` from Task 2 (which sets `module_path!()` / log target prefix to `"faroterm"`).
- Produces: `"faroterm"` included in `ALLOWED_TARGETS`, logfile naming `FAROTERM-<pid>.log`, and env vars `FAROTERM_LOG` / `FAROTERM_EXTRA_LOG_TARGETS`.

- [ ] **Step 1: Write failing unit tests for FAROTERM logging target and logfile name**

Append to the end of `alacritty/src/logging.rs`:
```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faroterm_log_target_is_allowed() {
        assert!(is_allowed_target(Level::Info, "faroterm"));
        assert!(is_allowed_target(Level::Error, "faroterm"));
    }

    #[test]
    fn log_file_uses_faroterm_prefix_and_env() {
        let log_file = OnDemandLogFile::new();
        let file_name = log_file.path().file_name().unwrap().to_string_lossy();
        assert!(
            file_name.starts_with("FAROTERM-") && file_name.ends_with(".log"),
            "unexpected log file name: {file_name}"
        );
        assert_eq!(env::var(FAROTERM_LOG_ENV).unwrap(), log_file.path().to_string_lossy());
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm logging::tests
```
Expected: FAIL (compile error: `FAROTERM_LOG_ENV` not found, and `faroterm` not in `ALLOWED_TARGETS`).

- [ ] **Step 3: Update `alacritty/src/logging.rs` constants, allowed targets, and logfile naming**

1. Update env var constants and `ALLOWED_TARGETS` in `alacritty/src/logging.rs`:
```rust
/// Name for the environment variable containing the log file's path.
const FAROTERM_LOG_ENV: &str = "FAROTERM_LOG";

/// Logging target for config error messages.
pub const LOG_TARGET_CONFIG: &str = "alacritty_config_derive";

/// Logging target for winit events.
pub const LOG_TARGET_WINIT: &str = "alacritty_winit_event";

/// Name for the environment variable containing extra logging targets.
///
/// The targets are semicolon separated.
const FAROTERM_EXTRA_LOG_TARGETS_ENV: &str = "FAROTERM_EXTRA_LOG_TARGETS";

/// User configurable extra log targets to include.
fn extra_log_targets() -> &'static [String] {
    static EXTRA_LOG_TARGETS: OnceLock<Vec<String>> = OnceLock::new();

    EXTRA_LOG_TARGETS.get_or_init(|| {
        env::var(FAROTERM_EXTRA_LOG_TARGETS_ENV)
            .map_or(Vec::new(), |targets| targets.split(';').map(ToString::to_string).collect())
    })
}

/// List of targets which will be logged by FAROTERM.
const ALLOWED_TARGETS: &[&str] = &[
    LOG_TARGET_IPC_CONFIG,
    LOG_TARGET_CONFIG,
    LOG_TARGET_WINIT,
    "alacritty_config_derive",
    "alacritty_terminal",
    "alacritty",
    "faroterm",
    "crossfont",
];
```

2. Update `message_bar_log` env var formatting:
```rust
        #[cfg(not(windows))]
        let env_var = format!("${FAROTERM_LOG_ENV}");
        #[cfg(windows)]
        let env_var = format!("%{FAROTERM_LOG_ENV}%");
```

3. Update `OnDemandLogFile::new()`:
```rust
    fn new() -> Self {
        let mut path = env::temp_dir();
        path.push(format!("FAROTERM-{}.log", process::id()));

        // Set log path as an environment variable.
        unsafe { env::set_var(FAROTERM_LOG_ENV, path.as_os_str()) };

        OnDemandLogFile { path, file: None, created: Arc::new(AtomicBool::new(false)) }
    }
```

- [ ] **Step 4: Run tests to verify they pass**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm logging::tests
```
Expected: PASS (2 tests pass).

- [ ] **Step 5: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/logging.rs
git -C E:\gemmini\FAROTERM commit -m "feat: allow faroterm log target and brand logfile naming"
```

---

### Task 5: Standalone FAROTERM Config Path & `default_config_path()` Helper

**Files:**
- Modify: `alacritty/src/config/mod.rs:220-226`, `alacritty/src/config/mod.rs:364-453`

**Interfaces:**
- Consumes: `dirs::config_dir()` (Windows), `xdg` / `HOME` (non-Windows), `tempfile::tempdir()` (in tests).
- Produces:
  - `pub fn default_config_path() -> Option<PathBuf>` — canonical path (`%APPDATA%\faroterm\faroterm.toml` on Windows; `$XDG_CONFIG_HOME/faroterm/faroterm.toml` or `$HOME/.config/faroterm/faroterm.toml` on non-Windows). Reused by Milestone 3 Settings UI when saving a new config file.
  - `pub fn installed_config(suffix: &str) -> Option<PathBuf>` — looks exclusively under `faroterm/faroterm.<suffix>` with no fallback to `alacritty.*`.
  - Private testable helpers `config_path_in(base_dir: &Path, suffix: &str) -> PathBuf` and `installed_config_in(base_dir: &Path, suffix: &str) -> Option<PathBuf>`.

- [ ] **Step 1: Write failing unit tests for `default_config_path` and standalone config discovery**

Add inside `mod tests` in `alacritty/src/config/mod.rs`:
```rust
    #[test]
    fn default_config_path_ends_with_faroterm_toml() {
        let path = default_config_path().expect("default config path should resolve");
        assert!(
            path.ends_with(Path::new("faroterm").join("faroterm.toml")),
            "unexpected default config path: {}",
            path.display()
        );
    }

    #[test]
    fn installed_config_in_finds_faroterm_and_ignores_alacritty() {
        let temp_dir = tempfile::tempdir().unwrap();

        // Only alacritty config exists -> must NOT be picked up.
        let alacritty_dir = temp_dir.path().join("alacritty");
        fs::create_dir_all(&alacritty_dir).unwrap();
        fs::write(alacritty_dir.join("alacritty.toml"), "").unwrap();
        assert_eq!(installed_config_in(temp_dir.path(), "toml"), None);

        // Once faroterm config exists -> must be returned.
        let faroterm_dir = temp_dir.path().join("faroterm");
        fs::create_dir_all(&faroterm_dir).unwrap();
        let expected = faroterm_dir.join("faroterm.toml");
        fs::write(&expected, "").unwrap();
        assert_eq!(installed_config_in(temp_dir.path(), "toml"), Some(expected));
    }
```

- [ ] **Step 2: Run tests to verify they fail**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm config::tests
```
Expected: FAIL (compile error: `default_config_path` and `installed_config_in` not found).

- [ ] **Step 3: Implement `config_path_in`, `installed_config_in`, `default_config_path`, and update `installed_config`**

1. Update YAML deprecation warning in `alacritty/src/config/mod.rs` line 223:
```rust
        warn!(
            "YAML config {path:?} is deprecated, please migrate to TOML using `faroterm migrate`"
        );
```

2. Replace `installed_config` (lines 364–405) in `alacritty/src/config/mod.rs` with:
```rust
/// Build the FAROTERM config file path inside a base configuration directory.
fn config_path_in(base_dir: &Path, suffix: &str) -> PathBuf {
    base_dir.join("faroterm").join(format!("faroterm.{suffix}"))
}

/// Return the FAROTERM config path inside `base_dir` if it exists on disk.
fn installed_config_in(base_dir: &Path, suffix: &str) -> Option<PathBuf> {
    let path = config_path_in(base_dir, suffix);
    path.exists().then_some(path)
}

/// Return the canonical FAROTERM configuration file path (`faroterm.toml`).
///
/// This path may not exist on disk yet; it serves as the canonical save target
/// for the settings UI and as the primary lookup location on Windows.
#[cfg(not(windows))]
pub fn default_config_path() -> Option<PathBuf> {
    if let Ok(xdg_config_home) = env::var("XDG_CONFIG_HOME") {
        if !xdg_config_home.is_empty() {
            return Some(config_path_in(Path::new(&xdg_config_home), "toml"));
        }
    }

    env::var("HOME")
        .ok()
        .map(|home| config_path_in(&PathBuf::from(home).join(".config"), "toml"))
}

/// Return the canonical FAROTERM configuration file path (`%APPDATA%\faroterm\faroterm.toml`).
#[cfg(windows)]
pub fn default_config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|path| config_path_in(&path, "toml"))
}

/// Get the location of the first found default config file paths
/// according to the following order:
///
/// 1. $XDG_CONFIG_HOME/faroterm/faroterm.toml
/// 2. $XDG_CONFIG_HOME/faroterm.toml
/// 3. $HOME/.config/faroterm/faroterm.toml
/// 4. $HOME/.faroterm.toml
/// 5. /etc/faroterm/faroterm.toml
#[cfg(not(windows))]
pub fn installed_config(suffix: &str) -> Option<PathBuf> {
    if suffix == "toml" {
        if let Some(path) = default_config_path().filter(|path| path.exists()) {
            return Some(path);
        }
    }

    let file_name = format!("faroterm.{suffix}");

    // Try using XDG location by default.
    xdg::BaseDirectories::with_prefix("faroterm")
        .find_config_file(&file_name)
        .or_else(|| xdg::BaseDirectories::new().find_config_file(&file_name))
        .or_else(|| {
            if let Ok(home) = env::var("HOME") {
                // Fallback path: $HOME/.config/faroterm/faroterm.toml.
                if let Some(fallback) =
                    installed_config_in(&PathBuf::from(&home).join(".config"), suffix)
                {
                    return Some(fallback);
                }
                // Fallback path: $HOME/.faroterm.toml.
                let hidden_name = format!(".{file_name}");
                let fallback = PathBuf::from(&home).join(hidden_name);
                if fallback.exists() {
                    return Some(fallback);
                }
            }

            let fallback = PathBuf::from("/etc/faroterm").join(&file_name);
            fallback.exists().then_some(fallback)
        })
}

#[cfg(windows)]
pub fn installed_config(suffix: &str) -> Option<PathBuf> {
    if suffix == "toml" {
        return default_config_path().filter(|path| path.exists());
    }
    dirs::config_dir().and_then(|path| installed_config_in(&path, suffix))
}
```

- [ ] **Step 4: Run config tests to verify they pass**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm config::tests
```
Expected: PASS (all config tests including both new tests pass, zero dead-code warnings).

- [ ] **Step 5: Commit**

```powershell
git -C E:\gemmini\FAROTERM add alacritty/src/config/mod.rs
git -C E:\gemmini\FAROTERM commit -m "feat: use standalone faroterm.toml config path and add default_config_path helper"
```

---

### Task 6: Full Workspace Verification, Windows Build, and CLI Smoke Test

**Files:**
- Verification only (no code edits unless a regression or lint failure is discovered)

**Interfaces:**
- Consumes: All changes from Tasks 1–5.
- Produces: Verified green workspace test suite, clean clippy check, compiled `target\debug\faroterm.exe`, and verified `--version` / `--help` CLI output.

- [ ] **Step 1: Run full workspace test suite**

Run:
```powershell
cargo test --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace
```
Expected: PASS across all 4 workspace crates (`alacritty`, `alacritty_terminal`, `alacritty_config`, `alacritty_config_derive`).

- [ ] **Step 2: Run clippy across workspace to ensure strict lints pass**

Run:
```powershell
cargo clippy --manifest-path E:\gemmini\FAROTERM\Cargo.toml --workspace --all-targets
```
Expected: PASS with 0 warnings / 0 errors.

- [ ] **Step 3: Build Windows `faroterm.exe` binary and run CLI smoke tests**

Run:
```powershell
cargo build --manifest-path E:\gemmini\FAROTERM\Cargo.toml --bin faroterm
E:\gemmini\FAROTERM\target\debug\faroterm.exe --version
E:\gemmini\FAROTERM\target\debug\faroterm.exe --help
```
Expected:
- `E:\gemmini\FAROTERM\target\debug\faroterm.exe` exists.
- `--version` prints `faroterm 0.18.0-dev (<commit>)`.
- `--help` prints `"FAROTERM - GPU-accelerated terminal emulator based on Alacritty"`, `[default: %APPDATA%\faroterm\faroterm.toml]`, and `[default: FAROTERM]`.
