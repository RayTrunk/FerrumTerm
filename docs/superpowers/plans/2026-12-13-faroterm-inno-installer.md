# FAROTERM Milestone 5: Inno Setup (`.iss`) Installer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task.

**Goal:** Create a branded, bilingual Inno Setup 6 installer (`dist/FAROTERM-1.0.0-Setup.exe`) featuring the FAROTERM Lighthouse logo, a full License Agreement page, Explorer context menu & PATH integration, and unsigned-by-default compilation via `build-inno.ps1`.

**Architecture:** All Inno Setup assets, license text, `.iss` script, and PowerShell build script live under `packaging/inno/`. Wizard BMP artwork is generated deterministically from `alacritty/windows/faroterm.svg` via headless Edge + pure-Python BMP writer. `build-inno.ps1` reads the version from `alacritty/Cargo.toml`, invokes `ISCC.exe`, and emits `dist/FAROTERM-1.0.0-Setup.exe` (git-ignored).

**Spec:** `docs/superpowers/specs/2026-12-13-faroterm-inno-design.md`

---

### Task 1: Branded Wizard BMP Artwork Generator & License Installer Text

**Files:**
- Create: `packaging/inno/generate-wizard-art.py`
- Create: `packaging/inno/assets/wizard-sidebar.bmp` (164x314)
- Create: `packaging/inno/assets/wizard-sidebar-200.bmp` (328x628)
- Create: `packaging/inno/assets/wizard-small.bmp` (55x55)
- Create: `packaging/inno/assets/wizard-small-200.bmp` (110x110)
- Create: `packaging/inno/LICENSE-INSTALLER.txt`

- [ ] **Step 1: Create `packaging/inno/generate-wizard-art.py`**
  - Stdlib-only Python script that reads `alacritty/windows/faroterm.svg` and `alacritty/Cargo.toml` (for version badge text `v1.0.0`), renders high-res HTML/SVG compositions via headless Microsoft Edge (`msedge.exe --headless=new --disable-gpu`) into PNGs, decodes them in pure Python, and writes standard uncompressed 24-bit Windows BMPs (`BI_RGB`) for:
    - `wizard-sidebar.bmp` (164×314) and `wizard-sidebar-200.bmp` (328×628): sleek dark slate `#141821` -> `#0d1017` gradient, soft warm/cyan lighthouse glow behind centered Lighthouse SVG, clean bold `FAROTERM` title, subtle subtitle `GPU TERMINAL`, and crisp `v1.0.0` pill badge.
    - `wizard-small.bmp` (55×55) and `wizard-small-200.bmp` (110×110): crisp Lighthouse SVG centered on `#141821` background with subtle border/glow so it looks sharp on light or dark wizard headers.
  - Run `python packaging/inno/generate-wizard-art.py` (`BypassSandbox: true`) and verify all 4 BMP headers (`BM`, exact width/height, 24 bpp) and visually inspect rendered images via `read_file` (or PNG preview) to confirm clean typography and centering.

