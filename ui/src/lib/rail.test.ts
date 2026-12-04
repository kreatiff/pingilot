import { describe, expect, it } from 'vitest';
import type { ServiceSummary, WorkspaceSummary } from './api';
import {
  buildRail,
  focusOrder,
  folderAriaLabel,
  folderTooltip,
  nextFocus,
  rowPosition,
  serviceSubline,
  serviceTooltip,
} from './rail';

function ws(id: string, over: Partial<WorkspaceSummary> = {}): WorkspaceSummary {
  return {
    id, name: id, icon: null, image: null, color: null, serviceCount: 0, enabledCount: 0,
    unreadDirect: 0, unreadIndirect: 0, isActive: false, ...over,
  };
}
function svc(id: string, workspaceId: string, over: Partial<ServiceSummary> = {}): ServiceSummary {
  return {
    id, workspaceId, recipeId: 'r-' + id, name: id, state: 'background', active: false,
    iconSvg: null, unreadLabel: '', directCount: 0, indirectCount: 0, notificationsEnabled: true,
    audible: false, capturingMedia: false, unresponsive: false, crashLimited: false, enabled: true,
    appearance: { text: null, image: null, background: null }, ...over,
  };
}

const two = [ws('home', { isActive: true }), ws('work')];
const all = [svc('a', 'home'), svc('b', 'home'), svc('c', 'work', { directCount: 5 }), svc('d', 'work', { directCount: 7 })];

describe('buildRail', () => {
  it('opens only the folder asked for and aggregates unread', () => {
    const m = buildRail({ workspaces: two, services: all, openWorkspaceId: 'home' });
    expect(m.flat).toBe(false);
    expect(m.folders.map((f) => f.open)).toEqual([true, false]);
    expect(m.folders[1]!.unreadDirect).toBe(12);
    expect(m.folders[0]!.active).toBe(true);
  });
  it('keeps the active marker on a collapsed active folder', () => {
    const m = buildRail({ workspaces: two, services: all, openWorkspaceId: 'work' });
    expect(m.folders.map((f) => [f.open, f.active])).toEqual([[false, true], [true, false]]);
  });
  it('collapses every folder for null or an unknown id', () => {
    for (const id of [null, 'gone']) {
      const m = buildRail({ workspaces: two, services: all, openWorkspaceId: id });
      expect(m.folders.map((f) => f.open)).toEqual([false, false]);
    }
  });
  it('is flat for a single workspace', () => {
    expect(buildRail({ workspaces: [ws('x', { isActive: true })], services: [], openWorkspaceId: null }).flat).toBe(true);
  });
  it('pads previews to four slots and keeps empty workspaces', () => {
    const m = buildRail({ workspaces: [ws('e', { isActive: true }), ws('f')], services: [], openWorkspaceId: null });
    expect(m.folders[0]!.previews).toEqual([null, null, null, null]);
    expect(m.folders[0]!.services).toEqual([]);
  });
});

describe('rowPosition', () => {
  it('rounds the first and last rows', () => {
    expect([0, 1, 2].map((i) => rowPosition(i, 3))).toEqual(['top', 'mid', 'bottom']);
    expect(rowPosition(0, 1)).toBe('only');
    expect(rowPosition(1, 2)).toBe('bottom');
  });
});

describe('tooltips', () => {
  it('joins the available parts or says Running', () => {
    expect(serviceSubline(svc('a', 'w'))).toBe('Running');
    expect(serviceSubline(svc('a', 'w', { directCount: 3, state: 'suspended', notificationsEnabled: false }), 'Work')).toBe('Work · 3 unread · Sleeping · Muted');
    expect(serviceSubline(svc('a', 'w', { state: 'crashed' }))).toBe('Crashed');
  });
  it('adds the shortcut for the first nine services only', () => {
    expect(serviceTooltip(svc('a', 'w'), 2)).toBe('a\nRunning\nCtrl+3');
    expect(serviceTooltip(svc('a', 'w'), 9)).toBe('a\nRunning');
  });
  it('describes folders', () => {
    const m = buildRail({ workspaces: two, services: all, openWorkspaceId: 'home' });
    expect(folderTooltip(m.folders[0]!)).toBe('home\n2 services · 0 unread\nCtrl+Alt+1 · Click to collapse');
    expect(folderTooltip(m.folders[1]!)).toBe('work\n2 services · 12 unread\nCtrl+Alt+2');
    expect(folderAriaLabel(m.folders[0]!)).toBe('Collapse home workspace');
    expect(folderAriaLabel(m.folders[1]!)).toBe('work workspace, 2 services, 12 unread. Expand');
  });
});

describe('focus', () => {
  it('orders headers, services and collapsed tiles', () => {
    const m = buildRail({ workspaces: two, services: all, openWorkspaceId: 'home' });
    expect(focusOrder(m)).toEqual(['h:home', 's:a', 's:b', 'a:home', 't:work']);
  });
  it('ends an open folder with its add tile', () => {
    const m = buildRail({ workspaces: two, services: [], openWorkspaceId: 'home' });
    expect(focusOrder(m)).toEqual(['h:home', 'a:home', 't:work']);
  });
  it('lists only services when flat', () => {
    const m = buildRail({ workspaces: [ws('x', { isActive: true })], services: [svc('a', 'x')], openWorkspaceId: null });
    expect(focusOrder(m)).toEqual(['s:a', 'a:x']);
  });
  it('moves and clamps', () => {
    const o = ['h:home', 's:a', 't:work'];
    expect(nextFocus(o, 'h:home', 'ArrowDown')).toBe('s:a');
    expect(nextFocus(o, 't:work', 'ArrowDown')).toBe('t:work');
    expect(nextFocus(o, 'h:home', 'ArrowUp')).toBe('h:home');
    expect(nextFocus(o, 's:a', 'Home')).toBe('h:home');
    expect(nextFocus(o, 's:a', 'End')).toBe('t:work');
    expect(nextFocus(o, 's:a', 'x')).toBeNull();
  });
});
