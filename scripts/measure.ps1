# Samples the private working set and CPU of a process tree every 5 seconds and
# writes a CSV (SPEC "Performance budgets"; Pingilot vs Rambox comparison).
#
# Usage (start the app and open the same 10 services first):
#   .\scripts\measure.ps1 -Root pingilot -Minutes 10 -Out docs\perf\M4.csv
#   .\scripts\measure.ps1 -Root Rambox   -Minutes 10 -Out docs\perf\rambox.local.csv
#
# -Root is the process name without ".exe". The tree is every descendant of every
# process with that name (for Pingilot that includes its msedgewebview2.exe children;
# for Electron apps, their helper processes), re-discovered on every sample so
# renderers that restart are still counted.
#
# Columns: timestamp (UTC, ISO 8601), elapsed_s, processes, private_ws_mb,
# cpu_percent (sum over the tree, 100 = one full core).
param(
    [Parameter(Mandatory = $true)][string]$Root,
    [int]$Minutes = 10,
    [int]$IntervalSeconds = 5,
    [string]$Out = "measure.local.csv"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if ($Minutes -lt 1) { throw "-Minutes must be at least 1." }
if ($IntervalSeconds -lt 1) { throw "-IntervalSeconds must be at least 1." }

function Get-TreeIds([string]$RootName) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
    $byParent = @{}
    foreach ($p in $all) {
        if (-not $byParent.ContainsKey([int]$p.ParentProcessId)) {
            $byParent[[int]$p.ParentProcessId] = New-Object System.Collections.Generic.List[int]
        }
        $byParent[[int]$p.ParentProcessId].Add([int]$p.ProcessId)
    }
    $roots = @($all | Where-Object { $_.Name -ieq "$RootName.exe" } | ForEach-Object { [int]$_.ProcessId })
    $seen = New-Object System.Collections.Generic.HashSet[int]
    $queue = New-Object System.Collections.Generic.Queue[int]
    foreach ($r in $roots) { if ($seen.Add($r)) { $queue.Enqueue($r) } }
    while ($queue.Count -gt 0) {
        $id = $queue.Dequeue()
        if ($byParent.ContainsKey($id)) {
            foreach ($child in $byParent[$id]) {
                if ($seen.Add($child)) { $queue.Enqueue($child) }
            }
        }
    }
    return ,$seen
}

$first = Get-TreeIds $Root
if ($first.Count -eq 0) {
    throw "No running process named '$Root.exe'. Start the app first."
}

$outDir = Split-Path -Parent $Out
if ($outDir -and -not (Test-Path $outDir)) { New-Item -ItemType Directory -Path $outDir | Out-Null }
"timestamp,elapsed_s,processes,private_ws_mb,cpu_percent" | Set-Content -Path $Out -Encoding ascii

$start = Get-Date
$end = $start.AddMinutes($Minutes)
Write-Host "Sampling '$Root' every ${IntervalSeconds}s for $Minutes min -> $Out"

while ((Get-Date) -lt $end) {
    $tickStart = Get-Date
    $ids = Get-TreeIds $Root
    $privateBytes = 0.0
    $cpu = 0.0
    $count = 0
    if ($ids.Count -gt 0) {
        # Perf counters give "working set - private" and per-process CPU in one query.
        $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Property IDProcess, WorkingSetPrivate, PercentProcessorTime
        foreach ($row in $perf) {
            if ($ids.Contains([int]$row.IDProcess)) {
                $privateBytes += [double]$row.WorkingSetPrivate
                $cpu += [double]$row.PercentProcessorTime
                $count++
            }
        }
    }
    $now = Get-Date
    $line = [string]::Format([cultureinfo]::InvariantCulture, "{0},{1:F0},{2},{3:F1},{4:F1}",
        $now.ToUniversalTime().ToString("o"),
        ($now - $start).TotalSeconds,
        $count,
        ($privateBytes / 1MB),
        $cpu)
    Add-Content -Path $Out -Value $line -Encoding ascii
    $sleep = $IntervalSeconds - ((Get-Date) - $tickStart).TotalSeconds
    if ($sleep -gt 0) { Start-Sleep -Seconds $sleep }
}

Write-Host "Done. $Out"
