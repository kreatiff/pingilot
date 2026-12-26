import { describe, expect, it } from 'vitest';
import {
  ONBOARDING_KEY,
  markOnboardingDone,
  shouldShowOnboarding,
  type KeyValueStore,
} from './onboarding';

function memoryStore(): KeyValueStore & { data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => void data.set(k, v),
  };
}

describe('onboarding flag', () => {
  it('shows on a fresh install', () => {
    expect(shouldShowOnboarding(0, memoryStore())).toBe(true);
  });

  it('does not show once done', () => {
    const store = memoryStore();
    markOnboardingDone(store);
    expect(store.data.get(ONBOARDING_KEY)).toBe('1');
    expect(shouldShowOnboarding(0, store)).toBe(false);
  });

  it('never shows to someone who already has services', () => {
    expect(shouldShowOnboarding(2, memoryStore())).toBe(false);
  });

  it('stays out of the way when storage is unavailable', () => {
    expect(shouldShowOnboarding(0, null)).toBe(false);
    const broken: KeyValueStore = {
      getItem: () => {
        throw new Error('denied');
      },
      setItem: () => {
        throw new Error('denied');
      },
    };
    expect(shouldShowOnboarding(0, broken)).toBe(false);
    expect(() => markOnboardingDone(broken)).not.toThrow();
  });
});
