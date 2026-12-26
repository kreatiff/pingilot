// JS notification fallback and ServiceWorker showNotification override (M3).
// SPEC: "Notifications" (JS fallback) and ADR 0001 (hidden webviews drop
// native WebView2 NotificationReceived, so document.hidden notifications route
// through the bridge as well).
(() => {
  'use strict';
  const bridge = window.__pingilot;
  if (!bridge || window.__pingilotNotifWrapped) return;
  window.__pingilotNotifWrapped = true;

  const instances = new Map();
  const register = (tag, instance) => {
    if (instances.size >= 64) {
      const oldest = instances.keys().next().value;
      if (oldest !== undefined) instances.delete(oldest);
    }
    if (tag) instances.set(tag, instance);
    instances.set('__latest__', instance);
  };

  // `strict` (inbox clicks, possibly hours old): only the notification with that tag. Falling
  // back to the latest one could open the wrong conversation.
  const fireClick = (tag, strict) => {
    const exact = tag ? instances.get(tag) : undefined;
    const target = strict ? exact : exact || instances.get('__latest__');
    if (!target) return;
    try {
      if (typeof target.dispatchEvent === 'function' && target.__pingilotShim) {
        target.dispatchEvent({ type: 'click', target });
      } else if (typeof target.onclick === 'function') {
        target.onclick({ type: 'click', target });
      }
    } catch (_) {
      // Do not break the host page if its onclick handler throws.
    }
  };

  bridge.onMessage((msg) => {
    if (msg && msg.type === 'notificationClick') {
      fireClick(msg.tag || '', msg.strict === true);
    }
  });

  if (typeof window.ServiceWorkerRegistration === 'function') {
    const proto = window.ServiceWorkerRegistration.prototype;
    if (proto && typeof proto.showNotification === 'function') {
      proto.showNotification = function showNotification(title, options = {}) {
        const opts = options || {};
        bridge._post('notification', {
          title: String(title == null ? '' : title),
          body: String(opts.body == null ? '' : opts.body),
          tag: opts.tag == null ? undefined : String(opts.tag),
          silent: Boolean(opts.silent),
        });
        return Promise.resolve();
      };
    }
  }

  class ShimNotification {
    constructor(title, options = {}) {
      const opts = options || {};
      this.__pingilotShim = true;
      this.title = String(title == null ? '' : title);
      this.body = String(opts.body == null ? '' : opts.body);
      this.tag = opts.tag == null ? '' : String(opts.tag);
      this.silent = Boolean(opts.silent);
      this.onclick = null;
      this.onshow = null;
      this.onclose = null;
      this.onerror = null;
      this._listeners = new Map();
      register(this.tag, this);
      bridge._post('notification', {
        title: this.title,
        body: this.body,
        tag: this.tag || undefined,
        silent: this.silent,
      });
      Promise.resolve().then(() => {
        if (typeof this.onshow === 'function') {
          try {
            this.onshow({ type: 'show', target: this });
          } catch (_) {}
        }
      });
    }

    addEventListener(type, fn) {
      if (typeof fn !== 'function') return;
      if (!this._listeners.has(type)) this._listeners.set(type, new Set());
      this._listeners.get(type).add(fn);
    }

    removeEventListener(type, fn) {
      const set = this._listeners.get(type);
      if (set) set.delete(fn);
    }

    dispatchEvent(ev) {
      const handler = this[`on${ev.type}`];
      if (typeof handler === 'function') handler.call(this, ev);
      const set = this._listeners.get(ev.type);
      if (set) {
        for (const fn of set) fn.call(this, ev);
      }
      return true;
    }

    close() {
      if (typeof this.onclose === 'function') {
        try {
          this.onclose({ type: 'close', target: this });
        } catch (_) {}
      }
    }
  }

  const Native = window.Notification;
  function WrappedNotification(title, options = {}) {
    const useShim =
      !Native ||
      window.__pingilotUseJsNotifications === true ||
      (typeof document !== 'undefined' && document.hidden === true);
    if (useShim) {
      return new ShimNotification(title, options);
    }
    const inst = new Native(title, options);
    const opts = options || {};
    register(opts.tag == null ? '' : String(opts.tag), inst);
    return inst;
  }

  WrappedNotification.prototype = Native ? Native.prototype : ShimNotification.prototype;
  Object.defineProperty(WrappedNotification, 'permission', {
    get() {
      if (window.__pingilotUseJsNotifications === true || !Native || Native.permission === 'default') {
        return 'granted';
      }
      return Native.permission;
    },
  });
  WrappedNotification.requestPermission = (cb) => {
    let p;
    if (window.__pingilotUseJsNotifications === true || !Native) {
      p = Promise.resolve('granted');
    } else if (Native.permission === 'default') {
      p = Promise.resolve(Native.requestPermission())
        .catch(() => {})
        .then(() => 'granted');
    } else {
      p = Native.requestPermission();
    }
    if (typeof cb === 'function') p.then(cb);
    return p;
  };

  window.Notification = WrappedNotification;
})();
