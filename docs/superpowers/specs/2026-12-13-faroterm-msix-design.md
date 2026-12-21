# FAROTERM Milestone 4: Release v1.0.0 Polish & MSIX Installer Design

**Date:** 2026-12-13
**Status:** Approved
**Target Branch:** `main` (local Git at `E:\gemmini\FAROTERM`)

## 1. Goals & Scope

Deliver the final release polish for **FAROTERM v1.0.0** on Windows and package the application as a signed, sideloadable Windows **MSIX installer** (`FAROTERM-1.0.0-x64.msix`).

### In Scope
1. **Version `1.0.0` & Window/Tab-Bar Branding Polish:**
   - Bump `alacritty/Cargo.toml` package version to `1.0.0`.
   - Display `FAROTERM v1.0.0` in the OS window titlebar next to the Lighthouse app icon (via `Identity::default().title`), while keeping `DEFAULT_NAME = "FAROTERM"` for window class identity.
   - Remove the redundant centered `"FAROTERM"` brand label (`brand_label`) from the GPU tab bar so the branding appears only once at top-left next to the app icon.
   - Embed standard Windows `VS_VERSION_INFO` metadata (`1.0.0.0`, `ProductName = "FAROTERM"`, `FileDescription = "FAROTERM Terminal Emulator"`) into `faroterm.exe` via `alacritty/windows/alacritty.rc`.
2. **MSIX Package Definition & Assets (`packaging/msix/`):**
   - Author `packaging/msix/AppxManifest.xml` for Windows 10 1809+ / Windows 11 (`x64`, `runFullTrust`, `uap5:AppExecutionAlias` for `faroterm.exe`).
   - Generate crisp transparent PNG tile/icon assets from `alacritty/windows/faroterm.svg` via a reproducible script (`packaging/msix/generate-assets.py`).
   - Include full license texts inside the MSIX under `licenses/` (`LICENSE-APACHE`, `LICENSE-MIT`, `THIRD_PARTY_NOTICES.md`, and complete verbatim `SIL-OFL-1.1.txt` for the bundled fonts).
3. **Build, Signing & Local Sideloading Scripts (`packaging/msix/`):**
   - `packaging/msix/build-msix.ps1`: release Cargo build, staging, `makeappx.exe` packing, and SHA-256 Authenticode signing with a local self-signed `CN=FAROTERM` certificate (or user-provided `-CertPath`).
   - `packaging/msix/install-cert.ps1`: helper script to trust `FAROTERM.cer` locally for double-click MSIX sideloading.
   - `.gitignore` hygiene to guarantee `dist/`, `*.msix`, `*.pfx`, and `*.cer` are never committed.
4. **End-to-End Verification:**
   - Workspace test suite (`cargo test --workspace`), clippy check (`--cap-lints warn`), full release MSIX build, archive inspection, executable version-resource verification, and Authenticode signature verification.

### Out of Scope
- Microsoft Store submission / EV hardware code-signing certificates (supported via `-CertPath` parameter, not required locally).
- Non-Windows packaging (DEB/RPM/DMG).
- Renaming internal workspace crates (`alacritty`, `alacritty_terminal`, `alacritty_config`, `alacritty_config_derive`).

---

## 2. Detailed Design

### 2.1 Version & Title/Tab-Bar Polish
- **`alacritty/Cargo.toml`**: Set `version = "1.0.0"`. Because `alacritty/build.rs` derives `VERSION` from `env!("CARGO_PKG_VERSION")` and `alacritty/src/config/window.rs` reads `env!("CARGO_PKG_VERSION")`, this provides a single source of truth across `--version`, window title, and the MSIX build script.
- **`alacritty/src/config/window.rs`**:
  - Keep `pub const DEFAULT_NAME: &str = "FAROTERM";`.
  - Add `pub fn default_window_title() -> String { format!("{DEFAULT_NAME} v{}", env!("CARGO_PKG_VERSION")) }`.
  - Update `Identity::default()` to set `title: default_window_title()` while `Class::default()` continues to use `DEFAULT_NAME`.
- **`alacritty/src/tabs/bar.rs` & `alacritty/src/display/mod.rs`**:
  - Remove `pub brand_label: Option<TabBarRect>` from `TabBarLayout`, its layout calculation, its unit test, and its `draw_string_at_pixel` block in `Display::draw_tab_bar`.
  - Result: clean top bar with tabs + `+` button on the left and the Settings gear button on the far right, with `FAROTERM v1.0.0` shown exclusively beside the Lighthouse icon in the OS titlebar.
- **`alacritty/windows/alacritty.rc`**:
  - Add a standard `1 VERSIONINFO` resource block (using explicit Win32 numeric flags `VS_FFI_FILEFLAGSMASK = 0x3f`, `VOS_NT_WINDOWS32 = 0x00040004`, `VFT_APP = 0x00000001` to avoid external header dependencies in `rc.exe`).
  - Populate `FILEVERSION 1,0,0,0`, `PRODUCTVERSION 1,0,0,0`, `CompanyName = "FAROTERM"`, `FileDescription = "FAROTERM Terminal Emulator"`, `FileVersion = "1.0.0.0"`, `InternalName = "faroterm"`, `LegalCopyright = "FAROTERM & Alacritty Contributors (Apache-2.0)"`, `OriginalFilename = "faroterm.exe"`, `ProductName = "FAROTERM"`, `ProductVersion = "1.0.0.0"`.

