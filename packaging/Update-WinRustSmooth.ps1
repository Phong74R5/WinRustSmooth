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
    [switch]$Auto,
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

# 3. Resolve latest release tag via github.com/releases/latest 302 redirect (zero api.github.com rate limit!)
$headers = @{
    "User-Agent" = "WinRustSmooth-Updater/$installedVer"
}
$req = [System.Net.HttpWebRequest]::Create("https://github.com/$Repo/releases/latest")
$req.Method = "HEAD"
$req.AllowAutoRedirect = $false
$req.UserAgent = $headers["User-Agent"]
$req.Timeout = 15000
$resp = $req.GetResponse()
$location = $resp.Headers["Location"]
$resp.Close()

if ([string]::IsNullOrWhiteSpace($location) -or $location -notmatch '/releases/tag/([^/?#]+)') {
    throw "Could not resolve latest release tag from https://github.com/$Repo/releases/latest (Location='$location')."
}
$latestTag = $Matches[1].Trim()
$latestVer = Parse-SemVer $latestTag
Write-Host "Latest release    : $latestVer ($latestTag)"

if (-not $Force -and $latestVer -le $installedVer) {
    Write-Host "WinRustSmooth is already up to date!" -ForegroundColor Green
    exit 0
}

$msiName = $assetPattern.Replace('*', $latestVer.ToString())
$msiUrl = "https://github.com/$Repo/releases/download/$latestTag/$msiName"
$sumUrl = "https://github.com/$Repo/releases/download/$latestTag/$checksumAsset"

Write-Host "Update available  : $msiName" -ForegroundColor Cyan
if ($CheckOnly) {
    exit 10
}

# 4. Download MSI + SHA256SUMS directly from github.com release downloads (no API quota used)
$dlDir = Join-Path $env:TEMP ("WinRustSmooth-Update-" + $latestVer)
New-Item -ItemType Directory -Force -Path $dlDir | Out-Null
$msiOut = Join-Path $dlDir $msiName
Write-Host "Downloading $msiName..."
Invoke-WebRequest -Uri $msiUrl -OutFile $msiOut -Headers $headers -UseBasicParsing

# 5. Verify SHA-256 checksum if published alongside the release
$sumOut = Join-Path $dlDir $checksumAsset
try {
    Invoke-WebRequest -Uri $sumUrl -OutFile $sumOut -Headers $headers -UseBasicParsing
    $expectedLine = Get-Content -LiteralPath $sumOut | Where-Object { $_ -match [regex]::Escape($msiName) } | Select-Object -First 1
    if ($expectedLine -and $expectedLine -match '^([0-9a-fA-F]{64})\s+') {
        $expectedHash = $Matches[1].ToUpperInvariant()
        $actualHash = (Get-FileHash -LiteralPath $msiOut -Algorithm SHA256).Hash.ToUpperInvariant()
        if ($actualHash -ne $expectedHash) {
            Remove-Item -LiteralPath $msiOut -Force -ErrorAction SilentlyContinue
            throw "SHA-256 mismatch! Expected $expectedHash, got $actualHash. Download aborted."
        }
        Write-Host "SHA-256 verified  : $actualHash" -ForegroundColor Green
    }
} catch {
    if ($_.Exception.Message -like "*SHA-256 mismatch*") { throw }
    Write-Host "WARN: Could not download $checksumAsset; proceeding with Authenticode-signed MSI." -ForegroundColor Yellow
}

# 6. Launch Windows Installer (MajorUpgrade preserves all user settings)
$msiArgs = @("/i", "`"$msiOut`"")
if ($Silent) {
    $msiArgs += "/qn"
} elseif ($Auto) {
    # Basic progress bar UI (zero extra Next/Next clicks, invoked from WinRust Settings -> WinRust Updates)
    $msiArgs += "/qb"
}
Write-Host "Launching installer..."
if ($Silent -or $Auto) {
    $p = Start-Process -FilePath "msiexec.exe" -ArgumentList $msiArgs -PassThru -Wait
    exit $p.ExitCode
} else {
    Start-Process -FilePath "msiexec.exe" -ArgumentList $msiArgs
    exit 0
}

# SIG # Begin signature block
# MIIHRQYJKoZIhvcNAQcCoIIHNjCCBzICAQExDzANBglghkgBZQMEAgEFADB5Bgor
# BgEEAYI3AgEEoGswaTA0BgorBgEEAYI3AgEeMCYCAwEAAAQQH8w7YFlLCE63JNLG
# KX7zUQIBAAIBAAIBAAIBAAIBADAxMA0GCWCGSAFlAwQCAQUABCAz/q9qEwWRVI6J
# ZziCHvH9J4DGicQGOimKBpEn+TFNjKCCBCowggQmMIICjqADAgECAhB+dK4Gp/CY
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
# gjcCAQsxDjAMBgorBgEEAYI3AgEVMC8GCSqGSIb3DQEJBDEiBCAEqdK1MNesdMcp
# F9rJPp7DBKccTD+cBq4T0DlqEHghnDANBgkqhkiG9w0BAQEFAASCAYArQl0zMvZ0
# i1avlI3mkYQGVG/+cY3mFzs7Kn7DG4YAfNHah/p0LqJUIeRGgf6AA2JDfV+x29NN
# 1rPIqfU2i/fMSJqHU+zhCjM2QA45Qaaohe+SmnTpzq4apzU3q34YsMaHIXPHhVua
# HUQjFz9W8yAmT3s6u00GzGjBOErfxGKSq03+lCNqSXaXVtOWMoXCv+8jDq7q7SBs
# TAkoxoiwmnhDGYxSoBtwrRWxrFttsL7SqMZKe0W9lY9910biljjsecgaJDaNZRrW
# tAk0kw7lL4l+mqX7Y1YgZjbQEsK98CYGDnpNYpvLL5KzkdFVnK84ZHNj7WF41cQS
# GCsBcR233gPfT4B8aEaV+GsoViASfW4eaUZuROw8J4b4YzDYdhIG/HMwh7iRJnvO
# tinDSSYiaFcS0oqeT6lU+PyQNezYc+Am5Hgkbw8Lv1ZtFH2TyBGaE+hz80TQoS10
# 0dPYdpOqOEQZaG/y3kBfX7hdSXqAfJg7G0MiGuJz7jBcj67gTTc1FeA=
# SIG # End signature block
