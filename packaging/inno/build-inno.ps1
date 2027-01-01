<#
.SYNOPSIS
    Builds the FerrumTerm Windows Inno Setup 6 installer (unsigned by default).

.DESCRIPTION
    Compiles the release ferrumterm.exe binary (unless -SkipCargoBuild is passed),
    discovers Inno Setup 6 (ISCC.exe), compiles packaging\inno\ferrumterm.iss into
    FerrumTerm-<version>-Setup.exe, and optionally signs the installer with
    signtool.exe only when -CertPath is explicitly provided.

.PARAMETER SkipCargoBuild
    Skip running `cargo build --release --bin ferrumterm` and reuse the existing
    target\release\ferrumterm.exe binary.

.PARAMETER OutputDir
    Directory where FerrumTerm-<version>-Setup.exe is written.
    Defaults to <repoRoot>\dist.

.PARAMETER IsccPath
    Optional explicit path to Inno Setup 6 ISCC.exe. When omitted, standard
    Inno Setup 6 install locations and PATH are searched automatically.

.PARAMETER CertPath
    Optional path to a .pfx code-signing certificate. When omitted, the setup
    executable is left unsigned (no self-signed certificate is created).

.PARAMETER CertPassword
    Optional password for the .pfx certificate specified by -CertPath.
#>
[CmdletBinding()]
param(
    [switch]$SkipCargoBuild,
    [string]$OutputDir = '',
    [string]$IsccPath = '',
    [string]$CertPath = '',
    [string]$CertPassword = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Find-IsccExe {
    param(
        [string]$ExplicitPath = ''
    )

    if (-not [string]::IsNullOrWhiteSpace($ExplicitPath)) {
        if (-not (Test-Path -LiteralPath $ExplicitPath)) {
            throw "Specified ISCC.exe was not found at '$ExplicitPath'."
        }
        return (Resolve-Path -LiteralPath $ExplicitPath).Path
    }

    $candidates = @()

    $localAppData = [Environment]::GetEnvironmentVariable('LOCALAPPDATA')
    if (-not [string]::IsNullOrWhiteSpace($localAppData)) {
        $candidates += Join-Path (Join-Path (Join-Path $localAppData 'Programs') 'Inno Setup 6') 'ISCC.exe'
    }

    $programFilesX86 = [Environment]::GetEnvironmentVariable('ProgramFiles(x86)')
    if (-not [string]::IsNullOrWhiteSpace($programFilesX86)) {
        $candidates += Join-Path (Join-Path $programFilesX86 'Inno Setup 6') 'ISCC.exe'
    }

    $programFiles = [Environment]::GetEnvironmentVariable('ProgramFiles')
    if (-not [string]::IsNullOrWhiteSpace($programFiles)) {
        $candidates += Join-Path (Join-Path $programFiles 'Inno Setup 6') 'ISCC.exe'
    }

    foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate) {
            return (Resolve-Path -LiteralPath $candidate).Path
        }
    }

    $pathCmd = Get-Command iscc -ErrorAction SilentlyContinue
    if ($null -ne $pathCmd -and -not [string]::IsNullOrWhiteSpace($pathCmd.Source)) {
        return $pathCmd.Source
    }

    throw 'Inno Setup 6 compiler (ISCC.exe) was not found. Install Inno Setup 6 (e.g. `winget install JRSoftware.InnoSetup`) or pass -IsccPath.'
}

