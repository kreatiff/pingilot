# Config portability: export, import, custom location, folder sync

Not in the original spec; added on the owner's request after M5. Spec section: "Config portability".
No network code: "online sync" means keeping the config file in a folder a sync client
(OneDrive, Dropbox, Syncthing) already syncs. D10 (no network calls of Pingilot's own) stands.

## Decisions

- A portable file holds services and settings only, never sessions. Sessions (cookies, logins)
  live in WebView2 profile folders; a service's profile is derived from its id (`svc-<id>`), so an
  imported service starts with an empty profile on a machine that never had it.
- Service ids are kept in the file, so importing the same service twice updates it instead of
  duplicating it, and folder sync converges.
- Import is never silent. The user picks what to import (each service, general settings, machine
  settings) and sees what changes first. Machine-specific settings (start with Windows, start hidden,
  global hotkey, memory cap) are off by default and only applied when ticked.
- `dnd` and `onepassword` are never exported or imported (runtime toggle; local `op` path/account).
- A file never carries trust: permissions and profiles are not imported (new services get no allow grants and their own profile; updated ones keep theirs), and an update that moves a service to another site (origin or recipe) resets both. Service ids come from the file on purpose (sync matches on them); the profile folder is `svc-<id>`, and a new service whose id equals a removed service's id reuses that profile's data, which is origin-scoped and needs a UUID the file author cannot know, so ids are not re-minted.
- Imported content is untrusted: URLs must be http(s), text sizes are capped, custom JS/CSS are
  flagged in the review, everything goes through the same validation as the UI.

## Status

Code done and tested in unit tests and against a mock UI; native dialogs, a real sync folder and
the live-service restart are unchecked (`docs/testing/M5.md` section 8).

## Steps

1. Core `portable.rs` (any OS, tested): `PortableConfig`, `from_config`, `validated`,
   `preview(current, file)`, `merge_settings`, `apply_services`. Public `config::read_file`.
2. App: `tauri-plugin-dialog` (Rust-side only, no JS capability; reason: native open/save dialogs).
   Commands `export_config`, `preview_import`, `apply_import`. Live services that changed are
   restarted (`ServiceManager::restart_service`). Settings go through `settings::apply` so hotkey and
   autostart keep their rollback.
3. Config location: `--config <path>` flag, else `location.json` pointer in the default folder,
   else default. Settings > General shows it; "Move config file..." copies the current config to a
   new place (refuses to overwrite an existing file) and repoints live. Missing path falls back with a
   visible error.
4. Disk-change watcher: poll the file's modified time every 5 s; if it differs from our last write
   and the content differs, emit `config-changed-on-disk`. The banner opens the import review on that
   file ("Review changes" / "Ignore"). Our next save overwrites if ignored (last writer wins).
5. UI: Settings > General "Config" section (export, import, location), import review dialog, banner.

## Risks

- Sync clients and the temp-file-then-rename save: test in a real OneDrive folder.
- Restarting an active service on import moves focus; reactivate it afterwards.
- Workspaces: new services go into the first workspace (workspaces have no UI).
- Plain JSON export contains service URLs and team ids; encryption is out of scope, say so in the UI.
