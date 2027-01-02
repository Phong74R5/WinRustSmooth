<#
.SYNOPSIS
  Remote updater for WinRustSmooth (Windows 10/11).
  Checks GitHub Releases defined in update-source.json (or -Repo owner/repo),
  verifies the SHA-256 checksum of the new .msi, stops locked suite processes,
  and runs a hands-free in-place MajorUpgrade (single UAC prompt, zero extra clicks).
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File "C:\Program Files\WinRustSmooth\scripts\Update-WinRustSmooth.ps1"
  powershell -ExecutionPolicy Bypass -File "C:\Program Files\WinRustSmooth\scripts\Update-WinRustSmooth.ps1" -Auto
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

function Test-IsAdmin {
    try {
        $id = [Security.Principal.WindowsIdentity]::GetCurrent()
        $p = New-Object Security.Principal.WindowsPrincipal($id)
        return $p.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    } catch {
        return $false
    }
}

$installDir = Split-Path $PSScriptRoot -Parent
$suiteProcs = @(
    "rs-shell", "smooth-keyhook", "smooth", "rs-unikey", "rs-snip",
    "rust-explorer", "rtaskmgr-win32", "wintools", "photoview",
    "rust-settings", "rs", "rs-launcher", "rs-du", "wiztree",
    "debloat", "rs-wallpaper", "rust-shortcuts"
)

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
    Write-Host "WARN: Could not download $checksumAsset; proceeding with MSI." -ForegroundColor Yellow
}

# 6. If started non-elevated (e.g. Start Menu shortcut), elevate ONCE now so we can cleanly stop
#    locked processes and run a completely unattended upgrade without FilesInUse or wizard clicks.
if (-not (Test-IsAdmin)) {
    $selfArgs = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"", "-Auto", "-Force")
    if ($Silent) { $selfArgs += "-Silent" }
    if (-not [string]::IsNullOrWhiteSpace($Repo)) { $selfArgs += @("-Repo", "`"$Repo`"") }
    $p = Start-Process -FilePath "powershell.exe" -Verb RunAs -ArgumentList $selfArgs -PassThru -Wait
    exit $p.ExitCode
}

# 7. Stop running suite processes BEFORE InstallValidate so Windows Installer never pops up
#    "Files in Use / Automatically close applications" or reboot prompts.
Write-Host "Stopping running WinRustSmooth components for seamless upgrade..."
Stop-Process -Name $suiteProcs -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 500

# 8. Launch completely hands-free Windows Installer (zero Next/FilesInUse/Finish/Reboot clicks)
$uiFlag = if ($Silent) { "/qn" } else { "/passive" }
$msiArgs = @(
    "/i", "`"$msiOut`"",
    $uiFlag,
    "/norestart",
    "REBOOT=ReallySuppress",
    "MSIRESTARTMANAGERCONTROL=Disable"
)

Write-Host "Installing WinRustSmooth $latestVer..."
$exitCode = 1
try {
    $p = Start-Process -FilePath "msiexec.exe" -ArgumentList $msiArgs -PassThru -Wait
    $exitCode = $p.ExitCode
} finally {
    # Safety net: ensure Smooth shell comes back even if MSI exited early or Configure script skipped handoff.
    Start-Sleep -Milliseconds 1200
    if (-not (Get-Process -Name "smooth" -ErrorAction SilentlyContinue)) {
        $rsShell = Join-Path $installDir "rs-shell.exe"
        $smoothExe = Join-Path $installDir "smooth.exe"
        if (Test-Path -LiteralPath $rsShell) {
            Start-Process -FilePath $rsShell -ErrorAction SilentlyContinue
        } elseif (Test-Path -LiteralPath $smoothExe) {
            Start-Process -FilePath $smoothExe -ArgumentList "--background" -ErrorAction SilentlyContinue
        }
    }
}

# Treat 3010 (ERROR_SUCCESS_REBOOT_REQUIRED) as success since reboot is suppressed and new binaries are active.
if ($exitCode -eq 3010) { $exitCode = 0 }
exit $exitCode
