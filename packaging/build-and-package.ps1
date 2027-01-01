<#
.SYNOPSIS
  Runs Smooth unit tests, builds Smooth (merged with WinRust integration) + WinRust native
  utilities in Release mode, and stages a clean portable folder at dist\WinRustSmooth.
#>
param(
    [switch]$SkipTests,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$smoothDir = Join-Path $root "smooth"
$winrustDir = Join-Path $root "WinRust"
$distDir = Join-Path $root "dist"
$stageDir = Join-Path $distDir "WinRustSmooth"

# 1. Locate Visual Studio C++ Build Tools and import vcvars64 environment
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (!(Test-Path $vswhere)) {
    throw "Visual Studio Build Tools not found ($vswhere)."
}
$vsPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (!$vsPath) {
    throw "Visual Studio C++ x64 build tools (VCTools) not installed yet."
}
$vcvars = Join-Path $vsPath "VC\Auxiliary\Build\vcvars64.bat"
if (!(Test-Path $vcvars)) {
    throw "vcvars64.bat not found at $vcvars"
}

Write-Host "=== Loading MSVC & Windows SDK environment from $vsPath ==="
$envDump = cmd.exe /c "`"$vcvars`" >nul 2>&1 && set"
if ($LASTEXITCODE -ne 0) { throw "Failed to initialize vcvars64.bat" }
foreach ($line in $envDump) {
    if ($line -match '^([^=]+)=(.*)$') {
        [Environment]::SetEnvironmentVariable($Matches[1], $Matches[2], 'Process')
    }
}

$cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
$env:PATH = "$cargoBin;$env:PATH"

$rc = Get-Command rc.exe -ErrorAction SilentlyContinue
if (!$rc) { throw "rc.exe not found after loading vcvars64.bat. Ensure Windows 10/11 SDK is installed." }
$env:RC = $rc.Source
Write-Host "rustc  : $(rustc --version)"
Write-Host "cargo  : $(cargo --version)"
Write-Host "rc.exe : $($rc.Source)"

# 2. Run unit tests on merged Smooth workspace
if (-not $SkipTests) {
    Write-Host "=== Running Smooth unit tests ==="
    Push-Location $smoothDir
    try {
        cargo test --workspace --locked
        if ($LASTEXITCODE -ne 0) { throw "Smooth cargo test failed" }
    } finally { Pop-Location }
}

# 3. Build Release binaries
if (-not $SkipBuild) {
    Write-Host "=== Building Smooth Release (smooth.exe) ==="
    Push-Location $smoothDir
    try {
        cargo build --release --locked -p smooth-shell
        if ($LASTEXITCODE -ne 0) { throw "Smooth release build failed" }
    } finally { Pop-Location }

    Write-Host "=== Building WinRust Native Utilities Release ==="
    Push-Location $winrustDir
    try {
        cargo build --release --locked `
            -p rs-shell `
            -p rust-explorer `
            -p rtaskmgr-win32 `
            -p rs-du `
            -p debloat `
            -p rust-settings `
            -p rs-wallpaper `
            -p rust-shortcuts `
            -p wintools `
            -p wiztree `
            -p photoview
        if ($LASTEXITCODE -ne 0) { throw "WinRust workspace build failed" }
    } finally { Pop-Location }

    Write-Host "=== Building WinRust NTFS Search & Launcher (rs.exe, rs-launcher.exe) ==="
    Push-Location (Join-Path $winrustDir "plugins\rust-search")
    try {
        cargo build --release --locked --bin rs --bin rs-launcher
        if ($LASTEXITCODE -ne 0) { throw "WinRust rs/rs-launcher build failed" }
    } finally { Pop-Location }

    Write-Host "=== Building WinRust UniKey (rs-unikey.exe) ==="
    Push-Location (Join-Path $root "rs-unikey")
    try {
        cargo test --locked
        if ($LASTEXITCODE -ne 0) { throw "rs-unikey tests failed" }
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw "rs-unikey release build failed" }
    } finally { Pop-Location }

    Write-Host "=== Building WinRust Snip (rs-snip.exe) ==="
    Push-Location (Join-Path $root "rs-snip")
    try {
        cargo test --locked
        if ($LASTEXITCODE -ne 0) { throw "rs-snip tests failed" }
        cargo build --release --locked
        if ($LASTEXITCODE -ne 0) { throw "rs-snip release build failed" }
    } finally { Pop-Location }
}

