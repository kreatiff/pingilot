// Offline icon library. Logos: SVG Logos (full colour, CC0) and Simple Icons (mono, CC0).
// General icons: Tabler (MIT) with its own categories and tags. The data files are big,
// so they load only when the icon picker opens.

import { ICON_SIZE } from './appearance';

export type IconSet = 'logos' | 'simple-icons' | 'tabler';

export interface LibIcon {
  set: IconSet;
  /** Icon name inside its set, e.g. `slack` or `brand-slack`. */
  name: string;
  body: string;
  width: number;
  height: number;
  /** Mono icons use `currentColor` and take a tint. */
  mono: boolean;
  category: string;
  /** Lower-cased words for matching: the name first, then Tabler's tags. */
  key: string;
  tags: string;
}

/** The category that holds both logo sets. */
export const LOGOS = 'Logos';

interface IconifyData {
  icons: Record<string, { body: string; width?: number; height?: number }>;
  aliases?: Record<string, { parent: string }>;
  width?: number;
  height?: number;
}

interface TablerMeta {
  category?: string;
  tags?: string[];
}

function normalise(text: string): string {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
}

function expand(
  set: IconSet,
  data: IconifyData,
  describe: (name: string) => { category: string; tags: string } | null,
): LibIcon[] {
  const width = data.width ?? 24;
  const height = data.height ?? 24;
  const out: LibIcon[] = [];
  const add = (name: string, icon: IconifyData['icons'][string]) => {
    const about = describe(name);
    if (!about) return;
    out.push({
      set,
      name,
      body: icon.body,
      width: icon.width ?? width,
      height: icon.height ?? height,
      mono: set !== 'logos',
      category: about.category,
      key: normalise(name),
      tags: about.tags,
    });
  };
  for (const [name, icon] of Object.entries(data.icons)) add(name, icon);
  for (const [alias, { parent }] of Object.entries(data.aliases ?? {})) {
    const target = data.icons[parent];
    if (target) add(alias, target);
  }
  return out;
}

let loading: Promise<LibIcon[]> | null = null;

/** Every icon from all three sets, loaded once on first use. */
export function loadIcons(): Promise<LibIcon[]> {
  loading ??= Promise.all([
    import('@iconify-json/logos/icons.json'),
    import('@iconify-json/simple-icons/icons.json'),
    import('@iconify-json/tabler/icons.json'),
    import('@tabler/icons/icons.json'),
  ]).then(([logos, simple, tabler, meta]) => {
    const info = meta.default as unknown as Record<string, TablerMeta>;
    const logo = () => ({ category: LOGOS, tags: '' });
    return [
      ...expand('logos', logos.default as IconifyData, logo),
      ...expand('simple-icons', simple.default as IconifyData, logo),
      ...expand('tabler', tabler.default as IconifyData, (name) => {
        // Filled variants share their outline icon's category and tags.
        const about = info[name] ?? info[name.replace(/-filled$/, '')];
        // Tabler's own brand marks overlap the logo sets, so leave them out.
        if (about?.category === 'Brand') return null;
        return {
          category: about?.category ?? 'Other',
          tags: normalise((about?.tags ?? []).join(' ')),
        };
      }),
    ];
  });
  return loading;
}

/** Which icons a picker offers: everything, only general icons, or only logos. */
export type IconScope = 'all' | 'icons' | 'logos';

export function scopeIcons(all: LibIcon[], scope: IconScope): LibIcon[] {
  if (scope === 'all') return all;
  return all.filter((icon) => (icon.category === LOGOS) === (scope === 'logos'));
}

/** Categories present in `all`, with counts: Logos first, then the rest alphabetically. */
export function listCategories(all: LibIcon[]): { name: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const icon of all) counts.set(icon.category, (counts.get(icon.category) ?? 0) + 1);
  return [...counts.entries()]
    .map(([name, count]) => ({ name, count }))
    .sort((a, b) =>
      a.name === LOGOS ? -1 : b.name === LOGOS ? 1 : a.name.localeCompare(b.name),
    );
}

/**
 * Icons in `category` (all when empty) that match every word of `query` in their
 * name or tags, best first: exact name, names starting with the query, names
 * containing every word, then tag-only matches. Full-colour logos win ties.
 */
export function searchIcons(
  all: LibIcon[],
  query: string,
  category = '',
  limit = 200,
): LibIcon[] {
  const q = normalise(query);
  const pool = category ? all.filter((icon) => icon.category === category) : all;
  if (!q) return pool.slice(0, limit);
  const words = q.split(' ');
  const scored: { icon: LibIcon; score: number }[] = [];
  for (const icon of pool) {
    let score: number;
    if (words.every((w) => icon.key.includes(w))) {
      if (icon.key === q) score = 0;
      else if (icon.key.startsWith(q)) score = 1;
      else if (icon.key.split(' ').some((part) => part.startsWith(words[0] ?? ''))) score = 2;
      else score = 3;
    } else if (words.every((w) => icon.key.includes(w) || icon.tags.includes(w))) {
      score = 4;
    } else {
      continue;
    }
    scored.push({ icon, score: score * 2 + (icon.mono ? 1 : 0) });
  }
  scored.sort((a, b) => a.score - b.score || a.icon.name.length - b.icon.name.length);
  return scored.slice(0, limit).map((s) => s.icon);
}

/** A standalone SVG document for the icon, with `tint` applied to mono icons. */
export function iconSvg(
  icon: LibIcon,
  tint = '#ffffff',
  size?: number | { width: number; height: number },
): string {
  const body = icon.mono ? icon.body.replaceAll('currentColor', tint) : icon.body;
  const box = typeof size === 'number' ? { width: size, height: size } : size;
  const dims = box ? ` width="${box.width}" height="${box.height}"` : '';
  return (
    `<svg xmlns="http://www.w3.org/2000/svg"${dims} ` +
    `viewBox="0 0 ${icon.width} ${icon.height}">${body}</svg>`
  );
}

export function svgUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/** Draw the icon onto a transparent 96 px canvas with a little padding; return a PNG data URL. */
export async function rasteriseIcon(icon: LibIcon, tint?: string): Promise<string> {
  // Fit the icon inside the padded square keeping its own aspect ratio. The SVG is
  // rendered at exactly that size and drawn 1:1, so a non-square logo is never stretched.
  const pad = Math.round(ICON_SIZE * 0.1);
  const box = ICON_SIZE - pad * 2;
  const scale = Math.min(box / icon.width, box / icon.height);
  const width = Math.max(1, Math.round(icon.width * scale));
  const height = Math.max(1, Math.round(icon.height * scale));
  const image = new Image();
  image.decoding = 'async';
  image.src = svgUrl(iconSvg(icon, tint, { width, height }));
  await image.decode();
  const canvas = document.createElement('canvas');
  canvas.width = ICON_SIZE;
  canvas.height = ICON_SIZE;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('canvas is not available');
  ctx.drawImage(
    image,
    Math.round((ICON_SIZE - width) / 2),
    Math.round((ICON_SIZE - height) / 2),
    width,
    height,
  );
  return canvas.toDataURL('image/png');
}
