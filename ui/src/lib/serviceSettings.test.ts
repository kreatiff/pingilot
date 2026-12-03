import { describe, expect, it } from 'vitest';
import type { ServiceSettings } from './api';
import {
  appearanceLabel,
  changedGroups,
  draftFrom,
  initialMarkMode,
  isServiceDirty,
  notificationsLabel,
  resourcePolicy,
  sleepLabel,
} from './serviceSettings';

const timers = { suspend_after_min: 5, hibernate_after_min: 60 };

function service(over: Partial<ServiceSettings> = {}): ServiceSettings {
  return {
    id: 's',
    name: 'Discord',
    notifications: { enabled: true, sound: true, showContent: true },
    permissions: {},
    appearance: { text: null, image: null, background: null },
    resources: 'default',
    showBadge: true,
    ...over,
  };
}

describe('draftFrom / resourcePolicy', () => {
  it('starts custom timers from the global ones', () => {
    const d = draftFrom(service(), timers);
    expect(d.sleepMode).toBe('default');
    expect([d.suspendMin, d.hibernateMin]).toEqual([5, 60]);
    expect(resourcePolicy(d)).toBe('default');
  });

  it('round-trips a custom policy', () => {
    const policy = { custom: { suspend_min: 2, hibernate_min: 9 } };
    const d = draftFrom(service({ resources: policy }), timers);
    expect(d.sleepMode).toBe('custom');
    expect(resourcePolicy(d)).toEqual(policy);
    expect(resourcePolicy({ ...d, suspendMin: 2.6 })).toEqual({
      custom: { suspend_min: 3, hibernate_min: 9 },
    });
  });

  it('keeps never-sleep as it is', () => {
    expect(resourcePolicy(draftFrom(service({ resources: 'keep_alive' }), timers))).toBe('keep_alive');
  });
});

describe('changedGroups', () => {
  const base = draftFrom(service(), timers);

  it('is clean for an identical copy', () => {
    expect(changedGroups({ ...base, notifications: { ...base.notifications } }, base)).toEqual([]);
    expect(isServiceDirty(base, base)).toBe(false);
  });

  it('names each group that changed', () => {
    expect(changedGroups({ ...base, notifications: { ...base.notifications, sound: false } }, base)).toEqual(['notifications']);
    expect(changedGroups({ ...base, showBadge: false }, base)).toEqual(['badge']);
    expect(changedGroups({ ...base, sleepMode: 'keep_alive' }, base)).toEqual(['sleep']);
    expect(changedGroups({ ...base, appearance: { ...base.appearance, background: '#fff' } }, base)).toEqual(['appearance']);
  });

  it('ignores timer edits unless the mode is custom', () => {
    expect(changedGroups({ ...base, suspendMin: 99 }, base)).toEqual([]);
    const custom = { ...base, sleepMode: 'custom' as const };
    expect(changedGroups({ ...custom, suspendMin: 99 }, custom)).toEqual(['sleep']);
  });
});

describe('labels', () => {
  const base = draftFrom(service(), timers);
  it('summarises each tab', () => {
    expect(notificationsLabel({ enabled: false, sound: true, showContent: true })).toBe('Off');
    expect(notificationsLabel(base.notifications)).toBe('On');
    expect(sleepLabel(base)).toBe('Global');
    expect(sleepLabel({ ...base, sleepMode: 'custom' })).toBe('Custom');
    expect(sleepLabel({ ...base, sleepMode: 'keep_alive' })).toBe('Never');
    expect(appearanceLabel(base.appearance)).toBe('Default');
    expect(appearanceLabel({ text: 'D', image: null, background: null })).toBe('Custom');
  });

  it('opens appearance on the mode that matches', () => {
    expect(initialMarkMode({ text: null, image: null, background: '#fff' })).toBe('default');
    expect(initialMarkMode({ text: 'D', image: null, background: null })).toBe('text');
    expect(initialMarkMode({ text: 'D', image: 'data:image/png;base64,AA==', background: null })).toBe('icon');
  });
});
