// Offline brand logo library: SVG Logos (full colour) and Simple Icons (mono), both CC0.
// The two JSON files are big, so they load only when the icon picker opens.

import { ICON_SIZE } from './appearance';

export type BrandSet = 'logos' | 'simple-icons';

export interface BrandIcon {
  set: BrandSet;
  /** Icon name inside its set, e.g. `slack`. */
  name: string;
  body: string;
  width: number;
  height: number;
  /** Mono icons use `currentColor` and take a tint. */
  mono: boolean;
}

interface IconifyData {
  icons: Record<string, { body: string; width?: number; height?: number }>;
  aliases?: Record<string, { parent: string }>;
  width?: number;
  height?: number;
}

let loading: Promise<BrandIcon[]> | null = null;

function expand(set: BrandSet, data: IconifyData): BrandIcon[] {
  const width = data.width ?? 24;
  const height = data.height ?? 24;
  const make = (name: string, icon: IconifyData['icons'][string]): BrandIcon => ({
    set,
    name,
    body: icon.body,
    width: icon.width ?? width,
    height: icon.height ?? height,
    mono: set === 'simple-icons',
  });
  const list = Object.entries(data.icons).map(([name, icon]) => make(name, icon));
  for (const [alias, { parent }] of Object.entries(data.aliases ?? {})) {
    const target = data.icons[parent];
    if (target) list.push(make(alias, target));
  }
  return list;
}

/** Every logo from both sets, loaded once on first use. */
export function loadBrands(): Promise<BrandIcon[]> {
  loading ??= Promise.all([
    import('@iconify-json/logos/icons.json'),
    import('@iconify-json/simple-icons/icons.json'),
  ]).then(([logos, simple]) => [
    ...expand('logos', logos.default as IconifyData),
    ...expand('simple-icons', simple.default as IconifyData),
  ]);
  return loading;
}

function normalise(text: string): string {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim();
}

/**
 * Brands whose name matches every word of `query`, best first: exact name, then
 * names that start with the query, then the rest. With no query, the list in
 * its natural (alphabetical) order. Full-colour logos win ties with mono ones.
 */
export function searchBrands(all: BrandIcon[], query: string, limit = 200): BrandIcon[] {
  const q = normalise(query);
  if (!q) return all.slice(0, limit);
  const words = q.split(' ');
  const scored: { icon: BrandIcon; score: number }[] = [];
  for (const icon of all) {
    const name = normalise(icon.name);
    if (!words.every((w) => name.includes(w))) continue;
    let score = 3;
    if (name === q) score = 0;
    else if (name.startsWith(q)) score = 1;
    else if (name.split(' ').some((part) => part.startsWith(words[0] ?? ''))) score = 2;
    scored.push({ icon, score: score * 2 + (icon.mono ? 1 : 0) });
  }
  scored.sort((a, b) => a.score - b.score || a.icon.name.length - b.icon.name.length);
  return scored.slice(0, limit).map((s) => s.icon);
}

/** A standalone SVG document for the icon, with `tint` applied to mono icons. */
export function brandSvg(icon: BrandIcon, tint = '#ffffff', size?: number): string {
  const body = icon.mono ? icon.body.replaceAll('currentColor', tint) : icon.body;
  const dims = size ? ` width="${size}" height="${size}"` : '';
  return (
    `<svg xmlns="http://www.w3.org/2000/svg"${dims} ` +
    `viewBox="0 0 ${icon.width} ${icon.height}">${body}</svg>`
  );
}

export function svgUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/** Draw the icon onto a transparent 96 px canvas with a little padding; return a PNG data URL. */
export async function rasteriseBrand(icon: BrandIcon, tint?: string): Promise<string> {
  const image = new Image();
  image.decoding = 'async';
  image.src = svgUrl(brandSvg(icon, tint, ICON_SIZE));
  await image.decode();
  const canvas = document.createElement('canvas');
  canvas.width = ICON_SIZE;
  canvas.height = ICON_SIZE;
  const ctx = canvas.getContext('2d');
  if (!ctx) throw new Error('canvas is not available');
  const pad = Math.round(ICON_SIZE * 0.1);
  const box = ICON_SIZE - pad * 2;
  const scale = Math.min(box / icon.width, box / icon.height);
  const w = icon.width * scale;
  const h = icon.height * scale;
  ctx.drawImage(image, (ICON_SIZE - w) / 2, (ICON_SIZE - h) / 2, w, h);
  return canvas.toDataURL('image/png');
}
