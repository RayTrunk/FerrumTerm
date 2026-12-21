# FAROTERM Milestone 4: Release v1.0.0 Polish & MSIX Installer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Polish FAROTERM for release `v1.0.0` (OS titlebar `FAROTERM v1.0.0` next to the icon, remove centered tab-bar brand label, embed Windows `VS_VERSION_INFO`) and build a reproducible, signed Windows MSIX installer (`dist/FAROTERM-1.0.0-x64.msix`).

**Architecture:** Version `1.0.0` lives in `alacritty/Cargo.toml` as the single source of truth for CLI `--version`, default OS window title, and MSIX packaging. MSIX manifest, icon assets (generated deterministically from `alacritty/windows/faroterm.svg`), license texts, and PowerShell packaging/signing scripts live cleanly under `packaging/msix/`, while build outputs and certificates go into git-ignored `dist/`.

**Tech Stack:** Rust (`alacritty` workspace), Win32 resource compiler (`rc.exe` via `embed-resource`), Python 3 + headless Microsoft Edge (asset generation), Windows PowerShell 5.1+, Windows 10/11 SDK (`makeappx.exe`, `signtool.exe`).

**Spec:** `docs/superpowers/specs/2026-12-13-faroterm-msix-design.md`

---

### Task 1: Release v1.0.0 Version, Window Title, Tab-Bar Polish & Windows Version Resource

**Files:**
- Modify: `alacritty/Cargo.toml`
- Modify: `alacritty/src/config/window.rs`
- Modify: `alacritty/src/tabs/bar.rs`
- Modify: `alacritty/src/display/mod.rs`
- Modify: `alacritty/windows/alacritty.rc`

- [ ] **Step 1: Update `alacritty/Cargo.toml` version to `1.0.0`**
  - Change line 3 `version = "0.18.0-dev"` to `version = "1.0.0"`.
  - Keep `name = "alacritty"`, `default-run = "faroterm"`, `[[bin]] name = "faroterm"`, and all dependency versions intact.

- [ ] **Step 2: Update `alacritty/src/config/window.rs` title default + TDD test**
  - Keep `pub const DEFAULT_NAME: &str = "FAROTERM";`.
  - Add helper:
    ```rust
    /// Default FAROTERM window title, displayed next to the window icon.
    pub fn default_window_title() -> String {
        format!("{DEFAULT_NAME} v{}", env!("CARGO_PKG_VERSION"))
    }
    ```
  - Update `Identity::default()` to use `title: default_window_title()` (while `Class::default()` continues to use `DEFAULT_NAME`).
  - Update `tests::default_identity_uses_faroterm_name` to assert:
    - `DEFAULT_NAME == "FAROTERM"`
    - `identity.title == format!("FAROTERM v{}", env!("CARGO_PKG_VERSION"))`
    - `identity.title == "FAROTERM v1.0.0"`
    - `identity.class.general == "FAROTERM"` and `identity.class.instance == "FAROTERM"`.

- [ ] **Step 3: Remove centered `brand_label` from `alacritty/src/tabs/bar.rs` and `alacritty/src/display/mod.rs`**
  - In `alacritty/src/tabs/bar.rs`:
    - Remove `pub brand_label: Option<TabBarRect>,` from `TabBarLayout`.
    - Remove the `brand_label` geometry calculation in `TabBarLayout::compute` and its field initializer.
    - Remove unit test `brand_label_centers_when_space_allows_and_hides_when_crowded`.
  - In `alacritty/src/display/mod.rs`:
    - Remove the `if let Some(brand_rect) = tab_bar.layout.brand_label { ... }` rendering block in `draw_tab_bar`.

- [ ] **Step 4: Add Windows `VS_VERSION_INFO` resource to `alacritty/windows/alacritty.rc`**
  - Append a clean, header-independent `1 VERSIONINFO` block with `FILEVERSION 1,0,0,0`, `PRODUCTVERSION 1,0,0,0`, `FILEFLAGSMASK 0x3fL`, `FILEFLAGS 0x0L`, `FILEOS 0x40004L`, `FILETYPE 0x1L`, `FILESUBTYPE 0x0L`, `StringFileInfo "040904b0"` (`CompanyName`, `FileDescription`, `FileVersion`, `InternalName`, `LegalCopyright`, `OriginalFilename`, `ProductName`, `ProductVersion`), and `VarFileInfo Translation 0x409, 1200`.

- [ ] **Step 5: Verify & commit**
  - Run `cargo test --bin faroterm` (with `BypassSandbox: true` for MSVC linker) and verify all tests pass.
  - Run `cargo clippy --bin faroterm --tests -- --cap-lints warn` and verify 0 new warnings.
  - Commit with `release: set FAROTERM v1.0.0 title, clean tab bar, and version metadata`.