function Find-SignToolExe {
    $programFilesX86 = [Environment]::GetEnvironmentVariable('ProgramFiles(x86)')
    if (-not [string]::IsNullOrWhiteSpace($programFilesX86)) {
        $kitsBinRoot = Join-Path (Join-Path (Join-Path $programFilesX86 'Windows Kits') '10') 'bin'
        if (Test-Path -LiteralPath $kitsBinRoot) {
            $versionDirs = @(
                Get-ChildItem -LiteralPath $kitsBinRoot -Directory |
                Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
                Sort-Object -Property @{ Expression = { [version]$_.Name }; Descending = $true }
            )

            foreach ($dir in $versionDirs) {
                $candidate = Join-Path (Join-Path $dir.FullName 'x64') 'signtool.exe'
                if (Test-Path -LiteralPath $candidate) {
                    return $candidate
                }
            }

            $fallbackCandidate = Join-Path (Join-Path $kitsBinRoot 'x64') 'signtool.exe'
            if (Test-Path -LiteralPath $fallbackCandidate) {
                return $fallbackCandidate
            }
        }
    }

    $pathCmd = Get-Command signtool -ErrorAction SilentlyContinue
    if ($null -ne $pathCmd -and -not [string]::IsNullOrWhiteSpace($pathCmd.Source)) {
        return $pathCmd.Source
    }

    throw 'Windows SDK signtool.exe was not found. Install the Windows 10/11 SDK Signing Tools to sign with -CertPath.'
}

function Get-CargoPackageVersion {
    param(
        [Parameter(Mandatory = $true)]
        [string]$CargoTomlPath
    )

    if (-not (Test-Path -LiteralPath $CargoTomlPath)) {
        throw "Cargo manifest not found at '$CargoTomlPath'."
    }

    $inPackageSection = $false
    $parsedVersion = $null

    foreach ($line in @(Get-Content -LiteralPath $CargoTomlPath -Encoding UTF8)) {
        $trimmed = $line.Trim()
        if ($trimmed -match '^\[([^\]]+)\]\s*$') {
            $inPackageSection = ($Matches[1].Trim() -eq 'package')
            continue
        }
        if ($inPackageSection -and $trimmed -match '^version\s*=\s*"([^"]+)"') {
            $parsedVersion = $Matches[1].Trim()
            break
        }
    }

    if ([string]::IsNullOrWhiteSpace($parsedVersion) -or ($parsedVersion -notmatch '^\d+\.\d+\.\d+$')) {
        throw "Expected a SemVer X.Y.Z version in [package] of '$CargoTomlPath', but found '$parsedVersion'."
    }

    return $parsedVersion
}

$RepoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$PackagingDir = $PSScriptRoot

if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $RepoRoot 'dist'
}
if (-not (Test-Path -LiteralPath $OutputDir)) {
    New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
}
$OutputDir = (Resolve-Path -LiteralPath $OutputDir).Path

$Iscc = Find-IsccExe -ExplicitPath $IsccPath
Write-Host "Using Inno Setup compiler: $Iscc"

$CargoTomlPath = Join-Path (Join-Path $RepoRoot 'alacritty') 'Cargo.toml'
$CargoVersion = Get-CargoPackageVersion -CargoTomlPath $CargoTomlPath
Write-Host "FerrumTerm version: $CargoVersion"

if (-not $SkipCargoBuild) {
    $cargoCmd = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $cargoCmd) {
        throw 'cargo was not found on PATH. Install Rust (rustup) or pass -SkipCargoBuild with an existing release binary.'
    }

    Write-Host 'Building release binary: cargo build --release --bin ferrumterm'
    Push-Location -LiteralPath $RepoRoot
    try {
        & cargo build --release --bin ferrumterm
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE."
        }
    }
    finally {
        Pop-Location
    }
}

$ExePath = Join-Path (Join-Path (Join-Path $RepoRoot 'target') 'release') 'ferrumterm.exe'
if (-not (Test-Path -LiteralPath $ExePath)) {
    throw "Release binary not found at '$ExePath'. Run without -SkipCargoBuild to compile it."
}

$IssPath = Join-Path $PackagingDir 'ferrumterm.iss'
if (-not (Test-Path -LiteralPath $IssPath)) {
    throw "Inno Setup script not found at '$IssPath'."
}

$LicenseInstallerPath = Join-Path $PackagingDir 'LICENSE-INSTALLER.txt'
if (-not (Test-Path -LiteralPath $LicenseInstallerPath)) {
    throw "Installer license file not found at '$LicenseInstallerPath'."
}

