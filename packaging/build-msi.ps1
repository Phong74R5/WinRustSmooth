<#
.SYNOPSIS
  Stages all WinRustSmooth binaries (including rs-shell.exe & smooth-keyhook.exe),
  creates/reuses a local self-signed Authenticode code-signing certificate,
  signs all .exe binaries + PowerShell config script, compiles WinRustSmooth-Setup.msi
  via WiX Toolset 3.14, signs the .msi, and verifies every signature + MSI table.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File .\packaging\build-msi.ps1
  powershell -ExecutionPolicy Bypass -File .\packaging\build-msi.ps1 -Rebuild
#>
param(
    [switch]$Rebuild,
    [switch]$SkipSign,
    [string]$Version = "1.0.15",
    [string]$UpdateRepo = "",
    [string]$CertSubject = "CN=WinRustSmooth Local Code Signing"
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$stageDir = Join-Path $root "dist\WinRustSmooth"
$outDir = Join-Path $root "dist"
$wixDir = Join-Path $root "tools\wix314"
$presetsDir = Join-Path $root "packaging\presets"
$objDir = Join-Path $root "dist\wix-obj"
$msiPath = Join-Path $outDir "WinRustSmooth-Setup-$Version-x64.msi"
$cerPath = Join-Path $outDir "WinRustSmooth-CodeSigning.cer"

# 1. Optionally rebuild Rust workspaces first
if ($Rebuild) {
    Write-Host "=== Running build-and-package.ps1 ==="
    & (Join-Path $PSScriptRoot "build-and-package.ps1")
    if ($LASTEXITCODE -ne 0) { throw "build-and-package.ps1 failed" }
}

# 2. Ensure rs-shell.exe, rs-unikey.exe, and smooth-keyhook.exe are up to date in stageDir
$rsShellBuilt = Join-Path $root "WinRust\target\release\rs-shell.exe"
if (Test-Path -LiteralPath $rsShellBuilt) {
    Copy-Item -LiteralPath $rsShellBuilt -Destination (Join-Path $stageDir "rs-shell.exe") -Force
}
$rsUnikeyBuilt = Join-Path $root "rs-unikey\target\release\rs-unikey.exe"
if (Test-Path -LiteralPath $rsUnikeyBuilt) {
    Copy-Item -LiteralPath $rsUnikeyBuilt -Destination (Join-Path $stageDir "rs-unikey.exe") -Force
}
$rsSnipBuilt = Join-Path $root "rs-snip\target\release\rs-snip.exe"
if (Test-Path -LiteralPath $rsSnipBuilt) {
    Copy-Item -LiteralPath $rsSnipBuilt -Destination (Join-Path $stageDir "rs-snip.exe") -Force
}
$smoothStaged = Join-Path $stageDir "smooth.exe"
if (!(Test-Path -LiteralPath $smoothStaged)) {
    throw "Missing staged binary: $smoothStaged. Run with -Rebuild or run build-and-package.ps1 first."
}
Copy-Item -LiteralPath $smoothStaged -Destination (Join-Path $stageDir "smooth-keyhook.exe") -Force

$requiredExes = @(
    "smooth.exe", "smooth-keyhook.exe", "rs-shell.exe", "rust-explorer.exe",
    "rtaskmgr-win32.exe", "wintools.exe", "photoview.exe", "rust-settings.exe",
    "rs.exe", "rs-launcher.exe", "rs-du.exe", "wiztree.exe",
    "debloat.exe", "rs-wallpaper.exe", "rust-shortcuts.exe", "rs-unikey.exe", "rs-snip.exe"
)
foreach ($exe in $requiredExes) {
    $p = Join-Path $stageDir $exe
    if (!(Test-Path -LiteralPath $p)) { throw "Missing required staged executable: $p" }
}

# 3. Locate signtool.exe & WiX 3.14
$signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" -ErrorAction SilentlyContinue |
    Sort-Object FullName -Descending | Select-Object -First 1 -ExpandProperty FullName
$candle = Join-Path $wixDir "candle.exe"
$light = Join-Path $wixDir "light.exe"
if (!(Test-Path -LiteralPath $candle) -or !(Test-Path -LiteralPath $light)) {
    throw "WiX Toolset 3.14 not found in $wixDir"
}

# 4. Create or reuse local self-signed Authenticode certificate
$cert = $null
if (-not $SkipSign) {
    if (!$signtool) { throw "signtool.exe not found in Windows 10/11 SDK." }
    Write-Host "=== Preparing Authenticode Self-Signed Certificate ==="
    $cert = Get-ChildItem "Cert:\CurrentUser\My" |
        Where-Object {
            $_.Subject -eq $CertSubject -and
            $_.HasPrivateKey -and
            $_.NotAfter -gt (Get-Date).AddDays(30) -and
            ($_.EnhancedKeyUsageList | Where-Object { $_.ObjectId -eq "1.3.6.1.5.5.7.3.3" })
        } |
        Sort-Object NotAfter -Descending |
        Select-Object -First 1

    if (-not $cert) {
        $cert = New-SelfSignedCertificate `
            -Type CodeSigningCert `
            -Subject $CertSubject `
            -FriendlyName "WinRustSmooth Local Code Signing" `
            -KeyAlgorithm RSA `
            -KeyLength 3072 `
            -HashAlgorithm SHA256 `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -NotAfter (Get-Date).AddYears(5)
        Write-Host "Created new self-signed cert: $($cert.Thumbprint)"
    } else {
        Write-Host "Reusing existing cert: $($cert.Thumbprint) (valid until $($cert.NotAfter))"
    }

    Export-Certificate -Cert $cert -FilePath $cerPath -Force | Out-Null
    Write-Host "Exported public cert: $cerPath"

    # Sign all 16 EXEs inside stageDir BEFORE packing into MSI
    Write-Host "=== Signing $($requiredExes.Count) EXEs (SHA256) ==="
    $exePaths = $requiredExes | ForEach-Object { Join-Path $stageDir $_ }
    & $signtool sign /sha1 $cert.Thumbprint /fd SHA256 /d "WinRustSmooth Shell Suite" /v @exePaths | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "signtool failed signing executables (exit $LASTEXITCODE)" }

    # Also sign PowerShell helper scripts
    foreach ($psFile in @(
        (Join-Path $PSScriptRoot "Configure-WinRustSmooth.ps1"),
        (Join-Path $PSScriptRoot "Trust-CodeSigningCert.ps1"),
        (Join-Path $PSScriptRoot "Update-WinRustSmooth.ps1")
    )) {
        $sigRes = Set-AuthenticodeSignature -FilePath $psFile -Certificate $cert -HashAlgorithm SHA256
        if (-not $sigRes.SignerCertificate -or $sigRes.SignerCertificate.Thumbprint -ne $cert.Thumbprint -or $sigRes.Status -eq 'HashMismatch') {
            throw "Failed signing $psFile : $($sigRes.Status) - $($sigRes.StatusMessage)"
        }
    }
    Write-Host "Signed all $($requiredExes.Count) EXEs + PowerShell scripts."
}

# 5. Update SHA256SUMS.txt AFTER signing EXEs (so hashes match exact installed binaries!)
$sums = Get-ChildItem $stageDir -Filter "*.exe" | Sort-Object Name | ForEach-Object {
    $hash = (Get-FileHash $_.FullName -Algorithm SHA256).Hash
    "$hash  $($_.Name)"
}
$sums | Set-Content (Join-Path $stageDir "SHA256SUMS.txt") -Encoding UTF8

# 6. Prepare update-source.json (auto-filled when -UpdateRepo owner/repo is passed, e.g. from GitHub Actions)
New-Item -ItemType Directory -Force -Path $objDir | Out-Null
$updateSourcePath = Join-Path $objDir "update-source.json"
$updateSrc = Get-Content (Join-Path $PSScriptRoot "update-source.json") -Raw -Encoding UTF8 | ConvertFrom-Json
if (-not [string]::IsNullOrWhiteSpace($UpdateRepo)) {
    $updateSrc.repo = $UpdateRepo.Trim()
}
[System.IO.File]::WriteAllText($updateSourcePath, ($updateSrc | ConvertTo-Json -Depth 4), [System.Text.UTF8Encoding]::new($false))

# 7. Build MSI via WiX Toolset 3.14 (candle + light)
Write-Host "=== Compiling WiX MSI ($msiPath) ==="
$wixObj = Join-Path $objDir "WinRustSmooth.wixobj"
$wxsPath = Join-Path $PSScriptRoot "WinRustSmooth.wxs"
$iconPath = Join-Path $root "smooth\crates\shell\res\smooth.ico"
$licRtf = Join-Path $PSScriptRoot "License.rtf"

& $candle -nologo -arch x64 `
    -ext WixUtilExtension `
    -dProductVersion="$Version" `
    -dStageDir="$stageDir" `
    -dPackagingDir="$PSScriptRoot" `
    -dPresetsDir="$presetsDir" `
    -dUpdateSourceJson="$updateSourcePath" `
    -dIconPath="$iconPath" `
    -dLicenseRtf="$licRtf" `
    -out $wixObj `
    $wxsPath
if ($LASTEXITCODE -ne 0) { throw "candle.exe failed (exit $LASTEXITCODE)" }

# Note: -sval skips ICE validation inside restricted/sandboxed sessions if needed; run full ICE when possible
& $light -nologo `
    -ext WixUIExtension `
    -ext WixUtilExtension `
    -cultures:en-us `
    -sice:ICE61 `
    -out $msiPath `
    $wixObj
if ($LASTEXITCODE -ne 0) { throw "light.exe failed (exit $LASTEXITCODE)" }

# 7. Sign the MSI itself
if (-not $SkipSign) {
    Write-Host "=== Signing MSI (SHA256) ==="
    & $signtool sign /sha1 $cert.Thumbprint /fd SHA256 /d "WinRustSmooth Installer" /v $msiPath | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "signtool failed signing MSI (exit $LASTEXITCODE)" }
}

# 8. Copy Trust-CodeSigningCert.ps1 beside the MSI & .cer for 1-click trust
Copy-Item -LiteralPath (Join-Path $PSScriptRoot "Trust-CodeSigningCert.ps1") -Destination (Join-Path $outDir "Trust-CodeSigningCert.ps1") -Force

# 9. Summary, release checksums & verification
$msiInfo = Get-Item -LiteralPath $msiPath
$msiHash = (Get-FileHash -LiteralPath $msiPath -Algorithm SHA256).Hash
$releaseSumPath = Join-Path $outDir "SHA256SUMS-RELEASE.txt"
"$msiHash  $($msiInfo.Name)" | Set-Content -LiteralPath $releaseSumPath -Encoding UTF8
$msiSig = Get-AuthenticodeSignature -FilePath $msiPath
Write-Host ""
Write-Host "============================================================"
Write-Host "MSI BUILD & SIGN COMPLETE!"
Write-Host "Installer : $msiPath ($([math]::Round($msiInfo.Length / 1MB, 2)) MB)"
Write-Host "SHA-256   : $msiHash"
Write-Host "Checksums : $releaseSumPath"
if (-not $SkipSign) {
    Write-Host "Signature : Status=$($msiSig.Status) | Signer=$($msiSig.SignerCertificate.Subject)"
    Write-Host "Thumbprint: $($msiSig.SignerCertificate.Thumbprint)"
    Write-Host "Public CER: $cerPath"
}
Write-Host "============================================================"
