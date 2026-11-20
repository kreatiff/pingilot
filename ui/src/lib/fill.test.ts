// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import fillJs from '../../../src-tauri/inject/fill.js?raw';
import loginDetectJs from '../../../src-tauri/inject/login-detect.js?raw';

type Payload = {
  origin: string;
  username?: string | null;
  password?: string | null;
  otp?: string | null;
  submit?: boolean;
};

function runFill(payload: Payload): string {
  const fn = new Function(`return (${fillJs.trim().replace(/;$/, '')});`)() as (p: Payload) => string;
  return fn({ username: null, password: null, otp: null, submit: false, ...payload });
}

// jsdom has no layout: give every element a box unless it is hidden by CSS.
beforeEach(() => {
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(
    () => ({ width: 100, height: 20, top: 0, left: 0, right: 100, bottom: 20, x: 0, y: 0, toJSON() {} }) as DOMRect,
  );
});
afterEach(() => {
  vi.restoreAllMocks();
  document.body.innerHTML = '';
});

describe('fill.js', () => {
  it('fills username and password and fires the events frameworks listen for', () => {
    document.body.innerHTML =
      '<form><input id="u" type="email" /><input id="p" type="password" /></form>';
    const seen: string[] = [];
    for (const type of ['input', 'change']) {
      document.getElementById('p')!.addEventListener(type, () => seen.push(type));
    }
    expect(runFill({ origin: location.origin, username: 'alice', password: 'hunter2' })).toBe(
      'filled:username,password',
    );
    expect((document.getElementById('u') as HTMLInputElement).value).toBe('alice');
    expect((document.getElementById('p') as HTMLInputElement).value).toBe('hunter2');
    expect(seen).toEqual(['input', 'change']);
  });

  it('refuses to run when the page is on another host than the one triggered', () => {
    document.body.innerHTML = '<input id="p" type="password" />';
    expect(runFill({ origin: 'https://somewhere-else.example', password: 'x' })).toBe('host-changed');
    expect((document.getElementById('p') as HTMLInputElement).value).toBe('');
  });

  it('refuses a different scheme or port on the same host, and subframes', () => {
    document.body.innerHTML = '<input id="p" type="password" />';
    const other = location.origin.startsWith('https') ? location.origin.replace('https', 'http') : location.origin.replace('http', 'https');
    expect(runFill({ origin: other, password: 'x' })).toBe('host-changed');
    expect(runFill({ origin: `${location.origin}:9`, password: 'x' })).toBe('host-changed');
    const top = Object.getOwnPropertyDescriptor(window, 'top');
    Object.defineProperty(window, 'top', { value: {}, configurable: true });
    expect(runFill({ origin: location.origin, password: 'x' })).toBe('subframe');
    if (top) Object.defineProperty(window, 'top', top);
    expect((document.getElementById('p') as HTMLInputElement).value).toBe('');
  });

  it('fills only the field a step shows (Google email step, then password step)', () => {
    document.body.innerHTML = '<input id="e" type="email" />';
    expect(runFill({ origin: location.origin, username: 'a@b.c', password: 'pw' })).toBe('filled:username');
    document.body.innerHTML = '<input id="p" type="password" />';
    expect(runFill({ origin: location.origin, username: 'a@b.c', password: 'pw' })).toBe('filled:password');
  });

  it('skips hidden and disabled fields and picks the text input before the password', () => {
    document.body.innerHTML = `
      <input id="decoy" type="text" style="display:none" />
      <input id="off" type="text" disabled />
      <input id="login" type="text" />
      <input id="p" type="password" />`;
    runFill({ origin: location.origin, username: 'bob', password: 'pw' });
    expect((document.getElementById('decoy') as HTMLInputElement).value).toBe('');
    expect((document.getElementById('off') as HTMLInputElement).value).toBe('');
    expect((document.getElementById('login') as HTMLInputElement).value).toBe('bob');
  });

  it('fills a one-time code field, by autocomplete hint or by name', () => {
    document.body.innerHTML = '<input id="c" autocomplete="one-time-code" />';
    expect(runFill({ origin: location.origin, otp: '123456' })).toBe('filled:otp');
    expect((document.getElementById('c') as HTMLInputElement).value).toBe('123456');
    document.body.innerHTML = '<input id="c2" type="text" name="totp_code" />';
    expect(runFill({ origin: location.origin, otp: '654321' })).toBe('filled:otp');
  });

  it('does nothing when there is nothing to fill, and submits only when asked', () => {
    document.body.innerHTML = '<p>No form here</p>';
    expect(runFill({ origin: location.origin, password: 'x' })).toBe('nothing-to-fill');

    document.body.innerHTML = '<form id="f"><input type="text" /><input type="password" /></form>';
    const form = document.getElementById('f') as HTMLFormElement;
    const submit = vi.fn();
    form.requestSubmit = submit;
    runFill({ origin: location.origin, username: 'a', password: 'b' });
    expect(submit).not.toHaveBeenCalled();
    runFill({ origin: location.origin, username: 'a', password: 'b', submit: true });
    expect(submit).toHaveBeenCalledOnce();
  });

  it('writes secrets as values only, never into the markup', () => {
    document.body.innerHTML = '<input id="p" type="password" />';
    runFill({ origin: location.origin, password: '"><script>x</script>' });
    expect(document.body.innerHTML).not.toContain('script');
    expect((document.getElementById('p') as HTMLInputElement).value).toBe('"><script>x</script>');
  });
});

