<#
.SYNOPSIS
    Builds, packages, and signs the FerrumTerm Windows MSIX installer.

.DESCRIPTION
    Compiles the release ferrumterm.exe binary (unless -SkipCargoBuild is passed),
    stages the executable, AppxManifest.xml, visual assets, and license files,
    packs them with makeappx.exe, and signs the resulting MSIX package with
    signtool.exe using either a supplied PFX certificate or a local self-signed
    CN=FerrumTerm code-signing certificate.

.PARAMETER SkipCargoBuild
    Skip running `cargo build --release --bin ferrumterm` and use the existing
    target\release\ferrumterm.exe binary.

.PARAMETER CertPath
    Optional path to a .pfx code-signing certificate. When omitted, a local
    self-signed certificate in Cert:\CurrentUser\My matching -Publisher is reused
    or created automatically.

.PARAMETER CertPassword
    Optional password for the .pfx certificate specified by -CertPath.

.PARAMETER Publisher
    Package Identity Publisher and self-signed certificate subject.
    Defaults to 'CN=FerrumTerm'.

.PARAMETER OutputDir
    Directory where the MSIX package (and FerrumTerm.cer when self-signing) are
    written. Defaults to <repoRoot>\dist.

.PARAMETER NoSign
    Skip Authenticode signing and produce an unsigned MSIX package.