---

### Task 2: MSIX Visual Assets, Manifest & Complete License Bundle

**Files:**
- Create: `packaging/msix/generate-assets.py`
- Create: `packaging/msix/Assets/*.png` (14 PNG assets)
- Create: `packaging/msix/AppxManifest.xml`
- Create: `packaging/msix/licenses/SIL-OFL-1.1.txt`
- Modify: `THIRD_PARTY_NOTICES.md`

- [ ] **Step 1: Create `packaging/msix/generate-assets.py`**
  - Uses headless Microsoft Edge (`msedge.exe --headless=new --disable-gpu --default-background-color=00000000 --window-size=512,512`) to rasterize `alacritty/windows/faroterm.svg` to a transparent 512×512 PNG, then uses pure-Python premultiplied-alpha area-box downsampling + PNG encoding to generate all 14 MSIX PNG assets in `packaging/msix/Assets/`:
    - `StoreLogo.png` (50×50)
    - `Square44x44Logo.png` (44×44)
    - `Square44x44Logo.targetsize-{16,24,32,48,256}.png`
    - `Square44x44Logo.altform-unplated_targetsize-{16,24,32,48,256}.png`
    - `Square150x150Logo.png` (150×150 canvas with centered 104×104 icon)
    - `Wide310x150Logo.png` (310×150 canvas with centered 104×104 icon)
  - Run the script and verify every generated PNG has the exact expected `(width, height)`, color type 6 (RGBA), and non-empty transparent alpha channel.

- [ ] **Step 2: Create `packaging/msix/AppxManifest.xml`**
  - Valid UTF-8 XML manifest with:
    - `Identity Name="FAROTERM.Terminal" Publisher="CN=FAROTERM" Version="1.0.0.0" ProcessorArchitecture="x64"`
    - `Properties` (`DisplayName`: `FAROTERM`, `PublisherDisplayName`: `FAROTERM`, `Logo`: `Assets\StoreLogo.png`)
    - `Dependencies` (`TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0"`)
    - `Resources` (`Language="en-us"`, `Language="de-de"`)
    - `Applications/Application` (`Id="FAROTERM"`, `Executable="faroterm.exe"`, `EntryPoint="Windows.FullTrustApplication"`)
    - `uap:VisualElements` (`DisplayName="FAROTERM"`, `Description="FAROTERM GPU-accelerated Terminal Emulator"`, `BackgroundColor="transparent"`, `Square150x150Logo="Assets\Square150x150Logo.png"`, `Square44x44Logo="Assets\Square44x44Logo.png"`, `uap:DefaultTile Wide310x150Logo="Assets\Wide310x150Logo.png"`)
    - `uap5:Extension Category="windows.appExecutionAlias"` -> `Alias="faroterm.exe"`
    - `Capabilities` -> `<rescap:Capability Name="runFullTrust" />`

- [ ] **Step 3: Create `packaging/msix/licenses/SIL-OFL-1.1.txt` and update `THIRD_PARTY_NOTICES.md`**
  - Write the exact verbatim SIL Open Font License Version 1.1 text into `packaging/msix/licenses/SIL-OFL-1.1.txt`.
  - Add a note in `THIRD_PARTY_NOTICES.md` pointing to `SIL-OFL-1.1.txt` for the complete verbatim license text.

- [ ] **Step 4: Verify & commit**
  - Validate `AppxManifest.xml` via PowerShell `[xml](Get-Content ...)` and verify every referenced `Assets\*.png` file exists.
  - Commit with `packaging(msix): add AppxManifest, Lighthouse PNG assets, and SIL OFL 1.1 license`.

---

### Task 3: MSIX Build, Signing & Certificate Install Scripts + Git Hygiene

**Files:**
- Modify: `.gitignore`
- Create: `packaging/msix/build-msix.ps1`
- Create: `packaging/msix/install-cert.ps1`
- Create: `packaging/msix/README.md`

- [ ] **Step 1: Update `.gitignore`**
  - Keep `target` and append:
    ```gitignore
    dist/
    *.msix
    *.pfx
    *.cer
    ```

