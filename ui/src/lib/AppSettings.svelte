<script lang="ts">
  // The global settings screen: the same look and the same draft + Save / Discard model as the
  // service settings screen. Config-file, diagnostics and About content come from the parent
  // as snippets because they depend on its state (import review, updates).
  import type { Snippet } from 'svelte';
  import {
    chooseDownloadFolder,
    getHotkeyStatus,
    opDetect,
    opTestConnection,
    updateSettings,
    type AppSettings,
    type OpDetect,
    type RecipeSummary,
    type ServiceSummary,
  } from './api';
  import './settingsShell.css';

  export type SettingsTabId =
    | 'general'
    | 'links'
    | 'notifications'
    | 'passwords'
    | 'performance'
    | 'diagnostics'
    | 'recipes'
    | 'about';

  interface Props {
    initial: AppSettings;
    services: ServiceSummary[];
    recipes: RecipeSummary[];
    version: string | null;
    tab: SettingsTabId;
    ontab: (id: SettingsTabId) => void;
    onclose: () => void;
    /** Saved: the parent may need the new values. */
    onsaved?: (settings: AppSettings) => void;
    onopenrecipes: () => void;
    configSection: Snippet;
    diagnosticsSection: Snippet;
    aboutSection: Snippet;
  }

  let {
    initial,
    services,
    recipes,
    version,
    tab,
    ontab,
    onclose,
    onsaved,
    onopenrecipes,
    configSection,
    diagnosticsSection,
    aboutSection,
  }: Props = $props();

  const TABS: { id: SettingsTabId; label: string; blurb: string }[] = [
    { id: 'general', label: 'General', blurb: 'Startup, window, downloads, theme and shortcut.' },
    { id: 'links', label: 'Links', blurb: 'How pop-ups and links to other sites open.' },
    { id: 'notifications', label: 'Notifications', blurb: 'Taskbar and badge behaviour.' },
    { id: 'passwords', label: 'Passwords', blurb: 'Fill logins and codes from 1Password.' },
    { id: 'performance', label: 'Performance', blurb: 'Sleep timers, battery saver and memory.' },
    { id: 'diagnostics', label: 'Diagnostics', blurb: 'What each service is using right now.' },
    { id: 'recipes', label: 'Recipes', blurb: 'The service types you can add.' },
    { id: 'about', label: 'About', blurb: 'Version, updates and licences.' },
  ];

  // svelte-ignore state_referenced_locally
  let saved = $state<AppSettings>(structuredClone($state.snapshot(initial)) as AppSettings);
  // svelte-ignore state_referenced_locally
  let draft = $state<AppSettings>(structuredClone($state.snapshot(initial)) as AppSettings);
  let error = $state<string | null>(null);
  let saving = $state(false);
  let pending = $state<(() => void) | null>(null);
  let hotkeyWarning = $state<string | null>(null);

  let newRulePattern = $state('');
  let newRuleService = $state('');
  let opDetected = $state<OpDetect | null>(null);
  let opBusy = $state(false);
  let opMessage = $state<string | null>(null);

  const dirty = $derived(JSON.stringify(draft) !== JSON.stringify(saved));
  const tabInfo = $derived(TABS.find((t) => t.id === tab) ?? TABS[0]);

  getHotkeyStatus().then(
    (w) => (hotkeyWarning = w),
    () => {},
  );

  const THEME_LABEL = { system: 'Match Windows', light: 'Light', dark: 'Dark' } as const;
  const summary = $derived<Record<SettingsTabId, string>>({
    general: THEME_LABEL[draft.theme],
    links: draft.link_rules.length ? `${draft.link_rules.length} rules` : 'Default',
    notifications: draft.badge_style === 'count' ? 'Number' : 'Dot',
    passwords: draft.onepassword.enabled ? 'On' : 'Off',
    performance: draft.sleep_enabled ? 'Sleep on' : 'Sleep off',
    diagnostics: '',
    recipes: String(recipes.length),
    about: version ?? '',
  });

  function discard() {
    draft = structuredClone($state.snapshot(saved)) as AppSettings;
    error = null;
  }

  function guard(action: () => void) {
    if (dirty) pending = action;
    else action();
  }

  /** For the parent: run `action` now, or after the user agrees to drop unsaved edits. */
  export function guarded(action: () => void) {
    guard(action);
  }

  async function save() {
    if (!dirty || saving) return;
    error = null;
    saving = true;
    try {
      const stored = await updateSettings($state.snapshot(draft) as AppSettings);
      saved = structuredClone($state.snapshot(stored)) as AppSettings;
      draft = structuredClone($state.snapshot(stored)) as AppSettings;
      hotkeyWarning = await getHotkeyStatus();
      onsaved?.(stored);
    } catch (err) {
      error = String(err);
    } finally {
      saving = false;
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      if (pending) pending = null;
      else if (dirty) discard();
      else onclose();
    }
  }

  // ---- Links -------------------------------------------------------------------------
  function addLinkRule() {
    const pattern = newRulePattern.trim();
    const serviceId = newRuleService || services[0]?.id;
    if (!pattern || !serviceId) return;
    draft.link_rules = [...draft.link_rules, { pattern, service_id: serviceId }];
    newRulePattern = '';
  }

  // ---- Downloads ---------------------------------------------------------------------
  async function pickDownloadFolder() {
    try {
      const dir = await chooseDownloadFolder();
      if (dir) draft.downloads.dir = dir;
    } catch (err) {
      error = String(err);
    }
  }

  // ---- 1Password ---------------------------------------------------------------------
  async function detectOp() {
    opBusy = true;
    opMessage = null;
    try {
      const typed = (draft.onepassword.op_path ?? '').trim();
      const detected = await opDetect(typed === '' ? null : typed);
      opDetected = detected;
      const only = detected.accounts.length === 1 ? detected.accounts[0] : undefined;
      if (only && !draft.onepassword.account_id) draft.onepassword.account_id = only.id;
    } catch (err) {
      opMessage = String(err);
    } finally {
      opBusy = false;
    }
  }

  async function testOp() {
    opBusy = true;
    opMessage = 'Waiting for 1Password (approve with Windows Hello if asked)...';
    try {
      const count = await opTestConnection();
      opMessage = `Connected: ${count} login${count === 1 ? '' : 's'} found.`;
    } catch (err) {
      opMessage = String(err);
    } finally {
      opBusy = false;
    }
  }

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
<div
  class="gs-screen"
  tabindex="-1"
  role="region"
  aria-label="Settings"
  data-testid="settings-dialog"
  onkeydown={onKeydown}
