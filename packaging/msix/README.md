# FerrumTerm MSIX Packaging

Scripts, manifest, and visual assets for building and sideloading the Windows MSIX installer (`FerrumTerm-1.0.0-x64.msix`).

## 1. Prerequisites

- **Rust toolchain** (`cargo` / `rustc`, MSVC x64 target) for building `ferrumterm.exe`.
- **Windows 10/11 SDK** installed with `makeappx.exe` and `signtool.exe` under `C:\Program Files (x86)\Windows Kits\10\bin\<version>\x64`.

## 2. Build and Sign the MSIX Package

From the repository root, run:

```powershell
powershell -ExecutionPolicy Bypass -File packaging\msix\build-msix.ps1
```

This compiles `target\release\ferrumterm.exe`, stages `AppxManifest.xml`, icons, and licenses, packs `dist\FerrumTerm-1.0.0-x64.msix`, and signs it with a local self-signed `CN=FerrumTerm` code-signing certificate (exporting only the public certificate to `dist\FerrumTerm.cer`).

Common options:

- **Sign with a custom `.pfx` certificate:**
  ```powershell
  powershell -ExecutionPolicy Bypass -File packaging\msix\build-msix.ps1 `
    -CertPath C:\path\to\signing.pfx `
    -CertPassword 'your-password' `
    -Publisher 'CN=Your Publisher'
  ```
- **Reuse an existing release binary:** pass `-SkipCargoBuild`.
- **Build an unsigned package:** pass `-NoSign`.

## 3. Trust the Local Self-Signed Certificate (One-Time Setup)

Windows App Installer requires the signing certificate to be trusted in `LocalMachine\TrustedPeople` before sideloading a self-signed MSIX. Open **PowerShell as Administrator** and run:

```powershell
powershell -ExecutionPolicy Bypass -File packaging\msix\install-cert.ps1
```

## 4. Install and Launch FerrumTerm

Once the certificate is trusted, install the package either by double-clicking `dist\FerrumTerm-1.0.0-x64.msix` in File Explorer or from PowerShell:

```powershell
Add-AppxPackage dist\FerrumTerm-1.0.0-x64.msix
```

After installation, launch FerrumTerm from the **Start Menu** or from any terminal via the registered `AppExecutionAlias`:

```powershell
ferrumterm
```

## 5. Regenerating PNG Icon Assets

All PNG files in `packaging\msix\Assets\` are generated from `alacritty\windows\ferrumterm.svg`. To regenerate them after updating the SVG:

```powershell
python packaging\msix\generate-assets.py
```