#>
[CmdletBinding()]
param(
    [switch]$SkipCargoBuild,
    [string]$CertPath = '',
    [string]$CertPassword = '',
    [string]$Publisher = 'CN=FerrumTerm',
    [string]$OutputDir = '',
    [switch]$NoSign
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Find-WindowsSdkBinDir {
    $programFilesX86 = [Environment]::GetEnvironmentVariable('ProgramFiles(x86)')
    if ([string]::IsNullOrWhiteSpace($programFilesX86)) {
        throw 'Environment variable ProgramFiles(x86) is not set; cannot locate the Windows 10/11 SDK.'
    }

    $kitsBinRoot = Join-Path $programFilesX86 'Windows Kits\10\bin'
    if (-not (Test-Path -LiteralPath $kitsBinRoot)) {
        throw "Windows SDK bin directory not found at '$kitsBinRoot'. Install the Windows 10/11 SDK (including MSIX Packaging Tools / Signing Tools) via Visual Studio Installer."
    }

    $versionDirs = @(
        Get-ChildItem -LiteralPath $kitsBinRoot -Directory |
        Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
        Sort-Object -Property @{ Expression = { [version]$_.Name }; Descending = $true }
    )

    foreach ($dir in $versionDirs) {
        $x64Dir = Join-Path $dir.FullName 'x64'
        $makeAppxCandidate = Join-Path $x64Dir 'makeappx.exe'
        $signToolCandidate = Join-Path $x64Dir 'signtool.exe'
        if ((Test-Path -LiteralPath $makeAppxCandidate) -and (Test-Path -LiteralPath $signToolCandidate)) {
            return $x64Dir
        }
    }

    $fallbackX64 = Join-Path $kitsBinRoot 'x64'
    if ((Test-Path -LiteralPath (Join-Path $fallbackX64 'makeappx.exe')) -and (Test-Path -LiteralPath (Join-Path $fallbackX64 'signtool.exe'))) {
        return $fallbackX64
    }

    throw "Could not find both makeappx.exe and signtool.exe under '$kitsBinRoot\*\x64'. Install the Windows 10/11 SDK via Visual Studio Installer or winget."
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

    foreach ($line in (Get-Content -LiteralPath $CargoTomlPath -Encoding UTF8)) {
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

$SdkBinDir = Find-WindowsSdkBinDir
$MakeAppx = Join-Path $SdkBinDir 'makeappx.exe'
$SignTool = Join-Path $SdkBinDir 'signtool.exe'
Write-Host "Using Windows SDK tools from: $SdkBinDir"

$CargoTomlPath = Join-Path (Join-Path $RepoRoot 'alacritty') 'Cargo.toml'
$CargoVersion = Get-CargoPackageVersion -CargoTomlPath $CargoTomlPath
$MsixVersion = "$CargoVersion.0"
Write-Host "FerrumTerm version: $CargoVersion (MSIX version: $MsixVersion)"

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

$ReleaseExePath = Join-Path (Join-Path (Join-Path $RepoRoot 'target') 'release') 'ferrumterm.exe'
if (-not (Test-Path -LiteralPath $ReleaseExePath)) {
    throw "Release binary not found at '$ReleaseExePath'. Run without -SkipCargoBuild to compile it."
}

$ManifestSourcePath = Join-Path $PackagingDir 'AppxManifest.xml'
if (-not (Test-Path -LiteralPath $ManifestSourcePath)) {
    throw "AppxManifest.xml not found at '$ManifestSourcePath'."
}

$AssetsSourceDir = Join-Path $PackagingDir 'Assets'
$AssetFiles = @(Get-ChildItem -LiteralPath $AssetsSourceDir -Filter '*.png' -File -ErrorAction SilentlyContinue)
if ($AssetFiles.Count -eq 0) {
    throw "No PNG assets found in '$AssetsSourceDir'. Run 'python packaging\msix\generate-assets.py' first."
}

$LicenseSources = @(
    (Join-Path $RepoRoot 'LICENSE-APACHE'),
    (Join-Path $RepoRoot 'LICENSE-MIT'),
    (Join-Path $RepoRoot 'THIRD_PARTY_NOTICES.md'),
    (Join-Path (Join-Path $PackagingDir 'licenses') 'SIL-OFL-1.1.txt')
)
foreach ($licenseFile in $LicenseSources) {
    if (-not (Test-Path -LiteralPath $licenseFile)) {
        throw "Required license file not found: '$licenseFile'."
    }
}

$StagingDir = Join-Path $OutputDir 'staging'
$MsixFileName = "FerrumTerm-$CargoVersion-x64.msix"
$MsixPath = Join-Path $OutputDir $MsixFileName

if (Test-Path -LiteralPath $StagingDir) {
    Remove-Item -LiteralPath $StagingDir -Recurse -Force
}

try {
    $StagedAssetsDir = Join-Path $StagingDir 'Assets'
    $StagedLicensesDir = Join-Path $StagingDir 'licenses'
    New-Item -ItemType Directory -Path $StagedAssetsDir -Force | Out-Null
    New-Item -ItemType Directory -Path $StagedLicensesDir -Force | Out-Null

    Write-Host "Staging package contents in: $StagingDir"
    Copy-Item -LiteralPath $ReleaseExePath -Destination (Join-Path $StagingDir 'ferrumterm.exe') -Force

    $manifestXml = New-Object System.Xml.XmlDocument
    $manifestXml.PreserveWhitespace = $true
    $manifestText = [System.IO.File]::ReadAllText($ManifestSourcePath, [System.Text.Encoding]::UTF8)
    $manifestXml.LoadXml($manifestText)

    $identityNode = $manifestXml.SelectSingleNode('/*[local-name()="Package"]/*[local-name()="Identity"]')
    if ($null -eq $identityNode) {
        throw "Failed to locate <Identity> element in '$ManifestSourcePath'."
    }
    $identityNode.SetAttribute('Version', $MsixVersion)
    $identityNode.SetAttribute('Publisher', $Publisher)

    $stagedManifestPath = Join-Path $StagingDir 'AppxManifest.xml'
    [System.IO.File]::WriteAllText($stagedManifestPath, $manifestXml.OuterXml, (New-Object System.Text.UTF8Encoding($false)))

    foreach ($asset in $AssetFiles) {
        Copy-Item -LiteralPath $asset.FullName -Destination (Join-Path $StagedAssetsDir $asset.Name) -Force
    }

    foreach ($licenseFile in $LicenseSources) {
        Copy-Item -LiteralPath $licenseFile -Destination (Join-Path $StagedLicensesDir (Split-Path -Leaf $licenseFile)) -Force
    }

    Write-Host "Packing MSIX: $MsixPath"
    & $MakeAppx pack /v /o /d $StagingDir /p $MsixPath
    if ($LASTEXITCODE -ne 0) {
        throw "makeappx.exe failed with exit code $LASTEXITCODE."
    }
}
finally {
    if (Test-Path -LiteralPath $StagingDir) {
        Remove-Item -LiteralPath $StagingDir -Recurse -Force
    }
}

$SignedThumbprint = ''
$ExportedCerPath = ''
$UsedSelfSigned = $false

if (-not $NoSign) {
    if (-not [string]::IsNullOrWhiteSpace($CertPath)) {
        if (-not (Test-Path -LiteralPath $CertPath)) {
            throw "Certificate file not found at '$CertPath'."
        }
        $resolvedPfxPath = (Resolve-Path -LiteralPath $CertPath).Path
        Write-Host "Signing MSIX with custom certificate: $resolvedPfxPath"

        $signArgs = @('sign', '/fd', 'SHA256', '/f', $resolvedPfxPath)
        if (-not [string]::IsNullOrWhiteSpace($CertPassword)) {
            $signArgs += @('/p', $CertPassword)
        }
        $signArgs += $MsixPath

        & $SignTool @signArgs
        if ($LASTEXITCODE -ne 0) {
            throw "signtool.exe failed with exit code $LASTEXITCODE."
        }

        $sig = Get-AuthenticodeSignature -FilePath $MsixPath
        if ($null -ne $sig.SignerCertificate) {
            $SignedThumbprint = $sig.SignerCertificate.Thumbprint
        }
    }
    else {
        $UsedSelfSigned = $true
        $now = Get-Date
        $existingCerts = @(
            Get-ChildItem -Path 'Cert:\CurrentUser\My' -CodeSigningCert -ErrorAction SilentlyContinue |
            Where-Object {
                $_.Subject -eq $Publisher -and
                $_.HasPrivateKey -and
                $_.NotAfter -gt $now -and
                $_.NotBefore -le $now
            } |
            Sort-Object -Property NotAfter -Descending
        )

        if ($existingCerts.Count -gt 0) {
            $cert = $existingCerts[0]
            Write-Host "Reusing existing code-signing certificate: $($cert.Thumbprint) (expires $($cert.NotAfter.ToString('yyyy-MM-dd')))"
        }
        else {
            Write-Host "Creating self-signed code-signing certificate for '$Publisher' in Cert:\CurrentUser\My..."
            $cert = New-SelfSignedCertificate `
                -Type CodeSigningCert `
                -Subject $Publisher `
                -CertStoreLocation 'Cert:\CurrentUser\My' `
                -FriendlyName 'FerrumTerm Local MSIX Signing' `
                -KeyExportPolicy Exportable `
                -NotAfter (Get-Date).AddYears(5)
        }

        $ExportedCerPath = Join-Path $OutputDir 'FerrumTerm.cer'
        Export-Certificate -Cert $cert -FilePath $ExportedCerPath -Force | Out-Null
        $SignedThumbprint = $cert.Thumbprint

        Write-Host "Signing MSIX with certificate thumbprint: $SignedThumbprint"
        & $SignTool sign /fd SHA256 /sha1 $cert.Thumbprint $MsixPath
        if ($LASTEXITCODE -ne 0) {
            throw "signtool.exe failed with exit code $LASTEXITCODE."
        }
    }
}

$msixInfo = Get-Item -LiteralPath $MsixPath
$sizeMb = [Math]::Round($msixInfo.Length / 1MB, 2)
$sha256 = (Get-FileHash -LiteralPath $MsixPath -Algorithm SHA256).Hash

Write-Host ''
Write-Host '================ FerrumTerm MSIX Build Summary ================'
Write-Host ("Package Path : {0}" -f $MsixPath)
Write-Host ("Package Size : {0:N2} MB ({1} bytes)" -f $sizeMb, $msixInfo.Length)
Write-Host ("SHA-256      : {0}" -f $sha256)
if ($NoSign) {
    Write-Host 'Signing      : Unsigned (-NoSign)'
}
else {
    Write-Host ("Thumbprint   : {0}" -f $SignedThumbprint)
    if (-not [string]::IsNullOrWhiteSpace($ExportedCerPath)) {
        Write-Host ("Public Cert  : {0}" -f $ExportedCerPath)
    }
}
Write-Host '============================================================='

if ($UsedSelfSigned) {
    Write-Host ''
    Write-Host 'Next step for local sideloading (run once in an elevated PowerShell):'
    Write-Host '  powershell -ExecutionPolicy Bypass -File packaging\msix\install-cert.ps1'
    Write-Host "After trusting the certificate, double-click '$MsixPath' to install FerrumTerm."
}
