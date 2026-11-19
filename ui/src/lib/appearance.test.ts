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