- [ ] **Step 2: Create `packaging/inno/LICENSE-INSTALLER.txt`**
  - UTF-8 with BOM text file for Inno Setup `LicenseFile`, structured with:
    1. Concise FAROTERM License Summary (Apache-2.0 base, `MIT OR Apache-2.0` for FAROTERM additions, notices for `resvg` MPL-2.0, Lucide ISC, and SIL OFL 1.1 bundled fonts `JetBrains Mono`, `Cascadia Mono`, `Fira Code`, noting full copies are installed in `licenses\`).
    2. Full verbatim text of root `LICENSE-APACHE`.
    3. Full verbatim text of root `LICENSE-MIT`.

- [ ] **Step 3: Commit**
  - Commit with `packaging(inno): add wizard BMP artwork generator, assets, and installer license`.

---

### Task 2: Inno Setup Script (`faroterm.iss`), Build Script (`build-inno.ps1`) & README

**Files:**
- Create: `packaging/inno/faroterm.iss`
- Create: `packaging/inno/build-inno.ps1`
- Create: `packaging/inno/README.md`

- [ ] **Step 1: Create `packaging/inno/faroterm.iss` (UTF-8 with BOM)**
  - Supports `#ifndef MyAppVersion` fallback `"1.0.0"` and `#ifndef MyExePath` fallback `"..\..\target\release\faroterm.exe"`.
  - `[Setup]`:
    - `AppId={{8E9B7F42-5C3A-4E1D-9A7B-2F6C4D8E1A90}`
    - `AppName=FAROTERM`, `AppVersion={#MyAppVersion}`, `AppVerName=FAROTERM v{#MyAppVersion}`
    - `AppPublisher=FAROTERM`, `AppComments=FAROTERM GPU-accelerated Terminal Emulator`
    - `DefaultDirName={autopf}\FAROTERM`, `DefaultGroupName=FAROTERM`
    - `AllowNoIcons=yes`, `DisableProgramGroupPage=auto`
    - `LicenseFile=LICENSE-INSTALLER.txt`
    - `PrivilegesRequired=lowest`, `PrivilegesRequiredOverridesAllowed=dialog`
    - `ArchitecturesAllowed=x64compatible`, `ArchitecturesInstallIn64BitMode=x64compatible`
    - `OutputDir=..\..\dist`, `OutputBaseFilename=FAROTERM-{#MyAppVersion}-Setup`
    - `SetupIconFile=..\..\alacritty\windows\faroterm.ico`
    - `UninstallDisplayIcon={app}\faroterm.exe`
    - `UninstallDisplayName=FAROTERM v{#MyAppVersion}`
    - `WizardStyle=modern`
    - `WizardImageFile=assets\wizard-sidebar.bmp,assets\wizard-sidebar-200.bmp` (check Inno Setup 6 syntax for multiple DPI wizard images — Inno Setup 6 supports comma-separated `WizardImageFile` / `WizardSmallImageFile`!)
    - `WizardSmallImageFile=assets\wizard-small.bmp,assets\wizard-small-200.bmp`
    - `Compression=lzma2/ultra64`, `SolidCompression=yes`
    - `ChangesEnvironment=yes`
    - `VersionInfoVersion={#MyAppVersion}.0`, `VersionInfoProductName=FAROTERM`, `VersionInfoDescription=FAROTERM Setup`
  - `[Languages]`: German (`compiler:Languages\German.isl`) first (default) + English (`compiler:Default.isl`).
  - `[CustomMessages]`: Localized German + English strings for tasks (`DesktopIcon`, `AddToPath`, `ExplorerMenu`, `ExplorerMenuLabel`, `LaunchApp`).
  - `[Tasks]`: `desktopicon`, `addtopath`, `explorermenu` (all enabled by default, user can uncheck any).
  - `[Files]`: `faroterm.exe` -> `{app}`, plus `LICENSE-APACHE`, `LICENSE-MIT`, `THIRD_PARTY_NOTICES.md`, `packaging/msix/licenses/SIL-OFL-1.1.txt` -> `{app}\licenses\`.
  - `[Icons]`: Start Menu shortcut + optional Desktop shortcut with `faroterm.exe` icon.
  - `[Registry]`: Explorer context menu under `Root: HKA` for `Software\Classes\Directory\Background\shell\FAROTERM` and `Software\Classes\Directory\shell\FAROTERM` (label `"In FAROTERM öffnen"`, `Icon` = `"{app}\faroterm.exe,0"`, `command` = `"""{app}\faroterm.exe"" --working-directory ""%V\."""`, with `uninsdeletekey` + `Tasks: explorermenu`).
  - `[Run]`: Launch `faroterm.exe` (`nowait postinstall skipifsilent`).
  - `[Code]`: Clean, idempotent Pascal `PATH` add/remove helpers (`AddDirToPath` on `ssPostInstall` if `WizardIsTaskSelected('addtopath')`, `RemoveDirFromPath` on `usPostUninstall`) supporting both `HKCU\Environment` (per-user) and `HKLM\SYSTEM\CurrentControlSet\Control\Session Manager\Environment` (`IsAdminInstallMode`), avoiding duplicates and cleanly preserving other PATH entries.

- [ ] **Step 2: Create `packaging/inno/build-inno.ps1`**
  - Windows PowerShell 5.1 compatible (`Set-StrictMode -Version Latest`, `$ErrorActionPreference = 'Stop'`).
  - Parameters: `[switch]$SkipCargoBuild`, `[string]$OutputDir = ''`, `[string]$IsccPath = ''`, `[string]$CertPath = ''`, `[string]$CertPassword = ''`.
  - **Unsigned by default** (only signs if `-CertPath` is explicitly supplied, locating Windows SDK `signtool.exe` only in that case).
  - Auto-discovers `ISCC.exe` (`-IsccPath`, `$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe`, `${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe`, `$env:ProgramFiles\Inno Setup 6\ISCC.exe`, `Get-Command iscc`).
  - Parses `[package]` `version` from `alacritty/Cargo.toml`, builds `cargo build --release --bin faroterm` unless `-SkipCargoBuild`, invokes `ISCC.exe` with `/DMyAppVersion=...` and `/O...`.
  - Prints summary: Setup EXE path, size (MB), SHA-256 hash, and signing status (`Unsigned` or `Signed`).

- [ ] **Step 3: Create `packaging/inno/README.md`**
  - Brief usage instructions for building (`build-inno.ps1`), optional future signing (`-CertPath`), and regenerating wizard artwork (`generate-wizard-art.py`).

- [ ] **Step 4: Syntax-verify PowerShell script & commit**
  - Parse `packaging/inno/build-inno.ps1` via `[System.Management.Automation.Language.Parser]::ParseFile`.
  - Commit with `packaging(inno): add faroterm.iss, build-inno.ps1, and README`.

---

### Task 3: End-to-End Compilation & Verification

- [ ] **Step 1: Run `packaging/inno/build-inno.ps1 -SkipCargoBuild`** (since `target/release/faroterm.exe` is already freshly built at `v1.0.0`, and verify `-SkipCargoBuild` / full script execution cleanly compiles `dist/FAROTERM-1.0.0-Setup.exe`).
- [ ] **Step 2: Verify output installer**
  - Confirm `E:\gemmini\FAROTERM\dist\FAROTERM-1.0.0-Setup.exe` exists, is non-empty, and is unsigned (`Status: NotSigned` as requested).
  - Inspect Win32 `VersionInfo` of `FAROTERM-1.0.0-Setup.exe` (`ProductName = FAROTERM`, `FileVersion = 1.0.0.0`).
  - Confirm `git status` is completely clean (`dist/` ignored).
