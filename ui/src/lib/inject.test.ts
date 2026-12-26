import { describe, expect, it, vi } from 'vitest';
import bridgeJs from '../../../src-tauri/inject/bridge.js?raw';
import ferdiumShimJs from '../../../src-tauri/inject/ferdium-shim.js?raw';
import recipeWrapperJs from '../../../src-tauri/inject/recipe-wrapper.js?raw';
import whatsappWebviewJs from '../../../recipes/whatsapp/webview.js?raw';
import slackWebviewJs from '../../../recipes/slack/webview.js?raw';
import gmailWebviewJs from '../../../recipes/gmail/webview.js?raw';
import mediaJs from '../../../src-tauri/inject/media.js?raw';
import notificationShimJs from '../../../src-tauri/inject/notification-shim.js?raw';

interface MockEnv {
  window: Record<string, unknown>;
  document: Record<string, unknown>;
  posted: Array<Record<string, unknown>>;
}

function createMockEnv(assets: Record<string, string> = {}): MockEnv {
  const posted: Array<Record<string, unknown>> = [];
  const doc: Record<string, unknown> = {
    adoptedStyleSheets: [] as Array<{ cssText: string }>,
    readyState: 'complete',
    addEventListener: () => {},
  };

  class MockCSSStyleSheet {
    cssText = '';
    replaceSync(css: string) {
      this.cssText = css;
    }
  }

  const win: Record<string, unknown> = {
    __pingilotAssets: assets,
    chrome: {
      webview: {
        postMessage(raw: string) {
          posted.push(JSON.parse(raw) as Record<string, unknown>);
        },
      },
    },
  };

  const runScript = (code: string) => {
    const fn = new Function('window', 'document', 'CSSStyleSheet', code);
    fn(win, doc, MockCSSStyleSheet);
  };

  runScript(bridgeJs);
  runScript(ferdiumShimJs);

  return { window: win, document: doc, posted };
}

