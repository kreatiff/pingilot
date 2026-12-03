// Pure model for the rail's workspace folders. No DOM, no Tauri: see rail.test.ts.
import type { ServiceSummary, WorkspaceSummary } from './api';
import { countLabel } from './workspace';

export type RowPosition = 'only' | 'top' | 'mid' | 'bottom';

/** Corner class of row `index` among `total` rows of one continuous folder container. */
export function rowPosition(index: number, total: number): RowPosition {
  if (total <= 1) return 'only';
  if (index === 0) return 'top';
  return index === total - 1 ? 'bottom' : 'mid';
}

export interface RailFolder {
  workspace: WorkspaceSummary;
  /** 1-based, for the Ctrl+Alt+N hint; null past 9. */
  shortcutIndex: number | null;
  open: boolean;
  /** The workspace on screen. It stays active while collapsed. */
  active: boolean;
  services: ServiceSummary[];
  unreadDirect: number;
  unreadIndirect: number;
  /** The first four services' slots in the collapsed 2x2 preview. */
  previews: (ServiceSummary | null)[];
}

export interface RailModel {
  /** One workspace: no folder chrome, just the service list. */
  flat: boolean;
  folders: RailFolder[];
}

export interface RailInput {
  workspaces: WorkspaceSummary[];
  /** Every service in every workspace, in order. */
  services: ServiceSummary[];
  /** The one open folder; null means every folder is collapsed. Ignored with a single workspace. */
  openWorkspaceId: string | null;
}

export function buildRail({ workspaces, services, openWorkspaceId }: RailInput): RailModel {
  const activeId = (workspaces.find((w) => w.isActive) ?? workspaces[0])?.id ?? null;
  const folders = workspaces.map((workspace, i): RailFolder => {
    const own = services.filter((s) => s.workspaceId === workspace.id);
    const previews: (ServiceSummary | null)[] = [0, 1, 2, 3].map((n) => own[n] ?? null);
    return {
      workspace,
      shortcutIndex: i < 9 ? i + 1 : null,
      open: workspace.id === openWorkspaceId,
      active: workspace.id === activeId,
      services: own,
      unreadDirect: own.reduce((sum, s) => sum + s.directCount, 0),
      unreadIndirect: own.reduce((sum, s) => sum + s.indirectCount, 0),
      previews,
    };
  });
  return { flat: workspaces.length <= 1, folders };
}

// ---- Account letters (two Gmail accounts) ---------------------------------------

function escapeRegex(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** The part of a service name that tells accounts apart: "Gmail Work" with recipe "Gmail" is "Work". */
export function accountLabel(name: string, recipeName: string | undefined): string {
  const trimmed = name.trim();
  if (!recipeName) return trimmed;
  const stripped = trimmed
    .replace(new RegExp(escapeRegex(recipeName.trim()), 'i'), '')
    .replace(/^[\s\-–—:|()[\]·.,]+|[\s\-–—:|()[\]·.,]+$/g, '')
    .trim();
  return stripped;
}

/**
 * Corner letters for services that share a recipe within one workspace. Services with a
 * unique recipe get none. A letter that two services would share becomes 1, 2, … for the
 * colliding group, in list order. Pure function of names; nothing is stored.
 */
export function accountLetters(
  services: ServiceSummary[],
  recipeNames: ReadonlyMap<string, string>,
): Map<string, string> {
  const out = new Map<string, string>();
  const byRecipe = new Map<string, ServiceSummary[]>();
  for (const s of services) byRecipe.set(s.recipeId, [...(byRecipe.get(s.recipeId) ?? []), s]);
  for (const group of byRecipe.values()) {
    if (group.length < 2) continue;
    const letters = group.map((s) => {
      const label = accountLabel(s.name, recipeNames.get(s.recipeId));
      return label.match(/[\p{L}\p{N}]/u)?.[0].toUpperCase() ?? '';
    });
    const counts = new Map<string, number>();
    for (const l of letters) counts.set(l, (counts.get(l) ?? 0) + 1);
    let next = 1;
    group.forEach((s, i) => {
      const l = letters[i];
      if (l && counts.get(l) === 1) out.set(s.id, l);
      else out.set(s.id, String(next++));
    });
  }
  return out;
}

// ---- Tooltip text ------------------------------------------------------------------

function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? '' : 's'}`;
}

/** " · "-joined facts about a service; counts only, never notification text. */
export function serviceSubline(service: ServiceSummary, label?: string): string {
  const parts: string[] = [];
  if (label) parts.push(label);
  if (service.directCount > 0) parts.push(`${service.directCount} unread`);
  if (!service.enabled) parts.push('Disabled');
  else if (service.state === 'suspended') parts.push('Sleeping');
  else if (service.state === 'unloaded') parts.push('Not loaded');
  else if (service.state === 'crashed') parts.push('Crashed');
  if (service.enabled && !service.notificationsEnabled) parts.push('Muted');
  return parts.length > 0 ? parts.join(' · ') : 'Running';
}

export function serviceShortcut(index: number): string | null {
  return index >= 0 && index < 9 ? `Ctrl+${index + 1}` : null;
}

/** Multi-line native tooltip (`title`) for a service tile. */
export function serviceTooltip(service: ServiceSummary, index: number, label?: string): string {
  return [service.name, serviceSubline(service, label), serviceShortcut(index)]
    .filter((l): l is string => !!l)
    .join('\n');
}

export function folderSubline(folder: RailFolder): string {
  return `${plural(folder.services.length, 'service')} · ${folder.unreadDirect} unread`;
}

export function folderTooltip(folder: RailFolder): string {
  const keys = folder.shortcutIndex ? `Ctrl+Alt+${folder.shortcutIndex}` : null;
  const last = folder.open
    ? [keys, 'Click to collapse'].filter(Boolean).join(' · ')
    : keys;
  return [folder.workspace.name, folderSubline(folder), last].filter(Boolean).join('\n');
}

export function folderAriaLabel(folder: RailFolder): string {
  const name = folder.workspace.name;
  if (folder.open) return `Collapse ${name} workspace`;
  const unread = folder.unreadDirect > 0 ? `, ${countLabel(folder.unreadDirect)} unread` : '';
  return `${name} workspace, ${plural(folder.services.length, 'service')}${unread}. Expand`;
}

// ---- Keyboard focus -------------------------------------------------------------------

/** Roving-focus keys in visual order: `h:<ws>` header, `t:<ws>` collapsed tile, `s:<id>` service, `a:<ws>` empty-folder add. */
export function focusOrder(model: RailModel): string[] {
  const keys: string[] = [];
  for (const f of model.folders) {
    if (model.flat) keys.push(...f.services.map((s) => `s:${s.id}`));
    else if (f.open) {
      keys.push(`h:${f.workspace.id}`);
      if (f.services.length === 0) keys.push(`a:${f.workspace.id}`);
      else keys.push(...f.services.map((s) => `s:${s.id}`));
    }
    else keys.push(`t:${f.workspace.id}`);
  }
  return keys;
}

/** Where focus goes for Up/Down/Home/End; null when the key is not a rail navigation key. */
export function nextFocus(order: string[], current: string | null, key: string): string | null {
  if (order.length === 0) return null;
  const at = current === null ? -1 : order.indexOf(current);
  switch (key) {
    case 'ArrowDown':
      return order[Math.min(order.length - 1, at + 1)] ?? null;
    case 'ArrowUp':
      return order[Math.max(0, at <= 0 ? 0 : at - 1)] ?? null;
    case 'Home':
      return order[0] ?? null;
    case 'End':
      return order[order.length - 1] ?? null;
    default:
      return null;
  }
}
