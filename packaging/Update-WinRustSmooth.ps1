<#
.SYNOPSIS
  Remote updater for WinRustSmooth (Windows 10/11).
  Checks GitHub Releases defined in update-source.json (or -Repo owner/repo),
  verifies the SHA-256 checksum of the new .msi, and launches Windows Installer
  for a seamless in-place MajorUpgrade preserving all user settings.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File "C:\Program Files\WinRustSmooth\scripts\Update-WinRustSmooth.ps1"
  powershell -ExecutionPolicy Bypass -File "C:\Program Files\WinRustSmooth\scripts\Update-WinRustSmooth.ps1" -Repo "myuser/WinRustSmooth" -CheckOnly
#>
param(
    [string]$Repo = "",
    [string]$ConfigPath = (Join-Path (Split-Path $PSScriptRoot -Parent) "update-source.json"),
    [switch]$CheckOnly,
    [switch]$Silent,
    [switch]$Force
)

$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

function Parse-SemVer {
    param([string]$Text)
    $clean = ($Text -replace '^[vV]', '' -replace '-.*$', '').Trim()
    try { return [version]$clean } catch { return [version]"0.0.0" }
}

# 1. Resolve update source configuration
$assetPattern = "WinRustSmooth-Setup-*-x64.msi"
$checksumAsset = "SHA256SUMS-RELEASE.txt"
if (Test-Path -LiteralPath $ConfigPath) {
    $srcCfg = Get-Content -LiteralPath $ConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json
    if ([string]::IsNullOrWhiteSpace($Repo) -and $srcCfg.repo) { $Repo = $srcCfg.repo }
    if ($srcCfg.asset_pattern) { $assetPattern = $srcCfg.asset_pattern }
    if ($srcCfg.checksum_asset) { $checksumAsset = $srcCfg.checksum_asset }
}

if ([string]::IsNullOrWhiteSpace($Repo) -or $Repo -match '^YOUR_GITHUB_USER/') {
    Write-Host "Remote update source is not configured yet." -ForegroundColor Yellow
    Write-Host "Edit: $ConfigPath"
    Write-Host 'Set "repo": "<your-github-username>/<repo-name>", or pass -Repo "<owner>/<repo>".'
    exit 2
}

# 2. Read installed version
$installedText = (Get-ItemProperty -Path "HKLM:\SOFTWARE\WinRustSmooth" -Name "Version" -ErrorAction SilentlyContinue).Version
if ([string]::IsNullOrWhiteSpace($installedText)) { $installedText = "0.0.0" }
$installedVer = Parse-SemVer $installedText
Write-Host "Installed version : $installedVer"
Write-Host "Checking GitHub   : https://github.com/$Repo/releases/latest"

# 3. Query GitHub Releases API
$headers = @{
    "User-Agent" = "WinRustSmooth-Updater/$installedVer"
    "Accept"     = "application/vnd.github+json"
}
$release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers $headers -UseBasicParsing
$latestTag = [string]$release.tag_name
$latestVer = Parse-SemVer $latestTag
Write-Host "Latest release    : $latestVer ($latestTag)"

if (-not $Force -and $latestVer -le $installedVer) {
    Write-Host "WinRustSmooth is already up to date!" -ForegroundColor Green
    exit 0
}

$msiAsset = $release.assets | Where-Object { $_.name -like $assetPattern } | Select-Object -First 1
if (-not $msiAsset) {
    throw "No MSI asset matching '$assetPattern' found in release $latestTag."
}

Write-Host "Update available  : $($msiAsset.name) ($([math]::Round($msiAsset.size / 1MB, 2)) MB)" -ForegroundColor Cyan
if ($CheckOnly) {
    exit 10
}

# 4. Download MSI + optional SHA256SUMS to clean temp folder
$dlDir = Join-Path $env:TEMP ("WinRustSmooth-Update-" + $latestVer)
New-Item -ItemType Directory -Force -Path $dlDir | Out-Null
$msiOut = Join-Path $dlDir $msiAsset.name
Write-Host "Downloading $($msiAsset.name)..."
Invoke-WebRequest -Uri $msiAsset.browser_download_url -OutFile $msiOut -Headers $headers -UseBasicParsing