describe('injected bridge, ferdium shim, and recipe wrapper', () => {
  it('defines non-writable window.__pingilot and clamps setBadge', () => {
    const env = createMockEnv();
    const bridge = env.window.__pingilot as {
      setBadge: (d: unknown, i?: unknown) => void;
      setDialogTitle: (t: unknown) => void;
    };

    expect(bridge).toBeDefined();
    expect(() => {
      (env.window as Record<string, unknown>).__pingilot = null;
    }).toThrow();

    bridge.setBadge(3, -2);
    bridge.setBadge('7', '2');
    bridge.setDialogTitle('Alice');

    expect(env.posted).toEqual([
      { ch: 'pingilot', v: 1, type: 'badge', direct: 3, indirect: 0 },
      { ch: 'pingilot', v: 1, type: 'badge', direct: 7, indirect: 2 },
      { ch: 'pingilot', v: 1, type: 'dialogTitle', title: 'Alice' },
    ]);
  });

  it('injectCSS uses adoptedStyleSheets, injectJSUnsafe posts injectJs, and unsupported APIs warn once', () => {
    const env = createMockEnv({ 'service.css': 'h1 { color: rgb(220, 38, 38); }' });
    const ferdium = env.window.Ferdium as {
      injectCSS: (p: string) => void;
      injectJSUnsafe: (p: string) => void;
      safeParseInt: (v: unknown) => number;
      someMissingApi: () => void;
    };

    ferdium.injectCSS('/virtual/service.css');
    const sheets = env.document.adoptedStyleSheets as Array<{ cssText: string }>;
    expect(sheets).toHaveLength(1);
    expect(sheets[0]?.cssText).toBe('h1 { color: rgb(220, 38, 38); }');

    ferdium.injectJSUnsafe('/virtual/extra.js');
    expect(ferdium.safeParseInt('42')).toBe(42);
    expect(ferdium.safeParseInt('nope')).toBe(0);

    ferdium.someMissingApi();
    ferdium.someMissingApi();

    expect(env.posted).toEqual([
      { ch: 'pingilot', v: 1, type: 'injectJs', file: 'extra.js' },
      {
        ch: 'pingilot',
        v: 1,
        type: 'log',
        level: 'warn',
        msg: 'unsupported Ferdium API: someMissingApi',
      },
    ]);
  });

  it('recipe-wrapper executes module.exports with Ferdium and settings and posts ready', () => {
    const env = createMockEnv();
    const wrapped = recipeWrapperJs
      .replaceAll('__RECIPE_ID__', 'slack')
      .replaceAll('__RECIPE_VERSION__', '1.0.0')
      .replaceAll('/*__SETTINGS__*/ {}', JSON.stringify({ teamId: 'acme' }))
      .replaceAll(
        '/*__RECIPE_SOURCE__*/',
        `module.exports = (Ferdium, settings) => {
          Ferdium.setDialogTitle(settings.teamId);
          Ferdium.setBadge(4, 1);
        };`,
      );

    const fn = new Function('window', 'document', wrapped);
    fn(env.window, env.document);

    expect(env.posted).toEqual([
      { ch: 'pingilot', v: 1, type: 'dialogTitle', title: 'acme' },
      { ch: 'pingilot', v: 1, type: 'badge', direct: 4, indirect: 1 },
      { ch: 'pingilot', v: 1, type: 'ready', recipe: 'slack', recipeVersion: '1.0.0' },
    ]);
  });

  it('whatsapp, slack, and gmail recipes report expected badge counts through recipe-wrapper', () => {
    const runRecipe = (
      id: string,
      source: string,
      title: string,
      selectors: Record<string, Array<{ textContent: string }>>,
    ) => {
      const posted: Array<Record<string, unknown>> = [];
      let loopFn: (() => void) | null = null;
      const doc = {
        adoptedStyleSheets: [],
        readyState: 'complete',
        title,
        addEventListener: () => {},
        querySelector: (sel: string) => selectors[sel]?.[0] ?? null,
        querySelectorAll: (sel: string) => selectors[sel] ?? [],
      };
      const win: Record<string, unknown> = {
        __pingilotAssets: {},
        chrome: {
          webview: {
            postMessage(raw: string) {
              posted.push(JSON.parse(raw) as Record<string, unknown>);
            },
          },
        },
      };
      const setIntervalSpy = vi.fn((fn: () => void) => {
        loopFn = fn;
        return 1;
      });
      new Function('window', 'document', bridgeJs)(win, doc);
      new Function('window', 'document', 'setInterval', ferdiumShimJs)(win, doc, setIntervalSpy);
      const wrapped = recipeWrapperJs
        .replaceAll('__RECIPE_ID__', id)
        .replaceAll('__RECIPE_VERSION__', '1.0.0')
        .replaceAll('/*__SETTINGS__*/ {}', '{}')
        .replaceAll('/*__RECIPE_SOURCE__*/', source);
      new Function('window', 'document', wrapped)(win, doc);
      if (loopFn) (loopFn as () => void)();
      return posted;
    };

    const waPosted = runRecipe('whatsapp', whatsappWebviewJs, '(4) WhatsApp', {});
    expect(waPosted).toContainEqual({ ch: 'pingilot', v: 1, type: 'badge', direct: 4, indirect: 0 });

    const slackPosted = runRecipe('slack', slackWebviewJs, 'Slack | Acme', {
      '.p-channel_sidebar__badge, [data-qa="channel_sidebar_badge"], .c-mention_badge': [
        { textContent: '2' },
        { textContent: '3' },
      ],
      '.p-channel_sidebar__channel--unread:not(.p-channel_sidebar__channel--muted)': [
        { textContent: '' },
      ],
    });
    expect(slackPosted).toContainEqual({
      ch: 'pingilot',
      v: 1,
      type: 'badge',
      direct: 5,
      indirect: 1,
    });

    const gmailPosted = runRecipe('gmail', gmailWebviewJs, 'Inbox (1,234) - user@example.com', {});
    expect(gmailPosted).toContainEqual({
      ch: 'pingilot',
      v: 1,
      type: 'badge',
      direct: 1234,
      indirect: 0,
    });
  });

  it('gmail recipe ignores category/label .aim .bsU badges when Inbox has 0 unread', () => {
    const runGmail = (
      title: string,
      hash: string,
      inboxBadgeText: string | null,
      hasInboxRow = true,
    ) => {
      const posted: Array<Record<string, unknown>> = [];
      let loopFn: (() => void) | null = null;
      const inboxRow = hasInboxRow
        ? {
            querySelector: (sel: string) =>
              sel === '.bsU' && inboxBadgeText !== null ? { textContent: inboxBadgeText } : null,
          }
        : null;
      const doc = {
        adoptedStyleSheets: [],
        readyState: 'complete',
        title,
        addEventListener: () => {},
        querySelector: (sel: string) => {
          if (sel === '.aHS-bnt, [data-tooltip="Inbox"]') return inboxRow;
          if (sel === '.aim .bsU') return { textContent: '14' };
          return null;
        },
        querySelectorAll: () => [],
      };
      const win: Record<string, unknown> = {
        __pingilotAssets: {},
        location: { hash },
        chrome: {
          webview: {
            postMessage(raw: string) {
              posted.push(JSON.parse(raw) as Record<string, unknown>);
            },
          },
        },
      };
      const setIntervalSpy = vi.fn((fn: () => void) => {
        loopFn = fn;
        return 1;
      });
      new Function('window', 'document', bridgeJs)(win, doc);
      new Function('window', 'document', 'setInterval', ferdiumShimJs)(win, doc, setIntervalSpy);
      const wrapped = recipeWrapperJs
        .replaceAll('__RECIPE_ID__', 'gmail')
        .replaceAll('__RECIPE_VERSION__', '1.0.0')
        .replaceAll('/*__SETTINGS__*/ {}', '{}')
        .replaceAll('/*__RECIPE_SOURCE__*/', gmailWebviewJs);
      new Function('window', 'document', wrapped)(win, doc);
      if (loopFn) (loopFn as () => void)();
      return posted;
    };

    const zeroPosted = runGmail('Purchases (14) - user@example.com', '#category/purchases', null);
    expect(zeroPosted).toContainEqual({ ch: 'pingilot', v: 1, type: 'badge', direct: 0, indirect: 0 });

    const sevenPosted = runGmail('Inbox (7) - user@example.com', '#inbox', '7');
    expect(sevenPosted).toContainEqual({
      ch: 'pingilot',
      v: 1,
      type: 'badge',
      direct: 7,
      indirect: 0,
    });
  });

  it('media.js tracks getUserMedia active tracks and emits media capturing true/false', async () => {
    const posted: Array<Record<string, unknown>> = [];
    const tracks = [
      { stop: vi.fn(), addEventListener: vi.fn() },
    ];
    const mockNav = {
      mediaDevices: {
        getUserMedia: vi.fn(async () => ({ getTracks: () => tracks })),
      },
    };
    const win: Record<string, unknown> = {
      chrome: {
        webview: {
          postMessage(raw: string) {
            posted.push(JSON.parse(raw) as Record<string, unknown>);
          },
        },
      },
    };
    new Function('window', 'document', bridgeJs)(win, {});
    new Function('window', 'navigator', mediaJs)(win, mockNav);

    const stream = (await (mockNav.mediaDevices.getUserMedia as () => Promise<{ getTracks: () => typeof tracks }>)());
    expect(posted).toEqual([{ ch: 'pingilot', v: 1, type: 'media', capturing: true }]);

    stream.getTracks()[0]?.stop();
    expect(posted).toEqual([
      { ch: 'pingilot', v: 1, type: 'media', capturing: true },
      { ch: 'pingilot', v: 1, type: 'media', capturing: false },
    ]);
  });

  it('notification-shim.js posts hidden/fallback notifications and dispatches onclick', async () => {
    const posted: Array<Record<string, unknown>> = [];
    const doc = { hidden: true };
    class FakeSWReg {
      showNotification(_title: string, _options?: { body?: string; silent?: boolean }) {
        return Promise.resolve();
      }
    }
    const win: Record<string, unknown> = {
      ServiceWorkerRegistration: FakeSWReg,
      chrome: {
        webview: {
          postMessage(raw: string) {
            posted.push(JSON.parse(raw) as Record<string, unknown>);
          },
        },
      },
    };
    new Function('window', 'document', bridgeJs)(win, doc);
    new Function('window', 'document', notificationShimJs)(win, doc);

    const Notif = win.Notification as new (t: string, o?: { body?: string; tag?: string }) => {
      onclick: ((ev: unknown) => void) | null;
    };
    const clicked = vi.fn();
    const n = new Notif('Alice', { body: 'hi', tag: 't1' });
    n.onclick = clicked;

    expect(posted).toEqual([
      { ch: 'pingilot', v: 1, type: 'notification', title: 'Alice', body: 'hi', tag: 't1', silent: false },
    ]);

    const bridge = win.__pingilot as { _receive: (m: unknown) => void };
    bridge._receive({ type: 'notificationClick', tag: 't1' });
    expect(clicked).toHaveBeenCalledOnce();

    // An inbox click is strict: the exact tag or nothing. A toast click falls back to the latest.
    bridge._receive({ type: 'notificationClick', tag: 'gone', strict: true });
    bridge._receive({ type: 'notificationClick', strict: true });
    expect(clicked).toHaveBeenCalledOnce();
    bridge._receive({ type: 'notificationClick', tag: 't1', strict: true });
    expect(clicked).toHaveBeenCalledTimes(2);
    bridge._receive({ type: 'notificationClick', tag: 'gone' });
    expect(clicked).toHaveBeenCalledTimes(3);

    await FakeSWReg.prototype.showNotification.call({}, 'SW', { body: 'sw body', silent: true });
    expect(posted[1]).toEqual({
      ch: 'pingilot',
      v: 1,
      type: 'notification',
      title: 'SW',
      body: 'sw body',
      silent: true,
    });
  });

  it('notification-shim.js reports granted when native permission starts at default', async () => {
    class NativeDefaultNotification {
      static permission = 'default';
      static requestPermission = vi.fn(async () => 'default');
    }
    const win: Record<string, unknown> = {
      Notification: NativeDefaultNotification,
      chrome: { webview: { postMessage() {} } },
    };
    const doc = { hidden: false };
    new Function('window', 'document', bridgeJs)(win, doc);
    new Function('window', 'document', notificationShimJs)(win, doc);

    const Wrapped = win.Notification as {
      permission: string;
      requestPermission: (cb?: (p: string) => void) => Promise<string>;
    };
    expect(Wrapped.permission).toBe('granted');
    const cb = vi.fn();
    await expect(Wrapped.requestPermission(cb)).resolves.toBe('granted');
    expect(NativeDefaultNotification.requestPermission).toHaveBeenCalledOnce();
    expect(cb).toHaveBeenCalledWith('granted');
  });
});