$AssetsDir = Join-Path $PackagingDir 'assets'
$RequiredAssets = @(
    'wizard-sidebar.bmp',
    'wizard-sidebar-200.bmp',
    'wizard-small.bmp',
    'wizard-small-200.bmp'
)
foreach ($assetName in $RequiredAssets) {
    $assetPath = Join-Path $AssetsDir $assetName
    if (-not (Test-Path -LiteralPath $assetPath)) {
        throw "Required wizard asset not found: '$assetPath'. Run 'python packaging\inno\generate-wizard-art.py' first."
    }
}

if (-not [string]::IsNullOrWhiteSpace($CertPath)) {
    if (-not (Test-Path -LiteralPath $CertPath)) {
        throw "Certificate file not found at '$CertPath'."
    }
    $resolvedCertPath = (Resolve-Path -LiteralPath $CertPath).Path
    $signTool = Find-SignToolExe

    Write-Host "Signing ferrumterm.exe before packaging with certificate: $resolvedCertPath"
    $exeSignArgs = @('sign', '/fd', 'SHA256', '/tr', 'http://timestamp.digicert.com', '/td', 'SHA256', '/f', $resolvedCertPath)
    if (-not [string]::IsNullOrWhiteSpace($CertPassword)) {
        $exeSignArgs += @('/p', $CertPassword)
    }
    $exeSignArgs += $ExePath

    & $signTool @exeSignArgs
    if ($LASTEXITCODE -ne 0) {
        throw "signtool.exe failed signing ferrumterm.exe with exit code $LASTEXITCODE."
    }
}

Write-Host "Compiling Inno Setup installer into: $OutputDir"
& $Iscc "/DMyAppVersion=$CargoVersion" "/DMyExePath=$ExePath" "/O$OutputDir" $IssPath
if ($LASTEXITCODE -ne 0) {
    throw "ISCC.exe failed with exit code $LASTEXITCODE."
}

$SetupExePath = Join-Path $OutputDir "FerrumTerm-$CargoVersion-Setup.exe"
if (-not (Test-Path -LiteralPath $SetupExePath)) {
    throw "Expected setup executable was not produced at '$SetupExePath'."
}

$SignatureStatus = 'Unsigned (no -CertPath provided)'
$SignedThumbprint = ''

if (-not [string]::IsNullOrWhiteSpace($CertPath)) {
    $resolvedCertPath = (Resolve-Path -LiteralPath $CertPath).Path
    $signTool = Find-SignToolExe

    Write-Host "Signing setup executable with certificate: $resolvedCertPath"
    $signArgs = @('sign', '/fd', 'SHA256', '/tr', 'http://timestamp.digicert.com', '/td', 'SHA256', '/f', $resolvedCertPath)
    if (-not [string]::IsNullOrWhiteSpace($CertPassword)) {
        $signArgs += @('/p', $CertPassword)
    }
    $signArgs += $SetupExePath

    & $signTool @signArgs
    if ($LASTEXITCODE -ne 0) {
        throw "signtool.exe failed with exit code $LASTEXITCODE."
    }

    $SignatureStatus = 'Signed (EXE + Setup + RFC-3161 Timestamp)'
    $sig = Get-AuthenticodeSignature -FilePath $SetupExePath
    if ($null -ne $sig.SignerCertificate) {
        $SignedThumbprint = $sig.SignerCertificate.Thumbprint
    }
}

$setupInfo = Get-Item -LiteralPath $SetupExePath
$sizeMb = [Math]::Round($setupInfo.Length / 1MB, 2)
$sha256 = (Get-FileHash -LiteralPath $SetupExePath -Algorithm SHA256).Hash

Write-Host ''
Write-Host '============= FerrumTerm Inno Setup Build Summary ============='
Write-Host ("Setup EXE    : {0}" -f $SetupExePath)
Write-Host ("File Size    : {0:N2} MB ({1} bytes)" -f $sizeMb, $setupInfo.Length)
Write-Host ("SHA-256      : {0}" -f $sha256)
Write-Host ("Signature    : {0}" -f $SignatureStatus)
if (-not [string]::IsNullOrWhiteSpace($SignedThumbprint)) {
    Write-Host ("Thumbprint   : {0}" -f $SignedThumbprint)
}
Write-Host '============================================================='