# 5. Verify SHA-256 checksum if published alongside the release
$sumAsset = $release.assets | Where-Object { $_.name -eq $checksumAsset } | Select-Object -First 1
if ($sumAsset) {
    $sumOut = Join-Path $dlDir $sumAsset.name
    Invoke-WebRequest -Uri $sumAsset.browser_download_url -OutFile $sumOut -Headers $headers -UseBasicParsing
    $expectedLine = Get-Content -LiteralPath $sumOut | Where-Object { $_ -match [regex]::Escape($msiAsset.name) } | Select-Object -First 1
    if ($expectedLine -and $expectedLine -match '^([0-9a-fA-F]{64})\s+') {
        $expectedHash = $Matches[1].ToUpperInvariant()
        $actualHash = (Get-FileHash -LiteralPath $msiOut -Algorithm SHA256).Hash.ToUpperInvariant()
        if ($actualHash -ne $expectedHash) {
            Remove-Item -LiteralPath $msiOut -Force -ErrorAction SilentlyContinue
            throw "SHA-256 mismatch! Expected $expectedHash, got $actualHash. Download aborted."
        }
        Write-Host "SHA-256 verified  : $actualHash" -ForegroundColor Green
    }
}

# 6. Launch Windows Installer (MajorUpgrade preserves all user settings)
$msiArgs = @("/i", "`"$msiOut`"")
if ($Silent) { $msiArgs += "/qn" }
Write-Host "Launching installer..."
Start-Process -FilePath "msiexec.exe" -ArgumentList $msiArgs
exit 0

# SIG # Begin signature block
# MIIHRQYJKoZIhvcNAQcCoIIHNjCCBzICAQExDzANBglghkgBZQMEAgEFADB5Bgor
# BgEEAYI3AgEEoGswaTA0BgorBgEEAYI3AgEeMCYCAwEAAAQQH8w7YFlLCE63JNLG
# KX7zUQIBAAIBAAIBAAIBAAIBADAxMA0GCWCGSAFlAwQCAQUABCDbmHvMXjFluWDD
# qEZkFSxNfS2b9BC8FsE8+a3xX0L/D6CCBCowggQmMIICjqADAgECAhB+dK4Gp/CY
# iku2ijD7JL6RMA0GCSqGSIb3DQEBCwUAMCsxKTAnBgNVBAMMIFdpblJ1c3RTbW9v
# dGggTG9jYWwgQ29kZSBTaWduaW5nMB4XDTI3MDEwMTEzMzQ1NFoXDTMyMDEwMTEz
# NDQ1M1owKzEpMCcGA1UEAwwgV2luUnVzdFNtb290aCBMb2NhbCBDb2RlIFNpZ25p
# bmcwggGiMA0GCSqGSIb3DQEBAQUAA4IBjwAwggGKAoIBgQDmzh7M+4tB9k/CCJq9
# x2Rx261hc2nDlK4MvjUfrvKQgzINYDzmBfY2qC1doElzGwofmBkjyF4Tl+v9YSmX
# Jze/Cu3Hn1Ol/81DwloiV609ztkv0KhzWVUctDJfCHdzVe7MUk0fq7+SsV3l8QuQ
# PTRdOW4M4YF2KoPm4bsRsE/bDPSWdCsYmkT8Fj7WXqFAiszvwDVE2qa6KaYoQMxB
# HG2RNrkHxbsd1WxwJ0L8025wO3oU9pqWt2bAEZpAWYZAsZd4GU6reZlsAVvwVt2I
# P2oGd+43BttCz9tSKPEL/aAuH9g3Q0mdVI+Y4mjzdoDiv8WEUd9n5ASzIlIkfaH+
# ChWb6xL5uzjzoVIwlN4i9I7YOiLH5umNvy+8KStm0fAAyHuOJ3VZrbpWEfX39+6Q
# Pwd9rkOrMWgjU1W+w3Ggp5BhV2TEa5A2Toq3JGphTzICgjtAdHdsVXWPCfvDqn5P
# lBLt+noUKoitO7pLKQt5b8aQJYUNSLMGxiZabVpI9m1grJUCAwEAAaNGMEQwDgYD
# VR0PAQH/BAQDAgeAMBMGA1UdJQQMMAoGCCsGAQUFBwMDMB0GA1UdDgQWBBT8+uVN
# LK51VRHTPHaLEGcelDB8IDANBgkqhkiG9w0BAQsFAAOCAYEAjbzgnPNbiF6KqZbO
# +IFYpJN6VFq+NqBlSeEyAPciXVqmy5tXkcSHxS23MqflnP4jbgOBg9KY2RzvPyon
# 1TdKrdDKNsT7EuTbUWMr4gZrJc9kmmlVN1x7phYiIiMmH7QNnC8dM4CXNy7kKHc8
# PyTK4qQEnuxKBna6icjkWKgrizdqQ2Rmol0wKx8zc/oOLEPrZ4DlRFnt2+VtxWwk
# FUz8vP2o5jetg2MADN5K184iRSaLFzA+HF9y7d0xMse1NEoETKSjJuvPzMNcCTAw
# 7ltsvLc+9u9Hh/ab8GM/8iVQbRAIY5V9iMHI4iOSVD9QjQhUhagSk1dHqaff4vP/
# GTGf57g7UEUOuQT7yMcZoR5AwNjcjqzBAqG3K9XSTkFwLzt2BPmImrIb7X1okwOO
# vIkOYuavkGEbE5i02jBbccSWxVq85lHxA48fPNRt/RzAtQB+FtZ5AN0wJhg2Nuu2
# j6fdzUn8GZ4MQq0JVkpSfLBZihOOlFB3UhaKXH4Qz+zZwUVzMYICcTCCAm0CAQEw
# PzArMSkwJwYDVQQDDCBXaW5SdXN0U21vb3RoIExvY2FsIENvZGUgU2lnbmluZwIQ
# fnSuBqfwmIpLtoow+yS+kTANBglghkgBZQMEAgEFAKCBhDAYBgorBgEEAYI3AgEM
# MQowCKACgAChAoAAMBkGCSqGSIb3DQEJAzEMBgorBgEEAYI3AgEEMBwGCisGAQQB
# gjcCAQsxDjAMBgorBgEEAYI3AgEVMC8GCSqGSIb3DQEJBDEiBCBz3r6mpFVDnnhh
# bdVqgDF2gFKd8UEfANPJEMUxgQU0cjANBgkqhkiG9w0BAQEFAASCAYBOpqzbQJAQ
# d52reUBEi6AXETdwfYSGzobyeXNcimDpCBr36uVpVDqkXD+DcgdAhQKc0xXjGX/F
# A/LQdoA0HblWudM7ZuZNjKG5inMk15xvlwvLcvblWz1GjxrkHnZDWn5OsfUgWPDC
# fJ07LbOK4r/lumjXO/CH985lGsegLIz4+eUf+lfkeNLl+tnMpKTqq4L04r5Cqvlq
# mEse6AunC599wYHoZcGJd3YVB0b0H0lHJqcUi6X4uAhN92JeDFACJXdYdKiBXTGi
# CdRmoX3k1EmGYHAhGQ0RKL19X392yHG73IQ/a3mA1/XEseG1F3jTsc0SiZy67voM
# JnMdNFHq4Zbe9vC8IG6ubemUEsIuBGOLPXDi1vUyOV21eKD9izeWQ8TimZ0nSdbS
# Lb3T6Rb+ebg5v54ZgIRfsIyi3ghnobXb/2xKBHV5SJnXbS3p0hlo93tCNrTlqyyi
# 0KQfHnWGLAn/XjqhGRb5Mj9Wsm9dpOEV/v3G7g3nfrrWNBM23DSpHVM=
# SIG # End signature block
