import { describe, expect, it } from 'vitest';
import { type BrandIcon, brandSvg, searchBrands } from './brands';

function icon(name: string, mono = false): BrandIcon {
  return {
    set: mono ? 'simple-icons' : 'logos',
    name,
    body: mono ? '<path fill="currentColor" d="M0 0"/>' : '<path d="M0 0"/>',
    width: 24,
    height: 24,
    mono,
  };
}

const all = [
  icon('slack-icon'),
  icon('slack'),
  icon('slack', true),
  icon('slackware', true),
  icon('notion'),
  icon('google-calendar'),
  icon('microsoft-teams'),
];

describe('searchBrands', () => {
  it('ranks an exact name first and prefers full colour', () => {
    const names = searchBrands(all, 'slack').map((i) => `${i.set}:${i.name}`);
    expect(names.slice(0, 2)).toEqual(['logos:slack', 'simple-icons:slack']);
    expect(names).toContain('simple-icons:slackware');
  });

  it('needs every word to match, in any order', () => {
    expect(searchBrands(all, 'calendar google').map((i) => i.name)).toEqual(['google-calendar']);
    expect(searchBrands(all, 'teams microsoft')).toHaveLength(1);
    expect(searchBrands(all, 'zzz')).toEqual([]);
  });

  it('ignores case and punctuation, and honours the limit', () => {
    expect(searchBrands(all, ' SLACK-icon ')[0]?.name).toBe('slack-icon');
    expect(searchBrands(all, '', 3)).toHaveLength(3);
    expect(searchBrands(all, 'slack', 1)).toHaveLength(1);
  });
});

describe('brandSvg', () => {
  it('tints mono icons only', () => {
    expect(brandSvg(icon('x', true), '#ff0000')).toContain('fill="#ff0000"');
    expect(brandSvg(icon('x', true), '#ff0000')).not.toContain('currentColor');
    expect(brandSvg(icon('x'), '#ff0000')).not.toContain('#ff0000');
  });

  it('sets a size when asked', () => {
    expect(brandSvg(icon('x'), '#fff', 96)).toContain('width="96" height="96"');
    expect(brandSvg(icon('x'))).not.toContain('width=');
  });
});
