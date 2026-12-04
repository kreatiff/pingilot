import { describe, expect, it } from 'vitest';
import { SWATCHES, inkFor } from './appearance';

describe('inkFor', () => {
  it('picks dark text on light backgrounds and light text on dark ones', () => {
    expect(inkFor('#ffffff')).toBe('#111827');
    expect(inkFor('#f2b544')).toBe('#111827');
    expect(inkFor('#000000')).toBe('#ffffff');
    expect(inkFor('#3b82f6')).toBe('#ffffff');
    expect(inkFor('#111827')).toBe('#ffffff');
  });

  it('leaves the default colour alone for missing or malformed values', () => {
    expect(inkFor(null)).toBeUndefined();
    expect(inkFor(undefined)).toBeUndefined();
    expect(inkFor('')).toBeUndefined();
    expect(inkFor('red')).toBeUndefined();
    expect(inkFor('#fff')).toBeUndefined();
  });

  it('every swatch is a valid #rrggbb', () => {
    for (const swatch of SWATCHES) expect(swatch).toMatch(/^#[0-9a-f]{6}$/);
  });
});

import { contrastRatio, parseHex, workspaceTints } from './appearance';

describe('workspaceTints', () => {
  const hexes = ['#ef4444', '#3b82f6', '#111827', '#ffffff', '#22c55e', '#64748b'];
  it('reaches 3:1 for the glyph on both rail backgrounds', () => {
    for (const dark of [true, false]) {
      const bg = dark ? [0x11, 0x14, 0x1b] : [0xf4, 0xf5, 0xf8];
      for (const hex of hexes) {
        const base = parseHex(hex)!;
        const fill = base.map((c, i) => bg[i]! + (c - bg[i]!) * 0.16) as [number, number, number];
        const tint = parseHex(workspaceTints(hex, dark).tint)!;
        expect(contrastRatio(tint, fill), `${hex} dark=${dark}`).toBeGreaterThanOrEqual(3);
      }
    }
  });
  it('uses 16% and 26% alpha fills and a 50% edge', () => {
    const t = workspaceTints('#3b82f6');
    expect(t.fill).toMatch(/, 0\.16\)$/);
    expect(t.fillStrong).toMatch(/, 0\.26\)$/);
    expect(t.edge).toMatch(/, 0\.5\)$/);
  });
  it('falls back for a bad colour', () => {
    expect(workspaceTints('red').tint).toMatch(/^#[0-9a-f]{6}$/);
  });
});
