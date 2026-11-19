# M6 spike: how many Windows Hello prompts does 1Password CLI need? (docs/plans/M6.md step 1)
#
# Needs the 1Password CLI (`winget install AgileBits.1Password.CLI`) and, in the 1Password app,
# Settings > Developer > Integrate with 1Password CLI. Run it in a normal terminal and WATCH FOR
# WINDOWS HELLO PROMPTS: write down how many appear. Slow calls (over 1500 ms) are a hint, not proof.
#
# It makes 1 `op item list` call and then -Fills `op item get` calls on the first Login item, one
# every -EverySeconds. Secrets are fetched but thrown away; nothing from `op` is printed or saved
# except timings. Output: a CSV of timings.
#
#   .\scripts\op-spike.ps1 -Fills 10 -EverySeconds 60 -Out docs\perf\op-spike.local.csv
param(
    [int]$Fills = 10,
    [int]$EverySeconds = 60,
    [string]$Account = "",
    [string]$Out = "op-spike.local.csv"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$op = Get-Command op -ErrorAction SilentlyContinue
if (-not $op) { throw "op.exe not found on PATH. Install it with: winget install AgileBits.1Password.CLI" }
"op version: $(& op --version)"

$accountArgs = @()
if ($Account) { $accountArgs = @("--account", $Account) }

function Measure-Op([string]$Label, [scriptblock]$Call) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $code = 0
    try { & $Call *> $null; $code = $LASTEXITCODE } catch { $code = -1 }
    $sw.Stop()
    [pscustomobject]@{
        timestamp = (Get-Date).ToUniversalTime().ToString("o")
        call      = $Label
        exit_code = $code
        ms        = [int]$sw.ElapsedMilliseconds
        slow      = ($sw.ElapsedMilliseconds -gt 1500)
    }
}

$rows = New-Object System.Collections.Generic.List[object]
Write-Host "Listing logins (expect the FIRST Windows Hello prompt)..."
$listJson = & op item list --categories Login --format json @accountArgs
$rows.Add([pscustomobject]@{ timestamp = (Get-Date).ToUniversalTime().ToString("o"); call = "item list"; exit_code = $LASTEXITCODE; ms = 0; slow = $false })
$items = $listJson | ConvertFrom-Json
if (-not $items -or $items.Count -eq 0) { throw "No Login items found in the selected account." }
$id = $items[0].id
Remove-Variable listJson, items

for ($i = 1; $i -le $Fills; $i++) {
    Write-Host "Fill $i of $Fills - count any Windows Hello prompt that appears."
    $rows.Add((Measure-Op "item get $i" { & op item get $id --fields "label=username,label=password" --reveal --format json @accountArgs }))
    if ($i -lt $Fills) { Start-Sleep -Seconds $EverySeconds }
}

$outDir = Split-Path -Parent $Out
if ($outDir -and -not (Test-Path $outDir)) { New-Item -ItemType Directory -Path $outDir | Out-Null }
$rows | Export-Csv -Path $Out -NoTypeInformation -Encoding ascii
$rows | Format-Table call, exit_code, ms, slow -AutoSize
Write-Host "Wrote $Out. Now record in docs/decisions/0002-1password.md: prompts seen, app locked/unlocked, op version."