### 2.2 MSIX Manifest & Assets (`packaging/msix/`)
- **Manifest (`packaging/msix/AppxManifest.xml`)**:
  - `Identity`: `Name="FAROTERM.Terminal"`, `Publisher="CN=FAROTERM"`, `Version="1.0.0.0"`, `ProcessorArchitecture="x64"`.
  - `Properties`: `DisplayName="FAROTERM"`, `PublisherDisplayName="FAROTERM"`, `Logo="Assets\StoreLogo.png"`.
  - `Dependencies`: `<TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0" />`.
  - `Applications/Application`: `Id="FAROTERM"`, `Executable="faroterm.exe"`, `EntryPoint="Windows.FullTrustApplication"`.
  - `uap:VisualElements`: `DisplayName="FAROTERM"`, `Description="FAROTERM GPU-accelerated Terminal Emulator"`, `BackgroundColor="transparent"`, `Square150x150Logo="Assets\Square150x150Logo.png"`, `Square44x44Logo="Assets\Square44x44Logo.png"`, `<uap:DefaultTile Wide310x150Logo="Assets\Wide310x150Logo.png" />`.
  - `Extensions`: `<uap5:Extension Category="windows.appExecutionAlias"><uap5:AppExecutionAlias><uap5:ExecutionAlias Alias="faroterm.exe" /></uap5:AppExecutionAlias></uap5:Extension>`.
  - `Capabilities`: `<rescap:Capability Name="runFullTrust" />`.
- **Visual Assets (`packaging/msix/Assets/`)**:
  - Generated from `alacritty/windows/faroterm.svg` via `packaging/msix/generate-assets.py` (renders 512×512 transparent RGBA via headless Microsoft Edge, then applies pure-Python premultiplied-alpha box downsampling + optional canvas centering):
    - `StoreLogo.png` (50×50)
    - `Square44x44Logo.png` (44×44)
    - `Square44x44Logo.targetsize-{16,24,32,48,256}.png`
    - `Square44x44Logo.altform-unplated_targetsize-{16,24,32,48,256}.png`
    - `Square150x150Logo.png` (150×150, icon centered at 104×104)
    - `Wide310x150Logo.png` (310×150, icon centered at 104×104)
- **Licenses (`packaging/msix/licenses/`)**:
  - `SIL-OFL-1.1.txt`: full verbatim SIL Open Font License 1.1 text for JetBrains Mono, Cascadia Mono, and Fira Code.
  - Packaged together with root `LICENSE-APACHE`, `LICENSE-MIT`, and `THIRD_PARTY_NOTICES.md` into `licenses/` inside the MSIX.

### 2.3 Packaging, Signing & Sideloading (`packaging/msix/`)
- **`packaging/msix/build-msix.ps1`**:
  - Compatible with Windows PowerShell 5.1 and PowerShell 7+.
  - Auto-locates the highest installed Windows 10/11 SDK `x64` directory under `${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64` containing both `makeappx.exe` and `signtool.exe`.
  - Reads the Cargo version from `alacritty/Cargo.toml` (`1.0.0` -> MSIX `1.0.0.0`) and updates staged `AppxManifest.xml` version/publisher consistently.
  - Builds `cargo build --release --bin faroterm` (unless `-SkipCargoBuild` is passed).
  - Stages `faroterm.exe`, `AppxManifest.xml`, `Assets\*`, and `licenses\*` into `dist\staging\`, runs `makeappx.exe pack /v /o /d <staging> /p dist\FAROTERM-1.0.0-x64.msix`.
  - Signing:
    - If `-CertPath` (`.pfx`) is supplied, signs with `signtool.exe sign /fd SHA256 /f <CertPath>` (and `/p` if `-CertPassword` is provided).
    - Otherwise looks up an existing non-expired code-signing certificate with `Subject = $Publisher` in `Cert:\CurrentUser\My`; if absent, creates one via `New-SelfSignedCertificate -Type CodeSigningCert -Subject $Publisher -CertStoreLocation Cert:\CurrentUser\My -FriendlyName "FAROTERM Local MSIX Signing" -KeyExportPolicy Exportable -NotAfter (Get-Date).AddYears(5)`.
    - Exports the public certificate to `dist\FAROTERM.cer` (never exporting private keys into the repo) and signs using `signtool.exe sign /fd SHA256 /sha1 <Thumbprint>`.
  - Removes the temporary staging folder after packing and outputs package path, size, SHA-256 hash, and certificate thumbprint.
- **`packaging/msix/install-cert.ps1`**:
  - Imports `dist\FAROTERM.cer` into `Cert:\LocalMachine\TrustedPeople` (required by Windows App Installer for sideloading MSIX packages; prints a clear message if not running elevated, or installs into `TrustedPeople` when elevated).
- **`.gitignore`**:
  - Add `dist/`, `*.msix`, `*.pfx`, `*.cer` so neither packaged binaries nor certificates can be accidentally committed.

---

## 3. Verification Criteria
1. `cargo test --workspace` passes 100% with zero failures.
2. `cargo clippy --bin faroterm --tests -- --cap-lints warn` produces 0 new warnings.
3. `packaging/msix/build-msix.ps1` succeeds end-to-end and generates `dist/FAROTERM-1.0.0-x64.msix` and `dist/FAROTERM.cer`.
4. `target/release/faroterm.exe --version` reports `faroterm 1.0.0 (<hash>)`, and Windows `FileVersionInfo` shows `ProductName = FAROTERM` and `FileVersion = 1.0.0.0`.
5. Unpacking `dist/FAROTERM-1.0.0-x64.msix` via `makeappx.exe unpack` confirms all expected files (`faroterm.exe`, `AppxManifest.xml`, `Assets/*.png`, `licenses/*`) are present and intact.
6. `Get-AuthenticodeSignature dist/FAROTERM-1.0.0-x64.msix` confirms a valid SHA-256 signature issued to `CN=FAROTERM`.
7. `git status` is clean after the build (all artifacts properly git-ignored).
