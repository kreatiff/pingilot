import { describe, expect, it } from 'vitest';
import type { DiagnosticsRow } from './api';
import { formatBytes, formatDiagnostics, formatIdle } from './diagnostics';

const row = (over: Partial<DiagnosticsRow>): DiagnosticsRow => ({
  id: 'x',
  recipeId: 'gmail',
  state: 'background',
  approxMemoryBytes: 150 * 1024 * 1024,
  unread: 2,
  idleSecs: 90,
  crashCount: 0,
  ...over,
});

describe('diagnostics formatting', () => {
  it('formats bytes and unknown memory', () => {
    expect(formatBytes(null)).toBe('n/a');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(150 * 1024 * 1024)).toBe('150.0 MB');
    expect(formatBytes(3 * 1024 ** 3)).toBe('3.0 GB');
  });

  it('formats idle time', () => {
    expect(formatIdle(null)).toBe('never');
    expect(formatIdle(45)).toBe('45s');
    expect(formatIdle(90)).toBe('1m');
    expect(formatIdle(3 * 3600 + 5 * 60)).toBe('3h 5m');
  });

  it('numbers services per recipe and never includes names or ids', () => {
    const text = formatDiagnostics(
      [
        row({ id: 'secret-uuid-1' }),
        row({ id: 'secret-uuid-2', state: 'suspended', approxMemoryBytes: null, idleSecs: null }),
        row({ id: 'secret-uuid-3', recipeId: 'slack', crashCount: 2 }),
      ],
      '0.1.0',
    );
    expect(text).toContain('Pingilot 0.1.0 diagnostics');
    expect(text).toContain('gmail #1 | background | 150.0 MB | 2 | 1m | 0');
    expect(text).toContain('gmail #2 | suspended | n/a | 2 | never | 0');
    expect(text).toContain('slack #1 | background | 150.0 MB | 2 | 1m | 2');
    expect(text).not.toContain('secret-uuid');
  });
});
