import type { WorkspaceSummary } from './api';

/** First letter (or digit) of a workspace name, upper-cased; "?" for a name with none. */
export function workspaceInitial(name: string): string {
  const match = name.trim().match(/[\p{L}\p{N}]/u);
  return match ? match[0].toUpperCase() : '?';
}

/** A stable colour per workspace id, for the first-letter fallback. */
export function workspaceColor(id: string): string {
  let hash = 0;
  for (let i = 0; i < id.length; i++) {
    hash = (hash * 31 + id.charCodeAt(i)) >>> 0;
  }
  return `hsl(${hash % 360} 55% 42%)`;
}

/** Unread direct messages in workspaces other than the one on screen. */
export function otherUnread(workspaces: WorkspaceSummary[]): { direct: number; indirect: number } {
  let direct = 0;
  let indirect = 0;
  for (const ws of workspaces) {
    if (ws.isActive) continue;
    direct += ws.unreadDirect;
    indirect += ws.unreadIndirect;
  }
  return { direct, indirect };
}

/** "5", "99+", or "" for none. */
export function countLabel(count: number): string {
  if (count <= 0) return '';
  return count > 99 ? '99+' : String(count);
}

/** The generated colour of `workspaceColor` as `#rrggbb`, for code that needs channels. */
export function workspaceColorHex(id: string): string {
  const match = workspaceColor(id).match(/hsl\((\d+) /);
  const h = match ? Number(match[1]) : 0;
  const s = 0.55;
  const l = 0.42;
  const a = s * Math.min(l, 1 - l);
  const f = (n: number) => {
    const k = (n + h / 30) % 12;
    return Math.round(255 * (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))));
  };
  return `#${[f(0), f(8), f(4)].map((c) => c.toString(16).padStart(2, '0')).join('')}`;
}
