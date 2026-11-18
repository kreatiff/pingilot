// Ferdium recipe API on top of window.__pingilot, so most Ferdium webview.js
// recipes run unmodified. SPEC: "Recipes" (Ferdium shim table).
// Rust defines window.__pingilotAssets before this runs: { "service.css": "...", ... }
// holding every .css/.js file in the recipe folder (M2).
(() => {
  'use strict';
  const bridge = window.__pingilot;
  if (!bridge || window.Ferdium) return;

  const assets = window.__pingilotAssets || {};
  const warned = new Set();
  const warnOnce = (name) => {
    if (warned.has(name)) return;
    warned.add(name);
    bridge.log('warn', `unsupported Ferdium API: ${name}`);
  };
  // Recipes pass paths built from __dirname; only the file name matters.
  const fileName = (p) => String(p).replace(/^.*[\\/]/, '');

  // Constructable stylesheets are not blocked by a page's style-src CSP.
  const addSheet = (css) => {
    try {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(css);
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
      return sheet;
    } catch (e) {
      bridge.log('warn', `injectCSS failed: ${e && e.message}`);
      return null;
    }
  };
  const removeSheet = (sheet) => {
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((s) => s !== sheet);
  };

  let darkSheet = null;
  let darkHandler = null;
  const darkHelpers = {
    enableDarkMode() {
      if (!darkSheet && assets['darkmode.css'] != null) darkSheet = addSheet(assets['darkmode.css']);
    },
    disableDarkMode() {
      if (darkSheet) removeSheet(darkSheet);
      darkSheet = null;
    },
    injectDarkModeStyle() {
      darkHelpers.enableDarkMode();
    },
    removeDarkModeStyle() {
      darkHelpers.disableDarkMode();
    },
    isDarkModeStyleInjected() {
      return darkSheet !== null;
    },
  };

  let lastLoopError = 0;
  const api = {
    setBadge(direct, indirect = 0) {
      bridge.setBadge(direct, indirect);
    },
    setDialogTitle(title) {
      bridge.setDialogTitle(title);
    },
    loop(fn) {
      setInterval(() => {
        try {
          fn();
        } catch (e) {
          const now = Date.now();
          if (now - lastLoopError > 60000) {
            lastLoopError = now;
            bridge.log('warn', `recipe loop error: ${e && e.message}`);
          }
        }
      }, 1000);
    },
    safeParseInt(text) {
      const n = parseInt(text, 10);
      return Number.isNaN(n) ? 0 : n;
    },
    isImage(url) {
      return /\.(png|jpe?g|gif|webp|svg|bmp|ico|avif)(\?.*)?$/i.test(String(url));
    },
    injectCSS(...paths) {
      for (const p of paths.flat()) {
        const css = assets[fileName(p)];
        if (css != null) addSheet(css);
        else bridge.log('warn', `injectCSS: no asset ${fileName(p)}`);
      }
    },
    injectJSUnsafe(...paths) {
      // Rust runs the file with ExecuteScript, which page CSP doesn't block.
      for (const p of paths.flat()) bridge._post('injectJs', { file: fileName(p) });
    },
    onNotify(fn) {
      const Native = window.Notification;
      if (!Native || Native.__pingilotWrapped) return;
      function Wrapped(title, options = {}) {
        let out = { title, options };
        try {
          const changed = fn({ title, options });
          if (changed) out = changed;
        } catch (_) {
          // Keep the original notification if the recipe hook throws.
        }
        return new Native(out.title, out.options);
      }
      Wrapped.prototype = Native.prototype;
      Object.defineProperty(Wrapped, 'permission', { get: () => Native.permission });
      Wrapped.requestPermission = Native.requestPermission.bind(Native);
      Wrapped.__pingilotWrapped = true;
      window.Notification = Wrapped;
    },
    handleDarkMode(cb) {
      darkHandler = cb;
    },
    clearStorageData() {
      bridge.log('debug', 'clearStorageData ignored: profiles handle storage');
    },
    releaseServiceWorkers() {
      bridge.log('debug', 'releaseServiceWorkers ignored');
    },
  };

  bridge.onMessage((msg) => {
    if (!msg || msg.type !== 'darkMode') return;
    if (darkHandler) {
      try {
        darkHandler(Boolean(msg.enabled), darkHelpers);
      } catch (e) {
        bridge.log('warn', `handleDarkMode failed: ${e && e.message}`);
      }
    } else if (msg.enabled) {
      darkHelpers.enableDarkMode();
    } else {
      darkHelpers.disableDarkMode();
    }
  });

  const ferdium = new Proxy(api, {
    get(target, prop) {
      if (prop in target) return target[prop];
      if (typeof prop === 'string') warnOnce(prop);
      return () => undefined;
    },
  });

  Object.defineProperty(window, 'Ferdium', { value: ferdium, writable: false, configurable: false });
})();
