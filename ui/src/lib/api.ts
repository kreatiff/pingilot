// Typed wrappers around Tauri commands (src-tauri/src/ui_api.rs).
// Rust owns all state; the UI sends commands and renders events.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export type { UnlistenFn };

export interface AppInfo {
  name: string;
  version: string;
}

/** Returns null outside Tauri (e.g. plain `pnpm dev` in a browser). */
export async function appInfo(): Promise<AppInfo | null> {
  try {
    return await invoke<AppInfo>('app_info');
  } catch {
    return null;
  }
}

/** Mirrors pingilot_core::lifecycle::Lifecycle's serde (snake_case). */
export type ServiceLifecycle =
  | 'unloaded'
  | 'loading'
  | 'active'
  | 'background'
  | 'suspended'
  | 'crashed'
  | 'disabled';

export interface ServiceSummary {
  id: string;
  recipeId: string;
  name: string;
  state: ServiceLifecycle;
  active: boolean;
  iconSvg: string | null;
  unreadLabel: string;
  directCount: number;
  indirectCount: number;
}

export interface RecipeSummary {
  id: string;
  name: string;
  iconSvg: string;
  serviceUrl: string;
  hasTeamId: boolean;
  urlInputPrefix: string | null;
  urlInputSuffix: string | null;
  hasCustomUrl: boolean;
}

export interface AddServiceInput {
  recipeId: string;
  name: string;
  teamId?: string | null;
  customUrl?: string | null;
  notificationsEnabled?: boolean;
}

export async function listServices(): Promise<ServiceSummary[]> {
  try {
    return await invoke<ServiceSummary[]>('list_services');
  } catch {
    return [];
  }
}

export async function listRecipes(): Promise<RecipeSummary[]> {
  try {
    return await invoke<RecipeSummary[]>('list_recipes');
  } catch {
    return [];
  }
}

export async function addService(input: AddServiceInput): Promise<string> {
  return invoke<string>('add_service', {
    recipeId: input.recipeId,
    name: input.name,
    teamId: input.teamId ?? null,
    customUrl: input.customUrl ?? null,
    notificationsEnabled: input.notificationsEnabled ?? true,
  });
}

export async function addCustomService(name: string, url: string): Promise<string> {
  return invoke<string>('add_custom_service', { name, url });
}

export async function activateService(id: string): Promise<void> {
  await invoke('activate_service', { id });
}

export async function setModalOpen(open: boolean): Promise<void> {
  try {
    await invoke('set_modal_open', { open });
  } catch {
    // Ignore outside Tauri (e.g. plain `pnpm dev` in a browser).
  }
}

/** Resolves once all listeners are attached; call the returned function to
 * detach them (e.g. on component destroy). */
export async function onServiceEvents(onChange: () => void): Promise<UnlistenFn> {
  const unlisten = await Promise.all([
    listen('service-added', onChange),
    listen('service-activated', onChange),
    listen('service-state-changed', onChange),
    listen('service-updated', onChange),
  ]);
  return () => unlisten.forEach((fn) => fn());
}
