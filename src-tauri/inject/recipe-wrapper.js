// Wraps a recipe's webview.js as a CommonJS module and runs it on DOMContentLoaded.
// Rust replaces the four placeholders below when it assembles the init scripts (M2):
//   __RECIPE_ID__, __RECIPE_VERSION__  plain strings (validated recipe id and semver)
//   /*__RECIPE_SOURCE__*/              the recipe's webview.js
//   /*__SETTINGS__*/                   a JSON object literal, e.g. {"teamId":"acme"}
// The placeholders sit in comments or strings so this file is valid JS as-is.
(() => {
  'use strict';
  const bridge = window.__pingilot;
  if (!bridge) return;

  const run = () => {
    const module = { exports: {} };
    // Only require('path') is supported (SPEC: Recipes).
    const require = (name) => {
      if (name === 'path') return { join: (...parts) => parts.join('/') };
      throw new Error(`Pingilot recipes cannot require "${name}"`);
    };
    const __dirname = 'pingilot-recipe://__RECIPE_ID__';
    try {
      (function (module, exports, require, __dirname) {
        /*__RECIPE_SOURCE__*/
      })(module, module.exports, require, __dirname);
      if (typeof module.exports === 'function') {
        module.exports(window.Ferdium, /*__SETTINGS__*/ {});
      }
      bridge._post('ready', { recipe: '__RECIPE_ID__', recipeVersion: '__RECIPE_VERSION__' });
    } catch (e) {
      bridge.log('error', `recipe failed: ${e && e.message}`);
    }
  };

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', run, { once: true });
  } else {
    run();
  }
})();