describe('login-detect.js', () => {
  function install() {
    const posted: Array<{ type: string; payload: Record<string, unknown> }> = [];
    (window as unknown as Record<string, unknown>).__pingilot = {
      _post: (type: string, payload: Record<string, unknown>) => posted.push({ type, payload }),
    };
    delete (window as unknown as Record<string, unknown>).__pingilotLoginDetect;
    new Function(loginDetectJs)();
    return posted;
  }

  it('reports a password form once, debounced, without reading any value', async () => {
    vi.useFakeTimers();
    document.body.innerHTML = '<input type="password" value="secret" />';
    const posted = install();
    expect(posted).toEqual([]);
    await vi.advanceTimersByTimeAsync(500);
    expect(posted).toEqual([{ type: 'loginForm', payload: { password: true, otp: false } }]);
    expect(JSON.stringify(posted)).not.toContain('secret');

    // An unrelated change does not repeat the message.
    document.body.appendChild(document.createElement('div'));
    await vi.advanceTimersByTimeAsync(600);
    expect(posted).toHaveLength(1);
    vi.useRealTimers();
  });

  it('notices a form that appears later and one-time-code fields', async () => {
    vi.useFakeTimers();
    document.body.innerHTML = '<p>loading</p>';
    const posted = install();
    await vi.advanceTimersByTimeAsync(600);
    expect(posted).toEqual([]);
    document.body.innerHTML = '<input autocomplete="one-time-code" />';
    await vi.advanceTimersByTimeAsync(600);
    expect(posted).toEqual([{ type: 'loginForm', payload: { password: false, otp: true } }]);
    vi.useRealTimers();
  });

  it('treats a username-only first step (Google, Microsoft) as a sign-in form', async () => {
    vi.useFakeTimers();
    document.body.innerHTML = '<input type="email" name="identifier" id="identifierId" />';
    const posted = install();
    await vi.advanceTimersByTimeAsync(600);
    expect(posted).toEqual([{ type: 'loginForm', payload: { password: true, otp: false } }]);
    vi.useRealTimers();
  });

  it('does not treat an ordinary email box as a sign-in form', async () => {
    vi.useFakeTimers();
    document.body.innerHTML = '<input type="email" name="newsletter" placeholder="you@example.com" />';
    const posted = install();
    await vi.advanceTimersByTimeAsync(600);
    expect(posted).toEqual([]);
    vi.useRealTimers();
  });
});
