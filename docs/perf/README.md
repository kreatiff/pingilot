# Performance results

Each milestone records `docs/perf/<milestone>.csv` from `scripts/measure.ps1`
(SPEC "Performance budgets"). Local runs that should not be committed end in
`.local.csv`. Any regression over 10% needs a note in the commit message.

## Reading the spans

Start the app with `RUST_LOG=perf=info` (or `pnpm tauri dev` with that set). Each line has
`metric`, `ms` and `budget_ms`; misses are warnings.

| metric | Meaning | Budget |
| --- | --- | --- |
| `cold_start` | `run()` start to the sidebar's first render | 800 ms |
| `switch_background_to_active` | `activate` on a Background service | 100 ms |
| `switch_suspended_to_active` | `activate` on a Suspended service | 500 ms |
| `ui_task` | Any manager task on the UI thread over budget (warning only) | 50 ms |

The switch spans measure the UI-thread work in `activate`, not the page's first paint after
`Resume`; treat them as a lower bound. Dev builds are slower than release: record the baseline
from `target/release` (`cargo xtask package` builds it).
