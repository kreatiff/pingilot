# 0003: Spell checker

Status: decided (M5.1 spike). One part is a desk finding that still needs a live check, see "To verify".

## Question

Rambox has a spell-checker setting with a language list. Can Pingilot offer the same on WebView2?

## Findings

- **No spellcheck API in our bindings.** `webview2-com-sys` 0.38.2 (the version pinned in
  `docs/decisions/0001-profiles.md`) contains no spellcheck member on `ICoreWebView2Settings`,
  `ICoreWebView2Profile*`, the environment options, or anywhere else.
- **Spellcheck is on by default** in WebView2 (the Edge engine), checking one language: the
  environment's `Language` option. Microsoft documents that option as the browser UI language.
  `wry` 0.55 sets it from `GetUserDefaultUILanguage()` (`wry/src/webview2/mod.rs`), so the
  checking language is the Windows display language. Edge's own spellcheck settings do not apply
  to embedded WebView2.
- **No way to choose languages or several languages.** The profile's `Preferences` file holds
  `spellcheck.dictionaries`, but edits are overwritten at the next start. A multi-language API on
  `ICoreWebView2Profile` is an open request
  ([WebView2Feedback #5817](https://github.com/MicrosoftEdge/WebView2Feedback/issues/5817)); an
  on/off API was also requested and not shipped
  ([#584](https://github.com/MicrosoftEdge/WebView2Feedback/issues/584),
  [#3758](https://github.com/MicrosoftEdge/WebView2Feedback/issues/3758)).
- **Suggestions in menus**: custom context menus have a spellcheck proposal
  ([spec](https://github.com/MicrosoftEdge/WebView2Feedback/blob/main/specs/CustomContextMenuSpellcheck.md));
  Pingilot does not use custom context menus, so the default menu applies.
- **Turning it off works from the page side**: the HTML `spellcheck` attribute is inherited, so an
  init script that sets `spellcheck="false"` on `<html>` switches checking off for every field that does
  not set it explicitly.

## Decision

1. **No language picker.** There is no API to build it on, and changing the environment `Language`
   would also change the language of WebView2's own menus and dialogs, and `wry` fixes it at creation.
   Revisit when #5817 ships.
2. **Document the behaviour**: spellcheck follows the Windows display language. Settings gets no
   control for it in v1.
3. **Optional later (cheap, not built)**: a global "Spell check" on/off setting, implemented as the
   `spellcheck="false"` init script above. Pages that set the attribute themselves win. Build it only if
   someone asks; it needs no new dependency.
4. Remove "Spell checker" from the M5.1 build list (it stays on the spec's open decisions as "follows
   Windows, no control").

## To verify (needs a person, not done)

In `pnpm tauri dev`, open a service with a text box (or `http://127.0.0.1:4731/` test pages), type
`teh recieve`, and check: red underlines appear, right-click offers suggestions, and the language is the
Windows display language. If underlines do not appear, spellcheck is off by default on this WebView2
runtime and decision 3 becomes the only direction (an on switch would then need a browser argument, to be
spiked on that runtime).
