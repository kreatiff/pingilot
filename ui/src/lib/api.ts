// Typed wrappers around Tauri commands (src-tauri/src/ui_api.rs).
// Rust owns all state; the UI sends commands and renders events.
import { invoke } from '@tauri-apps/api/core';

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