>
  <button type="button" class="gs-close" aria-label="Close settings" onclick={() => guard(onclose)}>
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
  </button>

  <nav class="gs-nav" aria-label="Settings sections">
    <div class="gs-who">
      <span class="gs-tile" style:--size="48px" aria-hidden="true">
        <svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3" /><path d="M19.4 13a7.6 7.6 0 0 0 0-2l2-1.6-2-3.4-2.4 1a7.4 7.4 0 0 0-1.7-1L15 3.5h-4l-.3 2.5a7.4 7.4 0 0 0-1.7 1l-2.4-1-2 3.4 2 1.6a7.6 7.6 0 0 0 0 2l-2 1.6 2 3.4 2.4-1c.5.4 1.1.7 1.7 1l.3 2.5h4l.3-2.5c.6-.3 1.2-.6 1.7-1l2.4 1 2-3.4z" /></svg>
      </span>
      <div class="gs-who-text">
        <span class="gs-who-name">Settings</span>
        <span class="gs-who-sub">Pingilot {version ?? ''}</span>
      </div>
    </div>
    <div role="tablist" aria-label="Settings sections" class="gs-tabs">
      {#each TABS as t (t.id)}
        <button
          type="button"
          role="tab"
          class="gs-tab"
          class:selected={tab === t.id}
          aria-selected={tab === t.id}
          data-testid={`settings-tab-${t.id}`}
          onclick={() => ontab(t.id)}
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            {#if t.id === 'general'}
              <path d="M4 7h10M18 7h2M4 17h2M10 17h10M14 4v6M6 14v6" />
            {:else if t.id === 'links'}
              <path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1" />
            {:else if t.id === 'notifications'}
              <path d="M6 9a6 6 0 0 1 12 0c0 6 2 7.5 2 7.5H4S6 15 6 9zM10 20a2 2 0 0 0 4 0" />
            {:else if t.id === 'passwords'}
              <circle cx="8" cy="15" r="4" /><path d="M10.8 12.2 20 3m-4 4 3 3m-5-1 2 2" />
            {:else if t.id === 'performance'}
              <path d="M13 3L5 14h6l-1 7 8-11h-6z" />
            {:else if t.id === 'diagnostics'}
              <path d="M3 12h4l3-8 4 16 3-8h4" />
            {:else if t.id === 'recipes'}
              <path d="M5 4h10l4 4v12H5zM14 4v5h5" />
            {:else}
              <circle cx="12" cy="12" r="9" /><path d="M12 11v5M12 8v.5" />
            {/if}
          </svg>
          <span class="gs-tab-label">{t.label}</span>
          <span class="gs-tab-sum">{summary[t.id]}</span>
        </button>
      {/each}
    </div>
    <p class="gs-foot">Changes apply when you press Save changes.</p>
  </nav>

  <div class="gs-main">
    <div class="gs-scroll" role="tabpanel">
      <div class="gs-cards">
        <header class="gs-head">
          <h2>{tabInfo?.label}</h2>
          <p>{tabInfo?.blurb}</p>
        </header>

        {#if tab === 'general'}
          <section class="gs-card">
            {@render row('Start with Windows', 'Launch Pingilot when you sign in.', draft.autostart, (v) => (draft.autostart = v))}
            {@render row('Start hidden in the tray', 'When launched at sign-in, do not show the window.', draft.start_minimized, (v) => (draft.start_minimized = v))}
            {@render row('Closing keeps it running', 'Closing the window leaves Pingilot in the tray.', draft.close_to_tray, (v) => (draft.close_to_tray = v))}
            {@render row('Show in the taskbar', 'Off means tray only.', draft.show_in_taskbar, (v) => (draft.show_in_taskbar = v), { testid: 'show-in-taskbar' })}
            {@render row('Keep the window on top', 'Stays above other windows.', draft.always_on_top, (v) => (draft.always_on_top = v), { testid: 'always-on-top' })}
            {@render row('Show the active service in the window title', 'The title follows the service on screen.', draft.window_title_follows_service, (v) => (draft.window_title_follows_service = v))}
            {@render row('Ask before quitting with Ctrl+Q', 'Confirm before every service stops.', draft.confirm_quit, (v) => (draft.confirm_quit = v), { testid: 'confirm-quit' })}
          </section>
          <section class="gs-card">
            {@render row('Hardware acceleration', 'Restart Pingilot to apply.', draft.hardware_acceleration, (v) => (draft.hardware_acceleration = v), { testid: 'hardware-acceleration' })}
            {@render row('Keyboard media keys', 'Let sites use them. Restart Pingilot to apply.', draft.media_keys, (v) => (draft.media_keys = v), { testid: 'media-keys' })}
          </section>
          <section class="gs-card">
            <label class="gs-field">
              <span class="gs-field-title">Theme</span>
              <select class="gs-select" bind:value={draft.theme} data-testid="theme-select">
                <option value="system">Match Windows</option>
                <option value="light">Light</option>
                <option value="dark">Dark</option>
              </select>
              <span class="gs-help">Also tells web pages which scheme you prefer.</span>
            </label>
            <label class="gs-field">
              <span class="gs-field-title">Show or hide Pingilot from anywhere</span>
              <span class="gs-inline">
                <input
                  type="text"
                  class="gs-input"
                  placeholder="Off"
                  data-testid="hotkey-input"
                  value={draft.global_hotkey ?? ''}
                  oninput={(e) => (draft.global_hotkey = e.currentTarget.value.trim() === '' ? null : e.currentTarget.value)}
                />
                {#if draft.global_hotkey}
                  <button type="button" class="gs-ghost" onclick={() => (draft.global_hotkey = null)}>Clear</button>
                {/if}
              </span>
              <span class="gs-help">For example Ctrl+Alt+Space. Needs Ctrl, Alt or Win.</span>
              {#if hotkeyWarning}
                <span class="gs-error">{hotkeyWarning}</span>
              {/if}
            </label>
          </section>
          <section class="gs-card" data-testid="downloads-section">
            <h3 class="gs-card-title">Downloads</h3>
            <p class="gs-help" data-testid="download-dir">
              {draft.downloads.dir ?? 'Ask where to save each file'}
            </p>
            <div class="gs-actions">
              <button type="button" class="gs-ghost" data-testid="pick-download-dir" onclick={pickDownloadFolder}>
                Choose folder...
              </button>
              {#if draft.downloads.dir}
                <button type="button" class="gs-ghost" onclick={() => (draft.downloads.dir = null)}>Ask every time</button>
              {/if}
            </div>
            {#if draft.downloads.dir}
              {@render row('Show the file in its folder', 'When the download finishes.', draft.downloads.open_folder_on_finish, (v) => (draft.downloads.open_folder_on_finish = v))}
              {@render row('Open the file when it finishes', 'Existing files are never overwritten. Only documents, images, audio, video and archives open automatically, never programs or scripts.', draft.downloads.open_file_on_finish, (v) => (draft.downloads.open_file_on_finish = v))}
            {/if}
          </section>
          {@render configSection()}
        {/if}

        {#if tab === 'links'}
          <section class="gs-card">
            <label class="gs-field">
              <span class="gs-field-title">Pop-ups and links to other sites</span>
              <select class="gs-select" bind:value={draft.default_links} data-testid="default-links">
                <option value="default">Default: same-site pop-ups in Pingilot, other sites in your browser</option>
                <option value="always_internal">Open everything in a Pingilot window</option>
                <option value="always_external">Open everything in your browser</option>
                <option value="block_popups">Block pop-up windows (other sites still open in your browser)</option>
              </select>
              <span class="gs-help">Sign-in pop-ups (Google, Microsoft, Okta...) always work.</span>
            </label>
          </section>
          <section class="gs-card" data-testid="link-rules">
            <h3 class="gs-card-title">Open links in a service</h3>
            <p class="gs-help">
              A link that would open in your browser opens in the chosen service instead. Use * as a
              wildcard, for example https://*.slack.com or https://github.com/acme/*. The first
              matching rule wins.
            </p>
            {#each draft.link_rules as rule, index (index)}
              <div class="gs-inline" data-testid="link-rule">
                <input type="text" class="gs-input" bind:value={rule.pattern} aria-label="Link pattern" />
                <select class="gs-select" bind:value={rule.service_id} aria-label="Service">
                  {#each services as svc (svc.id)}
                    <option value={svc.id}>{svc.name}</option>
                  {/each}
                </select>
                <button type="button" class="gs-ghost" onclick={() => (draft.link_rules = draft.link_rules.filter((_, i) => i !== index))}>Remove</button>
              </div>
            {/each}
            {#if services.length > 0}
              <div class="gs-inline">
                <input
                  type="text"
                  class="gs-input"
                  placeholder="https://*.example.com"
                  bind:value={newRulePattern}
                  aria-label="New link pattern"
                  data-testid="new-rule-pattern"
                />
                <select class="gs-select" bind:value={newRuleService} aria-label="Service for the new rule">
                  {#each services as svc (svc.id)}
                    <option value={svc.id}>{svc.name}</option>
                  {/each}
                </select>
                <button type="button" class="gs-ghost" data-testid="add-rule" onclick={addLinkRule}>Add rule</button>
              </div>
            {:else}
              <p class="gs-help">Add a service first.</p>
            {/if}
          </section>
        {/if}

        {#if tab === 'notifications'}
          <section class="gs-card">
            {@render row('Flash the taskbar', 'When a muted notification arrives.', draft.flash_taskbar, (v) => (draft.flash_taskbar = v))}
          </section>
          <section class="gs-card">
            <label class="gs-field">
              <span class="gs-field-title">Unread badge style</span>
              <select class="gs-select" bind:value={draft.badge_style}>
                <option value="count">Number</option>
                <option value="dot">Dot</option>
              </select>
            </label>
          </section>
          <p class="gs-note">
            Do Not Disturb is the bell in the rail. Each service has its own notification options in
            its settings.
          </p>
        {/if}

        {#if tab === 'passwords'}
          <section class="gs-card">
            {@render row('Fill from 1Password', 'Logins and one-time codes, only when you ask.', draft.onepassword.enabled, (v) => (draft.onepassword.enabled = v), { testid: 'op-enabled' })}
            <p class="gs-help">
              Press Ctrl+\ in a service, or use the Fill button over a login page. It needs the
              1Password CLI (<code>winget install AgileBits.1Password.CLI</code>) and "Integrate with
              1Password CLI" turned on under Settings &gt; Developer in the 1Password app. Applies to
              pages loaded after you turn it on; reload an open service to pick it up.
            </p>
          </section>
          <section class="gs-card">
            <div class="gs-field">
              <span class="gs-field-title">1Password CLI (op.exe)</span>
              <span class="gs-inline">
                <input
                  type="text"
                  class="gs-input"
                  data-testid="op-path"
                  placeholder="Found automatically"
                  value={draft.onepassword.op_path ?? ''}
                  oninput={(e) => (draft.onepassword.op_path = e.currentTarget.value.trim() === '' ? null : e.currentTarget.value)}
                />
                <button type="button" class="gs-ghost" data-testid="op-detect" disabled={opBusy} onclick={detectOp}>Find</button>
              </span>
            </div>
            {#if opDetected}
              <p class="gs-help" data-testid="op-detected">
                {#if opDetected.found}
                  Found {opDetected.path}{opDetected.version ? `, version ${opDetected.version}` : ''}.
                {:else}
                  1Password CLI not found.
                {/if}
              </p>
              {#if opDetected.advice}
                <p class="gs-error" data-testid="op-advice">{opDetected.advice}</p>
              {/if}
              {#if opDetected.accounts.length > 0}
                <label class="gs-field">
                  <span class="gs-field-title">Account</span>
                  <select class="gs-select" data-testid="op-account" bind:value={draft.onepassword.account_id}>
                    {#each opDetected.accounts as account (account.id)}
                      <option value={account.id}>{account.email} ({account.url})</option>
                    {/each}
                  </select>
                </label>
              {/if}
            {/if}
            <div class="gs-actions">
              <button type="button" class="gs-ghost" data-testid="op-test" disabled={opBusy} onclick={testOp}>Test connection</button>
            </div>
            {#if opMessage}
              <p class="gs-help" data-testid="op-message">{opMessage}</p>
            {/if}
            <p class="gs-help">Testing uses the saved settings. Save first if you changed the path.</p>
          </section>
          <section class="gs-card">
            {@render row('Submit after filling', 'Off by default.', draft.onepassword.submit_after_fill, (v) => (draft.onepassword.submit_after_fill = v))}
          </section>
          <p class="gs-note">
            Passkeys need no setup here: on Windows 11 with the November 2025 update and the
            Microsoft Store build of 1Password, set 1Password as the passkey provider under Settings
            &gt; Accounts &gt; Passkeys &gt; Advanced options.
          </p>
        {/if}

        {#if tab === 'performance'}
          <section class="gs-card">
            {@render row('Put background services to sleep', 'Off keeps every service running. A service can still use its own timers in its settings. Battery saver and the memory limit are separate.', draft.sleep_enabled, (v) => (draft.sleep_enabled = v), { testid: 'sleep-enabled' })}
            <div class="gs-pair">
              <label class="gs-field">
                <span class="gs-field-title">Suspend after (minutes)</span>
                <input type="number" class="gs-input" min="1" max="1440" bind:value={draft.suspend_after_min} disabled={!draft.sleep_enabled} data-testid="suspend-input" />
              </label>
              <label class="gs-field">
                <span class="gs-field-title">Unload after (minutes)</span>
                <input type="number" class="gs-input" min="1" max="10080" bind:value={draft.hibernate_after_min} disabled={!draft.sleep_enabled} />
              </label>
            </div>
          </section>
          <section class="gs-card">
            <label class="gs-field">
              <span class="gs-field-title">Battery saver</span>
              <select class="gs-select" bind:value={draft.battery_saver}>
                <option value="off">Off</option>
                <option value="on_battery">Only on battery</option>
                <option value="on">Always</option>
              </select>
              <span class="gs-help">Puts services that need notifications to sleep in short cycles.</span>
            </label>
            <label class="gs-field">
              <span class="gs-field-title">Memory limit (MB, empty for none)</span>
              <input type="number" class="gs-input" min="256" step="256" placeholder="No limit" bind:value={draft.memory_cap_mb} />
              <span class="gs-help">Past this, the least recently used background services are unloaded.</span>
            </label>
          </section>
        {/if}

        {#if tab === 'diagnostics'}
          {@render diagnosticsSection()}
        {/if}

        {#if tab === 'recipes'}
          <section class="gs-card">
            <ul class="gs-perms gs-recipes">
              {#each recipes as recipe (recipe.id)}
                <li>
                  <span class="gs-recipe-name">
                    <img src={svgDataUrl(recipe.iconSvg)} alt="" draggable="false" />
                    {recipe.name}
                  </span>
                  <span class="gs-decision">{recipe.id}</span>
                </li>
              {/each}
            </ul>
          </section>
          <div class="gs-actions">
            <button type="button" class="gs-ghost" onclick={onopenrecipes}>Open recipes folder</button>
          </div>
          <p class="gs-note">
            Drop a recipe folder in there and restart to add your own services to the catalog.
          </p>
        {/if}

        {#if tab === 'about'}
          {@render aboutSection()}
        {/if}
      </div>
    </div>

    <footer class="gs-footer">
      {#if pending}
        <span class="gs-status" role="alert">
          <strong>Discard changes?</strong> Your edits to settings are not saved.
        </span>
        <button type="button" class="gs-ghost" onclick={() => (pending = null)}>Keep editing</button>
        <button
          type="button"
          class="gs-danger-solid"
          onclick={() => {
            const next = pending;
            pending = null;
            next?.();
          }}
        >
          Discard
        </button>
      {:else}
        <span class="gs-status" class:dirty role="status">
          <span class="gs-status-dot" aria-hidden="true"></span>
          {#if error}
            <span class="gs-error" role="alert">{error}</span>
          {:else}
            {dirty ? 'Unsaved changes' : 'All changes saved'}
          {/if}
        </span>
        <button type="button" class="gs-ghost" data-testid="settings-discard" disabled={!dirty} onclick={discard}>
          Discard
        </button>
        <button type="button" class="gs-save" data-testid="settings-save" disabled={!dirty || saving} onclick={save}>
          Save changes
        </button>
      {/if}
    </footer>
  </div>
</div>

{#snippet row(
  title: string,
  hint: string,
  checked: boolean,
  set: (value: boolean) => void,
  opts: { disabled?: boolean; testid?: string } = {},
)}
  <label class="gs-row" class:disabled={opts.disabled}>
    <span class="gs-row-text">
      <span class="gs-row-title">{title}</span>
      <span class="gs-row-hint">{hint}</span>
    </span>
    <input
      type="checkbox"
      role="switch"
      class="gs-switch"
      {checked}
      disabled={opts.disabled}
      data-testid={opts.testid}
      onchange={(e) => set(e.currentTarget.checked)}
    />
  </label>
{/snippet}
