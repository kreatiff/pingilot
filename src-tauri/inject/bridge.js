// Pingilot bridge. Injected into every service page's MAIN FRAME before page
// scripts run (AddScriptToExecuteOnDocumentCreated). Plain ES2020, no build step.
// SPEC: "Injection layer and bridge". The page can call all of this too, so Rust
// treats every message as untrusted.
(() => {
  'use strict';
  if (window.__pingilot) return;

  const LEVELS = ['debug', 'info', 'warn', 'error'];
  const listeners = new Set();

  const post = (type, payload = {}) => {
    try {
      const webview = window.chrome && window.chrome.webview;
      if (webview) webview.postMessage(JSON.stringify({ ch: 'pingilot', v: 1, type, ...payload }));
    } catch (_) {
      // Never let the bridge break the page.
    }
  };

  const toCount = (n) => {
    const v = Math.trunc(Number(n));
    return Number.isFinite(v) && v > 0 ? v : 0;
  };

  const api = Object.freeze({
    setBadge(direct, indirect = 0) {
      post('badge', { direct: toCount(direct), indirect: toCount(indirect) });
    },
    setDialogTitle(title) {
      post('dialogTitle', { title: String(title == null ? '' : title) });
    },
    log(level, ...args) {
      const lvl = LEVELS.includes(level) ? level : 'info';
      post('log', { level: lvl, msg: args.map((a) => String(a)).join(' ').slice(0, 2000) });
    },
    /** Subscribe to messages from Rust (darkMode, settings). */
    onMessage(fn) {
      if (typeof fn === 'function') listeners.add(fn);
    },
    /** Internal: used by the shims in this folder. */
    _post: post,
    /** Called by Rust through ExecuteScript. */
    _receive(msg) {
      for (const fn of listeners) {
        try {
          fn(msg);
        } catch (_) {
          // A broken listener must not stop the others.
        }
      }
    },
  });

  Object.defineProperty(window, '__pingilot', {
    value: api,
    writable: false,
    configurable: false,
    enumerable: false,
  });
})();
