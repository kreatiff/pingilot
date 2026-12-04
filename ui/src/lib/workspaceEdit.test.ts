import { describe, expect, it } from 'vitest';
import {
  dropIndex,
  initialMode,
  isDirty,
  shortcutHint,
  workspaceSubtitle,
} from './workspaceEdit';

const saved = { name: 'Work', image: 'data:image/png;base64,AA==', color: '#3b82f6' };

describe('isDirty', () => {
  it('is clean when nothing differs, ignoring surrounding spaces in the name', () => {
    expect(isDirty({ ...saved }, saved)).toBe(false);
    expect(isDirty({ ...saved, name: '  Work ' }, saved)).toBe(false);
  });

  it('notices each field', () => {
    expect(isDirty({ ...saved, name: 'Play' }, saved)).toBe(true);
    expect(isDirty({ ...saved, image: null }, saved)).toBe(true);
    expect(isDirty({ ...saved, color: null }, saved)).toBe(true);
  });

  it('treats a new workspace as dirty once anything is entered', () => {
    expect(isDirty({ name: '', image: null, color: null }, null)).toBe(false);
    expect(isDirty({ name: '  ', image: null, color: null }, null)).toBe(false);
    expect(isDirty({ name: 'x', image: null, color: null }, null)).toBe(true);
    expect(isDirty({ name: '', image: null, color: '#fff' }, null)).toBe(true);
  });
});

describe('dropIndex', () => {
  const mids = [10, 30, 50, 70];
  it('counts the other rows above the pointer', () => {
    expect(dropIndex(mids, 0, 10)).toBe(0);
    expect(dropIndex(mids, 0, 55)).toBe(2);
    expect(dropIndex(mids, 0, 500)).toBe(3);
    expect(dropIndex(mids, 3, 0)).toBe(0);
    expect(dropIndex(mids, 3, 40)).toBe(2);
    expect(dropIndex(mids, 2, 50)).toBe(2);
  });
});

describe('labels', () => {
  it('describes services and unread', () => {
    expect(workspaceSubtitle({ serviceCount: 1, unreadDirect: 0 })).toBe('1 service · no unread');
    expect(workspaceSubtitle({ serviceCount: 4, unreadDirect: 12 })).toBe('4 services · 12 unread');
    expect(workspaceSubtitle({ serviceCount: 0, unreadDirect: 120 })).toBe('0 services · 99+ unread');
  });

  it('hints the first nine shortcuts only', () => {
    expect(shortcutHint(0)).toBe('Ctrl+Alt+1');
    expect(shortcutHint(8)).toBe('Ctrl+Alt+9');
    expect(shortcutHint(9)).toBeNull();
    expect(shortcutHint(-1)).toBeNull();
  });

  it('opens on Initial without an image, Icon otherwise', () => {
    expect(initialMode(null)).toBe('initial');
    expect(initialMode('data:image/png;base64,AA==')).toBe('icon');
  });
});
