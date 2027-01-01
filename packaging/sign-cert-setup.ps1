<#
.SYNOPSIS
    Creates a personal code-signing certificate (.pfx + .cer) for signing FerrumTerm
    executables and installers locally and in GitHub Actions.

.PARAMETER Subject
    Certificate subject name (default: 'CN=FerrumTerm').

.PARAMETER OutputDir
    Output folder for FerrumTerm-CodeSign.pfx and FerrumTerm-CodeSign.cer (default: dist).

.PARAMETER Password
    Password protecting the exported .pfx file. If omitted, you will be prompted securely.

.PARAMETER YearsValid
    Validity duration in years (default: 5).
#>
[CmdletBinding()]
param(
    [string]$Subject = 'CN=FerrumTerm',
    [string]$OutputDir = '',
    [string]$Password = '',
    [int]$YearsValid = 5
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $RepoRoot 'dist'
}
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null
$OutputDir = (Resolve-Path -LiteralPath $OutputDir).Path

if ([string]::IsNullOrWhiteSpace($Password)) {
    $sec = Read-Host -Prompt 'Enter password to protect FerrumTerm-CodeSign.pfx' -AsSecureString
} else {
    $sec = ConvertTo-SecureString -String $Password -Force -AsPlainText
}

$cert = New-SelfSignedCertificate `
    -Type CodeSigningCert `
    -Subject $Subject `
    -CertStoreLocation 'Cert:\CurrentUser\My' `
    -FriendlyName 'FerrumTerm Code Signing' `
    -KeyExportPolicy Exportable `
    -KeyLength 3072 `
    -HashAlgorithm SHA256 `
    -NotAfter (Get-Date).AddYears($YearsValid)

$pfxPath = Join-Path $OutputDir 'FerrumTerm-CodeSign.pfx'
$cerPath = Join-Path $OutputDir 'FerrumTerm-CodeSign.cer'

Export-PfxCertificate -Cert $cert -FilePath $pfxPath -Password $sec -Force | Out-Null
Export-Certificate -Cert $cert -FilePath $cerPath -Force | Out-Null

$b64 = [Convert]::ToBase64String([System.IO.File]::ReadAllBytes($pfxPath))
$b64Path = Join-Path $OutputDir 'FerrumTerm-CodeSign.pfx.base64.txt'
[System.IO.File]::WriteAllText($b64Path, $b64, (New-Object System.Text.UTF8Encoding($false)))

Write-Host ''
Write-Host '========= FerrumTerm Code-Signing Certificate Ready ========='
Write-Host "Subject    : $Subject"
Write-Host "Thumbprint : $($cert.Thumbprint)"
Write-Host "PFX File   : $pfxPath  (KEEP PRIVATE - NEVER COMMIT!)"
Write-Host "CER File   : $cerPath  (Share/import into Trusted Root on your PCs)"
Write-Host "Base64     : $b64Path"
Write-Host ''
Write-Host 'To enable automatic signing in GitHub Actions Releases, run:'
Write-Host "  gh secret set SIGN_CERT_BASE64 < `"$b64Path`""
Write-Host '  gh secret set SIGN_CERT_PASSWORD'
Write-Host '============================================================='
