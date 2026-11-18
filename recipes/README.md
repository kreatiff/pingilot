# Recipes

Bundled service recipes, one folder per recipe, in Ferdium's format plus an
optional `pingilot` block in `package.json`. See `docs/SPEC.md` "Recipes".

```
recipes/<id>/
  package.json   manifest (id must match the folder)
  webview.js     runs in the page: module.exports = (Ferdium, settings) => { ... }
  icon.svg       sidebar icon
  *.css, *.js    optional assets for injectCSS / injectJSUnsafe
  LICENSE        upstream licence (imported recipes)
  SOURCE         upstream repo URL and commit (imported recipes)
```

Import Ferdium recipes only with `cargo xtask import-ferdium` (M2), never by hand,
so every recipe keeps its MIT notice and source commit.

Planned for v1: WhatsApp, Slack, Gmail, Google Calendar, Outlook, Microsoft Teams,
Discord, Telegram, Messenger, Google Chat.
