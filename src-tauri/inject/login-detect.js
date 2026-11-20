// Pingilot login-form detector (SPEC "Password manager: 1Password", Triggers). Watches for a
// visible password or one-time-code field and tells Rust, which may then offer the fill bar.
// It never reads a value and never fills anything: secrets only arrive through a Rust
// ExecuteScript after a user action. A page can forge this message; the worst that does is
// show the bar. Plain ES2020, no build step.
(() => {
  'use strict';
  if (window.__pingilotLoginDetect) return;
  window.__pingilotLoginDetect = true;

  const DEBOUNCE_MS = 500;
  const otpHint = /otp|one.?time|verification|2fa|totp|authenticator|security.?code|passcode/i;

  // Google: identifier / identifierId; Microsoft: loginfmt; the rest are the usual names.
  const usernameName = /^(identifier|identifierId|loginfmt|username|user|userid|login)$/i;

  const visible = (el) => {
    if (el.disabled || el.readOnly) return false;
    const box = el.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) return false;
    const style = getComputedStyle(el);
    return style.visibility !== 'hidden' && style.display !== 'none';
  };

  const scan = () => {
    const inputs = Array.from(document.querySelectorAll('input')).filter(visible);
    const password = inputs.some((el) => el.type === 'password');
    const otp = inputs.some(
      (el) =>
        el.type !== 'password' &&
        ((el.getAttribute('autocomplete') || '').toLowerCase().includes('one-time-code') ||
          (['text', 'tel', 'number'].includes(el.type) &&
            otpHint.test([el.name, el.id, el.placeholder, el.getAttribute('aria-label')].join(' ')))),
    );
    // A bare username step (Google's and Microsoft's first page) has no password field. It counts
    // as a sign-in form too, so the bar is offered there; the message flag still means "sign-in".
    const usernameStep = inputs.some(
      (el) =>
        el.type !== 'password' &&
        ['text', 'email', 'tel'].includes(el.type) &&
        ((el.getAttribute('autocomplete') || '').toLowerCase().split(/\s+/).includes('username') ||
          usernameName.test(el.name) ||
          usernameName.test(el.id)),
    );
    return { password: password || usernameStep, otp };
  };

  // Start from "no login form": pages without one never post anything.
  let last = 'false,false';
  let timer = 0;
  const check = () => {
    timer = 0;
    const now = scan();
    const key = now.password + ',' + now.otp;
    if (key === last) return;
    last = key;
    const bridge = window.__pingilot;
    if (bridge && typeof bridge._post === 'function') {
      bridge._post('loginForm', { password: now.password, otp: now.otp });
    }
  };
  const schedule = () => {
    if (!timer) timer = setTimeout(check, DEBOUNCE_MS);
  };

  const start = () => {
    new MutationObserver(schedule).observe(document.documentElement, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['type', 'style', 'class', 'hidden', 'disabled'],
    });
    schedule();
  };
  if (document.documentElement) start();
  else document.addEventListener('DOMContentLoaded', start, { once: true });
})();
