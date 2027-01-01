#Requires -RunAsAdministrator
<#
.SYNOPSIS
  Admin configuration & cleanup engine for the WinRustSmooth MSI installer.
  Handles:
    - Seeding user presets (Smooth config.toml + WinRust Roaming configs)
    - Replacing Windows default tools (File Explorer, Task Manager, Notepad/Calc/Regedit/MMC/Player, Photo Viewer)
    - Enabling NTFS MFT instant search service (rs.exe --install)
    - Mode-2 Zero-Explorer Shell (Winlogon\Shell = rs-shell.exe, AutoRestartShell = 0, SmoothKeyHook elevated task)
    - VietKeys Limited-privilege startup compatibility
    - Windows Defender path exclusion
    - 100% clean, reversible Uninstall / RestoreExplorer
#>
param(
    [Parameter(Mandatory)]
    [Alias("A")]
    [ValidateSet("Install", "Uninstall", "RestoreExplorer", "StopRunning")]
    [string]$Action,

    [Alias("I")]
    [string]$InstallDir = (Split-Path $PSScriptRoot -Parent),
    [Alias("D")]
    [string]$UserDomain = "",
    [Alias("U")]
    [string]$LogonUser = "",
    [Alias("L")]
    [string]$LocalAppData = "",
    [Alias("R")]
    [string]$AppData = "",
    [Alias("F")]
    [string]$Flags = "",
    [int]$EnableZeroExplorer = 1,
    [int]$ReplaceDefaultTools = 1,
    [int]$EnableNtfsSearch = 1,
    [int]$ApplyPresets = 1,
    [int]$OverwritePresets = 0,
    [int]$AddDefenderExclusion = 1,
    [int]$EnableUniKey = 1,
    [int]$RemoveOneDrive = 0,
    [switch]$SkipLiveHandoff
)

if ($Flags -match '^[01]{6,8}$') {
    $EnableZeroExplorer   = [int]([string]$Flags[0])
    $ReplaceDefaultTools  = [int]([string]$Flags[1])
    $EnableNtfsSearch     = [int]([string]$Flags[2])
    $ApplyPresets         = [int]([string]$Flags[3])
    $OverwritePresets     = [int]([string]$Flags[4])
    $AddDefenderExclusion = [int]([string]$Flags[5])
    if ($Flags.Length -ge 7) {
        $EnableUniKey = [int]([string]$Flags[6])
    }
    if ($Flags.Length -ge 8) {
        $RemoveOneDrive = [int]([string]$Flags[7])
    }
}

