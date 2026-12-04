<script lang="ts">
  import {
    getSettings,
    moveServiceToWorkspace,
    renameService,
    resetServicePermissions,
    updateServiceAppearance,
    updateServiceBadge,
    updateServiceNotifications,
    updateServiceResources,
    type ServiceSettings,
    type WorkspaceSummary,
  } from './api';
  import { SWATCHES, fileToIconDataUrl, inkFor } from './appearance';
  import IconPicker from './IconPicker.svelte';
  import {
    type DraftGroup,
    type ServiceDraft,
    type ServiceMarkMode,
    appearanceIsDefault,
    appearanceLabel,
    changedGroups,
    draftFrom,
    formatPermissionKind,
    initialMarkMode,
    notificationsLabel,
    resourcePolicy,
    sleepLabel,
  } from './serviceSettings';

  type TabId = 'general' | 'notifications' | 'sleep' | 'appearance' | 'permissions';

  /** Add-service mode: the same screen, but Add service creates the service first. */
  export interface AddMode {
    recipeName: string;
    custom: boolean;
    hasTeamId: boolean;
    urlInputPrefix: string | null;
    urlInputSuffix: string | null;
    hasCustomUrl: boolean;
    workspaces: WorkspaceSummary[];
    workspaceId: string;
    /** How many services of this recipe already exist, for the "tell them apart" hint. */
    existingCount: number;
    /** Create the service (and a new workspace when asked); resolves with its id. */
    oncreate: (input: {
      name: string;
      teamId: string | null;
      customUrl: string | null;
      workspaceId: string;
      newWorkspaceName: string;
      notificationsEnabled: boolean;
    }) => Promise<string>;
    /** Back to the catalog. */
    onback: () => void;
    /** Created and configured: close and show it. */
    ondone: (id: string) => void | Promise<void>;
  }

  interface Props {
    /** What the backend returned when the screen was opened. */
    initial: ServiceSettings;
    workspaceName?: string;
    /** Editing: every workspace and the one this service is in, for the General tab. */
    workspaces?: WorkspaceSummary[];
    workspaceId?: string;
    add?: AddMode;
    /** The recipe's own icon, shown when the service has no custom one. */
    iconSvg: string | null;
    tab?: TabId;
    onclose: () => void;
    /** Something was saved: the rail should refetch. */
    onchanged: () => void | Promise<void>;
  }

  const ALL_TABS: { id: TabId; label: string }[] = [
    { id: 'general', label: 'General' },
    { id: 'notifications', label: 'Notifications' },
    { id: 'sleep', label: 'Sleep' },
    { id: 'appearance', label: 'Appearance' },
    { id: 'permissions', label: 'Permissions' },
  ];
  const MARK_MODES: [ServiceMarkMode, string][] = [
    ['default', 'Default'],
    ['text', 'Text'],
    ['icon', 'Icon'],
    ['logo', 'Logo'],
    ['upload', 'Upload'],
  ];

  let {
    initial,
    workspaceName = '',
    workspaces = [],
    workspaceId = '',
    add,
    iconSvg,
    tab = add ? 'general' : 'notifications',
    onclose,
    onchanged,
  }: Props = $props();

  // svelte-ignore state_referenced_locally
  const TABS = ALL_TABS;
  // Add mode only: the fields of the General tab.
  // svelte-ignore state_referenced_locally
  let addName = $state(add?.recipeName === 'Custom Website' ? '' : (add?.recipeName ?? ''));
  let addTeamId = $state('');
  let addUrl = $state('');
  // svelte-ignore state_referenced_locally
  let addWorkspaceId = $state(add?.workspaceId ?? '');
  let addNewWorkspaceName = $state('');
  const NEW_WORKSPACE = '__new__';
  // Editing only: the General tab's name and workspace, with what was last saved.
  // svelte-ignore state_referenced_locally
  let editName = $state(initial.name);
  // svelte-ignore state_referenced_locally
  let editWorkspaceId = $state(workspaceId);
  // svelte-ignore state_referenced_locally
  let savedGeneral = $state({ name: initial.name, workspaceId });
  const generalChanged = $derived(
    !add &&
      (editName.trim() !== savedGeneral.name || editWorkspaceId !== savedGeneral.workspaceId),
  );
  const editWorkspaceLabel = $derived(
    workspaces.find((w) => w.id === editWorkspaceId)?.name ?? workspaceName,
  );
  const addWorkspaceLabel = $derived(
    addWorkspaceId === NEW_WORKSPACE
      ? addNewWorkspaceName.trim() || 'a new workspace'
      : (add?.workspaces.find((w) => w.id === addWorkspaceId)?.name ?? ''),
  );

  // svelte-ignore state_referenced_locally
  let current = $state<ServiceSettings>(initial);
  const displayName = $derived(add ? addName.trim() || add.recipeName : current.name);
  // svelte-ignore state_referenced_locally
  let activeTab = $state<TabId>(tab);
  let timers = $state({ suspend_after_min: 5, hibernate_after_min: 60 });
  let sleepEnabled = $state(true);
  // svelte-ignore state_referenced_locally
  let saved = $state<ServiceDraft>(draftFrom(initial, timers));
  // svelte-ignore state_referenced_locally
  let draft = $state<ServiceDraft>(draftFrom(initial, timers));
  // svelte-ignore state_referenced_locally
  let markMode = $state<ServiceMarkMode>(initialMarkMode(initial.appearance));
  let iconTint = $state<string | null>(null);
  let error = $state<string | null>(null);
  let saving = $state(false);
  let pending = $state<(() => void) | null>(null);

  const groups = $derived(changedGroups(draft, saved));
  const dirty = $derived(groups.length > 0 || generalChanged);
  const permissionCount = $derived(Object.keys(current.permissions).length);

  // The global timers decide what "Global" means and where custom timers start.
  getSettings().then(
    (global) => {
      timers = global;
      sleepEnabled = global.sleep_enabled;
      if (draft.sleepMode !== 'custom') {
        draft.suspendMin = saved.suspendMin = global.suspend_after_min;
        draft.hibernateMin = saved.hibernateMin = global.hibernate_after_min;
      }
    },
    () => {},
  );

  function discard() {
    editName = savedGeneral.name;
    editWorkspaceId = savedGeneral.workspaceId;
    draft = structuredClone($state.snapshot(saved));
    markMode = initialMarkMode(draft.appearance);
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

  async function create() {
    if (!add || saving) return;
    error = null;
    const name = addName.trim();
    if (!name) return fail('general', 'Give the service a name.');
    if (add.hasTeamId && !addTeamId.trim()) return fail('general', 'Enter the team ID.');
    if ((add.custom || add.hasCustomUrl) && add.custom && !addUrl.trim())
      return fail('general', 'Enter the website address.');
    if (addWorkspaceId === NEW_WORKSPACE && !addNewWorkspaceName.trim())
      return fail('general', 'Name the new workspace.');
    saving = true;
    const want = $state.snapshot(draft) as ServiceDraft;
    let id: string;
    try {
      id = await add.oncreate({
        name,
        teamId: add.hasTeamId ? addTeamId.trim() : null,
        customUrl: add.custom || add.hasCustomUrl ? addUrl.trim() : null,
        workspaceId: addWorkspaceId,
        newWorkspaceName: addNewWorkspaceName.trim(),
        notificationsEnabled: want.notifications.enabled,
      });
    } catch (err) {
      saving = false;
      error = String(err);
      return;
    }
    // The service exists now; a failed extra setting must not stop it showing up.
    try {
      if (JSON.stringify(want.notifications) !== JSON.stringify(saved.notifications))
        await updateServiceNotifications(id, want.notifications);
      if (want.showBadge !== saved.showBadge) await updateServiceBadge(id, want.showBadge);
      if (groups.includes('sleep')) await updateServiceResources(id, resourcePolicy(want));
      if (groups.includes('appearance')) await updateServiceAppearance(id, want.appearance);
    } catch (err) {
      console.error('could not apply a setting to the new service', err);
    }
    saving = false;
    await add.ondone(id);
  }

  function fail(onTab: TabId, message: string) {
    activeTab = onTab;
    error = message;
  }

  async function save() {
    if (!dirty || saving) return;
    error = null;
    saving = true;
    const want = $state.snapshot(draft) as ServiceDraft;
    const apply: Record<DraftGroup, () => Promise<void>> = {
      notifications: async () => {
        await updateServiceNotifications(current.id, want.notifications);
        saved.notifications = { ...want.notifications };
      },
      badge: async () => {
        await updateServiceBadge(current.id, want.showBadge);
        saved.showBadge = want.showBadge;
      },
      sleep: async () => {
        await updateServiceResources(current.id, resourcePolicy(want));
        saved.sleepMode = want.sleepMode;
        saved.suspendMin = want.suspendMin;
        saved.hibernateMin = want.hibernateMin;
      },
      appearance: async () => {
        const stored = await updateServiceAppearance(current.id, want.appearance);
        saved.appearance = { ...stored };
        draft.appearance = { ...stored };
      },
    };
    try {
      if (generalChanged) {
        const name = editName.trim();
        if (!name) throw new Error('Give the service a name.');
        if (name !== savedGeneral.name) {
          await renameService(current.id, name);
          current.name = name;
          savedGeneral.name = name;
          editName = name;
        }
        if (editWorkspaceId !== savedGeneral.workspaceId) {
          await moveServiceToWorkspace(current.id, editWorkspaceId);
          savedGeneral.workspaceId = editWorkspaceId;
        }
      }
      for (const group of groups) await apply[group]();
    } catch (err) {
      error = String(err);
    } finally {
      saving = false;
      await onchanged();
    }
  }

  async function resetPermissions() {
    error = null;
    try {
      current = await resetServicePermissions(current.id);
    } catch (err) {
      error = String(err);
    }
  }

  function setMarkMode(next: ServiceMarkMode) {
    markMode = next;
    if (next === 'default') {
      draft.appearance.image = null;
      draft.appearance.text = null;
    } else if (next === 'text') {
      draft.appearance.image = null;
    }
  }

  async function onPickFile(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    error = null;
    try {
      draft.appearance.image = await fileToIconDataUrl(file);
    } catch (err) {
      error = `That file could not be used as an icon (${String(err)})`;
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

  const subtitle = $derived(
    {
      general: add ? 'Name it and choose the workspace it belongs to.' : `Rename ${displayName} or move it to another workspace.`,
      notifications: `Control what ${displayName} shows you.`,
      sleep: `Choose how ${displayName} behaves in the background.`,
      appearance: `Change how ${displayName} looks in the rail.`,
      permissions: `What ${displayName} may use on this computer.`,
    }[activeTab],
  );
  const summary = $derived<Record<TabId, string>>({
    general: add ? addWorkspaceLabel : editWorkspaceLabel,
    notifications: notificationsLabel(draft.notifications),
    sleep: sleepLabel(draft),
    appearance: appearanceLabel(draft.appearance),
    permissions: add ? 'Ask' : String(permissionCount),
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_no_noninteractive_element_interactions -->
<div
  class="ss-screen"
  tabindex="-1"
  role="region"
  aria-label="Service settings"
  data-testid="service-settings-dialog"
  onkeydown={onKeydown}
>
  <button
    type="button"
    class="ss-close"
    aria-label={add ? "Close add service" : "Close service settings"}
    onclick={() => guard(onclose)}
  >
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
  </button>

  <nav class="ss-nav" aria-label="Service settings sections">
    {#if add}
      <button type="button" class="ss-back" data-testid="add-back" onclick={() => guard(add.onback)}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M15 6l-6 6 6 6" /></svg>
        All services
      </button>
    {/if}
    <div class="ss-who">
      {@render tile(displayName, draft.appearance, 48)}
      <div class="ss-who-text">
        <span class="ss-who-name">{displayName}</span>
        <span class="ss-who-sub">
          {add ? `Adding to ${addWorkspaceLabel}` : `In the ${editWorkspaceLabel} workspace`}
        </span>
      </div>
    </div>
    <div role="tablist" aria-label="Service settings sections" class="ss-tabs">
      {#each TABS as t (t.id)}
        <button
          type="button"
          role="tab"
          class="ss-tab"
          class:selected={activeTab === t.id}
          aria-selected={activeTab === t.id}
          data-testid={`service-settings-tab-${t.id}`}
          onclick={() => (activeTab = t.id)}
        >
          <svg viewBox="0 0 24 24" aria-hidden="true">
            {#if t.id === 'general'}
              <path d="M4 7h10M18 7h2M4 17h2M10 17h10M14 4v6M6 14v6" />
            {:else if t.id === 'notifications'}
              <path d="M6 9a6 6 0 0 1 12 0c0 6 2 7.5 2 7.5H4S6 15 6 9zM10 20a2 2 0 0 0 4 0" />
            {:else if t.id === 'sleep'}
              <path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z" />
            {:else if t.id === 'appearance'}
              <path d="M12 3a9 9 0 1 0 0 18c1.4 0 2-.9 2-1.8 0-1.6-1.4-1.7-1.4-3 0-1 .8-1.7 1.8-1.7H16a5 5 0 0 0 5-5C21 5.9 17 3 12 3z" /><circle cx="8" cy="10" r="1" /><circle cx="12" cy="7.5" r="1" /><circle cx="16" cy="10" r="1" />
            {:else}
              <path d="M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6l7-3z" />
            {/if}
          </svg>
          <span class="ss-tab-label">{t.label}</span>
          <span class="ss-tab-sum">{summary[t.id]}</span>
        </button>
      {/each}
    </div>
    <p class="ss-foot">
      {#if add}
        Everything here has a default. You can change it later in the service's settings.
      {:else}
        These settings apply to {displayName} only. Global defaults live in Settings.
      {/if}
    </p>
  </nav>

  <div class="ss-main">
    <div class="ss-scroll" role="tabpanel">
      <div class="ss-cards">
        <header class="ss-head">
          <h2>{TABS.find((t) => t.id === activeTab)?.label}</h2>
          <p>{subtitle}</p>
        </header>

        {#if activeTab === 'general' && !add}
          <section class="ss-card" data-testid="edit-general">
            <label class="ss-field">
              <span class="ss-field-title">Name</span>
              <input
                type="text"
                class="ss-input"
                bind:value={editName}
                maxlength="50"
                data-testid="edit-name"
              />
            </label>
            <label class="ss-field">
              <span class="ss-field-title">Workspace</span>
              <select class="ss-select" bind:value={editWorkspaceId} data-testid="edit-workspace">
                {#each workspaces as ws (ws.id)}
                  <option value={ws.id}>{ws.name}</option>
                {/each}
              </select>
            </label>
          </section>
        {/if}

        {#if activeTab === 'general' && add}
          <section class="ss-card" data-testid="add-general">
            <label class="ss-field">
              <span class="ss-field-title">Name</span>
              <input
                type="text"
                class="ss-input"
                bind:value={addName}
                maxlength="50"
                placeholder="My service"
                data-testid="add-name"
              />
              {#if add.existingCount > 0}
                <span class="ss-help">
                  You already have {add.existingCount} {add.recipeName}. Add a label such as "{add.recipeName} Work" to tell them apart.
                </span>
              {/if}
            </label>
            {#if add.hasTeamId}
              <label class="ss-field">
                <span class="ss-field-title">Team ID</span>
                <span class="ss-affixed">
                  {#if add.urlInputPrefix}<span class="ss-affix">{add.urlInputPrefix}</span>{/if}
                  <input type="text" class="ss-input" bind:value={addTeamId} placeholder="acme" data-testid="add-team" />
                  {#if add.urlInputSuffix}<span class="ss-affix">{add.urlInputSuffix}</span>{/if}
                </span>
              </label>
            {/if}
            {#if add.custom || add.hasCustomUrl}
              <label class="ss-field">
                <span class="ss-field-title">Website address</span>
                <input type="url" class="ss-input" bind:value={addUrl} placeholder="https://example.com" data-testid="add-url" />
              </label>
            {/if}
            <label class="ss-field">
              <span class="ss-field-title">Workspace</span>
              <select class="ss-select" bind:value={addWorkspaceId} data-testid="add-workspace">
                {#each add.workspaces as ws (ws.id)}
                  <option value={ws.id}>{ws.name} ({ws.serviceCount} {ws.serviceCount === 1 ? 'service' : 'services'})</option>
                {/each}
                <option value={NEW_WORKSPACE}>+ New workspace...</option>
              </select>
            </label>
            {#if addWorkspaceId === NEW_WORKSPACE}
              <label class="ss-field">
                <span class="ss-field-title">New workspace name</span>
                <input
                  type="text"
                  class="ss-input"
                  bind:value={addNewWorkspaceName}
                  maxlength="50"
                  placeholder="Work"
                  data-testid="add-workspace-name"
                />
              </label>
            {/if}
          </section>
        {/if}

        {#if activeTab === 'notifications'}
          <section class="ss-card">
            {@render row(
              'Enable notifications',
              `Show a system toast when ${displayName} sends one.`,
              draft.notifications.enabled,
              (v) => (draft.notifications.enabled = v),
            )}
            <div class="ss-sub" class:off={!draft.notifications.enabled}>
              {@render row(
                'Play sound',
                'Use the notification sound.',
                draft.notifications.sound,
                (v) => (draft.notifications.sound = v),
                { disabled: !draft.notifications.enabled },
              )}
              {@render row(
                'Show message content in toast',
                'Turn off to show only the service name.',
                draft.notifications.showContent,
                (v) => (draft.notifications.showContent = v),
                { disabled: !draft.notifications.enabled },
              )}
            </div>
          </section>
          <section class="ss-card">
            {@render row(
              'Show unread count and dot',
              'On the icon in the rail and the taskbar.',
              draft.showBadge,
              (v) => (draft.showBadge = v),
              { testid: 'show-badge' },
            )}
          </section>
          <p class="ss-note">
            Do not disturb, quiet hours and global notification rules are set in Settings, under
            Notifications.
          </p>
        {/if}

        {#if activeTab === 'sleep'}
          <section class="ss-card" data-testid="sleep-section">
            <label class="ss-field">
              <span class="ss-field-title">When this service is in the background</span>
              <select class="ss-select" bind:value={draft.sleepMode} data-testid="sleep-mode">
                <option value="default">
                  {sleepEnabled
                    ? `Use the global timers (${timers.suspend_after_min} / ${timers.hibernate_after_min} min)`
                    : 'Use the global setting (sleep is off)'}
                </option>
                <option value="custom">Use its own timers</option>
                <option value="keep_alive">Never sleep</option>
              </select>
            </label>
            {#if draft.sleepMode === 'custom'}
              <div class="ss-pair">
                <label class="ss-field">
                  <span class="ss-field-title">Suspend after (minutes)</span>
                  <input
                    type="number"
                    class="ss-input"
                    min="1"
                    max="1440"
                    bind:value={draft.suspendMin}
                    data-testid="sleep-suspend"
                  />
                </label>
                <label class="ss-field">
                  <span class="ss-field-title">Unload after (minutes)</span>
                  <input
                    type="number"
                    class="ss-input"
                    min="1"
                    max="10080"
                    bind:value={draft.hibernateMin}
                    data-testid="sleep-hibernate"
                  />
                </label>
              </div>
            {/if}
            <p class="ss-help">
              {#if draft.sleepMode === 'keep_alive'}
                Stays loaded and running, so it uses memory all the time.
              {:else if draft.notifications.enabled}
                Notifications are on, so the timers do not apply; only Battery saver puts it to
                sleep. Turn notifications off to use them.
              {:else}
                Suspended services pause until you open them. Unloaded ones reload when you open
                them.
              {/if}
            </p>
          </section>
        {/if}

        {#if activeTab === 'appearance'}
          <section class="ss-card" data-testid="appearance-section">
            <h3 class="ss-card-title">Icon</h3>
            <div class="ss-preview-row">
              {@render tile(displayName, draft.appearance, 76)}
              <div class="ss-seg" role="group" aria-label="Icon source">
                {#each MARK_MODES as [value, label] (value)}
                  <button
                    type="button"
                    aria-pressed={markMode === value}
                    class:on={markMode === value}
                    onclick={() => setMarkMode(value)}
                  >
                    {label}
                  </button>
                {/each}
              </div>
            </div>

            <div class="ss-colour-row">
              <div class="ss-colors" role="group" aria-label="Background colour">
                <span class="ss-label">Background colour</span>
                <div class="ss-swatches">
                  <button
                    type="button"
                    class="ss-swatch none"
                    class:selected={!draft.appearance.background}
                    title="Default"
                    aria-label="Default background colour"
                    onclick={() => (draft.appearance.background = null)}
                  ></button>
                  {#each SWATCHES as swatch (swatch)}
                    <button
                      type="button"
                      class="ss-swatch"
                      class:selected={draft.appearance.background === swatch}
                      style:background={swatch}
                      title={swatch}
                      aria-label={`Background colour ${swatch}`}
                      onclick={() => (draft.appearance.background = swatch)}
                    ></button>
                  {/each}
                  <label class="ss-swatch custom" title="Custom background colour">
                    <input
                      type="color"
                      aria-label="Custom background colour"
                      value={draft.appearance.background ?? '#3b82f6'}
                      oninput={(e) => (draft.appearance.background = e.currentTarget.value)}
                    />
                  </label>
                </div>
              </div>
              {#if markMode === 'icon' || markMode === 'logo'}
                <div class="ss-colors" role="group" aria-label="Icon colour">
                  <span class="ss-label">Icon colour</span>
                  <div class="ss-swatches">
                    <button
                      type="button"
                      class="ss-swatch auto"
                      class:selected={iconTint === null}
                      title="Automatic"
                      aria-label="Automatic icon colour"
                      onclick={() => (iconTint = null)}
                    >
                      A
                    </button>
                    {#each SWATCHES as swatch (swatch)}
                      <button
                        type="button"
                        class="ss-swatch"
                        class:selected={iconTint === swatch}
                        style:background={swatch}
                        title={swatch}
                        aria-label={`Icon colour ${swatch}`}
                        onclick={() => (iconTint = swatch)}
                      ></button>
                    {/each}
                  </div>
                </div>
              {/if}
            </div>

            <div class="ss-mode-panel">
              {#if markMode === 'default'}
                <p class="ss-help">
                  Uses the service's own icon, or its first letter, on the background colour.
                </p>
              {:else if markMode === 'text'}
                <label class="ss-field">
                  <span class="ss-field-title">Icon text or emoji</span>
                  <input
                    type="text"
                    class="ss-input"
                    maxlength="8"
                    placeholder="Letters or an emoji"
                    data-testid="icon-text"
                    autocomplete="off"
                    bind:value={draft.appearance.text}
                  />
                </label>
              {:else if markMode === 'upload'}
                <div class="ss-upload">
                  <label class="ss-ghost ss-file">
                    Choose image...
                    <input
                      type="file"
                      accept="image/png,image/jpeg,image/webp,image/gif"
                      data-testid="icon-file"
                      onchange={onPickFile}
                    />
                  </label>
                  {#if draft.appearance.image}
                    <button
                      type="button"
                      class="ss-ghost"
                      onclick={() => (draft.appearance.image = null)}
                    >
                      Remove image
                    </button>
                  {/if}
                  <p class="ss-help">
                    PNG, JPEG, WebP or GIF. It is cropped to a square and shrunk to 96 px.
                  </p>
                </div>
              {:else}
                {#key markMode}
                  <IconPicker
                    scope={markMode === 'icon' ? 'icons' : 'logos'}
                    autofocus={false}
                    showTint={false}
                    bind:tint={iconTint}
                    background={draft.appearance.background}
                    fallbackTint="#9ca3af"
                    onpick={(picked) => {
                      draft.appearance.image = picked;
                    }}
                  />
                {/key}
              {/if}
            </div>

            <div class="ss-actions">
              <button
                type="button"
                class="ss-ghost"
                disabled={appearanceIsDefault(draft.appearance)}
                onclick={() => {
                  draft.appearance = { text: null, image: null, background: null };
                  markMode = 'default';
                }}
              >
                Reset appearance
              </button>
            </div>
          </section>
        {/if}

        {#if activeTab === 'permissions'}
          <section class="ss-card">
            {#if add}
              <h3 class="ss-card-title">Permissions</h3>
              <p class="ss-help">
                Pingilot asks the first time a site wants the camera, microphone, location or similar.
                Your answers are saved here once the service exists.
              </p>
            {:else}
            <div class="ss-card-head">
              <h3 class="ss-card-title">Saved permissions</h3>
              <button
                type="button"
                class="ss-ghost"
                data-testid="reset-permissions"
                disabled={permissionCount === 0}
                onclick={resetPermissions}
              >
                Reset permissions
              </button>
            </div>
            {#if permissionCount === 0}
              <p class="ss-help">No saved permissions for this service.</p>
            {:else}
              <ul class="ss-perms">
                {#each Object.entries(current.permissions) as [kind, decision] (kind)}
                  <li>
                    <span>{formatPermissionKind(kind)}</span>
                    <span class="ss-decision" class:deny={decision === 'deny'}>{decision}</span>
                  </li>
                {/each}
              </ul>
            {/if}
            <p class="ss-help">Resetting applies straight away; it is not part of Save.</p>
            {/if}
          </section>
        {/if}
      </div>
    </div>

    <footer class="ss-footer">
      {#if pending}
        <span class="ss-status" role="alert">
          <strong>Discard changes?</strong> Your edits to {displayName} are not saved.
        </span>
        <button type="button" class="ss-ghost" onclick={() => (pending = null)}>
          Keep editing
        </button>
        <button
          type="button"
          class="ss-danger-solid"
          onclick={() => {
            const next = pending;
            pending = null;
            next?.();
          }}
        >
          Discard
        </button>
      {:else if add}
        <span class="ss-status" class:dirty role="status">
          <span class="ss-status-dot" aria-hidden="true"></span>
          {#if error}
            <span class="ss-error" role="alert">{error}</span>
          {:else if dirty}
            {groups.length} {groups.length === 1 ? 'setting' : 'settings'} changed
          {:else}
            Using the default settings
          {/if}
        </span>
        <button type="button" class="ss-ghost" data-testid="add-cancel" onclick={() => guard(onclose)}>
          Cancel
        </button>
        <button type="button" class="ss-save" data-testid="add-submit" disabled={saving} onclick={create}>
          Add service
        </button>
      {:else}
        <span class="ss-status" class:dirty role="status">
          <span class="ss-status-dot" aria-hidden="true"></span>
          {#if error}
            <span class="ss-error" role="alert">{error}</span>
          {:else}
            {dirty ? 'Unsaved changes' : 'All changes saved'}
          {/if}
        </span>
        <button
          type="button"
          class="ss-ghost"
          data-testid="service-settings-discard"
          disabled={!dirty}
          onclick={discard}
        >
          Discard
        </button>
        <button
          type="button"
          class="ss-save"
          data-testid="service-settings-save"
          disabled={!dirty || saving}
          onclick={save}
        >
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
  <label class="ss-row" class:disabled={opts.disabled}>
    <span class="ss-row-text">
      <span class="ss-row-title">{title}</span>
      <span class="ss-row-hint">{hint}</span>
    </span>
    <input
      type="checkbox"
      role="switch"
      class="ss-switch"
      {checked}
      disabled={opts.disabled}
      data-testid={opts.testid}
      onchange={(e) => set(e.currentTarget.checked)}
    />
  </label>
{/snippet}

{#snippet tile(label: string, look: { text: string | null; image: string | null; background: string | null }, size: number)}
  <span
    class="ss-tile"
    style:--size={`${size}px`}
    style:background={look.background ?? undefined}
    style:color={inkFor(look.background)}
    aria-hidden="true"
  >
    {#if look.image}
      <img src={look.image} alt="" draggable="false" />
    {:else if look.text}
      {look.text}
    {:else if iconSvg}
      <img src={`data:image/svg+xml;utf8,${encodeURIComponent(iconSvg)}`} alt="" draggable="false" />
    {:else}
      {label.trim().charAt(0).toUpperCase() || '?'}
    {/if}
  </span>
{/snippet}

<style>
  .ss-screen {
    position: fixed;
    z-index: 21;
    top: 0;
    bottom: 0;
    right: 0;
    left: var(--rail-width);
    display: flex;
    background: var(--bg);
    color: var(--text);
    overflow: hidden;
    outline: none;
  }
  button,
  select,
  input {
    font: inherit;
  }
  svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  /* ---- Left nav ---- */
  .ss-nav {
    width: 280px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 18px 12px 14px;
    box-sizing: border-box;
    overflow-y: auto;
    border-right: 1px solid var(--border);
    background: var(--rail-bg);
  }
  .ss-back {
    display: flex;
    align-items: center;
    gap: 6px;
    align-self: flex-start;
    padding: 4px 8px 4px 4px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .ss-back:hover {
    color: var(--text);
    background: var(--hover);
  }
  .ss-back svg {
    width: 16px;
    height: 16px;
  }
  .ss-affixed {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .ss-affixed .ss-input {
    flex: 1;
    min-width: 0;
  }
  .ss-affix {
    color: var(--muted);
    font-size: 13px;
  }
  .ss-who {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 6px;
  }
  .ss-who-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .ss-who-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 16px;
    font-weight: 650;
  }
  .ss-who-sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--muted);
  }
  .ss-tabs {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .ss-tab {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 11px 12px;
    border: 1px solid transparent;
    border-radius: 12px;
    background: transparent;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .ss-tab:hover {
    background: var(--hover);
  }
  .ss-tab.selected {
    background: var(--accent-soft);
    border-color: var(--accent);
  }
  .ss-tab svg {
    flex: none;
    width: 18px;
    height: 18px;
    color: var(--muted);
  }
  .ss-tab.selected svg {
    color: var(--text);
  }
  .ss-tab-label {
    flex: 1;
    font-weight: 600;
  }
  .ss-tab-sum {
    font-size: 12px;
    color: var(--muted);
  }
  .ss-foot {
    margin: auto 6px 0;
    font-size: 12px;
    color: var(--muted);
  }

  /* ---- Pane ---- */
  .ss-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .ss-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 28px 32px;
  }
  .ss-cards {
    display: flex;
    flex-direction: column;
    gap: 18px;
    max-width: 780px;
  }
  .ss-head {
    padding-right: 36px;
  }
  .ss-head h2 {
    margin: 0;
    font-size: 22px;
    font-weight: 650;
  }
  .ss-head p {
    margin: 4px 0 0;
    color: var(--muted);
  }
  .ss-card {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 6px 20px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--bg);
  }
  .ss-card:has(.ss-card-title),
  .ss-card:has(.ss-field) {
    padding: 20px;
  }
  .ss-card-title {
    margin: 0;
    font-size: 14px;
    font-weight: 650;
  }
  .ss-card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .ss-note,
  .ss-help {
    margin: 0;
    font-size: 13px;
    color: var(--muted);
  }

  /* Rows with a switch */
  .ss-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 16px 0;
    cursor: pointer;
  }
  .ss-row.disabled {
    opacity: 0.5;
    cursor: default;
  }
  .ss-row-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .ss-row-title {
    font-size: 15px;
    font-weight: 600;
  }
  .ss-row-hint {
    font-size: 13px;
    color: var(--muted);
  }
  .ss-sub {
    margin: 0 0 6px 24px;
    border-top: 1px solid var(--border);
  }
  .ss-sub .ss-row + .ss-row {
    border-top: 1px solid var(--border);
  }
  .ss-switch {
    appearance: none;
    flex: none;
    position: relative;
    width: 46px;
    height: 26px;
    margin: 0;
    border-radius: 999px;
    background: var(--border-strong);
    cursor: pointer;
    transition: background var(--t);
  }
  .ss-switch::after {
    content: '';
    position: absolute;
    top: 3px;
    left: 3px;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--bg);
    transition: transform var(--t);
  }
  .ss-switch:checked {
    background: var(--accent);
  }
  .ss-switch:checked::after {
    transform: translateX(20px);
    background: var(--accent-ink);
  }
  .ss-switch:disabled {
    cursor: default;
  }

  /* Fields */
  .ss-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ss-field-title {
    font-size: 13px;
    font-weight: 600;
  }
  .ss-input,
  .ss-select {
    padding: 8px 10px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
  }
  .ss-pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
  }

  /* Appearance */
  .ss-tile {
    --size: 36px;
    flex: none;
    width: var(--size);
    height: var(--size);
    display: grid;
    place-items: center;
    box-sizing: border-box;
    padding: calc(var(--size) * 0.14);
    border-radius: calc(var(--size) * 0.28);
    background: var(--accent);
    color: #fff;
    font-size: calc(var(--size) * 0.42);
    font-weight: 650;
    overflow: hidden;
  }
  .ss-tile img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .ss-preview-row {
    display: flex;
    align-items: center;
    gap: 18px;
  }
  .ss-seg {
    display: inline-flex;
    padding: 3px;
    gap: 2px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--rail-bg);
  }
  .ss-seg button {
    padding: 5px 14px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .ss-seg button.on {
    background: var(--bg);
    color: var(--text);
    font-weight: 600;
    box-shadow: 0 0 0 1px var(--border);
  }
  .ss-colour-row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: 16px 24px;
  }
  .ss-colors {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .ss-label {
    font-size: 12px;
    color: var(--muted);
  }
  .ss-swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .ss-swatch {
    width: 22px;
    height: 22px;
    padding: 0;
    box-sizing: border-box;
    border: 1px solid var(--border-strong);
    border-radius: 50%;
    cursor: pointer;
  }
  .ss-swatch.none {
    background:
      linear-gradient(135deg, transparent 45%, var(--muted) 45%, var(--muted) 55%, transparent 55%),
      var(--bg);
  }
  .ss-swatch.auto {
    display: grid;
    place-items: center;
    background: var(--bg);
    color: var(--muted);
    font-size: 11px;
  }
  .ss-swatch.selected {
    box-shadow: 0 0 0 2px var(--bg), 0 0 0 4px var(--accent-strong);
  }
  .ss-swatch.custom {
    position: relative;
    display: block;
    background: conic-gradient(#ef4444, #f2b544, #22c55e, #06b6d4, #8b5cf6, #ec4899, #ef4444);
    overflow: hidden;
  }
  .ss-swatch.custom input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }
  .ss-mode-panel {
    min-width: 0;
  }
  .ss-upload {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .ss-upload .ss-help {
    flex: 1 0 100%;
  }
  .ss-file {
    position: relative;
    display: inline-block;
    overflow: hidden;
  }
  .ss-file input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .ss-actions {
    display: flex;
    justify-content: flex-end;
  }

  /* Permissions */
  .ss-perms {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }
  .ss-perms li {
    display: flex;
    justify-content: space-between;
    padding: 9px 0;
    border-top: 1px solid var(--border);
    text-transform: capitalize;
  }
  .ss-decision {
    color: var(--ok);
    text-transform: capitalize;
  }
  .ss-decision.deny {
    color: var(--danger);
  }

  /* Footer */
  .ss-footer {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 32px;
    border-top: 1px solid var(--border);
    background: var(--bg);
  }
  .ss-status {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
    color: var(--muted);
  }
  .ss-status-dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--ok);
  }
  .ss-status.dirty .ss-status-dot {
    background: var(--accent);
  }
  .ss-error {
    color: var(--danger);
  }
  .ss-ghost,
  .ss-save,
  .ss-danger-solid {
    padding: 8px 18px;
    border-radius: 8px;
    cursor: pointer;
  }
  .ss-ghost {
    border: 1px solid var(--border);
    background: transparent;
    color: var(--text);
  }
  .ss-ghost:hover:not(:disabled) {
    background: var(--hover);
  }
  .ss-save {
    border: 1px solid var(--accent);
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .ss-danger-solid {
    border: 1px solid var(--danger-solid);
    background: var(--danger-solid);
    color: #fff;
  }
  button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .ss-close {
    position: absolute;
    top: 14px;
    right: 16px;
    z-index: 3;
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .ss-close svg {
    width: 18px;
    height: 18px;
  }
  .ss-close:hover {
    background: var(--hover);
    color: var(--text);
  }

  button:focus-visible,
  select:focus-visible,
  .ss-input:focus-visible,
  .ss-switch:focus-visible,
  .ss-swatch.custom:focus-within,
  .ss-file:focus-within {
    outline: none;
    box-shadow: var(--ring);
  }
</style>
