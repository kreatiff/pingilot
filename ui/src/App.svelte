<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { appInfo, type AppInfo } from './lib/api';
  import {
    listServices,
    addCustomService,
    activateService,
    setModalOpen,
    onServiceEvents,
    type ServiceSummary,
    type UnlistenFn,
  } from './lib/api';

  let info = $state<AppInfo | null>(null);
  let services = $state<ServiceSummary[]>([]);
  let showAddForm = $state(false);
  let newName = $state('');
  let newUrl = $state('');
  let addError = $state<string | null>(null);
  let unlisten: UnlistenFn | null = null;

  async function refresh() {
    services = await listServices();
  }

  onMount(async () => {
    info = await appInfo();
    await refresh();
    unlisten = await onServiceEvents(refresh);
  });

  onDestroy(() => {
    unlisten?.();
  });

  function initial(name: string): string {
    return name.trim().charAt(0).toUpperCase() || '?';
  }

  // SPEC "UI shell": dimmed when Unloaded, a small moon when Suspended, a
  // warning mark when Crashed, greyed when Disabled.
  function stateBadge(state: ServiceSummary['state']): string {
    switch (state) {
      case 'suspended':
        return '🌙';
      case 'crashed':
        return '⚠';
      default:
        return '';
    }
  }

  async function toggleAddForm(open: boolean) {
    showAddForm = open;
    addError = null;
    await setModalOpen(open);
  }

  async function onActivate(id: string) {
    if (showAddForm) {
      showAddForm = false;
      addError = null;
      await setModalOpen(false);
    }
    await activateService(id);
    await refresh();
  }

  async function onAddService(event: SubmitEvent) {
    event.preventDefault();
    addError = null;
    try {
      const id = await addCustomService(newName, newUrl);
      newName = '';
      newUrl = '';
      showAddForm = false;
      await setModalOpen(false);
      await activateService(id);
      await refresh();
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
          <span class="avatar">{initial(service.name)}</span>
          {#if stateBadge(service.state)}
            <span class="badge" aria-hidden="true">{stateBadge(service.state)}</span>
          {/if}
        </button>
      {/each}
    </div>
    <button
      class="add"
      type="button"
      title="Add service"
      onclick={() => toggleAddForm(!showAddForm)}
    >
      +
    </button>
  </nav>

  {#if showAddForm}
    <form class="add-form" onsubmit={onAddService}>
      <h2>Add service</h2>
      <label>
        Name
        <input type="text" bind:value={newName} required placeholder="My service" />
      </label>
      <label>
        URL
        <input type="url" bind:value={newUrl} required placeholder="https://example.com" />
      </label>
      {#if addError}
        <p class="error">{addError}</p>
      {/if}
      <div class="actions">
        <button type="button" onclick={() => toggleAddForm(false)}>Cancel</button>
        <button type="submit">Add</button>
      </div>
    </form>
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
  }
  .service.active {
    border-color: var(--accent);
  }
  .service.dimmed {
    opacity: 0.5;
  }
  .avatar {
    font-weight: 600;
  }
  .badge {
    position: absolute;
    bottom: -4px;
    right: -4px;
    font-size: 11px;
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
  }
  .add-form {
    align-self: start;
    margin: 24px;
    padding: 16px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 280px;
  }
  .add-form h2 {
    margin: 0;
    font-size: 14px;
    color: var(--text);
  }
  .add-form label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--muted);
  }
  .add-form input {
    font: inherit;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 6px;
    background: var(--bg);
    color: var(--text);
  }
  .add-form .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .add-form button {
    font: inherit;
    padding: 6px 12px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--rail-bg);
    color: var(--text);
    cursor: pointer;
  }
  .error {
    color: #c0392b;
    font-size: 12px;
    margin: 0;
  }
</style>
