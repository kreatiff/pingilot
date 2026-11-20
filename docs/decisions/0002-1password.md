# 0002: 1Password through the `op` CLI

Status: accepted (spike partly done; see "Still open").

## Spike (owner, 2026-11-20, `scripts/op-spike.ps1`, 1 list + 10 `item get`, one per minute)

- **Windows Hello approval is per session, not per call.** One prompt at the start (the item
  list), none for the ten `item get` calls over about ten minutes with the 1Password app unlocked.
  So the spec's fallback (SDK in a Node sidecar) is not needed.
- **Every `item get` takes about 3.9 s** with no prompt: 3745 to 4152 ms, median 3879 ms, no
  trend. That is the CLI's own start-up and IPC to the desktop app, not an approval wait. The
  first list call was not timed.

Raw timings: `docs/perf/op-spike.local.csv` (not committed).

## Consequences

- A fill needs a visible "Waiting for 1Password" state; about 4 s is long enough to feel broken
  without one. The 60 s approval timeout stays for the first call after a lock.
- A username and password fill plus a one-time code is two calls (`--otp` cannot be combined with
  `--fields`). Run them in parallel, not in sequence: about 4 s, not 8 s.
- Cache the item list for 10 minutes (spec) so a fill is only the `item get` call(s).
- No prefetching of secrets before a user action (spec: fills are never automatic).
- Open idea: one `op item get <id> --format json` may return the fields and the current one-time
  code together, which would make every fill one call. It also returns every field of the item, so
  it only wins if the extra exposure (in memory, wiped, never logged) is acceptable. Measure with
  `scripts/op-spike-fields.ps1`.

## Still open

- `op --version` of the tested machine.
- Behaviour after the 1Password app locks (new Hello prompt, or an error, and which message).
- Real `op item list` / `op account list` JSON to replace the documented-format fixtures.
