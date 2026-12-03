import { describe, expect, it } from 'vitest';
import type { WorkspaceSummary } from './api';
import { countLabel, otherUnread, workspaceColor, workspaceInitial } from './workspace';

function ws(over: Partial<WorkspaceSummary>): WorkspaceSummary {
  return {
    id: 'a',
    name: 'A',
    icon: null,
    image: null,
    color: null,
    serviceCount: 0,
    enabledCount: 0,
    unreadDirect: 0,
    unreadIndirect: 0,
    isActive: false,
    ...over,
  };
}

describe('workspace helpers', () => {
  it('takes the first letter or digit as the initial', () => {
    expect(workspaceInitial('work')).toBe('W');
    expect(workspaceInitial('  1st team')).toBe('1');
    expect(workspaceInitial('—Éclair')).toBe('É');
    expect(workspaceInitial('---')).toBe('?');
  });

  it('gives the same colour for the same id', () => {
    expect(workspaceColor('abc')).toBe(workspaceColor('abc'));
    expect(workspaceColor('abc')).not.toBe(workspaceColor('abd'));
  });

  it('sums unread in the workspaces that are not on screen', () => {
    const list = [
      ws({ id: '1', isActive: true, unreadDirect: 9, unreadIndirect: 9 }),
      ws({ id: '2', unreadDirect: 3, unreadIndirect: 1 }),
      ws({ id: '3', unreadDirect: 2 }),
    ];
    expect(otherUnread(list)).toEqual({ direct: 5, indirect: 1 });
    expect(otherUnread([])).toEqual({ direct: 0, indirect: 0 });
  });

  it('formats counts', () => {
    expect(countLabel(0)).toBe('');
    expect(countLabel(7)).toBe('7');
    expect(countLabel(100)).toBe('99+');
  });
});
