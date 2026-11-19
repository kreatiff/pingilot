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