- [ ] **Step 2: Create `packaging/msix/build-msix.ps1`**
  - Strict PowerShell 5.1 compatible script (`Set-StrictMode -Version Latest`, `$ErrorActionPreference = 'Stop'`).
  - Parameters: `[switch]$SkipCargoBuild`, `[string]$CertPath = ''`, `[string]$CertPassword = ''`, `[string]$Publisher = 'CN=FAROTERM'`, `[string]$OutputDir = ''`, `[switch]$NoSign`.
  - Auto-discovers Windows SDK `x64` tools (`makeappx.exe`, `signtool.exe`) sorted descending by SDK version under `${env:ProgramFiles(x86)}\Windows Kits\10\bin`.
  - Parses `version = "X.Y.Z"` from `alacritty/Cargo.toml` -> MSIX 4-part version `X.Y.Z.0`.
  - Runs `cargo build --release --bin faroterm` unless `-SkipCargoBuild`.
  - Creates clean staging directory `<OutputDir>\staging\`:
    - Copies `target\release\faroterm.exe`
    - Copies `packaging\msix\AppxManifest.xml` and ensures `Identity.Version` and `Identity.Publisher` match the build parameters (UTF-8 without BOM)
    - Copies `packaging\msix\Assets\*` -> `staging\Assets\`
    - Copies `LICENSE-APACHE`, `LICENSE-MIT`, `THIRD_PARTY_NOTICES.md`, and `packaging\msix\licenses\SIL-OFL-1.1.txt` -> `staging\licenses\`
  - Packs via `makeappx.exe pack /v /o /d <staging> /p <OutputDir>\FAROTERM-<ver>-x64.msix`.
  - Unless `-NoSign`:
    - If `-CertPath` is set: signs with `signtool.exe sign /fd SHA256 /f $CertPath` (adding `/p $CertPassword` when non-empty).
    - Else: finds existing valid `CodeSigning` certificate matching `$Publisher` in `Cert:\CurrentUser\My`, or creates one with `New-SelfSignedCertificate -Type CodeSigningCert -Subject $Publisher -CertStoreLocation Cert:\CurrentUser\My -FriendlyName 'FAROTERM Local MSIX Signing' -KeyExportPolicy Exportable -NotAfter (Get-Date).AddYears(5)`. Exports public cert to `<OutputDir>\FAROTERM.cer` and signs with `signtool.exe sign /fd SHA256 /sha1 <Thumbprint>`.
  - Cleans up `<OutputDir>\staging\` in a `finally` block.
  - Prints final summary (MSIX path, file size in MB, SHA-256 hash, certificate path/thumbprint).

- [ ] **Step 3: Create `packaging/msix/install-cert.ps1` and `packaging/msix/README.md`**
  - `install-cert.ps1`: takes optional `[string]$CertPath` (default `<repo>\dist\FAROTERM.cer`), checks elevation for `Cert:\LocalMachine\TrustedPeople` (prints clear copy-paste Administrator command if not elevated, imports cert cleanly if elevated, idempotent if already trusted).
  - `README.md`: clear build, trust-certificate, and install guide.

- [ ] **Step 4: Verify & commit**
  - Parse both `.ps1` scripts with `[System.Management.Automation.Language.Parser]::ParseFile(...)` and confirm 0 syntax errors.
  - Commit with `packaging(msix): add build-msix, install-cert scripts, and gitignore rules`.

---

### Task 4: Full Verification, End-to-End MSIX Build & Signature Verification

**Files:**
- Read/verify only (no untracked files left behind in repo; `dist/` is git-ignored)

- [ ] **Step 1: Run full workspace test suite and Clippy**
  - `cargo test --workspace` -> confirm 100% pass.
  - `cargo clippy --bin faroterm --tests -- --cap-lints warn` -> confirm 0 warnings in FAROTERM code.

- [ ] **Step 2: Run `packaging/msix/build-msix.ps1` end-to-end**
  - Execute `powershell -ExecutionPolicy Bypass -File E:\gemmini\FAROTERM\packaging\msix\build-msix.ps1`.
  - Verify `dist\FAROTERM-1.0.0-x64.msix` and `dist\FAROTERM.cer` exist and are non-empty.

- [ ] **Step 3: Verify release binary, MSIX contents, and Authenticode signature**
  - Run `target\release\faroterm.exe --version` -> confirm `faroterm 1.0.0 (...)`.
  - Inspect `(Get-Item target\release\faroterm.exe).VersionInfo` -> confirm `ProductName = FAROTERM`, `FileVersion = 1.0.0.0`, `ProductVersion = 1.0.0.0`.
  - Unpack `dist\FAROTERM-1.0.0-x64.msix` to a temp directory via `makeappx.exe unpack` and verify `faroterm.exe`, `AppxManifest.xml`, all 14 PNGs under `Assets\`, and all 4 files under `licenses\`, then remove temp dir.
  - Run `Get-AuthenticodeSignature E:\gemmini\FAROTERM\dist\FAROTERM-1.0.0-x64.msix` -> confirm `SignerCertificate.Subject` contains `CN=FAROTERM`, `HashAlgorithm = SHA256`, signature present (status `Valid` or `UnknownError` only for untrusted self-signed root before `install-cert.ps1`, never `HashMismatch` or `NotSigned`).
  - Confirm `git -C E:\gemmini\FAROTERM status` is completely clean.
