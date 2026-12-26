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
/** Quick switcher ranking, done in Rust so the logic is tested once. */
export async function rankServices(
  query: string,
  candidates: { id: string; name: string; unread: number }[],
): Promise<string[]> {
  return invoke<string[]>('rank_services', { query, candidates });
}

/** Tells Rust the sidebar rendered (ends the cold-start span). */
export function uiReady(): void {
  invoke('ui_ready').catch(() => {});
}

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

import type { Appearance } from './appearance';
export type { Appearance };

export interface ServiceSummary {
  id: string;
  workspaceId: string;
  recipeId: string;
  name: string;
  state: ServiceLifecycle;
  active: boolean;
  iconSvg: string | null;
  unreadLabel: string;
  directCount: number;
  indirectCount: number;
  notificationsEnabled: boolean;
  audible: boolean;
  capturingMedia: boolean;
  /** Renderer stopped responding; the user has not answered the prompt yet. */
  unresponsive: boolean;
  /** Auto-reload budget (3 crashes in 10 min) is used up. */
  crashLimited: boolean;
  enabled: boolean;
  appearance: Appearance;
}

export interface DiagnosticsRow {
  id: string;
  recipeId: string;
  state: ServiceLifecycle;
  approxMemoryBytes: number | null;
  unread: number;
  idleSecs: number | null;
  crashCount: number;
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
  /** Defaults to the workspace being shown. */
  workspaceId?: string | null;
}

/** How a workspace looks: a picture (a picked icon or logo) and a chip colour. */
export interface WorkspaceLook {
  image: string | null;
  color: string | null;
}

export interface WorkspaceSummary {
  id: string;
  name: string;
  /** A single emoji, or null for the first-letter fallback. */
  icon: string | null;
  /** Rasterised logo or picture (PNG data URL); wins over `icon`. */
  image: string | null;
  /** Chip background as `#rrggbb`, or null for the generated colour. */
  color: string | null;
  serviceCount: number;
  enabledCount: number;
  unreadDirect: number;
  unreadIndirect: number;
  isActive: boolean;
}

export interface DndSchedule {
  startMinute: number;
  endMinute: number;
}

export interface DndStatus {
  enabled: boolean;
  schedule: DndSchedule | null;
}

export interface NotificationPrefs {
  enabled: boolean;
  sound: boolean;
  showContent: boolean;
}

export type PermissionKind =
  | 'notifications'
  | 'camera'
  | 'microphone'
  | 'geolocation'
  | 'clipboard_read'
  | 'other_sensors'
  | 'autoplay'
  | 'multiple_automatic_downloads'
  | 'file_read_write'
  | 'local_fonts'
  | 'midi'
  | 'window_management';

export type PermissionDecision = 'allow' | 'deny';

/** How a service sleeps: the global timers, its own timers (minutes), or never. */
export type ResourcePolicy =
  | 'default'
  | 'keep_alive'
  | { custom: { suspend_min: number; hibernate_min: number } };

export interface ServiceSettings {
  id: string;
  name: string;
  notifications: NotificationPrefs;
  permissions: Partial<Record<PermissionKind, PermissionDecision>>;
  appearance: Appearance;
  resources: ResourcePolicy;
  /** `false` hides the unread count and dot for this service. */
  showBadge: boolean;
}

export interface PermissionPrompt {
  requestId: number;
  serviceId: string;
  serviceName: string;
  kind: PermissionKind;
  origin: string;
}

export async function listServices(): Promise<ServiceSummary[]> {
  try {
    return await invoke<ServiceSummary[]>('list_services');
  } catch {
    return [];
  }
}

/** Every service in every workspace (the quick switcher searches all of them). */
export async function listAllServices(): Promise<ServiceSummary[]> {
  try {
    return await invoke<ServiceSummary[]>('list_all_services');
  } catch {
    return [];
  }
}

export async function listWorkspaces(): Promise<WorkspaceSummary[]> {
  try {
    return await invoke<WorkspaceSummary[]>('list_workspaces');
  } catch {
    return [];
  }
}

