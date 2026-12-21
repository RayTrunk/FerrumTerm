<#
.SYNOPSIS
    Installs the FerrumTerm public signing certificate for local MSIX sideloading.

.DESCRIPTION
    Imports the public certificate (.cer) exported by build-msix.ps1 into
    Cert:\LocalMachine\TrustedPeople so Windows App Installer trusts locally
    built FerrumTerm MSIX packages for double-click installation.

.PARAMETER CertPath
    Path to the public .cer file. Defaults to <repoRoot>\dist\FerrumTerm.cer.
#>
[CmdletBinding()]
param(
    [string]$CertPath = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)

if ([string]::IsNullOrWhiteSpace($CertPath)) {
    $CertPath = Join-Path (Join-Path $RepoRoot 'dist') 'FerrumTerm.cer'
}

if (-not (Test-Path -LiteralPath $CertPath)) {
    throw "Certificate file not found at '$CertPath'. Run 'powershell -ExecutionPolicy Bypass -File packaging\msix\build-msix.ps1' first to generate dist\FerrumTerm.cer."
}

$ResolvedCertPath = (Resolve-Path -LiteralPath $CertPath).Path
$cert = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2($ResolvedCertPath)
try {
    $subject = $cert.Subject
    $thumbprint = $cert.Thumbprint
    $notAfter = $cert.NotAfter
}
finally {
    $cert.Reset()
}

Write-Host 'Certificate details:'
Write-Host ("  Path       : {0}" -f $ResolvedCertPath)
Write-Host ("  Subject    : {0}" -f $subject)
Write-Host ("  Thumbprint : {0}" -f $thumbprint)
Write-Host ("  Expires    : {0}" -f $notAfter.ToString('yyyy-MM-dd'))
Write-Host ''

$currentIdentity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($currentIdentity)
$isAdmin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

if (-not $isAdmin) {
    Write-Warning 'Administrator privileges are required.'
    Write-Host 'Windows MSIX sideloading requires importing the signing certificate into LocalMachine\TrustedPeople.'
    Write-Host 'Open PowerShell as Administrator and run:'
    Write-Host ''
    Write-Host ("  powershell -ExecutionPolicy Bypass -File `"{0}`" -CertPath `"{1}`"" -f $PSCommandPath, $ResolvedCertPath)
    Write-Host ''
    exit 1
}

$storePath = 'Cert:\LocalMachine\TrustedPeople'
$existingCerts = @(
    Get-ChildItem -Path $storePath -ErrorAction SilentlyContinue |
    Where-Object { $_.Thumbprint -eq $thumbprint }
)

if ($existingCerts.Count -gt 0) {
    Write-Host ("Certificate ({0}) is already trusted in {1}." -f $thumbprint, $storePath)
}
else {
    Import-Certificate -FilePath $ResolvedCertPath -CertStoreLocation $storePath | Out-Null
    Write-Host ("Imported certificate ({0}) into {1}." -f $thumbprint, $storePath)
}

Write-Host ''
Write-Host 'FerrumTerm-1.0.0-x64.msix can now be installed via double-click or Add-AppxPackage.'
