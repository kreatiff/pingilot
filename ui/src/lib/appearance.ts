// Helpers for a service's custom rail icon and box background.

export interface Appearance {
  text: string | null;
  image: string | null;
  background: string | null;
}

export const EMPTY_APPEARANCE: Appearance = { text: null, image: null, background: null };

/** Ready-made box colours offered in the picker. */
export const SWATCHES = [
  '#ef4444',
  '#f97316',
  '#f2b544',
  '#22c55e',
  '#06b6d4',
  '#3b82f6',
  '#8b5cf6',
  '#ec4899',
  '#64748b',
  '#111827',
  '#ffffff',
] as const;

/** Black or white, whichever reads better on `background` (`#rrggbb`). */
export function inkFor(background: string | null | undefined): string | undefined {
  if (!background || !/^#[0-9a-fA-F]{6}$/.test(background)) return undefined;
  const channel = (i: number) => {
    const c = parseInt(background.slice(1 + i * 2, 3 + i * 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  const luminance = 0.2126 * channel(0) + 0.7152 * channel(1) + 0.0722 * channel(2);
  return luminance > 0.45 ? '#111827' : '#ffffff';
}

/** Longest edge of a stored picture; the rail shows it at 24 to 32 px. */
export const ICON_SIZE = 96;

/** Crop to a centred square and scale a picked file to a small PNG data URL. */
export async function fileToIconDataUrl(file: File): Promise<string> {
  const bitmap = await createImageBitmap(file);
  try {
    const side = Math.min(bitmap.width, bitmap.height);
    const canvas = document.createElement('canvas');
    canvas.width = ICON_SIZE;
    canvas.height = ICON_SIZE;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('canvas is not available');
    ctx.drawImage(
      bitmap,
      (bitmap.width - side) / 2,
      (bitmap.height - side) / 2,
      side,
      side,
      0,
      0,
      ICON_SIZE,
      ICON_SIZE,
    );
    return canvas.toDataURL('image/png');
  } finally {
    bitmap.close();
  }
}

// ---- Workspace folder colours -------------------------------------------------

type Rgb = [number, number, number];

/** `#rrggbb` to 0..255 channels; null for anything else. */
export function parseHex(hex: string): Rgb | null {
  if (!/^#[0-9a-fA-F]{6}$/.test(hex)) return null;
  return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as Rgb;
}

function toHex([r, g, b]: Rgb): string {
  return `#${[r, g, b].map((c) => Math.round(c).toString(16).padStart(2, '0')).join('')}`;
}

function luminanceOf(rgb: Rgb): number {
  const [r = 0, g = 0, b = 0] = rgb.map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio between two opaque colours. */
export function contrastRatio(a: Rgb, b: Rgb): number {
  const la = luminanceOf(a);
  const lb = luminanceOf(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

function mix(from: Rgb, to: Rgb, t: number): Rgb {
  return [0, 1, 2].map((i) => from[i]! + (to[i]! - from[i]!) * t) as Rgb;
}

export interface WorkspaceTints {
  /** Open-folder container fill (colour at 16% alpha). */
  fill: string;
  /** Collapsed-tile fill (colour at 26% alpha). */
  fillStrong: string;
  /** Border: the colour lightened, at 50% alpha. */
  edge: string;
  /** Glyph colour that reaches 3:1 against the fill over the rail background. */
  tint: string;
}

const RAIL_BG_DARK: Rgb = [0x11, 0x14, 0x1b];
const RAIL_BG_LIGHT: Rgb = [0xf4, 0xf5, 0xf8];

/**
 * Derive the folder colours from a workspace colour (`#rrggbb`). `dark` says which rail
 * background the fill sits on; the tint moves toward white on dark and toward black on light
 * until it reaches 3:1 against the composited fill.
 */
export function workspaceTints(hex: string, dark = true): WorkspaceTints {
  const base = parseHex(hex) ?? [0x64, 0x74, 0x8b];
  const bg = dark ? RAIL_BG_DARK : RAIL_BG_LIGHT;
  const rgba = (c: Rgb, a: number) => `rgba(${Math.round(c[0])}, ${Math.round(c[1])}, ${Math.round(c[2])}, ${a})`;
  const fillOver = mix(bg, base, 0.16);
  const toward: Rgb = dark ? [255, 255, 255] : [0, 0, 0];
  let tint = base;
  for (let t = 0; t <= 1 && contrastRatio(tint, fillOver) < 3; t += 0.05) {
    tint = mix(base, toward, t);
  }
  if (contrastRatio(tint, fillOver) < 3) tint = toward;
  return {
    fill: rgba(base, 0.16),
    fillStrong: rgba(base, 0.26),
    edge: rgba(mix(base, [255, 255, 255], dark ? 0.35 : 0.1), 0.5),
    tint: toHex(tint),
  };
}
