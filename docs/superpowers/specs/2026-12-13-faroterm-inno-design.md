# FAROTERM Milestone 5: Inno Setup (`.iss`) Installer Design

**Date:** 2026-12-13
**Status:** Approved
**Target Branch:** `main` (local Git at `E:\gemmini\FAROTERM`)

## 1. Goals & Scope

Deliver a polished, native Windows **Inno Setup 6** installer (`dist/FAROTERM-1.0.0-Setup.exe`) alongside the existing MSIX package, showcasing the FAROTERM Lighthouse branding, an interactive License Agreement page, German/English localization, and clean Windows desktop integration — built **unsigned by default** (with optional `-CertPath` support once a production code-signing certificate is acquired).

### In Scope
1. **Branded Wizard Artwork (`packaging/inno/assets/` + `packaging/inno/generate-wizard-art.py`):**
   - Generate crisp 24-bit BMP assets from `alacritty/windows/faroterm.svg` via headless Microsoft Edge + pure-Python BMP encoder (stdlib-only, zero pip dependencies):
     - `wizard-sidebar.bmp` (`164×314`) and `wizard-sidebar-200.bmp` (`328×628` HiDPI): dark `#141821` vertical gradient with subtle cyan/amber lighthouse glow accent, centered Lighthouse logo, `FAROTERM` wordmark, and `v1.0.0` badge.
     - `wizard-small.bmp` (`55×55`) and `wizard-small-200.bmp` (`110×110` HiDPI): centered Lighthouse logo on dark `#141821` rounded/clean header tile for interior wizard pages.
   - Reuse `alacritty/windows/faroterm.ico` for `SetupIconFile` and `UninstallDisplayIcon`.
2. **License Agreement Page (`packaging/inno/LICENSE-INSTALLER.txt`):**
   - Displayed as a required acceptance page (`LicenseFile`) during installation.
   - Structured clearly: FAROTERM License Summary (Apache-2.0 base, `MIT OR Apache-2.0` for FAROTERM additions, notices for `resvg` MPL-2.0, Lucide ISC, and SIL OFL 1.1 bundled fonts), followed by the complete `Apache License 2.0` and `MIT License` texts.
   - Full license files (`LICENSE-APACHE`, `LICENSE-MIT`, `THIRD_PARTY_NOTICES.md`, `SIL-OFL-1.1.txt`) are also installed into `{app}\licenses\`.
3. **Inno Setup Script (`packaging/inno/faroterm.iss`, UTF-8 with BOM):**
   - `WizardStyle=modern`, `ArchitecturesAllowed=x64compatible`, `ArchitecturesInstallIn64BitMode=x64compatible`, `Compression=lzma2/ultra64`, `SolidCompression=yes`.
   - Stable `AppId` GUID for clean in-place upgrades.
   - Bilingual: German (`German.isl`, default) and English (`Default.isl`).
   - Install scope: `PrivilegesRequired=lowest` with `PrivilegesRequiredOverridesAllowed=dialog` (per-user `%LOCALAPPDATA%\Programs\FAROTERM` by default, optional system-wide install).
   - Optional `[Tasks]` (all checked by default):
     - Create Desktop shortcut (`desktopicon`)
     - Add `faroterm` to `PATH` (`addtopath`, managed safely via Pascal `[Code]` with clean removal on uninstall + `ChangesEnvironment=yes`)
     - Register Windows Explorer context menu *"In FAROTERM öffnen"* (`explorermenu`, using `Root: HKA` and identical `Software\Classes\Directory\Background\shell\FAROTERM` / `Directory\shell\FAROTERM` keys and `--working-directory "%V\."` format as `alacritty/src/settings/explorer.rs`)
   - Finish page checkbox: *"FAROTERM jetzt starten"* / *"Launch FAROTERM"* (`postinstall skipifsilent nowait`).
4. **Build Script & Documentation (`packaging/inno/build-inno.ps1`, `packaging/inno/README.md`):**
   - Auto-discovers `ISCC.exe` (`%LOCALAPPDATA%\Programs\Inno Setup 6`, `Program Files (x86)`, `Program Files`, `PATH`).
   - Parses version dynamically from `alacritty/Cargo.toml` (`1.0.0`), builds `cargo build --release --bin faroterm` unless `-SkipCargoBuild`, passes `/DMyAppVersion=<ver>` and `/O<OutputDir>` to `ISCC.exe`, producing `dist/FAROTERM-1.0.0-Setup.exe`.
   - **Unsigned by default** (no self-signed cert generation). Optional `-CertPath` (and `-CertPassword`) signs the installer via Windows SDK `signtool.exe /fd SHA256` when a real certificate is provided later.
5. **Verification:**
   - Validate generated BMPs (exact dimensions, 24-bit BI_RGB BMP header), PowerShell AST check, end-to-end `build-inno.ps1` execution compiling `dist/FAROTERM-1.0.0-Setup.exe`, verify output binary version metadata & size, and confirm `git status` stays clean.
