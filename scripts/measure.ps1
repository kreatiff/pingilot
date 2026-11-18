# TODO(M4): sample private working set and CPU for a process tree every 5 s
# for 10 minutes and write CSV (SPEC "Performance budgets", Rambox comparison).
#
# Planned usage:
#   .\scripts\measure.ps1 -Root pingilot -Minutes 10 -Out docs\perf\M4.csv
#   .\scripts\measure.ps1 -Root Rambox   -Minutes 10 -Out docs\perf\rambox.local.csv
param(
    [Parameter(Mandatory = $true)][string]$Root,
    [int]$Minutes = 10,
    [string]$Out = "measure.local.csv"
)
Write-Error "measure.ps1 is not implemented yet (M4)."
exit 1
