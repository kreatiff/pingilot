// Pure helpers for the M4 Diagnostics view. No Tauri imports so they stay unit-testable.
import type { DiagnosticsRow } from './api';

const UNITS = ['B', 'KB', 'MB', 'GB'];

/** `null` means "no estimate": renderers can be shared, so memory is approximate. */
export function formatBytes(bytes: number | null): string {
  if (bytes === null) return 'n/a';
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return unit === 0 ? `${Math.round(value)} B` : `${value.toFixed(1)} ${UNITS[unit]}`;
}

export function formatIdle(secs: number | null): string {
  if (secs === null) return 'never';
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m`;
  return `${Math.floor(mins / 60)}h ${mins % 60}m`;
}

/**
 * Plain-text table for "Copy diagnostics". Redacted by construction: rows
 * carry only recipe ids (never names, URLs or page titles), and services are
 * numbered per recipe so two Gmail accounts stay distinguishable.
 */
export function formatDiagnostics(rows: DiagnosticsRow[], appVersion: string | null): string {
  const seen = new Map<string, number>();
  const lines = [`Pingilot ${appVersion ?? 'unknown'} diagnostics`];
  lines.push('service | state | memory (approx) | unread | idle | crashes');
  for (const row of rows) {
    const n = (seen.get(row.recipeId) ?? 0) + 1;
    seen.set(row.recipeId, n);
    lines.push(
      [
        `${row.recipeId} #${n}`,
        row.state,
        formatBytes(row.approxMemoryBytes),
        String(row.unread),
        formatIdle(row.idleSecs),
        String(row.crashCount),
      ].join(' | '),
    );
  }
  return lines.join('\n');
}
