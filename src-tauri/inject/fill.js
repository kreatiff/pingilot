// Pingilot 1Password fill (SPEC "Password manager: 1Password", Fill). One function expression:
// Rust calls it through ExecuteScript with the payload as JSON, right after a user action, and
// drops the script afterwards. Secrets are only ever in `payload`; nothing is stored or posted.
// Plain ES2020, no build step.
(payload) => {
  'use strict';

  // Bound to the exact origin (scheme, host, port) the user acted on, and to the top frame:
  // never fill after a redirect or into an embedded frame.
  if (window.top !== window) return 'subframe';
  if (location.origin !== payload.origin) return 'host-changed';

  const visible = (el) => {
    if (el.disabled || el.readOnly) return false;
    const box = el.getBoundingClientRect();
    if (box.width === 0 || box.height === 0) return false;
    const style = getComputedStyle(el);
    return style.visibility !== 'hidden' && style.display !== 'none';
  };
  const inputs = Array.from(document.querySelectorAll('input')).filter(visible);
  const textLike = (el) => ['text', 'email', 'tel', 'search', 'number'].includes(el.type);
  const tokens = (el) => (el.getAttribute('autocomplete') || '').toLowerCase().split(/\s+/);

  const password = inputs.find((el) => el.type === 'password');
  const otpHint = /otp|one.?time|verification|2fa|totp|authenticator|security.?code|passcode/i;
  const otp = inputs.find(
    (el) =>
      el !== password &&
      (tokens(el).includes('one-time-code') ||
        (textLike(el) &&
          otpHint.test([el.name, el.id, el.placeholder, el.getAttribute('aria-label')].join(' ')))),
  );
  const username =
    inputs.find((el) => el !== otp && (tokens(el).includes('username') || el.type === 'email')) ||
    (password
      ? inputs
          .slice(0, inputs.indexOf(password))
          .reverse()
          .find((el) => el !== otp && textLike(el))
      : inputs.find((el) => el !== otp && textLike(el)));

  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  const filled = [];
  let last = null;
  const put = (name, el, value) => {
    if (!el || typeof value !== 'string' || value === '') return;
    // The native setter, then events: React and Vue only notice changes made this way.
    setter.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    filled.push(name);
    last = el;
  };

  put('username', username, payload.username);
  put('password', password, payload.password);
  put('otp', otp, payload.otp);

  if (payload.submit && last) {
    const form = last.form;
    if (form && typeof form.requestSubmit === 'function') form.requestSubmit();
  }
  return filled.length ? 'filled:' + filled.join(',') : 'nothing-to-fill';
}
