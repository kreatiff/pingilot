<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import {
    appInfo,
    listServices,
    listRecipes,
    addService,
    activateService,
    setModalOpen,
    onServiceEvents,
    onM3Events,
    getDnd,
    setDnd,
    listPermissionPrompts,
    respondPermissionPrompt,
    getServiceSettings,
    updateServiceNotifications,
    resetServicePermissions,
    reloadService,
    waitUnresponsiveService,
    setTopInset,
    getDiagnostics,
    onBrowserProcessExited,
    type DiagnosticsRow,
    type AppInfo,
    type ServiceSummary,
    type RecipeSummary,
    type DndStatus,
    type PermissionPrompt,
    type ServiceSettings,
    type UnlistenFn,
  } from './lib/api';
  import { formatBytes, formatDiagnostics, formatIdle } from './lib/diagnostics';

  let info = $state<AppInfo | null>(null);
  let services = $state<ServiceSummary[]>([]);
  let recipes = $state<RecipeSummary[]>([]);
  let dnd = $state<DndStatus>({ enabled: false, schedule: null });
  let permissionPrompts = $state<PermissionPrompt[]>([]);
  let settingsService = $state<ServiceSettings | null>(null);
  let rememberPermission = $state(false);
  let modalError = $state<string | null>(null);

  let showAddForm = $state(false);
  let recipeSearch = $state('');
  let selectedRecipe = $state<RecipeSummary | 'custom' | null>(null);
  let newName = $state('');
  let newTeamId = $state('');
  let newUrl = $state('');
  let newNotifications = $state(true);
  let addError = $state<string | null>(null);

  let showDiagnostics = $state(false);
  let diagnostics = $state<DiagnosticsRow[]>([]);
  let copied = $state(false);
  let browserExitedBanner = $state(false);

  // Height of the browser-exited banner. The service area is shifted down by
  // the same amount (set_top_inset) so the service HWND does not cover it.
  const BANNER_HEIGHT = 40;

  let unlisten: UnlistenFn | null = null;
  let unlistenBrowser: UnlistenFn | null = null;
  let unlistenM3: UnlistenFn | null = null;
  let modalOpenSent = false;

  const filteredRecipes = $derived(
    recipes.filter((r) => {
      const q = recipeSearch.trim().toLowerCase();
      return !q || r.name.toLowerCase().includes(q) || r.id.toLowerCase().includes(q);
    }),
  );

  const activeService = $derived(services.find((s) => s.active) ?? services[0] ?? null);
  const currentPrompt = $derived(permissionPrompts[0] ?? null);
  // A Crashed service has its HWND hidden by Rust, so the overlay is drawn
  // straight into this webview; "Not responding" is a modal (the page is live).
  const crashedActive = $derived(activeService?.state === 'crashed' ? activeService : null);
  const unresponsiveService = $derived(services.find((s) => s.unresponsive) ?? null);

  async function syncModalState() {
    const want =
      showAddForm ||
      settingsService !== null ||
      permissionPrompts.length > 0 ||
      unresponsiveService !== null ||
      showDiagnostics;
    if (want !== modalOpenSent) {
      modalOpenSent = want;
      await setModalOpen(want);
    }
  }

  async function refresh() {
    services = await listServices();
    if (showDiagnostics) diagnostics = await getDiagnostics();
    await syncModalState();
  }

  onMount(async () => {
    const [loadedInfo, loadedRecipes, loadedDnd, loadedPrompts] = await Promise.all([
      appInfo(),
      listRecipes(),
      getDnd(),
      listPermissionPrompts(),
    ]);
    info = loadedInfo;
    recipes = loadedRecipes;
    dnd = loadedDnd;
    permissionPrompts = loadedPrompts;
    await refresh();
    await syncModalState();

    unlisten = await onServiceEvents(refresh);
    unlistenBrowser = await onBrowserProcessExited(async () => {
      browserExitedBanner = true;
      await setTopInset(BANNER_HEIGHT);
    });
    unlistenM3 = await onM3Events(
      async (prompt) => {
        if (!permissionPrompts.some((p) => p.requestId === prompt.requestId)) {
          permissionPrompts = [...permissionPrompts, prompt];
          rememberPermission = false;
          modalError = null;
          await syncModalState();
        }
      },
      (nextDnd) => {
        dnd = nextDnd;
      },
    );
  });

  onDestroy(() => {
    unlisten?.();
    unlistenM3?.();
    unlistenBrowser?.();
  });

  function initial(name: string): string {
    return name.trim().charAt(0).toUpperCase() || '?';
  }

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }

  // SPEC "UI shell": dimmed when Unloaded, a small moon when Suspended, a
  // warning mark when Crashed, greyed when Disabled.
  function stateBadge(service: ServiceSummary): string {
    switch (service.state) {
      case 'suspended':
        return '🌙';
      case 'crashed':
        return '⚠';
      default:
        if (service.capturingMedia) return '🎙';
        if (service.audible) return '🔊';
        if (!service.notificationsEnabled) return '🔇';
        return '';
    }
  }

  function formatPermissionKind(kind: string): string {
    return kind.replace(/_/g, ' ');
  }

  async function toggleAddForm(open: boolean) {
    showAddForm = open;
    addError = null;
    if (open) {
      settingsService = null;
      recipeSearch = '';
      selectedRecipe = null;
      if (recipes.length === 0) {
        recipes = await listRecipes();
      }
    }
    await syncModalState();
  }

  function pickRecipe(choice: RecipeSummary | 'custom') {
    selectedRecipe = choice;
    addError = null;
    newName = choice === 'custom' ? '' : choice.name;
    newTeamId = '';
    newUrl = '';
    newNotifications = true;
  }

  async function onActivate(id: string) {
    if (showAddForm) {
      showAddForm = false;
      addError = null;
    }
    if (settingsService !== null) {
      settingsService = null;
      modalError = null;
    }
    showDiagnostics = false;
    modalOpenSent = permissionPrompts.length > 0 || unresponsiveService !== null;
    await activateService(id);
    await refresh();
    await syncModalState();
  }

  async function dismissBrowserBanner() {
    browserExitedBanner = false;
    await setTopInset(0);
  }

  async function onReload(id: string) {
    modalError = null;
    try {
      await reloadService(id);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onWait(id: string) {
    modalError = null;
    try {
      await waitUnresponsiveService(id);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function toggleDiagnostics(open: boolean) {
    showDiagnostics = open;
    copied = false;
    if (open) {
      showAddForm = false;
      settingsService = null;
      diagnostics = await getDiagnostics();
    }
    await syncModalState();
  }

  async function copyDiagnostics() {
    try {
      await navigator.clipboard.writeText(formatDiagnostics(diagnostics, info?.version ?? null));
      copied = true;
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onToggleDnd() {
    dnd = await setDnd(!dnd.enabled);
  }

  async function openServiceSettings(id: string) {
    showAddForm = false;
    modalError = null;
    try {
      settingsService = await getServiceSettings(id);
      await syncModalState();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function closeServiceSettings() {
    settingsService = null;
    modalError = null;
    await syncModalState();
  }

  async function saveServiceNotifications() {
    if (!settingsService) return;
    modalError = null;
    try {
      await updateServiceNotifications(settingsService.id, settingsService.notifications);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onResetPermissions() {
    if (!settingsService) return;
    modalError = null;
    try {
      settingsService = await resetServicePermissions(settingsService.id);
    } catch (err) {
      modalError = String(err);
    }
  }

  async function answerPermissionPrompt(allow: boolean) {
    const prompt = currentPrompt;
    if (!prompt) return;
    modalError = null;
    try {
      await respondPermissionPrompt(prompt.requestId, allow, rememberPermission);
      permissionPrompts = permissionPrompts.filter((p) => p.requestId !== prompt.requestId);
      rememberPermission = false;
      await syncModalState();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onAddService(event: SubmitEvent) {
    event.preventDefault();
    if (!selectedRecipe) return;
    addError = null;
    try {
      const id = await addService({
        recipeId: selectedRecipe === 'custom' ? 'custom' : selectedRecipe.id,
        name: newName,
        teamId: selectedRecipe !== 'custom' && selectedRecipe.hasTeamId ? newTeamId : null,
        customUrl:
          selectedRecipe === 'custom' || selectedRecipe.hasCustomUrl ? newUrl : null,
        notificationsEnabled: newNotifications,
      });
      newName = '';
      newTeamId = '';
      newUrl = '';
      selectedRecipe = null;
      showAddForm = false;
      modalOpenSent = permissionPrompts.length > 0;
      await setModalOpen(false);
      await activateService(id);
      await refresh();
      await syncModalState();
    } catch (err) {
      addError = String(err);
    }
  }
</script>

<!--
  SPEC "UI shell": this webview fills the window and sits UNDER the service
  webviews, which cover everything right of the rail. Modals hide the active
  service webview so they can use the full window.
-->
<div class="shell">
  <nav class="rail" aria-label="Services">
    <div class="logo" title="Pingilot">
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M12 2l2.2 6.8L21 11l-6.8 2.2L12 20l-2.2-6.8L3 11l6.8-2.2z" />
      </svg>
    </div>
    <div class="services">
      {#each services as service (service.id)}
        <button
          type="button"
          class="service"
          class:active={service.active}
          class:dimmed={service.state === 'unloaded' || service.state === 'disabled'}
          title={service.name}
          onclick={() => onActivate(service.id)}
        >
          {#if service.iconSvg}
            <img class="recipe-icon" src={svgDataUrl(service.iconSvg)} alt="" />
          {:else}
            <span class="avatar">{initial(service.name)}</span>
          {/if}
          {#if service.directCount > 0}
            <span class="unread-badge">{service.unreadLabel}</span>
          {:else if service.indirectCount > 0}
            <span class="unread-dot" aria-hidden="true"></span>
          {/if}
          {#if stateBadge(service)}
            <span class="badge" aria-hidden="true">{stateBadge(service)}</span>
          {/if}
        </button>
      {/each}
    </div>
    <div class="rail-footer">
      <button
        class="rail-btn"
        class:dnd-active={dnd.enabled}
        type="button"
        data-testid="dnd-toggle"
        title={dnd.enabled ? 'Do Not Disturb: On' : 'Do Not Disturb: Off'}
        aria-pressed={dnd.enabled}
        onclick={onToggleDnd}
      >
        {dnd.enabled ? '🔕' : '🔔'}
      </button>
      <button
        class="rail-btn"
        type="button"
        data-testid="diagnostics-btn"
        title="Diagnostics"
        onclick={() => toggleDiagnostics(!showDiagnostics)}
      >
        📊
      </button>
      {#if activeService}
        <button
          class="rail-btn"
          type="button"
          data-testid="service-settings-btn"
          title="Service settings"
          onclick={() => openServiceSettings(activeService.id)}
        >
          ⚙
        </button>
      {/if}
      <button
        class="add"
        type="button"
        title="Add service"
        onclick={() => toggleAddForm(!showAddForm)}
      >
        +
      </button>
    </div>
  </nav>

  {#if browserExitedBanner}
    <div
      class="banner"
      role="status"
      data-testid="browser-exited-banner"
      style:height="{BANNER_HEIGHT}px"
    >
      <span>The browser engine restarted. Your services are reloading.</span>
      <button type="button" onclick={dismissBrowserBanner}>Dismiss</button>
    </div>
  {/if}

  {#if currentPrompt}
    <div class="add-dialog" data-testid="permission-dialog">
      <div class="dialog-header">
        <h2>Permission request</h2>
      </div>
      <p class="prompt-text">
        <strong>{currentPrompt.serviceName}</strong> ({currentPrompt.origin}) asks to use
        <strong>{formatPermissionKind(currentPrompt.kind)}</strong>.
      </p>
      <label class="checkbox-row">
        <input type="checkbox" bind:checked={rememberPermission} />
        <span>Remember this decision</span>
      </label>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      <div class="actions">
        <button type="button" data-testid="perm-deny" onclick={() => answerPermissionPrompt(false)}>
          Deny
        </button>
        <button type="button" data-testid="perm-allow" onclick={() => answerPermissionPrompt(true)}>
          Allow
        </button>
      </div>
    </div>
  {:else if settingsService}
    <div class="add-dialog" data-testid="service-settings-dialog">
      <div class="dialog-header">
        <h2>{settingsService.name} settings</h2>
        <button type="button" class="ghost" onclick={closeServiceSettings}>Close</button>
      </div>
      <div class="settings-section">
        <h3>Notifications</h3>
        <label class="checkbox-row">
          <input
            type="checkbox"
            bind:checked={settingsService.notifications.enabled}
            onchange={saveServiceNotifications}
          />
          <span>Enable notifications</span>
        </label>
        <label class="checkbox-row">
          <input
            type="checkbox"
            bind:checked={settingsService.notifications.sound}
            onchange={saveServiceNotifications}
          />
          <span>Play sound</span>
        </label>
        <label class="checkbox-row">
          <input
            type="checkbox"
            bind:checked={settingsService.notifications.showContent}
            onchange={saveServiceNotifications}
          />
          <span>Show message content in toast</span>
        </label>
      </div>
      <div class="settings-section">
        <div class="dialog-header">
          <h3>Permissions</h3>
          <button
            type="button"
            data-testid="reset-permissions"
            disabled={Object.keys(settingsService.permissions).length === 0}
            onclick={onResetPermissions}
          >
            Reset permissions
          </button>
        </div>
        {#if Object.keys(settingsService.permissions).length === 0}
          <p class="meta">No saved permissions for this service.</p>
        {:else}
          <ul class="perm-list">
            {#each Object.entries(settingsService.permissions) as [kind, decision] (kind)}
              <li>
                <span>{formatPermissionKind(kind)}</span>
                <span class="perm-decision">{decision}</span>
              </li>
            {/each}
          </ul>
        {/if}
      </div>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
    </div>
  {:else if unresponsiveService}
    <div class="add-dialog" data-testid="unresponsive-dialog">
      <div class="dialog-header">
        <h2>Not responding</h2>
      </div>
      <p class="prompt-text">
        <strong>{unresponsiveService.name}</strong> has stopped responding. You can wait for it to
        recover or reload it (unsaved input on that page is lost).
      </p>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      <div class="actions">
        <button
          type="button"
          data-testid="unresponsive-wait"
          onclick={() => onWait(unresponsiveService.id)}
        >
          Wait
        </button>
        <button
          type="button"
          data-testid="unresponsive-reload"
          onclick={() => onReload(unresponsiveService.id)}
        >
          Reload
        </button>
      </div>
    </div>
  {:else if showDiagnostics}
    <div class="add-dialog diag" data-testid="diagnostics-dialog">
      <div class="dialog-header">
        <h2>Diagnostics</h2>
        <button type="button" class="ghost" onclick={() => toggleDiagnostics(false)}>Close</button>
      </div>
      <p class="meta">Memory is approximate: services can share a renderer process.</p>
      <table class="diag-table">
        <thead>
          <tr>
            <th>Service</th><th>State</th><th>Memory</th><th>Unread</th><th>Idle</th><th>Crashes</th>
          </tr>
        </thead>
        <tbody>
          {#each diagnostics as row (row.id)}
            <tr>
              <td>{services.find((s) => s.id === row.id)?.name ?? row.recipeId}</td>
              <td>{row.state}</td>
              <td>{formatBytes(row.approxMemoryBytes)}</td>
              <td>{row.unread}</td>
              <td>{formatIdle(row.idleSecs)}</td>
              <td>{row.crashCount}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      <div class="actions">
        <button type="button" data-testid="copy-diagnostics" onclick={copyDiagnostics}>
          {copied ? 'Copied' : 'Copy diagnostics'}
        </button>
      </div>
      <p class="meta">The copied text lists recipe types only, never names, URLs or page titles.</p>
    </div>
  {:else if showAddForm}
    <div class="add-dialog">
      {#if selectedRecipe === null}
        <div class="dialog-header">
          <h2>Add service</h2>
          <button type="button" class="ghost" onclick={() => toggleAddForm(false)}>Close</button>
        </div>
        <input
          class="search"
          type="search"
          bind:value={recipeSearch}
          placeholder="Search services..."
        />
        <div class="catalog">
          {#each filteredRecipes as recipe (recipe.id)}
            <button type="button" class="catalog-item" onclick={() => pickRecipe(recipe)}>
              <img class="catalog-icon" src={svgDataUrl(recipe.iconSvg)} alt="" />
              <span>{recipe.name}</span>
            </button>
          {/each}
          <button type="button" class="catalog-item" onclick={() => pickRecipe('custom')}>
            <span class="catalog-custom">+</span>
            <span>Custom Website</span>
          </button>
        </div>
      {:else}
        <form class="add-form" onsubmit={onAddService}>
          <div class="dialog-header">
            <button type="button" class="ghost" onclick={() => (selectedRecipe = null)}>← Back</button>
            <h2>{selectedRecipe === 'custom' ? 'Custom Website' : selectedRecipe.name}</h2>
          </div>
          <label>
            Name
            <input type="text" bind:value={newName} required placeholder="My service" />
          </label>
          {#if selectedRecipe !== 'custom' && selectedRecipe.hasTeamId}
            <label>
              Team ID
              <div class="team-row">
                {#if selectedRecipe.urlInputPrefix}
                  <span class="affix">{selectedRecipe.urlInputPrefix}</span>
                {/if}
                <input type="text" bind:value={newTeamId} required placeholder="acme" />
                {#if selectedRecipe.urlInputSuffix}
                  <span class="affix">{selectedRecipe.urlInputSuffix}</span>
                {/if}
              </div>
            </label>
          {/if}
          {#if selectedRecipe === 'custom' || selectedRecipe.hasCustomUrl}
            <label>
              URL
              <input
                type="url"
                bind:value={newUrl}
                required={selectedRecipe === 'custom'}
                placeholder="https://example.com"
              />
            </label>
          {/if}
          <label class="checkbox">
            <input type="checkbox" bind:checked={newNotifications} />
            <span>Enable notifications</span>
          </label>
          {#if addError}
            <p class="error">{addError}</p>
          {/if}
          <div class="actions">
            <button type="button" onclick={() => toggleAddForm(false)}>Cancel</button>
            <button type="submit">Add</button>
          </div>
        </form>
      {/if}
    </div>
  {:else if crashedActive}
    <main class="empty crash" data-testid="crash-overlay">
      <h1>{crashedActive.name} crashed</h1>
      {#if crashedActive.crashLimited}
        <p>It crashed 3 times in 10 minutes, so automatic reloading has stopped.</p>
      {:else}
        <p>Reloading automatically...</p>
      {/if}
      <div class="actions">
        <button
          type="button"
          data-testid="crash-reload"
          onclick={() => onReload(crashedActive.id)}
        >
          Reload now
        </button>
      </div>
    </main>
  {:else if services.length === 0}
    <main class="empty">
      <h1>Pingilot</h1>
      <p>Add your first service.</p>
      {#if info}
        <p class="meta">v{info.version}</p>
      {/if}
    </main>
  {/if}
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--rail-width) 1fr;
    height: 100vh;
  }
  .rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 12px 0;
    background: var(--rail-bg);
    border-right: 1px solid var(--border);
  }
  .logo svg {
    width: 32px;
    height: 32px;
    fill: var(--accent);
  }
  .services {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: center;
    overflow-y: auto;
    padding: 4px 0;
  }
  .service {
    position: relative;
    width: 40px;
    height: 40px;
    border-radius: 10px;
    border: 1px solid transparent;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 0;
  }
  .service.active {
    border-color: var(--accent);
  }
  .service.dimmed {
    opacity: 0.5;
  }
  .recipe-icon {
    width: 24px;
    height: 24px;
    display: block;
  }
  .avatar {
    font-weight: 600;
  }
  .unread-badge {
    position: absolute;
    top: -4px;
    right: -6px;
    min-width: 16px;
    height: 16px;
    padding: 0 4px;
    border-radius: 999px;
    background: #dc2626;
    color: #fff;
    font-size: 10px;
    font-weight: 700;
    line-height: 16px;
    text-align: center;
  }
  .unread-dot {
    position: absolute;
    top: -2px;
    right: -2px;
    width: 9px;
    height: 9px;
    border-radius: 999px;
    background: #dc2626;
  }
  .badge {
    position: absolute;
    bottom: -4px;
    right: -4px;
    font-size: 11px;
  }
  .rail-footer {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
  }
  .rail-btn {
    width: 36px;
    height: 32px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-size: 15px;
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 0;
  }
  .rail-btn.dnd-active {
    border-color: var(--accent);
  }
  .add {
    width: 40px;
    height: 40px;
    border-radius: 10px;
    border: 1px dashed var(--border);
    background: transparent;
    color: var(--muted);
    font-size: 22px;
    cursor: pointer;
  }
  .empty {
    display: grid;
    place-content: center;
    text-align: center;
    color: var(--muted);
  }
  .empty h1 {
    color: var(--text);
    margin: 0 0 8px;
  }
  .meta {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
  }
  .add-dialog {
    align-self: start;
    margin: 24px;
    padding: 16px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 12px;
    width: 440px;
    max-width: calc(100% - 48px);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .dialog-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .dialog-header h2 {
    margin: 0;
    font-size: 15px;
    color: var(--text);
  }
  .settings-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--border);
  }
  .settings-section h3 {
    margin: 0;
    font-size: 13px;
    color: var(--text);
  }
  .prompt-text {
    margin: 0;
    font-size: 13px;
    color: var(--text);
    line-height: 1.4;
  }
  .checkbox-row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--text);
  }
  .perm-list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
  }
  .perm-list li {
    display: flex;
    justify-content: space-between;
    padding: 4px 8px;
    border-radius: 6px;
    background: var(--rail-bg);
  }
  .perm-decision {
    color: var(--muted);
    text-transform: capitalize;
  }
  .search {
    font: inherit;
    padding: 8px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
  }
  .catalog {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
    max-height: 320px;
    overflow-y: auto;
  }
  .catalog-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 12px 8px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--rail-bg);
    color: var(--text);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
    text-align: center;
  }
  .catalog-icon {
    width: 28px;
    height: 28px;
  }
  .catalog-custom {
    width: 28px;
    height: 28px;
    display: grid;
    place-items: center;
    font-size: 20px;
    color: var(--muted);
  }
  .add-form {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .add-form label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--muted);
  }
  .add-form label.checkbox {
    flex-direction: row;
    align-items: center;
    gap: 8px;
    color: var(--text);
  }
  .add-form input:not([type='checkbox']) {
    font: inherit;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
    flex: 1;
    min-width: 0;
  }
  .team-row {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .affix {
    font-size: 12px;
    color: var(--muted);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .add-dialog button:not(.catalog-item) {
    font: inherit;
    padding: 6px 12px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--rail-bg);
    color: var(--text);
    cursor: pointer;
  }
  .add-dialog button:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .add-dialog button.ghost {
    border: none;
    background: transparent;
    color: var(--muted);
    padding: 4px 6px;
  }
  .error {
    color: #c0392b;
    font-size: 12px;
    margin: 0;
  }
  .banner {
    position: absolute;
    top: 0;
    left: var(--rail-width);
    right: 0;
    z-index: 5;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 0 16px;
    background: var(--rail-bg);
    border-bottom: 1px solid var(--border);
    color: var(--text);
    font-size: 13px;
  }
  .banner button {
    background: none;
    border: 1px solid var(--border);
    border-radius: 6px;
    color: var(--text);
    padding: 4px 10px;
    cursor: pointer;
  }
  .crash .actions {
    justify-content: center;
    margin-top: 12px;
  }
  .add-dialog.diag {
    width: 640px;
  }
  .diag-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }
  .diag-table th,
  .diag-table td {
    text-align: left;
    padding: 4px 8px;
    border-bottom: 1px solid var(--border);
  }
  .diag-table th {
    color: var(--muted);
    font-weight: 500;
  }
</style>
