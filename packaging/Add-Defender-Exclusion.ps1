#Requires -RunAsAdministrator
<#
.SYNOPSIS
  Optional helper to add/remove the portable WinRustSmooth folder in Windows Defender Exclusions.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\Add-Defender-Exclusion.ps1
  powershell -ExecutionPolicy Bypass -File .\Add-Defender-Exclusion.ps1 -Undo
#>
param(
    [string]$TargetDir = (Split-Path $PSScriptRoot -Parent),
    [switch]$Undo
)

$ErrorActionPreference = 'Stop'
if ($Undo) {
    Remove-MpPreference -ExclusionPath $TargetDir -ErrorAction SilentlyContinue
    Write-Host "Removed Windows Defender exclusion: $TargetDir"
} else {
    Add-MpPreference -ExclusionPath $TargetDir
    Write-Host "Added Windows Defender exclusion: $TargetDir"
}
