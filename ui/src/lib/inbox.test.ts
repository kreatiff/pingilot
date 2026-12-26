import { describe, expect, it } from 'vitest';
import { formatWhen, inboxBadge, nextRow } from './inbox';

describe('inbox helpers', () => {
  it('caps the badge and hides it at zero', () => {
    expect([0, 1, 99, 100].map(inboxBadge)).toEqual(['', '1', '99', '99+']);
  });

  it('formats how long ago', () => {
    const now = Date.UTC(2026, 0, 10, 12);
    const min = 60_000;
    expect(formatWhen(now - 59_000, now)).toBe('just now');
    expect(formatWhen(now + min, now)).toBe('just now');
    expect(formatWhen(now - 59 * min, now)).toBe('59 min ago');
    expect(formatWhen(now - 23 * 60 * min, now)).toBe('23 h ago');
    expect(formatWhen(now - 48 * 60 * min, now)).toMatch(/8/);
  });

  it('moves between rows without wrapping', () => {
    expect(nextRow(0, 3, 'ArrowDown')).toBe(1);
    expect(nextRow(2, 3, 'ArrowDown')).toBe(2);
    expect(nextRow(0, 3, 'ArrowUp')).toBe(0);
    expect(nextRow(1, 3, 'End')).toBe(2);
    expect(nextRow(1, 3, 'Home')).toBe(0);
    expect(nextRow(1, 3, 'a')).toBeNull();
    expect(nextRow(0, 0, 'ArrowDown')).toBeNull();
  });
});