# 4. Stage portable suite
Write-Host "=== Staging portable suite into $stageDir ==="
if (Test-Path $stageDir) { Remove-Item -Recurse -Force $stageDir }
New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "scripts") | Out-Null

$binaries = @(
    (Join-Path $smoothDir "target\release\smooth.exe"),
    (Join-Path $winrustDir "target\release\rs-shell.exe"),
    (Join-Path $winrustDir "target\release\rust-explorer.exe"),
    (Join-Path $winrustDir "target\release\rtaskmgr-win32.exe"),
    (Join-Path $winrustDir "target\release\rs-du.exe"),
    (Join-Path $winrustDir "target\release\debloat.exe"),
    (Join-Path $winrustDir "target\release\rust-settings.exe"),
    (Join-Path $winrustDir "target\release\rs-wallpaper.exe"),
    (Join-Path $winrustDir "target\release\rust-shortcuts.exe"),
    (Join-Path $winrustDir "target\release\wintools.exe"),
    (Join-Path $winrustDir "target\release\wiztree.exe"),
    (Join-Path $winrustDir "target\release\photoview.exe"),
    (Join-Path $winrustDir "plugins\rust-search\target\release\rs.exe"),
    (Join-Path $winrustDir "plugins\rust-search\target\release\rs-launcher.exe"),
    (Join-Path $root "rs-unikey\target\release\rs-unikey.exe"),
    (Join-Path $root "rs-snip\target\release\rs-snip.exe")
)

foreach ($bin in $binaries) {
    if (!(Test-Path -LiteralPath $bin)) { throw "Missing built binary: $bin" }
    Copy-Item -LiteralPath $bin -Destination $stageDir -Force
}

Copy-Item (Join-Path $smoothDir "LICENSE") (Join-Path $stageDir "LICENSE-SMOOTH-GPL3.txt") -Force
Copy-Item (Join-Path $winrustDir "LICENSE-MIT") (Join-Path $stageDir "LICENSE-WINRUST-MIT.txt") -Force
Copy-Item (Join-Path $winrustDir "LICENSE-APACHE") (Join-Path $stageDir "LICENSE-WINRUST-APACHE.txt") -Force
Copy-Item (Join-Path $PSScriptRoot "Add-Defender-Exclusion.ps1") (Join-Path $stageDir "scripts\Add-Defender-Exclusion.ps1") -Force
Copy-Item (Join-Path $PSScriptRoot "Optional-NtfsSearch.ps1") (Join-Path $stageDir "scripts\Optional-NtfsSearch.ps1") -Force

# 5. Write SHA-256 checksums & verify smooth.exe --version
Write-Host "=== Checksums & Smoke Check ==="
$ver = & (Join-Path $stageDir "smooth.exe") --version
Write-Host "smooth --version: $ver"
$sums = Get-ChildItem $stageDir -Filter "*.exe" | ForEach-Object {
    $hash = (Get-FileHash $_.FullName -Algorithm SHA256).Hash
    $sizeMb = [math]::Round($_.Length / 1MB, 2)
    Write-Host ("{0,-24} | {1,6} MB | {2}" -f $_.Name, $sizeMb, $hash.Substring(0, 16))
    "$hash  $($_.Name)"
}
$sums | Set-Content (Join-Path $stageDir "SHA256SUMS.txt") -Encoding UTF8

Write-Host ""
Write-Host "BUILD COMPLETE!"
Write-Host "Portable Suite: $stageDir"
Write-Host "Safe test     : `"$stageDir\smooth.exe`" --try"
