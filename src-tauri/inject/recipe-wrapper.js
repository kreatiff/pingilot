// Wraps a recipe's webview.js as a CommonJS module and runs it on DOMContentLoaded.
// Rust replaces the four template markers below (RECIPE_ID, RECIPE_VERSION,
// RECIPE_SOURCE, SETTINGS) when assembling the init scripts (M2).
// The markers sit in comments or strings so this file is valid JS as-is.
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
