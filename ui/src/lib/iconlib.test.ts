import { describe, expect, it } from 'vitest';
import { LOGOS, type LibIcon, iconSvg, listCategories, scopeIcons, searchIcons } from './iconlib';

function icon(name: string, over: Partial<LibIcon> = {}): LibIcon {
  const mono = over.mono ?? false;
  return {
    set: mono ? 'simple-icons' : 'logos',
    name,
    body: mono ? '<path fill="currentColor" d="M0 0"/>' : '<path d="M0 0"/>',
    width: 24,
    height: 24,
    mono,
    category: LOGOS,
    key: name.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim(),
    tags: '',
    ...over,
  };
}

const all = [
  icon('slack-icon'),
  icon('slack'),
  icon('slack', { mono: true }),
  icon('slackware', { mono: true }),
  icon('notion'),
  icon('google-calendar'),
  icon('microsoft-teams'),
  icon('home', { set: 'tabler', mono: true, category: 'Buildings', tags: 'house building' }),
  icon('mail', { set: 'tabler', mono: true, category: 'Communication', tags: 'email envelope' }),
  icon('mail-filled', { set: 'tabler', mono: true, category: 'Communication', tags: 'email' }),
];

describe('searchIcons', () => {
  it('ranks an exact name first and prefers full colour', () => {
    const names = searchIcons(all, 'slack').map((i) => `${i.set}:${i.name}`);
    expect(names.slice(0, 2)).toEqual(['logos:slack', 'simple-icons:slack']);
    expect(names).toContain('simple-icons:slackware');
  });

  it('needs every word to match, in any order', () => {
    expect(searchIcons(all, 'calendar google').map((i) => i.name)).toEqual(['google-calendar']);
    expect(searchIcons(all, 'teams microsoft')).toHaveLength(1);
    expect(searchIcons(all, 'zzz')).toEqual([]);
  });

  it('ignores case and punctuation, and honours the limit', () => {
    expect(searchIcons(all, ' SLACK-icon ')[0]?.name).toBe('slack-icon');
    expect(searchIcons(all, '', '', 3)).toHaveLength(3);
    expect(searchIcons(all, 'slack', '', 1)).toHaveLength(1);
  });

  it('finds icons by tag, after the ones named for the query', () => {
    expect(searchIcons(all, 'house').map((i) => i.name)).toEqual(['home']);
    expect(searchIcons(all, 'email').map((i) => i.name)).toEqual(['mail', 'mail-filled']);
    const names = searchIcons(all, 'mail').map((i) => i.name);
    expect(names).toEqual(['mail', 'mail-filled']);
  });

  it('filters by category', () => {
    expect(searchIcons(all, '', 'Buildings').map((i) => i.name)).toEqual(['home']);
    expect(searchIcons(all, 'mail', LOGOS)).toEqual([]);
    expect(searchIcons(all, 'slack', LOGOS).length).toBeGreaterThan(0);
  });
});

describe('scopeIcons', () => {
  it('splits logos from general icons', () => {
    expect(scopeIcons(all, 'all')).toHaveLength(all.length);
    const logos = scopeIcons(all, 'logos');
    expect(logos).toHaveLength(7);
    expect(logos.every((i) => i.category === LOGOS)).toBe(true);
    const general = scopeIcons(all, 'icons');
    expect(general.map((i) => i.name)).toEqual(['home', 'mail', 'mail-filled']);
  });

  it('keeps categories honest for each scope', () => {
    expect(listCategories(scopeIcons(all, 'icons')).map((c) => c.name)).toEqual([
      'Buildings',
      'Communication',
    ]);
    expect(listCategories(scopeIcons(all, 'logos')).map((c) => c.name)).toEqual([LOGOS]);
  });
});

describe('listCategories', () => {
  it('puts Logos first, then the rest alphabetically, with counts', () => {
    expect(listCategories(all)).toEqual([
      { name: LOGOS, count: 7 },
      { name: 'Buildings', count: 1 },
      { name: 'Communication', count: 2 },
    ]);
  });
});

describe('iconSvg', () => {
  it('tints mono icons only', () => {
    expect(iconSvg(icon('x', { mono: true }), '#ff0000')).toContain('fill="#ff0000"');
    expect(iconSvg(icon('x', { mono: true }), '#ff0000')).not.toContain('currentColor');
    expect(iconSvg(icon('x'), '#ff0000')).not.toContain('#ff0000');
  });

  it('keeps a wide icon aspect ratio when given a box', () => {
    const wide = icon('wide', { width: 200, height: 100 });
    const svg = iconSvg(wide, '#fff', { width: 76, height: 38 });
    expect(svg).toContain('width="76" height="38"');
    expect(svg).toContain('viewBox="0 0 200 100"');
  });

  it('sets a size when asked', () => {
    expect(iconSvg(icon('x'), '#fff', 96)).toContain('width="96" height="96"');
    expect(iconSvg(icon('x'))).not.toContain('width=');
  });
});
