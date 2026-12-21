# FAROTERM v1.1 UX Package Design

**Date:** 2026-12-13
**Status:** Approved
**Target Branch:** `main` (local Git at `E:\gemmini\FAROTERM`)

## 1. Goals & Scope

Upgrade FAROTERM from `v1.0.0` to **`v1.1.0`** with high-impact daily-driver Windows UX improvements:

1. **Windows 11 Dark Titlebar & Backdrop (`DwmSetWindowAttribute`):**
   - Automatically sync the OS window titlebar between dark and light mode based on the active theme's background luminance (`DWMWA_USE_IMMERSIVE_DARK_MODE`).
   - Configurable Windows 11 backdrop (`[window] backdrop = "auto" | "none" | "mica" | "acrylic"`) applied via `DWMWA_SYSTEMBACKDROP_TYPE` with live preview and silent graceful fallback on Windows 10.
2. **Shell Profile Dropdown on `+` Button:**
   - Compact `v` chevron button (`chevron-down.svg` from Iconify Lucide) immediately right of `+`, plus right-click on `+`, opens a GPU-rendered popup menu listing all detected shells (`Auto (Default)`, `PowerShell 7`, `PowerShell 5`, `Command Prompt`, `WSL`).
   - Clicking an entry spawns a new tab with that specific shell without changing the user's global default shell.
3. **Tab Comfort:**
   - **Double-Click Tab to Rename:** Inline text editing directly inside the tab slot (`Enter` or click outside commits, `Esc` cancels, empty string resets to dynamic shell title; isolates keyboard input from the terminal PTY).
   - **Drag & Drop Tab Reordering:** Left-click + horizontal drag (`>= 8px * scale`) reorders tabs live (`TabManager::move_tab`) without misfiring clicks or double-clicks.
   - **Horizontal Overflow Scrolling & Arrows:** Tabs retain a readable minimum width (`96px * scale`); when tabs overflow, `<` and `>` Lucide chevron buttons appear, mouse-wheel scrolling over the tab bar scrolls horizontally, and active/new tabs auto-scroll into view.
4. **Settings Polish:**
   - `Appearance`: Add **Window Backdrop** (`Auto / None / Mica / Acrylic`).
   - `Shell & Scroll`: Add **Start Directory** (`working_directory` presets: `Auto (Default)`, `Home (~)`, `Desktop`, `Documents`, `C:\`, plus preserving any custom path from `faroterm.toml`).
   - New **`About`** category in Settings sidebar displaying version (`FAROTERM v1.1.0`), license (`Apache-2.0 / MIT`), config path, and interactive **`Open File`** (`faroterm.toml`, auto-creating if absent) and **`Open Folder`** action buttons.
5. **Release `v1.1.0` & Installers:**
   - Bump version to `1.1.0`, regenerate Inno Setup wizard artwork with `v1.1.0` badge, and rebuild both `dist/FAROTERM-1.1.0-x64.msix` and unsigned `dist/FAROTERM-1.1.0-Setup.exe`.
