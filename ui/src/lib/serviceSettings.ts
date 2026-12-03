// Pure helpers for the service settings screen: the draft, its labels and its diff.

import type { NotificationPrefs, ResourcePolicy, ServiceSettings } from './api';
import type { Appearance } from './appearance';

export type SleepMode = 'default' | 'custom' | 'keep_alive';

export interface ServiceDraft {
  notifications: NotificationPrefs;
  showBadge: boolean;
  sleepMode: SleepMode;
  suspendMin: number;
  hibernateMin: number;
  appearance: Appearance;
}

export interface GlobalTimers {
  suspend_after_min: number;
  hibernate_after_min: number;
}

/** A draft from what the backend returned; custom timers start from the global ones. */
export function draftFrom(service: ServiceSettings, timers: GlobalTimers): ServiceDraft {
  const policy = service.resources;
  const custom = typeof policy === 'object' ? policy.custom : null;
  return {
    notifications: { ...service.notifications },
    showBadge: service.showBadge,
    sleepMode: typeof policy === 'object' ? 'custom' : policy,
    suspendMin: custom?.suspend_min ?? timers.suspend_after_min,
    hibernateMin: custom?.hibernate_min ?? timers.hibernate_after_min,
    appearance: { ...service.appearance },
  };
}

/** The resource policy the draft's sleep fields stand for. */
export function resourcePolicy(draft: ServiceDraft): ResourcePolicy {
  return draft.sleepMode === 'custom'
    ? {
        custom: {
          suspend_min: Math.round(Number(draft.suspendMin)),
          hibernate_min: Math.round(Number(draft.hibernateMin)),
        },
      }
    : draft.sleepMode;
}

export type DraftGroup = 'notifications' | 'badge' | 'sleep' | 'appearance';

/** Which groups of settings differ between two drafts. */
export function changedGroups(a: ServiceDraft, b: ServiceDraft): DraftGroup[] {
  const groups: DraftGroup[] = [];
  if (JSON.stringify(a.notifications) !== JSON.stringify(b.notifications)) groups.push('notifications');
  if (a.showBadge !== b.showBadge) groups.push('badge');
  const sleep = (d: ServiceDraft) =>
    d.sleepMode === 'custom'
      ? ['custom', Number(d.suspendMin), Number(d.hibernateMin)]
      : [d.sleepMode];
  if (JSON.stringify(sleep(a)) !== JSON.stringify(sleep(b))) groups.push('sleep');
  if (JSON.stringify(a.appearance) !== JSON.stringify(b.appearance)) groups.push('appearance');
  return groups;
}

export function isServiceDirty(draft: ServiceDraft, saved: ServiceDraft): boolean {
  return changedGroups(draft, saved).length > 0;
}

export function notificationsLabel(n: NotificationPrefs): string {
  return n.enabled ? 'On' : 'Off';
}

export function sleepLabel(draft: ServiceDraft): string {
  return { default: 'Global', custom: 'Custom', keep_alive: 'Never' }[draft.sleepMode];
}

export function appearanceIsDefault(a: Appearance): boolean {
  return !a.text && !a.image && !a.background;
}

export function appearanceLabel(a: Appearance): string {
  return appearanceIsDefault(a) ? 'Default' : 'Custom';
}

export function formatPermissionKind(kind: string): string {
  return kind.replace(/_/g, ' ');
}

export type ServiceMarkMode = 'default' | 'text' | 'icon' | 'logo' | 'upload';

/** Pictures do not record where they came from, so any picture opens the Icon tab. */
export function initialMarkMode(a: Appearance): ServiceMarkMode {
  if (a.image) return 'icon';
  if (a.text) return 'text';
  return 'default';
}