$ErrorActionPreference = 'Continue'
function Normalize-DirPath {
    param([string]$Path)
    if ([string]::IsNullOrWhiteSpace($Path)) { return "" }
    try { return [System.IO.Path]::GetFullPath($Path).TrimEnd('\') } catch { return $Path.TrimEnd('\', '.') }
}
$InstallDir = Normalize-DirPath $InstallDir
$LocalAppData = Normalize-DirPath $LocalAppData
$AppData = Normalize-DirPath $AppData

$logDir = Join-Path $env:ProgramData "WinRustSmooth"
New-Item -ItemType Directory -Force -Path $logDir -ErrorAction SilentlyContinue | Out-Null
$logFile = Join-Path $logDir "setup.log"

function Write-Log {
    param([string]$Message)
    $ts = (Get-Date).ToString("yyyy-MM-dd HH:mm:ss")
    $line = "[$ts] [$Action] $Message"
    Write-Output $line
    Add-Content -Path $logFile -Value $line -Encoding UTF8 -ErrorAction SilentlyContinue
}

function Resolve-TargetUser {
    $dom = $UserDomain
    $usr = $LogonUser

    if ([string]::IsNullOrWhiteSpace($usr) -or $usr -match '^(SYSTEM|LOCAL SERVICE|NETWORK SERVICE)$' -or $usr.EndsWith('$')) {
        # Fallback: inspect interactive session owner (explorer, rs-shell, or sihost)
        foreach ($procName in @("rs-shell", "explorer", "sihost")) {
            $p = Get-CimInstance Win32_Process -Filter "Name='$procName.exe'" -ErrorAction SilentlyContinue | Select-Object -First 1
            if ($p) {
                $owner = Invoke-CimMethod -InputObject $p -MethodName GetOwner -ErrorAction SilentlyContinue
                if ($owner -and $owner.User -and $owner.User -notmatch '^(SYSTEM|LOCAL SERVICE|NETWORK SERVICE)$') {
                    $usr = $owner.User
                    $dom = $owner.Domain
                    break
                }
            }
        }
    }

    if ([string]::IsNullOrWhiteSpace($usr)) {
        $usr = $env:USERNAME
        $dom = $env:USERDOMAIN
    }

    $accountName = if ([string]::IsNullOrWhiteSpace($dom)) { $usr } else { "$dom\$usr" }
    $sid = $null
    try {
        $sid = ([System.Security.Principal.NTAccount]$accountName).Translate([System.Security.Principal.SecurityIdentifier]).Value
    } catch {
        try {
            $sid = ([System.Security.Principal.NTAccount]$usr).Translate([System.Security.Principal.SecurityIdentifier]).Value
        } catch {
            Write-Log "WARN: Could not resolve SID for '$accountName': $_"
        }
    }

    $profileDir = ""
    if ($sid) {
        $profKey = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$sid"
        $profileDir = (Get-ItemProperty -Path $profKey -Name ProfileImagePath -ErrorAction SilentlyContinue).ProfileImagePath
    }
    if ([string]::IsNullOrWhiteSpace($profileDir) -and -not [string]::IsNullOrWhiteSpace($LocalAppData)) {
        $profileDir = Split-Path (Split-Path $LocalAppData -Parent) -Parent
    }
    $localDir = if (-not [string]::IsNullOrWhiteSpace($LocalAppData)) { $LocalAppData } elseif ($profileDir) { Join-Path $profileDir "AppData\Local" } else { "" }
    $roamingDir = if (-not [string]::IsNullOrWhiteSpace($AppData)) { $AppData } elseif ($profileDir) { Join-Path $profileDir "AppData\Roaming" } else { "" }

    return [PSCustomObject]@{
        Domain       = $dom
        User         = $usr
        Account      = $accountName
        Sid          = $sid
        ProfileDir   = $profileDir
        LocalAppData = $localDir
        AppData      = $roamingDir
        HkuRoot      = if ($sid) { "Registry::HKEY_USERS\$sid" } else { $null }
    }
}

function Grant-UserModify {
    param([string]$Path, [string]$Sid)
    if (-not $Sid -or -not (Test-Path -LiteralPath $Path)) { return }
    try {
        $acl = Get-Acl -LiteralPath $Path
        $id = New-Object System.Security.Principal.SecurityIdentifier($Sid)
        $rule = New-Object System.Security.AccessControl.FileSystemAccessRule(
            $id,
            [System.Security.AccessControl.FileSystemRights]::Modify,
            ([System.Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [System.Security.AccessControl.InheritanceFlags]::ObjectInherit),
            [System.Security.AccessControl.PropagationFlags]::None,
            [System.Security.AccessControl.AccessControlType]::Allow
        )
        $acl.AddAccessRule($rule)
        Set-Acl -LiteralPath $Path -AclObject $acl
    } catch {
        Write-Log "WARN: Grant-UserModify failed on $Path : $_"
    }
}

function Notify-ShellAssocChanged {
    try {
        Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class WinRustShellNotify {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
"@ -ErrorAction SilentlyContinue
        [WinRustShellNotify]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
    } catch {
        Write-Log "WARN: SHChangeNotify failed: $_"
    }
}

function Run-AsInteractiveUserOnce {
    param(
        [string]$Account,
        [string]$Execute,
        [string]$Arguments = "",
        [string]$WorkingDirectory = ""
    )
    if ([string]::IsNullOrWhiteSpace($Account)) { return }
    $taskName = "WinRustSmoothRunOnce_" + ([guid]::NewGuid().ToString("N").Substring(0, 8))
    try {
        $principal = New-ScheduledTaskPrincipal -UserId $Account -LogonType Interactive -RunLevel Limited
        $actionParams = @{ Execute = $Execute }
        if (-not [string]::IsNullOrWhiteSpace($Arguments)) { $actionParams.Argument = $Arguments }
        if (-not [string]::IsNullOrWhiteSpace($WorkingDirectory)) { $actionParams.WorkingDirectory = $WorkingDirectory }
        $action = New-ScheduledTaskAction @actionParams
        $settings = New-ScheduledTaskSettingsSet `
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
            -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -StartWhenAvailable
        Register-ScheduledTask -TaskName $taskName -Action $action -Principal $principal -Settings $settings -Force | Out-Null
        Start-ScheduledTask -TaskName $taskName
        Start-Sleep -Milliseconds 1500
    } catch {
        Write-Log "WARN: Run-AsInteractiveUserOnce($Execute) failed: $_"
    } finally {
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false -ErrorAction SilentlyContinue
    }
}

function Restore-WindowsExplorerShell {
    param([string]$Account)
    if ([string]::IsNullOrWhiteSpace($Account)) { return }

    # Critical: kill any stale/folder-only explorer.exe first. If any explorer.exe exists without a taskbar,
    # launching explorer.exe only opens a folder window instead of initializing the Desktop & Taskbar shell.
    Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
    $stopDeadline = (Get-Date).AddSeconds(3)
    while ((Get-Date) -lt $stopDeadline -and (Get-Process -Name explorer -ErrorAction SilentlyContinue)) {
        Start-Sleep -Milliseconds 150
    }
    Start-Sleep -Milliseconds 300

    # Launch explorer.exe inside the interactive user's Session 1 desktop, unhide taskbars & broadcast shell refresh.
    $restoreCmd = @'
Add-Type -TypeDefinition '
using System;
using System.Runtime.InteropServices;
public static class WinRustRestoreDesktop {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern bool SystemParametersInfoW(uint uiAction, uint uiParam, IntPtr pvParam, uint fWinIni);
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int wEventId, uint uFlags, IntPtr dwItem1, IntPtr dwItem2);
}
' -ErrorAction SilentlyContinue
# Reset desktop workarea (clears Smooth topbar margin) before launching Explorer
[WinRustRestoreDesktop]::SystemParametersInfoW(0x002F, 0, [IntPtr]::Zero, 0x0002) | Out-Null
Start-Process -FilePath "$env:SystemRoot\explorer.exe"
$dl = (Get-Date).AddSeconds(8)
while ((Get-Date) -lt $dl) {
    $tray = [WinRustRestoreDesktop]::FindWindow("Shell_TrayWnd", $null)
    if ($tray -ne [IntPtr]::Zero) {
        [WinRustRestoreDesktop]::ShowWindow($tray, 5) | Out-Null
        $sec = [WinRustRestoreDesktop]::FindWindow("Shell_SecondaryTrayWnd", $null)
        if ($sec -ne [IntPtr]::Zero) { [WinRustRestoreDesktop]::ShowWindow($sec, 5) | Out-Null }
        [WinRustRestoreDesktop]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
        break
    }
    Start-Sleep -Milliseconds 250
}
'@
    $encoded = [Convert]::ToBase64String([System.Text.Encoding]::Unicode.GetBytes($restoreCmd))
    Run-AsInteractiveUserOnce `
        -Account $Account `
        -Execute "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" `
        -Arguments "-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -EncodedCommand $encoded"

    # Wait up to 4s for explorer.exe to come up; if still missing, fall back to direct launch
    $upDeadline = (Get-Date).AddSeconds(4)
    $expProc = $null
    while ((Get-Date) -lt $upDeadline) {
        $expProc = Get-Process -Name explorer -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($expProc) { break }
        Start-Sleep -Milliseconds 250
    }
    if (-not $expProc) {
        Run-AsInteractiveUserOnce -Account $Account -Execute "$env:SystemRoot\explorer.exe"
        Start-Sleep -Milliseconds 800
        $expProc = Get-Process -Name explorer -ErrorAction SilentlyContinue | Select-Object -First 1
    }
    if ($expProc) {
        Write-Log "Restarted Windows Explorer shell cleanly for $Account (PID=$($expProc.Id))."
    } else {
        Write-Log "WARN: Explorer did not report running immediately; Winlogon\Shell is restored to explorer.exe."
    }
}

function Stop-SuiteProcesses {
    param([switch]$ShellOnly)
    # Give Smooth a brief chance to close gracefully so it restores workarea & taskbar state before force-stop
    foreach ($sp in (Get-Process -Name smooth -ErrorAction SilentlyContinue)) {
        try { $null = $sp.CloseMainWindow() } catch {}
    }
    Start-Sleep -Milliseconds 350

    $names = if ($ShellOnly) {
        @("rs-shell", "smooth-keyhook", "smooth", "rust-explorer", "ShellAppRuntime")
    } else {
        @("rs-shell", "smooth-keyhook", "smooth", "rust-explorer", "rtaskmgr-win32", "wintools",
          "photoview", "rust-settings", "rust-shortcuts", "rs-launcher", "rs-wallpaper",
          "wiztree", "debloat", "rs-du", "rs", "rs-unikey", "rs-snip", "ShellAppRuntime")
    }
    foreach ($n in $names) {
        Stop-Process -Name $n -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Milliseconds 400
}

function Set-RegNoneValue {
    param([string]$RegKeyPath, [string]$ValueName)
    # PowerShell New-ItemProperty cannot create REG_NONE directly; reg.exe /t REG_NONE is exact.
    & reg.exe add $RegKeyPath /v $ValueName /t REG_NONE /f | Out-Null
}

function Register-DefaultFileApps {
    param([string]$Dir)
    $wtExe = Join-Path $Dir "wintools.exe"
    $pvExe = Join-Path $Dir "photoview.exe"

    # 1. WinRust Notepad & WinRust Player (wintools.exe)
    if (Test-Path -LiteralPath $wtExe) {
        $wtTypes = @(
            @{ Prog = "WinRustText";  App = "WinRust Notepad"; Tool = "notepad"; Desc = "Text file";  IconId = 0;  Exts = @("txt","log","ini","cfg","md","env") },
            @{ Prog = "WinRustMedia"; App = "WinRust Player";  Tool = "player";  Desc = "Media file"; IconId = -7; Exts = @("mp3","wav","wma","m4a","aac","flac","ogg","opus","mp4","m4v","mkv","avi","wmv","mov","webm","3gp") }
        )
        foreach ($t in $wtTypes) {
            $icon = "`"$wtExe`",$($t.IconId)"
            $progKey = "HKLM:\SOFTWARE\Classes\$($t.Prog)"
            New-Item -Path "$progKey\DefaultIcon", "$progKey\Application", "$progKey\shell\open\command" -Force | Out-Null
            Set-ItemProperty -Path $progKey -Name "(default)" -Value $t.Desc
            Set-ItemProperty -Path $progKey -Name "FriendlyTypeName" -Value $t.Desc
            Set-ItemProperty -Path "$progKey\DefaultIcon" -Name "(default)" -Value $icon
            Set-ItemProperty -Path "$progKey\Application" -Name "ApplicationName" -Value $t.App
            Set-ItemProperty -Path "$progKey\Application" -Name "ApplicationDescription" -Value $t.Desc
            Set-ItemProperty -Path "$progKey\Application" -Name "ApplicationIcon" -Value $icon
            Set-ItemProperty -Path "$progKey\shell\open\command" -Name "(default)" -Value "`"$wtExe`" $($t.Tool) `"%1`""

            $capsRel = "SOFTWARE\WinRust\wintools\$($t.Tool)\Capabilities"
            $capsKey = "HKLM:\$capsRel"
            New-Item -Path "$capsKey\FileAssociations" -Force | Out-Null
            Set-ItemProperty -Path $capsKey -Name "ApplicationName" -Value $t.App
            Set-ItemProperty -Path $capsKey -Name "ApplicationDescription" -Value $t.Desc
            Set-ItemProperty -Path $capsKey -Name "ApplicationIcon" -Value $icon
            foreach ($e in $t.Exts) {
                Set-ItemProperty -Path "$capsKey\FileAssociations" -Name ".$e" -Value $t.Prog
                Set-RegNoneValue -RegKeyPath "HKLM\SOFTWARE\Classes\.$e\OpenWithProgids" -ValueName $t.Prog
            }
            Set-ItemProperty -Path "HKLM:\SOFTWARE\RegisteredApplications" -Name $t.App -Value $capsRel
        }
        Write-Log "Registered WinRust Notepad & WinRust Player file associations."
    }

    # 2. WinRust Photo Viewer (photoview.exe)
    if (Test-Path -LiteralPath $pvExe) {
        $pvProg = "WinRustPhoto"
        $pvApp = "WinRust Photo Viewer"
        $pvExts = @("jpg","jpeg","jfif","png","bmp","gif","tif","tiff","webp","heic","avif")
        $pvIcon = "`"$pvExe`",0"
        $pvCmd = "`"$pvExe`" `"%1`""

        $progKey = "HKLM:\SOFTWARE\Classes\$pvProg"
        New-Item -Path "$progKey\DefaultIcon", "$progKey\Application", "$progKey\shell\open\command" -Force | Out-Null
        Set-ItemProperty -Path $progKey -Name "(default)" -Value "Picture"
        Set-ItemProperty -Path $progKey -Name "FriendlyTypeName" -Value "Picture"
        Set-ItemProperty -Path "$progKey\DefaultIcon" -Name "(default)" -Value $pvIcon
        Set-ItemProperty -Path "$progKey\Application" -Name "ApplicationName" -Value $pvApp
        Set-ItemProperty -Path "$progKey\Application" -Name "ApplicationDescription" -Value "Fast picture viewer"
        Set-ItemProperty -Path "$progKey\Application" -Name "ApplicationIcon" -Value $pvIcon
        Set-ItemProperty -Path "$progKey\shell\open\command" -Name "(default)" -Value $pvCmd

        $appKey = "HKLM:\SOFTWARE\Classes\Applications\photoview.exe"
        New-Item -Path "$appKey\DefaultIcon", "$appKey\shell\open\command", "$appKey\SupportedTypes" -Force | Out-Null
        Set-ItemProperty -Path $appKey -Name "FriendlyAppName" -Value $pvApp
        Set-ItemProperty -Path "$appKey\DefaultIcon" -Name "(default)" -Value $pvIcon
        Set-ItemProperty -Path "$appKey\shell\open\command" -Name "(default)" -Value $pvCmd

        $capsRel = "SOFTWARE\WinRust\PhotoView\Capabilities"
        $capsKey = "HKLM:\$capsRel"
        New-Item -Path "$capsKey\FileAssociations" -Force | Out-Null
        Set-ItemProperty -Path $capsKey -Name "ApplicationName" -Value $pvApp
        Set-ItemProperty -Path $capsKey -Name "ApplicationDescription" -Value "Fast picture viewer"
        Set-ItemProperty -Path $capsKey -Name "ApplicationIcon" -Value $pvIcon

        foreach ($e in $pvExts) {
            Set-ItemProperty -Path "$appKey\SupportedTypes" -Name ".$e" -Value ""
            Set-ItemProperty -Path "$capsKey\FileAssociations" -Name ".$e" -Value $pvProg
            Set-RegNoneValue -RegKeyPath "HKLM\SOFTWARE\Classes\.$e\OpenWithProgids" -ValueName $pvProg
        }
        Set-ItemProperty -Path "HKLM:\SOFTWARE\RegisteredApplications" -Name $pvApp -Value $capsRel
        Write-Log "Registered WinRust Photo Viewer file associations."
    }

    Notify-ShellAssocChanged
}

function Unregister-DefaultFileApps {
    $allExts = @("txt","log","ini","cfg","md","env","mp3","wav","wma","m4a","aac","flac","ogg","opus","mp4","m4v","mkv","avi","wmv","mov","webm","3gp","jpg","jpeg","jfif","png","bmp","gif","tif","tiff","webp","heic","avif")
    foreach ($e in $allExts) {
        $owp = "HKLM:\SOFTWARE\Classes\.$e\OpenWithProgids"
        if (Test-Path $owp) {
            foreach ($p in @("WinRustText", "WinRustMedia", "WinRustPhoto")) {
                Remove-ItemProperty -Path $owp -Name $p -ErrorAction SilentlyContinue
            }
        }
    }
    foreach ($a in @("WinRust Notepad", "WinRust Player", "WinRust Photo Viewer")) {
        Remove-ItemProperty -Path "HKLM:\SOFTWARE\RegisteredApplications" -Name $a -ErrorAction SilentlyContinue
    }
    foreach ($k in @(
        "HKLM:\SOFTWARE\Classes\WinRustText",
        "HKLM:\SOFTWARE\Classes\WinRustMedia",
        "HKLM:\SOFTWARE\Classes\WinRustPhoto",
        "HKLM:\SOFTWARE\Classes\Applications\photoview.exe",
        "HKLM:\SOFTWARE\WinRust\wintools",
        "HKLM:\SOFTWARE\WinRust\PhotoView"
    )) {
        if (Test-Path $k) { Remove-Item -Path $k -Recurse -Force -ErrorAction SilentlyContinue }
    }
    Notify-ShellAssocChanged
    Write-Log "Removed WinRust file association registrations."
}

# --- MAIN DISPATCH ---
Write-Log "Started (InstallDir=$InstallDir, Domain=$UserDomain, User=$LogonUser, ZeroExp=$EnableZeroExplorer, Tools=$ReplaceDefaultTools, NTFS=$EnableNtfsSearch, Presets=$ApplyPresets, Def=$AddDefenderExclusion)"

if ($Action -eq "StopRunning") {
    Stop-SuiteProcesses
    Write-Log "Stopped running WinRustSmooth processes."
    exit 0
}

$target = Resolve-TargetUser
Write-Log "Resolved target user: Account=$($target.Account), SID=$($target.Sid), LocalAppData=$($target.LocalAppData), AppData=$($target.AppData)"

$backupDir = Join-Path $InstallDir "backup"
$iniBootKey = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\IniFileMapping\system.ini\boot"
$hklmWinlogon = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"
$ifeoRoot = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options"
$wtIfeoTargets = @("notepad.exe", "calc.exe", "regedit.exe", "mmc.exe", "wmplayer.exe")

# ==============================================================================
# UNINSTALL / RESTORE EXPLORER
# ==============================================================================
if ($Action -eq "Uninstall" -or $Action -eq "RestoreExplorer") {
    $isFullUninstall = ($Action -eq "Uninstall")

    # 1. Unregister scheduled tasks FIRST so Task Scheduler cannot auto-restart processes while stopping/removing files
    Unregister-ScheduledTask -TaskName "SmoothKeyHook" -Confirm:$false -ErrorAction SilentlyContinue
    if ($isFullUninstall) {
        Unregister-ScheduledTask -TaskName "WinRustUniKey" -Confirm:$false -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName "SmoothAgyLimits" -Confirm:$false -ErrorAction SilentlyContinue
        Enable-ScheduledTask -TaskName "VietKeysStartup" -ErrorAction SilentlyContinue | Out-Null
    }

    Stop-SuiteProcesses -ShellOnly:(-not $isFullUninstall)

    # 2. Restore Winlogon Shell (both HKU & HKLM), IniFileMapping, AutoRestartShell
    if ($target.HkuRoot -and (Test-Path $target.HkuRoot)) {
        $uWinlogon = Join-Path $target.HkuRoot "Software\Microsoft\Windows NT\CurrentVersion\Winlogon"
        $curShell = (Get-ItemProperty -Path $uWinlogon -Name "Shell" -ErrorAction SilentlyContinue).Shell
        if ($curShell -and $curShell -match 'rs-shell\.exe') {
            Remove-ItemProperty -Path $uWinlogon -Name "Shell" -ErrorAction SilentlyContinue
            Write-Log "Removed HKU Winlogon\Shell ($curShell)."
        }
        $uRsShell = Join-Path $target.HkuRoot "Software\rs-shell"
        Remove-ItemProperty -Path $uRsShell -Name "ReplaceExplorer" -ErrorAction SilentlyContinue
    }

    $curHklmShell = (Get-ItemProperty -Path $hklmWinlogon -Name "Shell" -ErrorAction SilentlyContinue).Shell
    if ([string]::IsNullOrWhiteSpace($curHklmShell) -or $curHklmShell -match 'rs-shell\.exe') {
        Set-ItemProperty -Path $hklmWinlogon -Name "Shell" -Value "explorer.exe" -Type String -ErrorAction SilentlyContinue
    }

    $origIni = "SYS:Microsoft\Windows NT\CurrentVersion\Winlogon"
    $iniBak = Join-Path $backupDir "IniFileMapping-Boot-Shell.txt"
    if (Test-Path -LiteralPath $iniBak) {
        $v = (Get-Content -LiteralPath $iniBak -Raw -ErrorAction SilentlyContinue).Trim()
        if ($v) { $origIni = $v }
    }
    Set-ItemProperty -Path $iniBootKey -Name "Shell" -Value $origIni -Type String -ErrorAction SilentlyContinue

    $origAuto = 1
    $autoBak = Join-Path $backupDir "AutoRestartShell.txt"
    if (Test-Path -LiteralPath $autoBak) {
        $parsed = 1
        if ([int]::TryParse((Get-Content -LiteralPath $autoBak -Raw -ErrorAction SilentlyContinue).Trim(), [ref]$parsed)) { $origAuto = $parsed }
    }
    Set-ItemProperty -Path $hklmWinlogon -Name "AutoRestartShell" -Value $origAuto -Type DWord -ErrorAction SilentlyContinue
    Write-Log "Restored IniFileMapping\Shell='$origIni', HKLM\Shell='explorer.exe', and AutoRestartShell=$origAuto."

    if ($isFullUninstall) {
        # 3. Uninstall NTFS search service
        $rsExe = Join-Path $InstallDir "rs.exe"
        if (Test-Path -LiteralPath $rsExe) {
            try { & $rsExe --uninstall | Out-Null; Write-Log "Uninstalled rs.exe NTFS search service." } catch { Write-Log "WARN: rs.exe --uninstall: $_" }
        }

        # 4. Revert IFEO redirects (taskmgr + wintools)
        $tmKey = Join-Path $ifeoRoot "taskmgr.exe"
        $tmDbg = (Get-ItemProperty -Path $tmKey -Name "Debugger" -ErrorAction SilentlyContinue).Debugger
        if ($tmDbg -and $tmDbg -match 'rtaskmgr-win32\.exe') {
            Remove-ItemProperty -Path $tmKey -Name "Debugger" -ErrorAction SilentlyContinue
            Write-Log "Restored default Task Manager (taskmgr.exe)."
        }

        foreach ($t in $wtIfeoTargets) {
            $k = Join-Path $ifeoRoot $t
            if (Test-Path $k) {
                $cur = (Get-ItemProperty -Path $k -Name "Debugger" -ErrorAction SilentlyContinue).Debugger
                if ($cur -and $cur -match 'wintools\.exe') {
                    Remove-ItemProperty -Path $k -Name "Debugger" -ErrorAction SilentlyContinue
                    Write-Log "Restored default Windows tool: $t"
                }
                $savedFilter = (Get-ItemProperty -Path $k -Name "WinRustUseFilter" -ErrorAction SilentlyContinue).WinRustUseFilter
                if ($savedFilter -eq 1) {
                    Set-ItemProperty -Path $k -Name "UseFilter" -Value 1 -Type DWord -ErrorAction SilentlyContinue
                    Remove-ItemProperty -Path $k -Name "WinRustUseFilter" -ErrorAction SilentlyContinue
                    Write-Log "Restored UseFilter=1 for $t"
                }
            }
        }

        # 5. Remove RegisteredApplications / ProgIDs
        Unregister-DefaultFileApps

        # 6. Restore HKU Directory/Folder/Drive bindings
        if ($target.HkuRoot -and (Test-Path $target.HkuRoot)) {
            foreach ($cls in @("Directory", "Folder", "Drive")) {
                $regPath = Join-Path $target.HkuRoot "Software\Classes\$cls\shell\open"
                $cmdVal = (Get-ItemProperty -Path "$regPath\command" -Name "(default)" -ErrorAction SilentlyContinue).'(default)'
                $bakReg = Join-Path $backupDir "hku-$cls-open.reg"
                if (Test-Path -LiteralPath $bakReg) {
                    if (Test-Path $regPath) { Remove-Item -Path $regPath -Recurse -Force -ErrorAction SilentlyContinue }
                    & reg.exe import $bakReg | Out-Null
                    Write-Log "Restored $cls binding from backup."
                } elseif ($cmdVal -and $cmdVal -match 'rust-explorer\.exe') {
                    Remove-Item -Path $regPath -Recurse -Force -ErrorAction SilentlyContinue
                    Write-Log "Removed rust-explorer binding for $cls."
                }
            }
        }

        # 7. Remove Defender exclusion
        Remove-MpPreference -ExclusionPath $InstallDir -ErrorAction SilentlyContinue
        Write-Log "Removed Defender exclusion for $InstallDir."
    }

    # 8. Bring Windows Explorer desktop & taskbar shell back immediately under normal user token
    if (-not $SkipLiveHandoff -and $target.Account) {
        Restore-WindowsExplorerShell -Account $target.Account
    }

    Write-Log "Completed $Action cleanly."
    exit 0
}

# ==============================================================================
# INSTALL
# ==============================================================================
New-Item -ItemType Directory -Force -Path $backupDir | Out-Null

# 0. Stop any legacy processes (e.g. from %LOCALAPPDATA%\Smooth) and clean stale per-user Start Menu duplicates
Stop-SuiteProcesses -ShellOnly
if ($target.AppData) {
    $legacyStartMenu = Join-Path $target.AppData "Microsoft\Windows\Start Menu\Programs\WinRustSmooth"
    if (Test-Path -LiteralPath $legacyStartMenu) {
        Remove-Item -LiteralPath $legacyStartMenu -Recurse -Force -ErrorAction SilentlyContinue
        Write-Log "Cleaned stale per-user Start Menu shortcuts: $legacyStartMenu"
    }
}

# 1. Seed approved Smooth & WinRust presets
if ($ApplyPresets -eq 1 -and $target.LocalAppData -and $target.AppData) {
    $presetsDir = Join-Path $InstallDir "presets"
    $smoothDst = Join-Path $target.LocalAppData "Smooth"
    $wrDst = Join-Path $target.AppData "WinRust"
    New-Item -ItemType Directory -Force -Path $smoothDst, $wrDst | Out-Null

    $smoothPresetDir = Join-Path $presetsDir "smooth"
    if (Test-Path -LiteralPath $smoothPresetDir) {
        foreach ($f in @("config.toml", "update-agy-limits.ps1", "run-agy-limits.vbs")) {
            $src = Join-Path $smoothPresetDir $f
            $dst = Join-Path $smoothDst $f
            if (-not (Test-Path -LiteralPath $src)) { continue }
            $shouldWrite = (-not (Test-Path -LiteralPath $dst)) -or ($OverwritePresets -eq 1)
            if ($shouldWrite) {
                if (Test-Path -LiteralPath $dst) {
                    Copy-Item -LiteralPath $dst -Destination "$dst.bak" -Force -ErrorAction SilentlyContinue
                }
                $txt = (Get-Content -LiteralPath $src -Raw -Encoding UTF8).Replace("__LOCALAPPDATA__", $target.LocalAppData)
                [System.IO.File]::WriteAllText($dst, $txt, [System.Text.UTF8Encoding]::new($false))
                Write-Log "Seeded Smooth preset: $dst"
            } else {
                Write-Log "Preserved existing Smooth config: $dst"
            }
        }
    }

    $wrPresetDir = Join-Path $presetsDir "winrust-roaming"
    if (Test-Path -LiteralPath $wrPresetDir) {
        foreach ($item in (Get-ChildItem -LiteralPath $wrPresetDir -File)) {
            $dst = Join-Path $wrDst $item.Name
            $shouldWrite = (-not (Test-Path -LiteralPath $dst)) -or ($OverwritePresets -eq 1)
            if ($shouldWrite) {
                if (Test-Path -LiteralPath $dst) {
                    Copy-Item -LiteralPath $dst -Destination "$dst.bak" -Force -ErrorAction SilentlyContinue
                }
                $txt = Get-Content -LiteralPath $item.FullName -Raw -Encoding UTF8
                if ($null -eq $txt) { $txt = "" }
                if ($target.ProfileDir) {
                    $txt = $txt.Replace("__USERPROFILE__", $target.ProfileDir)
                }
                [System.IO.File]::WriteAllText($dst, $txt, [System.Text.UTF8Encoding]::new($false))
                Write-Log "Seeded WinRust preset: $dst"
            } else {
                Write-Log "Preserved existing WinRust config: $dst"
            }
        }
    }

    Grant-UserModify -Path $smoothDst -Sid $target.Sid
    Grant-UserModify -Path $wrDst -Sid $target.Sid
}

# 2. Windows Defender exclusion
if ($AddDefenderExclusion -eq 1) {
    try {
        Add-MpPreference -ExclusionPath $InstallDir -ErrorAction Stop
        Write-Log "Added Windows Defender exclusion: $InstallDir"
    } catch {
        Write-Log "WARN: Add-MpPreference failed (may be managed by policy): $_"
    }
}

# 3. Replace ALL default Windows tools
if ($ReplaceDefaultTools -eq 1) {
    # 3a. File Explorer (Directory, Folder, Drive) -> rust-explorer.exe
    $rxExe = Join-Path $InstallDir "rust-explorer.exe"
    if ((Test-Path -LiteralPath $rxExe) -and $target.HkuRoot -and (Test-Path $target.HkuRoot)) {
        foreach ($cls in @("Directory", "Folder", "Drive")) {
            $openPath = Join-Path $target.HkuRoot "Software\Classes\$cls\shell\open"
            $cmdPath = Join-Path $openPath "command"
            $bakReg = Join-Path $backupDir "hku-$cls-open.reg"
            if (-not (Test-Path -LiteralPath $bakReg) -and (Test-Path $openPath)) {
                $existingCmd = (Get-ItemProperty -Path $cmdPath -Name "(default)" -ErrorAction SilentlyContinue).'(default)'
                if (-not ($existingCmd -and $existingCmd -match 'rust-explorer\.exe')) {
                    & reg.exe export "HKU\$($target.Sid)\Software\Classes\$cls\shell\open" $bakReg /y | Out-Null
                }
            }
            New-Item -Path $cmdPath -Force | Out-Null
            Set-ItemProperty -Path $cmdPath -Name "(default)" -Value "`"$rxExe`" `"%1`""
            Set-ItemProperty -Path $cmdPath -Name "DelegateExecute" -Value ""
        }
        Write-Log "Bound Directory, Folder, Drive -> $rxExe"
    }

    # 3b. Task Manager -> rtaskmgr-win32.exe
    $tmExe = Join-Path $InstallDir "rtaskmgr-win32.exe"
    if (Test-Path -LiteralPath $tmExe) {
        $tmKey = Join-Path $ifeoRoot "taskmgr.exe"
        New-Item -Path $tmKey -Force | Out-Null
        Set-ItemProperty -Path $tmKey -Name "Debugger" -Value "`"$tmExe`""
        Write-Log "Redirected taskmgr.exe -> $tmExe"
    }

    # 3c. WinTools (notepad, calc, regedit, mmc, wmplayer) -> wintools.exe
    $wtExe = Join-Path $InstallDir "wintools.exe"
    if (Test-Path -LiteralPath $wtExe) {
        foreach ($t in $wtIfeoTargets) {
            $k = Join-Path $ifeoRoot $t
            New-Item -Path $k -Force | Out-Null
            # Windows 11 Store Notepad sets UseFilter=1 which bypasses IFEO Debugger
            $uf = (Get-ItemProperty -Path $k -Name "UseFilter" -ErrorAction SilentlyContinue).UseFilter
            if ($uf -eq 1) {
                Set-ItemProperty -Path $k -Name "WinRustUseFilter" -Value 1 -Type DWord
                Set-ItemProperty -Path $k -Name "UseFilter" -Value 0 -Type DWord
            }
            Set-ItemProperty -Path $k -Name "Debugger" -Value "`"$wtExe`""
        }
        Write-Log "Redirected notepad, calc, regedit, mmc, wmplayer -> $wtExe"
    }

    # 3d. File associations & RegisteredApplications (WinRust Notepad, Player, Photo Viewer)
    Register-DefaultFileApps -Dir $InstallDir
}

# 4. NTFS Instant Search Service (rs.exe)
if ($EnableNtfsSearch -eq 1) {
    $rsExe = Join-Path $InstallDir "rs.exe"
    if (Test-Path -LiteralPath $rsExe) {
        try {
            & $rsExe --install | Out-Null
            Write-Log "Installed WinRust NTFS MFT search service (rs.exe)."
        } catch {
            Write-Log "WARN: rs.exe --install failed: $_"
        }
    }
}

# 4b. WinRust UniKey (native Rust Vietnamese IME at Highest privilege -> works in normal & Admin windows)
if ($EnableUniKey -eq 1 -and $target.Account) {
    $unikeyExe = Join-Path $InstallDir "rs-unikey.exe"
    if (Test-Path -LiteralPath $unikeyExe) {
        # Avoid double Vietnamese IME hook collision with VietKeys
        Disable-ScheduledTask -TaskName "VietKeysStartup" -ErrorAction SilentlyContinue | Out-Null
        Stop-Process -Name "VietKeys", "rs-unikey" -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 200

        $ukPrincipal = New-ScheduledTaskPrincipal -UserId $target.Account -LogonType Interactive -RunLevel Highest
        $ukAction = New-ScheduledTaskAction -Execute $unikeyExe -WorkingDirectory $InstallDir
        $ukTrigger = New-ScheduledTaskTrigger -AtLogOn -User $target.Account
        $ukSettings = New-ScheduledTaskSettingsSet `
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
            -ExecutionTimeLimit (New-TimeSpan -Seconds 0) `
            -MultipleInstances IgnoreNew -Priority 5 -StartWhenAvailable `
            -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
        Register-ScheduledTask -TaskName "WinRustUniKey" `
            -Action $ukAction -Trigger $ukTrigger -Principal $ukPrincipal -Settings $ukSettings `
            -Description "WinRust UniKey native Rust Vietnamese IME (Telex/VNI, works over Admin windows)" -Force | Out-Null
        Write-Log "Registered WinRustUniKey scheduled task (Highest)."
        if (-not $SkipLiveHandoff) {
            Start-ScheduledTask -TaskName "WinRustUniKey" -ErrorAction SilentlyContinue
            Write-Log "Started WinRustUniKey."
        }
    }
} elseif ($target.Account -and -not (Get-ScheduledTask -TaskName "VietKeysStartup" -ErrorAction SilentlyContinue)) {
    # Fallback if user deselected WinRust UniKey: keep VietKeys at Limited privilege for Smooth compatibility
    $vkPkg = Get-AppxPackage -AllUsers -Name 'NguyenNamSK.VietKeys' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($vkPkg) {
        $vkExe = Join-Path $vkPkg.InstallLocation "VietKeys.exe"
        if (Test-Path -LiteralPath $vkExe) {
            $vkPrincipal = New-ScheduledTaskPrincipal -UserId $target.Account -LogonType Interactive -RunLevel Limited
            $vkAction = New-ScheduledTaskAction -Execute $vkExe -Argument "--tray" -WorkingDirectory $vkPkg.InstallLocation
            $vkTrigger = New-ScheduledTaskTrigger -AtLogOn -User $target.Account
            $vkSettings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -MultipleInstances IgnoreNew -Priority 5 -StartWhenAvailable
            Register-ScheduledTask -TaskName "VietKeysStartup" -Action $vkAction -Trigger $vkTrigger -Principal $vkPrincipal -Settings $vkSettings -Description "Launch VietKeys at normal privilege for Smooth compatibility" -Force | Out-Null
            Write-Log "Registered VietKeysStartup scheduled task (Limited)."
        }
    }
}

# 4c. Optional Microsoft OneDrive app removal (keeps user files in %USERPROFILE%\OneDrive untouched)
if ($RemoveOneDrive -eq 1) {
    Write-Log "Removing Microsoft OneDrive application (user-selected option)..."
    Stop-Process -Name "OneDrive" -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 300

    $odSetups = @(
        (Join-Path $env:SystemRoot "SysWOW64\OneDriveSetup.exe"),
        (Join-Path $env:SystemRoot "System32\OneDriveSetup.exe")
    )
    if ($target.LocalAppData) {
        $odLocal = Join-Path $target.LocalAppData "Microsoft\OneDrive"
        if (Test-Path -LiteralPath $odLocal) {
            $odSetups += Get-ChildItem -LiteralPath $odLocal -Filter "OneDriveSetup.exe" -Recurse -ErrorAction SilentlyContinue | Select-Object -ExpandProperty FullName
        }
    }
    foreach ($setup in ($odSetups | Select-Object -Unique)) {
        if (Test-Path -LiteralPath $setup) {
            try {
                Start-Process -FilePath $setup -ArgumentList "/uninstall" -WindowStyle Hidden -Wait -ErrorAction SilentlyContinue
                Write-Log "Ran OneDrive uninstaller: $setup"
            } catch {
                Write-Log "WARN: OneDrive uninstaller failed ($setup): $_"
            }
        }
    }
    # Disable OneDrive scheduled tasks, startup Run value, Explorer pin, and Start Menu shortcut
    Get-ScheduledTask -ErrorAction SilentlyContinue | Where-Object { $_.TaskName -like "OneDrive*" } | ForEach-Object {
        Disable-ScheduledTask -TaskName $_.TaskName -TaskPath $_.TaskPath -ErrorAction SilentlyContinue | Out-Null
    }
    if ($target.HkuRoot -and (Test-Path $target.HkuRoot)) {
        Remove-ItemProperty -Path (Join-Path $target.HkuRoot "Software\Microsoft\Windows\CurrentVersion\Run") -Name "OneDrive" -ErrorAction SilentlyContinue
        Remove-ItemProperty -Path (Join-Path $target.HkuRoot "Software\Microsoft\Windows\CurrentVersion\Run") -Name "OneDriveSetup" -ErrorAction SilentlyContinue
        $odClsid = Join-Path $target.HkuRoot "Software\Classes\CLSID\{018D5C66-4533-4307-9B53-224DE2ED1FE6}"
        New-Item -Path $odClsid -Force -ErrorAction SilentlyContinue | Out-Null
        Set-ItemProperty -Path $odClsid -Name "System.IsPinnedToNameSpaceTree" -Value 0 -Type DWord -ErrorAction SilentlyContinue
    }
    $odPolicy = "HKLM:\SOFTWARE\Policies\Microsoft\Windows\OneDrive"
    New-Item -Path $odPolicy -Force -ErrorAction SilentlyContinue | Out-Null
    Set-ItemProperty -Path $odPolicy -Name "DisableFileSyncNGSC" -Value 1 -Type DWord -ErrorAction SilentlyContinue
    foreach ($lnkDir in @("C:\ProgramData\Microsoft\Windows\Start Menu\Programs", $(if ($target.AppData) { Join-Path $target.AppData "Microsoft\Windows\Start Menu\Programs" }))) {
        if ($lnkDir -and (Test-Path -LiteralPath $lnkDir)) {
            Remove-Item -LiteralPath (Join-Path $lnkDir "OneDrive.lnk") -Force -ErrorAction SilentlyContinue
        }
    }
    Write-Log "Microsoft OneDrive app removed cleanly."
}

# 4d. Register & immediately run SmoothAgyLimits task if Antigravity CLI (agy.exe) is present
if ($target.Account -and $target.LocalAppData) {
    $agyExe = Join-Path $target.LocalAppData "agy\bin\agy.exe"
    if (-not (Test-Path -LiteralPath $agyExe)) {
        $agyCmd = Get-Command agy.exe -ErrorAction SilentlyContinue
        if ($agyCmd) { $agyExe = $agyCmd.Source }
    }
    $agyVbs = Join-Path $target.LocalAppData "Smooth\run-agy-limits.vbs"
    if ((Test-Path -LiteralPath $agyExe) -and (Test-Path -LiteralPath $agyVbs)) {
        $agyPrincipal = New-ScheduledTaskPrincipal -UserId $target.Account -LogonType Interactive -RunLevel Limited
        $agyAction = New-ScheduledTaskAction -Execute "wscript.exe" -Argument "//B //Nologo `"$agyVbs`"" -WorkingDirectory (Join-Path $target.LocalAppData "Smooth")
        $tLogon = New-ScheduledTaskTrigger -AtLogOn -User $target.Account
        $tRepeat = New-ScheduledTaskTrigger -Once -At (Get-Date).AddMinutes(1) -RepetitionInterval (New-TimeSpan -Minutes 5) -RepetitionDuration (New-TimeSpan -Days 3650)
        $agySettings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -MultipleInstances IgnoreNew -StartWhenAvailable
        Register-ScheduledTask -TaskName "SmoothAgyLimits" -Action $agyAction -Trigger @($tLogon, $tRepeat) -Principal $agyPrincipal -Settings $agySettings -Description "Refresh agy-limits.json every 5 minutes for Smooth AI rings" -Force | Out-Null
        if (-not $SkipLiveHandoff) {
            Start-ScheduledTask -TaskName "SmoothAgyLimits" -ErrorAction SilentlyContinue
        }
        Write-Log "Registered & triggered SmoothAgyLimits scheduled task (every 5 min)."
    }
}

# 5. Mode-2 Zero-Explorer Shell & Startup
if ($EnableZeroExplorer -eq 1) {
    $rsShellExe = Join-Path $InstallDir "rs-shell.exe"
    $hookExe = Join-Path $InstallDir "smooth-keyhook.exe"

    # Backup original IniFileMapping & AutoRestartShell (never overwrite existing backup)
    $iniBak = Join-Path $backupDir "IniFileMapping-Boot-Shell.txt"
    if (-not (Test-Path -LiteralPath $iniBak)) {
        $curIni = (Get-ItemProperty -Path $iniBootKey -Name "Shell" -ErrorAction SilentlyContinue).Shell
        if ($curIni -and $curIni -notmatch '^USR:') { Set-Content -LiteralPath $iniBak -Value $curIni }
    }
    Set-ItemProperty -Path $iniBootKey -Name "Shell" -Value "USR:Software\Microsoft\Windows NT\CurrentVersion\Winlogon" -Type String

    $autoBak = Join-Path $backupDir "AutoRestartShell.txt"
    if (-not (Test-Path -LiteralPath $autoBak)) {
        $curAuto = (Get-ItemProperty -Path $hklmWinlogon -Name "AutoRestartShell" -ErrorAction SilentlyContinue).AutoRestartShell
        if ($null -eq $curAuto -or $curAuto -eq 0) { $curAuto = 1 }
        Set-Content -LiteralPath $autoBak -Value $curAuto
    }
    Set-ItemProperty -Path $hklmWinlogon -Name "AutoRestartShell" -Value 0 -Type DWord

    if ($target.HkuRoot -and (Test-Path $target.HkuRoot)) {
        $uWinlogon = Join-Path $target.HkuRoot "Software\Microsoft\Windows NT\CurrentVersion\Winlogon"
        New-Item -Path $uWinlogon -Force | Out-Null
        Set-ItemProperty -Path $uWinlogon -Name "Shell" -Value $rsShellExe -Type String

        $uRsShell = Join-Path $target.HkuRoot "Software\rs-shell"
        New-Item -Path $uRsShell -Force | Out-Null
        Set-ItemProperty -Path $uRsShell -Name "ReplaceExplorer" -Value 1 -Type DWord

        # Clean up legacy HKCU Run\Smooth entry (rs-shell launches smooth.exe at second 0)
        $uRun = Join-Path $target.HkuRoot "Software\Microsoft\Windows\CurrentVersion\Run"
        Remove-ItemProperty -Path $uRun -Name "Smooth" -ErrorAction SilentlyContinue
        Write-Log "Set HKU Winlogon\Shell = $rsShellExe and ReplaceExplorer = 1."
    }

    # Disable conflicting legacy startup tasks
    Disable-ScheduledTask -TaskName "SmoothStartup" -ErrorAction SilentlyContinue | Out-Null
    Unregister-ScheduledTask -TaskName "WinRustDesktopStartup" -Confirm:$false -ErrorAction SilentlyContinue

    # Register SmoothKeyHook (Admin / Highest, handles Alt+Tab & Win over Admin windows)
    if ((Test-Path -LiteralPath $hookExe) -and $target.Account) {
        $hookPrincipal = New-ScheduledTaskPrincipal -UserId $target.Account -LogonType Interactive -RunLevel Highest
        $hookAction = New-ScheduledTaskAction -Execute $hookExe -Argument "--key-hook" -WorkingDirectory $InstallDir
        $hookTrigger = New-ScheduledTaskTrigger -AtLogOn -User $target.Account
        $hookSettings = New-ScheduledTaskSettingsSet `
            -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
            -ExecutionTimeLimit (New-TimeSpan -Seconds 0) `
            -MultipleInstances IgnoreNew -Priority 5 -StartWhenAvailable `
            -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
        Register-ScheduledTask -TaskName "SmoothKeyHook" `
            -Action $hookAction -Trigger $hookTrigger -Principal $hookPrincipal -Settings $hookSettings `
            -Description "Elevated keyboard-hook and foreground broker for WinRustSmooth" -Force | Out-Null
        Write-Log "Registered SmoothKeyHook scheduled task (Highest)."
    }

    # Live session handoff (safe: only stops explorer.exe once BOTH smooth & rust-explorer are confirmed alive)
    if (-not $SkipLiveHandoff -and $target.Account -and (Test-Path -LiteralPath $rsShellExe)) {
        Start-ScheduledTask -TaskName "SmoothKeyHook" -ErrorAction SilentlyContinue
        Run-AsInteractiveUserOnce -Account $target.Account -Execute $rsShellExe -WorkingDirectory $InstallDir

        $deadline = (Get-Date).AddSeconds(15)
        $ready = $false
        while ((Get-Date) -lt $deadline) {
            $hasSmooth = [bool](Get-Process -Name smooth -ErrorAction SilentlyContinue)
            $hasRx = [bool](Get-Process -Name rust-explorer -ErrorAction SilentlyContinue)
            if ($hasSmooth -and $hasRx) { $ready = $true; break }
            Start-Sleep -Milliseconds 300
        }
        if ($ready) {
            Start-Sleep -Milliseconds 600
            Stop-Process -Name explorer -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 400
            # Start ShellAppRuntime under normal user token right after explorer stops (required for Win+Shift+S Snipping Tool overlay & Store apps)
            $appRuntime = Join-Path $env:SystemRoot "System32\ShellAppRuntime.exe"
            if ((Test-Path -LiteralPath $appRuntime) -and -not (Get-Process -Name ShellAppRuntime -ErrorAction SilentlyContinue)) {
                Run-AsInteractiveUserOnce -Account $target.Account -Execute $appRuntime
            }
            Write-Log "Live handoff succeeded: smooth + rust-explorer + rs-shell + ShellAppRuntime active; explorer.exe stopped."
        } else {
            Write-Log "WARN: Live handoff timed out waiting for smooth/rust-explorer; explorer.exe kept alive until next sign-in."
        }
    }
}

Write-Log "Install configuration finished cleanly."
exit 0

# SIG # Begin signature block
# MIIHRQYJKoZIhvcNAQcCoIIHNjCCBzICAQExDzANBglghkgBZQMEAgEFADB5Bgor
# BgEEAYI3AgEEoGswaTA0BgorBgEEAYI3AgEeMCYCAwEAAAQQH8w7YFlLCE63JNLG
# KX7zUQIBAAIBAAIBAAIBAAIBADAxMA0GCWCGSAFlAwQCAQUABCCdod8Vxzdx19QH
# AvC6YRfJb1IVjXa5/dFFPY5Ie55evKCCBCowggQmMIICjqADAgECAhB+dK4Gp/CY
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
# gjcCAQsxDjAMBgorBgEEAYI3AgEVMC8GCSqGSIb3DQEJBDEiBCDSq2b7pSLg7F2Q
# tnXrPr1TnGpgw2+GhVBKawIUntXFHDANBgkqhkiG9w0BAQEFAASCAYCUQaQ4tfV1
# MxihJ/lJ8vFZWIfnHUIk1x+16XEMgEwpoZDgIjRrBcHngcaode8RfimXzqMjCYEF
# Dy58101fKyoH32ERLNpzzKu+cXKLDdu3HEU2IN5gnFIUhHmyjVEhDB9C9lHvb0BZ
# mcBzD82AgeWzGgxdB2IwRfgrtFTgyh61voDtkGCpUVHK8PcB4qQZ0OO0lJghfgiw
# 9qvBh0CxU9Ft8Jzi0Rrxo27RQrTRj+nYepIVlG5bp3vg331QTHeKjwfzbmdjAFmA
# lCSjHkrWL8/sFNfzBzSNDZep/bIM0e4d5ZvsOkm2Et2U8dks3FcXpnCRCoaXPRnV
# vwu+wAnyK1SP8RSjScAKCzMzRZ9klw+FxAlYNeDZ3jQ3kTfA8USvl/Ryt0Xnbj1q
# Qh3eMxHgZgQ77GYAdzW9lby4J+VjpFQLBaLzfjdAomfXSRkLcBowAMgnn7ANRcAX
# Zu3GhpJWgBKdd/5Jp6d3cZw9Gy6trf62LCbmMrA01VTnrXx+cUK8AKc=
# SIG # End signature block
