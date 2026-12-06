# Release checklist (v1)

Everything below needs a human on real Windows. Code for M0 to M6 and M5.1 is built and CI is
green; what is left is verification, a few decisions, and ticking the boxes in `docs/SPEC.md`.
Detailed steps live in the per-milestone files under `docs/testing/`.

## 1. Decisions (before the first installer anyone else installs)

- [ ] **App identifier.** Confirm `dev.pingilot.app`. It fixes the data folder and the toast
  AUMID; changing it later orphans users' data.
- [ ] **Code signing.** No certificate means SmartScreen warns on every install. Get one, or
  document the gap in the release notes.
- [ ] **Project licence.** Only if the source is published (default: MIT OR Apache-2.0).
- [ ] **Updater signing key.** Add the GitHub secret `TAURI_SIGNING_PRIVATE_KEY` (contents of
  `~/.tauri/pingilot.key`). Back the key up: if it is lost, installed copies can never update.
  The public half is in `src-tauri/tauri.conf.json`.
- [ ] **Public repo.** Rename this repo to `pingilot-beta` (stays private), create an empty public
  `kreatiff/pingilot`, and push one squashed commit with a generic noreply identity. Develop in the
  public repo from then on with a noreply git identity. Add `TAURI_SIGNING_PRIVATE_KEY` to the new
  repo (same key, so installed 0.1.x copies keep updating from the unchanged endpoint).
- [ ] **Updater end-to-end.** Tag `v0.1.0` and install it, bump `version` in the root
  `Cargo.toml`, tag `v0.1.1`; within the check interval (or Settings > About > Check for
  updates) the ribbon appears, "Update and restart" installs and relaunches on 0.1.1.

## 2. M4: resource management (`docs/testing/M4.md`)

Regressions found here take priority over everything below.

- [ ] With `--debug-timers`, a notifications-off service suspends, then unloads, on schedule.
- [ ] A service with a live `getUserMedia` track never suspends.
- [ ] Killing a renderer in Task Manager shows Crashed, then auto-reloads.
- [ ] Killing the WebView2 browser process recreates the environment and reloads services.
- [ ] `docs/perf/M4.csv` records Pingilot and Rambox with the same 10 services
  (`scripts/measure.ps1`).
- [ ] Tick the M4 boxes in `docs/SPEC.md`.

## 3. M5: polish and packaging (`docs/testing/M5.md`)

- [ ] Every shortcut works while focus is inside a service page (section 1).
- [ ] Autostart, global hotkey and theme switching (section 6).
- [ ] Fresh Windows 10 VM: the installer runs, bootstraps WebView2, and the app starts.
- [ ] Uninstall removes the app and asks before deleting user data (unticked keeps data).
- [ ] Baseline `docs/perf/M5.csv` from a release build (`cargo xtask package`); each budget
  miss is documented.
- [ ] Tick the M5 boxes in `docs/SPEC.md`.

## 4. M5.1: settings gaps (`docs/plans/M5.1.md`)

- [ ] Link rules open the right service; `BlockPopups` still allows Google sign-in popups.
- [ ] Downloads go to the chosen folder; "open folder on finish" works.
- [ ] Ctrl+Q confirms when `confirm_quit` is on.
- [ ] Always on top and tray-only mode apply immediately and survive a restart.
- [ ] Export/import carries the new general settings and leaves machine-specific ones alone.

## 5. M6: 1Password (`docs/testing/M6.md`)

Needs the `op` CLI, "Integrate with 1Password CLI" on, and Windows Hello. The spike result is
already recorded in `docs/decisions/0002-1password.md`.

- [ ] Ctrl+\ fills Slack's login with one match, and opens the picker with two.
- [ ] Google two-step login (email, then password) fills both steps from one pick.
- [ ] A one-time code fills into a 2FA field.
- [ ] Host changes between trigger and fill: nothing is filled (`login-redirect.html`).
- [ ] A full-session log (`RUST_LOG=debug`) has no secrets, item titles or `op` output.
- [ ] With 1Password as the Windows passkey provider, a passkey sign-in works in a service.
- [ ] With `op` missing or the integration off, Settings shows a clear fix and nothing breaks.
- [ ] Sign-in popups: Ctrl+\ fills a Google/Microsoft popup (native picker menu and focus are
  unverified live).
- [ ] Tick the M6 boxes in `docs/SPEC.md`.

## 6. Account sign-in sweep (carried over from M0, M2 and M3)

- [ ] Two Google accounts survive a restart (`docs/testing/M0.md`).
- [ ] Google sign-in works in Gmail and Chat; Microsoft sign-in in Teams and Outlook.
- [ ] WhatsApp, Slack and Gmail badges are correct within 2 s while Active.
- [ ] Test against the WebView2 Beta channel before major Edge releases (standing risk).

## 7. Ship

- [ ] All spec boxes ticked; `cargo fmt`, `clippy`, `cargo test`, `pnpm --dir ui check`,
  `pnpm --dir ui test` pass; CI green on the release commit.
- [ ] Installer from CI is under 20 MiB and installs cleanly.
- [ ] Update the status block in `CLAUDE.md`.
