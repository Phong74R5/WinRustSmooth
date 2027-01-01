$ErrorActionPreference = 'Stop'

$agy = Join-Path $env:LOCALAPPDATA "agy\bin\agy.exe"
if (!(Test-Path -LiteralPath $agy)) {
    $cmd = Get-Command agy.exe -ErrorAction SilentlyContinue
    if ($cmd) { $agy = $cmd.Source } else { exit 0 }
}

$outFile = Join-Path $PSScriptRoot 'agy-limits.json'
$tmpFile = "$outFile.tmp"

$raw = & $agy usage --json 2>$null
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($raw)) {
    exit 0
}

$data = $raw | ConvertFrom-Json
$groups = $data.command.data.groups
if (-not $groups) {
    exit 0
}

$accounts = @()
foreach ($group in $groups) {
    $shortName = switch -Wildcard ($group.name) {
        '*Gemini*' { 'Antigravity Gemini' }
        '*Claude*' { 'Antigravity Claude/GPT' }
        default    { "Antigravity $($group.name)" }
    }

    $windows = @()
    foreach ($bucket in $group.buckets) {
        if ($bucket.disabled -eq $true) {
            continue
        }

        $label = switch ($bucket.window) {
            '5h'     { '5h' }
            'weekly' { 'Week' }
            default  { $bucket.name }
        }

        $minutes = switch ($bucket.window) {
            '5h'     { 300 }
            'weekly' { 10080 }
            default  { $null }
        }

        $used = [math]::Round((1.0 - [double]$bucket.remaining_fraction) * 100.0, 1)
        if ($used -lt 0) { $used = 0 }
        if ($used -gt 100) { $used = 100 }

        $win = [ordered]@{
            label = $label
            used  = $used
        }
        if ($bucket.reset_time) {
            $win['resets_at'] = $bucket.reset_time
        }
        if ($null -ne $minutes) {
            $win['minutes'] = $minutes
        }

        $windows += $win
    }

    if ($windows.Count -gt 0) {
        $accounts += [ordered]@{
            name    = $shortName
            windows = $windows
        }
    }
}

$payload = [ordered]@{ accounts = $accounts } | ConvertTo-Json -Depth 5
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($tmpFile, $payload, $utf8NoBom)
Move-Item -Path $tmpFile -Destination $outFile -Force
