#Requires -RunAsAdministrator
<#
.SYNOPSIS
  Optionally enables or disables WinRust's background NTFS/ReFS MFT search service (rs.exe --serve)
  so Smooth's Start search and rust-explorer get millisecond file search over \\.\pipe\rs-search-<D>.
  Does NOT disable Windows Search or SearchHost.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\Optional-NtfsSearch.ps1 -Enable
  powershell -ExecutionPolicy Bypass -File .\Optional-NtfsSearch.ps1 -Disable
#>
param(
    [string]$InstallDir = (Split-Path $PSScriptRoot -Parent),
    [switch]$Enable,
    [switch]$Disable
)

$ErrorActionPreference = 'Stop'
$rsExe = Join-Path $InstallDir "rs.exe"
if (!(Test-Path -LiteralPath $rsExe)) {
    throw "rs.exe not found at $rsExe"
}

if ($Disable) {
    & $rsExe --uninstall
    Write-Host "Disabled WinRust NTFS search service."
    exit 0
}

if ($Enable) {
    & $rsExe --install
    Write-Host "Enabled WinRust NTFS search service (SYSTEM scheduled task)."
    exit 0
}

Write-Host "Usage: .\Optional-NtfsSearch.ps1 -Enable | -Disable"
