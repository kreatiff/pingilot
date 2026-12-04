// Pure helpers for the workspace settings screen.

import type { WorkspaceSummary } from './api';
import { countLabel } from './workspace';

export interface WorkspaceDraft {
  name: string;
  image: string | null;
  color: string | null;
}

/**
 * Has the draft changed from what is saved? `saved` is null for a workspace that does
 * not exist yet, which counts as dirty as soon as anything has been entered.
 */
export function isDirty(
  draft: WorkspaceDraft,
  saved: Pick<WorkspaceSummary, 'name' | 'image' | 'color'> | null,
): boolean {
  const name = draft.name.trim();
  if (!saved) return name !== '' || draft.image !== null || draft.color !== null;
  return name !== saved.name || draft.image !== saved.image || draft.color !== saved.color;
}

/**
 * Where a dragged row would land: the number of other rows whose midpoint is above `y`.
 * `mids` holds every row's midpoint in list order, including the dragged row at `from`.
 */
export function dropIndex(mids: number[], from: number, y: number): number {
  return mids.filter((mid, i) => i !== from && mid < y).length;
}

/** "3 services · 2 unread", as shown under a workspace name in the list. */
export function workspaceSubtitle(ws: Pick<WorkspaceSummary, 'serviceCount' | 'unreadDirect'>): string {
  const services = ws.serviceCount === 1 ? '1 service' : `${ws.serviceCount} services`;
  return `${services} · ${ws.unreadDirect > 0 ? countLabel(ws.unreadDirect) : 'no'} unread`;
}

/** The Ctrl+Alt+N shortcut for the workspace at `index`, or null past the ninth. */
export function shortcutHint(index: number): string | null {
  return index >= 0 && index < 9 ? `Ctrl+Alt+${index + 1}` : null;
}

export type AppearanceMode = 'initial' | 'icon' | 'logo' | 'upload';

/** The store does not record where an image came from, so any image opens the Icon tab. */
export function initialMode(image: string | null): AppearanceMode {
  return image ? 'icon' : 'initial';
}