/** Rejects with a message the UI can show (empty name, bad icon, too many). */
export async function addWorkspace(name: string, look: WorkspaceLook): Promise<string> {
  return invoke<string>('add_workspace', { name, ...look });
}

export async function updateWorkspace(
  id: string,
  name: string,
  look: WorkspaceLook,
): Promise<void> {
  await invoke('update_workspace', { id, name, ...look });
}

/** Returns the id of the workspace that received the removed one's services. */
export async function removeWorkspace(id: string): Promise<string> {
  return invoke<string>('remove_workspace', { id });
}

export async function reorderWorkspace(id: string, newIndex: number): Promise<void> {
  await invoke('reorder_workspace', { id, newIndex });
}

/** Returns the service that will be showing, or null for an empty workspace. */
export async function switchWorkspace(id: string): Promise<string | null> {
  return invoke<string | null>('switch_workspace', { id });
}

export async function moveServiceToWorkspace(
  serviceId: string,
  workspaceId: string,
  index?: number,
): Promise<void> {
  await invoke('move_service_to_workspace', {
    serviceId,
    workspaceId,
    index: index ?? null,
  });
}

/** Workspaces were added, renamed, reordered, removed or switched. */
export async function onWorkspacesChanged(handler: () => void): Promise<UnlistenFn> {
  return listen('workspaces-changed', () => handler());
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
    workspaceId: input.workspaceId ?? null,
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

export async function getDnd(): Promise<DndStatus> {
  try {
    return await invoke<DndStatus>('get_dnd');
  } catch {
    return { enabled: false, schedule: null };
  }
}

export async function setDnd(enabled: boolean): Promise<DndStatus> {
  return invoke<DndStatus>('set_dnd', { enabled });
}

export async function listPermissionPrompts(): Promise<PermissionPrompt[]> {
  try {
    return await invoke<PermissionPrompt[]>('list_permission_prompts');
  } catch {
    return [];
  }
}

export async function respondPermissionPrompt(
  requestId: number,
  allow: boolean,
  remember: boolean,
): Promise<void> {
  await invoke('respond_permission_prompt', { requestId, allow, remember });
}

export async function getServiceSettings(id: string): Promise<ServiceSettings> {
  return invoke<ServiceSettings>('get_service_settings', { id });
}

export async function updateServiceNotifications(
  id: string,
  prefs: NotificationPrefs,
): Promise<ServiceSummary> {
  return invoke<ServiceSummary>('update_service_notifications', { id, prefs });
}

export async function renameService(id: string, name: string): Promise<void> {
  await invoke('rename_service', { id, name });
}

export async function updateServiceBadge(id: string, show: boolean): Promise<ServiceSummary> {
  return invoke<ServiceSummary>('update_service_badge', { id, show });
}

export async function resetServicePermissions(id: string): Promise<ServiceSettings> {
  return invoke<ServiceSettings>('reset_service_permissions', { id });
}

export async function reloadService(id: string): Promise<void> {
  await invoke('reload_service', { id });
}

export async function waitUnresponsiveService(id: string): Promise<void> {
  await invoke('wait_unresponsive_service', { id });
}

/** Reserve logical px at the top of the service area so a banner is not covered. */
export async function setTopInset(inset: number): Promise<void> {
  try {
    await invoke('set_top_inset', { inset });
  } catch {
    // Ignore outside Tauri.
  }
}

export async function getDiagnostics(): Promise<DiagnosticsRow[]> {
  try {
    return await invoke<DiagnosticsRow[]>('get_diagnostics');
  } catch {
    return [];
  }
}

export async function simulateToastClick(toastId: number): Promise<void> {
  await invoke('simulate_toast_click', { toastId });
}

/** A missed notification. `title` and `body` are untrusted page text. */
export interface InboxEntry {
  id: number;
  serviceId: string;
  title: string;
  body: string;
  receivedAtMs: number;
  count: number;
  heldByDnd: boolean;
  read: boolean;
}

/** Newest first. */
export async function listInbox(): Promise<InboxEntry[]> {
  try {
    return await invoke<InboxEntry[]>('list_inbox');
  } catch {
    return [];
  }
}

export async function openInboxEntry(entryId: number): Promise<void> {
  await invoke('open_inbox_entry', { entryId });
}

export async function dismissInboxEntry(entryId: number): Promise<void> {
  await invoke('dismiss_inbox_entry', { entryId });
}

export async function clearInbox(): Promise<void> {
  await invoke('clear_inbox');
}

/** `changed` gets the unread count; fetch the entries with `listInbox`. `activated` fires when
 * Rust put a service on screen, which covers the inbox. */
export async function onInboxEvents(
  changed: (unread: number) => void,
  activated: () => void,
): Promise<UnlistenFn> {
  const unlisten = await Promise.all([
    listen<number>('inbox-changed', (event) => changed(event.payload)),
    listen('service-activated', activated),
  ]);
  return () => unlisten.forEach((fn) => fn());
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

/** Fires when WebView2's browser process exited and services are being restored. */
export async function onBrowserProcessExited(onExit: () => void): Promise<UnlistenFn> {
  return listen('browser-process-exited', onExit);
}

export interface UpdateInfo {
  version: string;
  notes: string | null;
}

export interface UpdateProgress {
  downloaded: number;
  total: number | null;
}

/** The update the background check already found, if any. */
export async function getPendingUpdate(): Promise<UpdateInfo | null> {
  try {
    return await invoke<UpdateInfo | null>('get_pending_update');
  } catch {
    return null;
  }
}

/** Manual check. Resolves to null when up to date; rejects with a message on failure. */
export async function checkForUpdate(): Promise<UpdateInfo | null> {
  return invoke<UpdateInfo | null>('check_for_update');
}

/** Downloads, verifies and installs. The app exits and the installer relaunches it. */
export async function installUpdate(): Promise<void> {
  await invoke('install_update');
}

export async function onUpdateEvents(handlers: {
  available: (info: UpdateInfo) => void;
  progress: (progress: UpdateProgress) => void;
  installing: () => void;
}): Promise<UnlistenFn> {
  const offs = await Promise.all([
    listen<UpdateInfo>('update-available', (e) => handlers.available(e.payload)),
    listen<UpdateProgress>('update-progress', (e) => handlers.progress(e.payload)),
    listen('update-installing', () => handlers.installing()),
  ]);
  return () => offs.forEach((off) => off());
}

/** Subscribe to permission prompt and DND events pushed by Rust. */
export async function onM3Events(
  onPermissionPrompt: (prompt: PermissionPrompt) => void,
  onDndChange: (dnd: DndStatus) => void,
): Promise<UnlistenFn> {
  const unlisten = await Promise.all([
    listen<PermissionPrompt>('permission-requested', (event) => onPermissionPrompt(event.payload)),
    listen<DndStatus>('dnd-changed', (event) => onDndChange(event.payload)),
  ]);
  return () => unlisten.forEach((fn) => fn());
}

/** A keyboard shortcut the Rust side ran that needs the sidebar's help. */
export type ShortcutKind = 'quick-switcher' | 'settings' | 'activated' | 'confirm-quit';

export async function onShortcut(handler: (kind: ShortcutKind) => void): Promise<UnlistenFn> {
  return listen<ShortcutKind>('shortcut', (event) => handler(event.payload));
}

/** Why the global hotkey is not registered, or null when it is (or is off). */
export async function getHotkeyStatus(): Promise<string | null> {
  try {
    return await invoke<string | null>('get_hotkey_status');
  } catch {
    return null;
  }
}

/** Pops up the native right-click menu for a rail service. */
export async function showServiceMenu(id: string): Promise<void> {
  await invoke('show_service_menu', { id });
}

/** Put a service at `newIndex` (0-based) within its workspace. */
export async function reorderService(id: string, newIndex: number): Promise<void> {
  await invoke('reorder_service', { id, newIndex });
}

export async function removeService(id: string): Promise<void> {
  await invoke('remove_service', { id });
}

/** Events raised by the native service menu. */
export async function onServiceMenuEvents(
  onOpenSettings: (id: string) => void,
  onConfirmRemove: (id: string) => void,
): Promise<UnlistenFn> {
  const unlisten = await Promise.all([
    listen<string>('open-service-settings', (event) => onOpenSettings(event.payload)),
    listen<string>('confirm-remove-service', (event) => onConfirmRemove(event.payload)),
  ]);
  return () => unlisten.forEach((fn) => fn());
}

/** Save a service's sleep policy; rejects with a message when the minutes are out of range. */
export async function updateServiceResources(
  id: string,
  resources: ResourcePolicy,
): Promise<ResourcePolicy> {
  return invoke<ResourcePolicy>('update_service_resources', { id, resources });
}

/** Save a service's custom icon and box background; returns what was stored. */
export async function updateServiceAppearance(
  id: string,
  appearance: Appearance,
): Promise<Appearance> {
  return invoke<Appearance>('update_service_appearance', { id, appearance });
}

// ---- App settings ---------------------------------------------------------

export type ThemeSetting = 'system' | 'light' | 'dark';
export type BatterySaverSetting = 'off' | 'on' | 'on_battery';
export type BadgeStyleSetting = 'count' | 'dot';
export type LinkHandlingSetting = 'default' | 'always_internal' | 'always_external' | 'block_popups';

/** Open links matching `pattern` (`https://*.slack.com`) in the service `service_id`. */
export interface LinkRule {
  pattern: string;
  service_id: string;
}

export interface DownloadsSetting {
  /** null = ask every time. */
  dir: string | null;
  open_folder_on_finish: boolean;
  open_file_on_finish: boolean;
}

/** Mirrors `pingilot_core::config::Settings` (snake_case, as serialized). */
export interface AppSettings {
  start_minimized: boolean;
  close_to_tray: boolean;
  autostart: boolean;
  theme: ThemeSetting;
  dnd: { enabled: boolean; hide_badges: boolean; schedule: unknown };
  sleep_enabled: boolean;
  suspend_after_min: number;
  hibernate_after_min: number;
  battery_saver: BatterySaverSetting;
  memory_cap_mb: number | null;
  global_hotkey: string | null;
  badge_style: BadgeStyleSetting;
  flash_taskbar: boolean;
  onepassword: OnePasswordSettings;
  default_links: LinkHandlingSetting;
  link_rules: LinkRule[];
  confirm_quit: boolean;
  always_on_top: boolean;
  show_in_taskbar: boolean;
  window_title_follows_service: boolean;
  downloads: DownloadsSetting;
  hardware_acceleration: boolean;
  media_keys: boolean;
}

export interface OnePasswordSettings {
  enabled: boolean;
  op_path: string | null;
  account_id: string | null;
  submit_after_fill: boolean;
}

export interface OpAccount {
  id: string;
  email: string;
  url: string;
}

export interface OpDetect {
  found: boolean;
  path: string | null;
  version: string | null;
  supported: boolean;
  accounts: OpAccount[];
  /** What to do next when something is missing. */
  advice: string | null;
}

/** Look for the 1Password CLI (at `path` when given) and list the signed-in accounts. */
export async function opDetect(path: string | null): Promise<OpDetect> {
  return invoke<OpDetect>('op_detect', { path });
}

/** Lists logins with the saved settings; this is the call that asks for Windows Hello. */
export async function opTestConnection(): Promise<number> {
  return invoke<number>('op_test_connection');
}

export async function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>('get_settings');
}

/** Validates and applies; rejects with a message when something is not allowed. */
export async function updateSettings(settings: AppSettings): Promise<AppSettings> {
  return invoke<AppSettings>('update_settings', { settings });
}

export async function openRecipesFolder(): Promise<void> {
  await invoke('open_recipes_folder');
}

/** Third-party licence texts bundled with the app. */
export async function getLicenses(): Promise<string> {
  return invoke<string>('get_licenses');
}

// ---- Config portability ----------------------------------------------------

export interface ConfigLocation {
  path: string;
  defaultPath: string;
  source: 'default' | 'pointer' | 'flag';
  warning: string | null;
}

export interface SettingChange {
  key: string;
  label: string;
  from: string;
  to: string;
}

export interface ServiceChange {
  id: string;
  name: string;
  kind: 'new' | 'changed';
  recipe: string;
  /** The address the service opens, shown so a lookalike is visible. */
  url: string;
  fields: string[];
  customCode: boolean;
  /** Moves to another site: granted permissions and a shared profile are reset. */
  resetsTrust: boolean;
}

export interface ImportPreview {
  services: ServiceChange[];
  unchangedServices: number;
  general: SettingChange[];
  machine: SettingChange[];
  machineIncluded: boolean;
}

export interface ImportSelection {
  serviceIds: string[];
  generalSettings: boolean;
  machineSettings: boolean;
}

export interface ImportResult {
  added: number;
  updated: number;
  settingsApplied: boolean;
}

export async function getConfigLocation(): Promise<ConfigLocation> {
  return invoke<ConfigLocation>('get_config_location');
}

/** Opens a save dialog and writes the export; the path, or null when cancelled. */
export async function exportConfig(includeMachineSettings: boolean): Promise<string | null> {
  return invoke<string | null>('export_config', { includeMachineSettings });
}

/** Opens a file dialog; what importing the chosen file would change, or null when cancelled. */
export async function beginImport(): Promise<ImportPreview | null> {
  return invoke<ImportPreview | null>('begin_import');
}

/** Review the live config file (it changed outside Pingilot) as an import. */
export async function beginImportFromDisk(): Promise<ImportPreview> {
  return invoke<ImportPreview>('begin_import_from_disk');
}

export async function cancelImport(): Promise<void> {
  await invoke('cancel_import');
}

export async function applyImport(selection: ImportSelection): Promise<ImportResult> {
  return invoke<ImportResult>('apply_import', { selection });
}

export async function chooseConfigLocation(): Promise<string | null> {
  return invoke<string | null>('choose_config_location');
}

/** Native folder picker for the download folder; null when cancelled. */
export async function chooseDownloadFolder(): Promise<string | null> {
  return invoke<string | null>('choose_download_folder');
}

/** The quit confirmation's OK button. */
export async function quitApp(): Promise<void> {
  await invoke('quit_app');
}

/** What to do when the chosen location already holds a file. */
export type ConfigConflict = 'use_existing' | 'replace_with_current';

/** What is at a candidate config location (a null path is the default one). */
export interface ConfigTarget {
  exists: boolean;
  /** Services in the existing file, when it is a usable config. */
  services: number | null;
  /** Why the existing file cannot be switched to (it can still be replaced). */
  problem: string | null;
}

export async function inspectConfigTarget(path: string | null): Promise<ConfigTarget> {
  return invoke<ConfigTarget>('inspect_config_target', { path });
}

/**
 * Move the config file; a null path goes back to the default location. A file already there is
 * left alone unless `conflict` says what to do. `use_existing` restarts the app.
 */
export async function setConfigLocation(
  path: string | null,
  conflict: ConfigConflict | null = null,
): Promise<ConfigLocation> {
  return invoke<ConfigLocation>('set_config_location', { path, conflict });
}

export async function onConfigChangedOnDisk(handler: () => void): Promise<UnlistenFn> {
  return listen('config-changed-on-disk', handler);
}

export async function onConfigImported(handler: () => void): Promise<UnlistenFn> {
  return listen('config-imported', handler);
}

// ---- 1Password fill bar ------------------------------------------------------

export interface FillCandidate {
  id: string;
  title: string;
  username: string | null;
}

/** What the sidebar shows for one service. Never carries secrets. */
export type FillBarState =
  | { kind: 'hidden' }
  | { kind: 'available'; host: string; count: number | null }
  | { kind: 'waiting' }
  | { kind: 'pick'; host: string; candidates: FillCandidate[] }
  | { kind: 'error'; message: string };

export type FillBarEvent = FillBarState & { serviceId: string };

export async function onOnePasswordBar(handler: (event: FillBarEvent) => void): Promise<UnlistenFn> {
  return listen<FillBarEvent>('onepassword-bar', (event) => handler(event.payload));
}

export async function onePasswordFill(id: string): Promise<void> {
  await invoke('onepassword_fill', { id });
}

export async function onePasswordPick(id: string, itemId: string): Promise<void> {
  await invoke('onepassword_pick', { id, itemId });
}

export async function onePasswordDismiss(id: string): Promise<void> {
  await invoke('onepassword_dismiss', { id });
}
