# Times `op item get <id> --format json` and reports only the SHAPE of the result: how long it
# took, which fields exist (label and type) and whether a current one-time code is included.
# No field value is printed or saved. (docs/decisions/0002-1password.md, "Open idea".)
#
#   .\scripts\op-spike-fields.ps1                 # uses the first Login item
#   .\scripts\op-spike-fields.ps1 -Account <id>   # pick an account
param([string]$Account = "")

$ErrorActionPreference = "Stop"
$accountArgs = @(); if ($Account) { $accountArgs = @("--account", $Account) }

$items = (& op item list --categories Login --format json @accountArgs) | ConvertFrom-Json
if (-not $items) { throw "No Login items." }
# Prefer an item that has a one-time password, so the check is meaningful.
$id = $items[0].id
foreach ($i in $items | Select-Object -First 15) {
    $t = (& op item get $i.id --format json @accountArgs) | ConvertFrom-Json
    if ($t.fields | Where-Object { $_.type -eq "OTP" }) { $id = $i.id; break }
}

$sw = [System.Diagnostics.Stopwatch]::StartNew()
$item = (& op item get $id --format json @accountArgs) | ConvertFrom-Json
$sw.Stop()
"item get --format json: $($sw.ElapsedMilliseconds) ms"
"fields (label / type / has value / has totp):"
$item.fields | ForEach-Object {
    "  {0,-20} {1,-10} value={2} totp={3}" -f $_.label, $_.type, [bool]$_.value, [bool]$_.totp
}

$sw.Restart()
& op item get $id --otp @accountArgs *> $null
$sw.Stop()
"item get --otp: $($sw.ElapsedMilliseconds) ms (exit $LASTEXITCODE)"
