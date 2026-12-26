// First-run onboarding: shown once, to a user who has no services yet.
// The "seen" flag lives in the sidebar webview's localStorage (UI-only state, never exported).

export const ONBOARDING_KEY = 'pingilot.onboarding.done';

export interface KeyValueStore {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

function defaultStore(): KeyValueStore | null {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
}

/** Onboarding shows only on a fresh install: nothing seen before and no services configured. */
export function shouldShowOnboarding(
  serviceCount: number,
  store: KeyValueStore | null = defaultStore(),
): boolean {
  if (serviceCount > 0) return false;
  if (!store) return false;
  try {
    return store.getItem(ONBOARDING_KEY) !== '1';
  } catch {
    return false;
  }
}

export function markOnboardingDone(store: KeyValueStore | null = defaultStore()): void {
  try {
    store?.setItem(ONBOARDING_KEY, '1');
  } catch {
    // Storage unavailable: the walkthrough may show again next launch, which is harmless.
  }
}

export interface OnboardingStep {
  title: string;
  body: string;
}

export const ONBOARDING_STEPS: OnboardingStep[] = [
  {
    title: 'Welcome to Pingilot',
    body: 'One fast window for all your web apps: mail, chat, calendars and more. Each one keeps its own sign-in, and unread counts show up right in the rail.',
  },
  {
    title: 'Services',
    body: 'A service is a single web app, like Gmail or Slack. Add as many as you like, and add the same app twice to use two accounts side by side. Services you are not using go to sleep to save memory.',
  },
  {
    title: 'Workspaces',
    body: 'A workspace is a folder of services, such as Work and Personal. Switch workspace to change the whole set at once, and turn on Do Not Disturb when you need quiet.',
  },
];
