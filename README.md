<p align="center">
  <img width="160" alt="FerrumTerm Logo" src="./alacritty/windows/ferrumterm-256.png">
</p>

<h1 align="center">FerrumTerm</h1>

<p align="center">
  <strong>GPU-accelerated Windows terminal emulator — a modern fork of <a href="https://github.com/alacritty/alacritty">Alacritty</a></strong><br>
  Built in Rust · Companion terminal to <a href="https://github.com/RayTrunk/FerrumFS">FerrumFS</a>
</p>

---

## About

**FerrumTerm** is a Windows-focused fork of [Alacritty](https://github.com/alacritty/alacritty) that keeps Alacritty's GPU-accelerated OpenGL terminal engine while adding modern daily-driver UX features out of the box:

- **Native Multi-Tab Bar** — Drag-and-drop tab reordering, inline tab renaming, overflow scrolling, and a Shell Profile dropdown (PowerShell 7, Windows PowerShell, CMD, WSL).
- **Split Panes** — Vertical (`Ctrl+Shift+D`) and horizontal (`Ctrl+Shift+E`) splits inside any tab with click-to-focus, smart close, and independent PTY lifecycles.
- **Hybrid SSH Session Detection** — Automatically detects active `ssh.exe` / `sftp.exe` sessions (green status indicator in the tab bar) and cleanly recovers from SSH exits & unexpected disconnects (resets stuck alt-screen/mouse/paste/Kitty modes without clearing scrollback, shows differentiated Info/Warning banners, and guards against accidental tab/window close).
- **GPU Settings Overlay (`Ctrl+,`)** — Apple-HIG-inspired split-pane settings panel with live preview, comment-preserving TOML persistence (`%APPDATA%\ferrumterm\ferrumterm.toml`), curated themes (**FerrumTerm Dark**, **FerrumTerm Light**, Tokyo Night, Catppuccin Mocha, Gruvbox Dark, One Dark, Solarized Dark), Windows 11 Mica/Acrylic backdrop, Copy on Select, Line Spacing, and Windows Explorer context menu integration.
- **Command Palette (`Ctrl+Shift+P`)** — Instant keyboard & mouse quick-switcher for tabs, themes, bundled fonts, shell profiles, panes, and terminal actions.
- **Native Windows Notifications** — Supports `OSC 9` and `OSC 777` terminal desktop notifications.
- **8 Bundled Open-Source Terminal Fonts (`SIL OFL 1.1`)** — Automatically installed per-user on Windows (no admin rights required):
  - JetBrains Mono, Cascadia Mono, Fira Code, IBM Plex Mono, Hack, Source Code Pro, Geist Mono, Inconsolata.

---

## Keyboard Shortcuts

| Action | Shortcut |
| --- | --- |
| New Tab | `Ctrl+Shift+T` |
| Close Active Pane / Tab | `Ctrl+Shift+W` |
| Close Active Pane | `Ctrl+Shift+X` |
| Switch Tabs | `Ctrl+Tab` / `Ctrl+1..9` |
| Split Pane Vertical (Right) | `Ctrl+Shift+D` |
| Split Pane Horizontal (Down) | `Ctrl+Shift+E` |
| Switch Focused Pane | `Ctrl+Shift+O` |
| Command Palette | `Ctrl+Shift+P` |
| Settings Panel | `Ctrl+,` |
| Search | `Ctrl+Shift+F` |
| Clear Terminal & Scrollback | `Ctrl+Shift+L` |
| Zoom In / Out / Reset | `Ctrl++` / `Ctrl+-` / `Ctrl+0` |

---

## Building from Source (Windows)

### Requirements

- Rust toolchain (`rustup` / `cargo`)
- Windows 10 (1809+) or Windows 11 with ConPTY and OpenGL ES 2.0+

### Build & Test

```powershell
cargo test --workspace
cargo build --release --bin ferrumterm
```

The release binary is written to `target\release\ferrumterm.exe`.

### Building Windows Installers

- **Inno Setup 6 Installer:** `powershell -ExecutionPolicy Bypass -File packaging\inno\build-inno.ps1`
- **MSIX Package:** `powershell -ExecutionPolicy Bypass -File packaging\msix\build-msix.ps1`

---

## Configuration

FerrumTerm stores its configuration at `%APPDATA%\ferrumterm\ferrumterm.toml` (and automatically falls back to a legacy `%APPDATA%\faroterm\faroterm.toml` if present). Most options can be configured live via `Ctrl+,`.

---

## Credits & License

FerrumTerm is a fork of [Alacritty](https://github.com/alacritty/alacritty) (Apache License 2.0). FerrumTerm additions are dual-licensed under `MIT OR Apache-2.0`. Bundled fonts are licensed under `SIL OFL 1.1`, and bundled Lucide UI icons under `ISC`.

See [LICENSE-APACHE](./LICENSE-APACHE), [LICENSE-MIT](./LICENSE-MIT), and [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md) for full notices.
