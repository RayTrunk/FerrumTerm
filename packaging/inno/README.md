# FerrumTerm Inno Setup Packaging

Script, wizard artwork, and build automation for producing the Windows Inno Setup 6 installer (`FerrumTerm-1.0.0-Setup.exe`).

## 1. Prerequisites

- **Rust toolchain** (`cargo` / `rustc`, MSVC x64 target) for building `ferrumterm.exe`.
- **Inno Setup 6** (`ISCC.exe`), installed via [jrsoftware.org](https://jrsoftware.org/isinfo.php) or `winget install JRSoftware.InnoSetup`.
- **Windows 10/11 SDK** (`signtool.exe`) — only required if you sign the installer with `-CertPath`.

## 2. Building the Installer

From the repository root, run:

```powershell
powershell -ExecutionPolicy Bypass -File packaging\inno\build-inno.ps1
```

This builds `target\release\ferrumterm.exe`, reads the version from `alacritty\Cargo.toml`, compiles `packaging\inno\ferrumterm.iss` with `ISCC.exe`, and writes an **unsigned** installer to `dist\FerrumTerm-<version>-Setup.exe`.

Common options:

- **Reuse an existing release binary:** pass `-SkipCargoBuild`.
- **Custom output directory:** pass `-OutputDir C:\path\to\out`.
- **Custom `ISCC.exe` path:** pass `-IsccPath "C:\Program Files (x86)\Inno Setup 6\ISCC.exe"`.

## 3. Optional Code Signing

By default, `build-inno.ps1` produces an unsigned installer and does not create or use self-signed certificates. Once a code-signing `.pfx` certificate is available, pass `-CertPath` (and optionally `-CertPassword`):

```powershell
powershell -ExecutionPolicy Bypass -File packaging\inno\build-inno.ps1 `
  -CertPath C:\path\to\signing.pfx `
  -CertPassword 'your-password'
```

## 4. Regenerating Wizard BMP Artwork

The 24-bit BMP wizard images in `packaging\inno\assets\` (`wizard-sidebar*.bmp`, `wizard-small*.bmp`) are generated from `alacritty\windows\ferrumterm.svg` using headless Microsoft Edge and the Python standard library. To regenerate them after updating the SVG or version badge:

```powershell
python packaging\inno\generate-wizard-art.py
```
