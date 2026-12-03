<script lang="ts">
  import {
    addWorkspace,
    removeWorkspace,
    reorderWorkspace,
    updateWorkspace,
    type WorkspaceSummary,
  } from './api';
  import { SWATCHES, inkFor } from './appearance';
  import IconPicker from './IconPicker.svelte';
  import {
    ICON_CHOICES,
    countLabel,
    workspaceColor,
    workspaceInitial,
  } from './workspace';

  interface Props {
    workspaces: WorkspaceSummary[];
    onclose: () => void;
    onswitch: (id: string) => void | Promise<void>;
    /** A workspace was added, changed, moved or removed. */
    onchanged: () => void | Promise<void>;
  }

  const MAX_WORKSPACES = 20;

  let { workspaces, onclose, onswitch, onchanged }: Props = $props();

  // `null` = nothing being edited, 'new' = the creation row, otherwise a workspace id.
  let editing = $state<string | null>(null);
  let name = $state('');
  let icon = $state<string | null>(null);
  let image = $state<string | null>(null);
  let color = $state<string | null>(null);
  let showLogos = $state(false);
  let error = $state<string | null>(null);
  let confirmRemove = $state(false);

  const editedIndex = $derived(workspaces.findIndex((w) => w.id === editing));
  const edited = $derived(editedIndex >= 0 ? workspaces[editedIndex] : null);
  const receiver = $derived(
    edited ? (workspaces[editedIndex > 0 ? editedIndex - 1 : 1] ?? null) : null,
  );

  function startEdit(ws: WorkspaceSummary) {
    editing = ws.id;
    name = ws.name;
    icon = ws.icon;
    image = ws.image;
    color = ws.color;
    showLogos = false;
    error = null;
    confirmRemove = false;
  }

  function startNew() {
    editing = 'new';
    name = '';
    icon = null;
    image = null;
    color = null;
    showLogos = false;
    error = null;
    confirmRemove = false;
  }

  function cancelEdit() {
    editing = null;
    error = null;
    confirmRemove = false;
  }

  async function save() {
    error = null;
    try {
      if (editing === 'new') {
        editing = await addWorkspace(name, { icon, image, color });
      } else if (editing) {
        await updateWorkspace(editing, name, { icon, image, color });
      }
      await onchanged();
    } catch (err) {
      error = String(err);
    }
  }

  async function move(delta: number) {
    if (!edited) return;
    error = null;
    try {
      await reorderWorkspace(edited.id, editedIndex + delta);
      await onchanged();
    } catch (err) {
      error = String(err);
    }
  }

  async function remove() {
    if (!edited) return;
    if (edited.serviceCount > 0 && !confirmRemove) {
      confirmRemove = true;
      return;
    }
    error = null;
    try {
      await removeWorkspace(edited.id);
      editing = null;
      confirmRemove = false;
      await onchanged();
    } catch (err) {
      error = String(err);
    }
  }

  function onFormKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      cancelEdit();
    } else if (event.key === 'Enter' && event.target instanceof HTMLInputElement) {
      event.preventDefault();
      void save();
    }
  }

  function plural(n: number): string {
    return n === 1 ? '1 service' : `${n} services`;
  }
</script>

{#if editing}
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="ws-screen"
  aria-label="Workspace settings"
  data-testid="workspace-settings"
  onkeydown={onFormKeydown}
>
  <button type="button" class="ws-close" aria-label="Close workspace settings" onclick={onclose}>✕</button>
  <nav class="ws-nav" aria-label="Workspaces">
    <div class="ws-nav-header"><span>Workspaces</span></div>
    {#each workspaces as ws (ws.id)}
      <button
        type="button"
        class="ws-nav-item"
        class:selected={editing === ws.id}
        onclick={() => startEdit(ws)}
      >
        {@render mark(ws.id, ws.name, ws.icon, ws.image, ws.color)}
        <span class="ws-name">{ws.name}</span>
      </button>
    {/each}
    {#if workspaces.length < MAX_WORKSPACES}
      <button
        type="button"
        class="ws-nav-item"
        class:selected={editing === 'new'}
        onclick={startNew}
      >
        + New workspace
      </button>
    {/if}
  </nav>
  <div class="ws-pane">
    <h2 class="ws-title">{editing === 'new' ? 'New workspace' : (edited?.name ?? 'Workspace')}</h2>
    {@render editor(editing ?? 'new')}
  </div>
</div>
{:else}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="ws-backdrop" onclick={onclose}></div>
  <div class="ws-menu" role="dialog" aria-label="Workspaces" data-testid="workspace-menu">
    <ul class="ws-list">
      {#each workspaces as ws (ws.id)}
        <li>
            <div class="ws-row" class:active={ws.isActive}>
              <button
                type="button"
                class="ws-pick"
                data-testid="workspace-row"
                aria-current={ws.isActive ? 'true' : undefined}
                onclick={() => onswitch(ws.id)}
              >
                <span class="ws-check" aria-hidden="true">{ws.isActive ? '✓' : ''}</span>
                {@render mark(ws.id, ws.name, ws.icon, ws.image, ws.color)}
                <span class="ws-name">{ws.name}</span>
                {#if ws.unreadDirect > 0}
                  <span class="ws-unread">{countLabel(ws.unreadDirect)}</span>
                {:else if ws.unreadIndirect > 0}
                  <span class="ws-dot" aria-label="Activity"></span>
                {/if}
              </button>
              <button
                type="button"
                class="ws-edit"
                title="Edit workspace"
                aria-label={`Edit ${ws.name}`}
                data-testid="workspace-edit"
                onclick={() => startEdit(ws)}
              >
                ✎
              </button>
            </div>
        </li>
      {/each}
    </ul>

    {#if workspaces.length < MAX_WORKSPACES}
      <button type="button" class="ws-new" data-testid="workspace-new" onclick={startNew}>
        + New workspace
      </button>
    {/if}
  </div>

{/if}

{#snippet mark(
  id: string,
  label: string,
  emoji: string | null,
  picture: string | null,
  tile: string | null,
)}
  {#if picture}
    <span class="ws-mark image" style:background={tile ?? undefined} aria-hidden="true">
      <img src={picture} alt="" draggable="false" />
    </span>
  {:else if emoji}
    <span class="ws-mark emoji" style:background={tile ?? undefined} aria-hidden="true">
      {emoji}
    </span>
  {:else}
    <span
      class="ws-mark"
      style:background={tile ?? workspaceColor(id)}
      style:color={inkFor(tile)}
      aria-hidden="true"
    >
      {workspaceInitial(label)}
    </span>
  {/if}
{/snippet}

{#snippet editor(id: string)}
  <div class="ws-fields">
    <span class="ws-mark-wrap">{@render mark(id, name || '?', icon, image, color)}</span>
    <!-- svelte-ignore a11y_autofocus -->
    <input
      type="text"
      class="ws-input"
      placeholder="Workspace name"
      aria-label="Workspace name"
      data-testid="workspace-name"
      maxlength="50"
      autofocus
      autocomplete="off"
      bind:value={name}
    />
  </div>
  <div class="ws-icons" role="group" aria-label="Icon">
    <button
      type="button"
      class="ws-icon-choice"
      class:selected={icon === null}
      title="Use the first letter"
      aria-label="No icon"
      onclick={() => (icon = null)}
    >
      Aa
    </button>
    {#each ICON_CHOICES as choice (choice)}
      <button
        type="button"
        class="ws-icon-choice"
        class:selected={icon === choice}
        aria-label={`Icon ${choice}`}
        onclick={() => (icon = choice)}
      >
        {choice}
      </button>
    {/each}
  </div>
  <div class="ws-colors" role="group" aria-label="Background colour" data-testid="workspace-colors">
    <span class="ws-label">Colour</span>
    <button
      type="button"
      class="ws-swatch none"
      class:selected={color === null}
      title="Automatic"
      aria-label="Automatic colour"
      onclick={() => (color = null)}
    ></button>
    {#each SWATCHES as swatch (swatch)}
      <button
        type="button"
        class="ws-swatch"
        class:selected={color === swatch}
        style:background={swatch}
        title={swatch}
        aria-label={`Colour ${swatch}`}
        onclick={() => (color = swatch)}
      ></button>
    {/each}
    <label class="ws-swatch custom" title="Custom colour">
      <input
        type="color"
        aria-label="Custom colour"
        value={color ?? '#3b82f6'}
        oninput={(e) => (color = e.currentTarget.value)}
      />
    </label>
  </div>
  <div class="ws-logo-row">
    <button
      type="button"
      data-testid="workspace-logos"
      aria-expanded={showLogos}
      onclick={() => (showLogos = !showLogos)}
    >
      {showLogos ? 'Hide logos' : 'Choose a logo...'}
    </button>
    {#if image}
      <button type="button" onclick={() => (image = null)}>Remove logo</button>
    {/if}
  </div>
  {#if showLogos}
    <IconPicker
      background={color}
      onpick={(picked) => {
        image = picked;
        showLogos = false;
      }}
    />
  {/if}
  <input
    type="text"
    class="ws-input small"
    placeholder="Or paste any emoji"
    aria-label="Custom emoji"
    autocomplete="off"
    value={icon && !ICON_CHOICES.includes(icon) ? icon : ''}
    oninput={(e) => {
      const v = e.currentTarget.value.trim();
      if (v) icon = v;
    }}
  />
  {#if error}
    <p class="ws-error" role="alert">{error}</p>
  {/if}
  {#if confirmRemove && edited && receiver}
    <p class="ws-warn">
      Remove "{edited.name}"? Its {plural(edited.serviceCount)} will move to "{receiver.name}".
    </p>
  {/if}
  <div class="ws-actions">
    {#if id !== 'new'}
      <button
        type="button"
        class="ws-danger"
        data-testid="workspace-remove"
        disabled={workspaces.length < 2}
        onclick={remove}
      >
        {confirmRemove ? 'Confirm remove' : 'Remove'}
      </button>
      <button
        type="button"
        class="ws-move"
        title="Move up"
        aria-label="Move up"
        disabled={editedIndex <= 0}
        onclick={() => move(-1)}
      >
        ↑
      </button>
      <button
        type="button"
        class="ws-move"
        title="Move down"
        aria-label="Move down"
        disabled={editedIndex < 0 || editedIndex >= workspaces.length - 1}
        onclick={() => move(1)}
      >
        ↓
      </button>
    {/if}
    <span class="ws-spacer"></span>
    <button type="button" onclick={cancelEdit}>Cancel</button>
    <button type="button" class="primary" data-testid="workspace-save" onclick={save}>
      {id === 'new' ? 'Create' : 'Save'}
    </button>
  </div>
{/snippet}

<style>
  .ws-screen {
    position: fixed;
    z-index: 21;
    top: 0;
    bottom: 0;
    right: 0;
    left: var(--rail-width);
    display: flex;
    background: var(--bg);
    overflow: hidden;
  }
  .ws-close {
    position: absolute;
    top: 10px;
    right: 12px;
    width: 28px;
    height: 28px;
    padding: 0;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: var(--muted);
    font-size: 13px;
    cursor: pointer;
  }
  .ws-close:hover {
    background: var(--hover);
    color: var(--text);
  }
  .ws-nav {
    width: 168px;
    flex-shrink: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    border-right: 1px solid var(--border);
    background: var(--rail-bg);
  }
  .ws-nav-header {
    padding: 10px 12px 8px;
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    border-bottom: 1px solid var(--border);
  }
  .ws-nav-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 8px 14px;
    border: none;
    background: transparent;
    color: var(--muted);
    font: inherit;
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }
  .ws-nav-item:hover {
    background: var(--hover);
    color: var(--text);
  }
  .ws-nav-item.selected {
    background: var(--accent-soft);
    color: var(--text);
    font-weight: 600;
  }
  .ws-pane {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 20px 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    max-width: 560px;
  }
  .ws-title {
    margin: 0;
    font-size: 16px;
    font-weight: 650;
    color: var(--text);
  }
  .ws-actions button {
    font: inherit;
    font-size: 13px;
    padding: 7px 14px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }
  .ws-actions button:hover:not(:disabled) {
    background: var(--hover);
  }
  .ws-actions button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .ws-actions button.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .ws-actions .ws-move {
    padding: 7px 0;
  }
  .ws-backdrop {
    position: fixed;
    inset: 0;
    z-index: 20;
    background: rgba(0, 0, 0, 0.18);
  }
  .ws-menu {
    position: fixed;
    z-index: 21;
    top: 12px;
    left: calc(var(--rail-width) + 8px);
    width: 300px;
    max-height: calc(100vh - 24px);
    overflow-y: auto;
    padding: 6px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow);
    box-sizing: border-box;
    animation: ws-pop var(--t) ease-out;
  }
  @keyframes ws-pop {
    from {
      opacity: 0;
      transform: translateX(-4px);
    }
    to {
      opacity: 1;
      transform: none;
    }
  }
  .ws-list {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .ws-row {
    display: flex;
    align-items: center;
    border-radius: 9px;
  }
  .ws-row:hover,
  .ws-row.active {
    background: var(--hover);
  }
  .ws-pick {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 8px;
    border: 0;
    background: transparent;
    color: var(--text);
    font: inherit;
    text-align: left;
    cursor: pointer;
    border-radius: 9px;
  }
  .ws-check {
    width: 12px;
    color: var(--accent-strong);
    font-size: 12px;
  }
  .ws-mark {
    flex: none;
    width: 26px;
    height: 26px;
    display: grid;
    place-items: center;
    border-radius: 8px;
    color: #fff;
    font-size: 13px;
    font-weight: 650;
  }
  .ws-mark.image {
    padding: 3px;
    box-sizing: border-box;
  }
  .ws-mark.image img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .ws-colors {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
  }
  .ws-label {
    flex: 1 0 100%;
    font-size: 11px;
    color: var(--muted);
  }
  .ws-swatch {
    width: 20px;
    height: 20px;
    padding: 0;
    box-sizing: border-box;
    border: 1px solid var(--border-strong);
    border-radius: 50%;
    cursor: pointer;
  }
  .ws-swatch.none {
    background:
      linear-gradient(135deg, transparent 45%, var(--muted) 45%, var(--muted) 55%, transparent 55%),
      var(--bg);
  }
  .ws-swatch.selected {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .ws-swatch.custom {
    position: relative;
    display: block;
    background: conic-gradient(#ef4444, #f2b544, #22c55e, #06b6d4, #8b5cf6, #ec4899, #ef4444);
    overflow: hidden;
  }
  .ws-swatch.custom input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }
  .ws-logo-row {
    display: flex;
    gap: 6px;
  }
  .ws-mark.emoji {
    background: var(--hover);
    font-size: 16px;
    line-height: 1;
  }
  .ws-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ws-unread {
    min-width: 18px;
    padding: 0 5px;
    height: 18px;
    border-radius: 999px;
    background: var(--danger-solid);
    color: #fff;
    font-size: 11px;
    font-weight: 700;
    line-height: 18px;
    text-align: center;
    box-sizing: border-box;
  }
  .ws-dot {
    width: 9px;
    height: 9px;
    border-radius: 999px;
    background: var(--danger-solid);
  }
  .ws-edit {
    flex: none;
    width: 28px;
    height: 28px;
    margin-right: 4px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    opacity: 0;
  }
  .ws-row:hover .ws-edit,
  .ws-edit:focus-visible {
    opacity: 1;
  }
  .ws-edit:hover {
    background: var(--border);
    color: var(--text);
  }
  .ws-new {
    width: 100%;
    margin-top: 4px;
    padding: 8px;
    border: 0;
    border-top: 1px solid var(--border);
    border-radius: 0 0 9px 9px;
    background: transparent;
    color: var(--muted);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .ws-new:hover {
    color: var(--accent-strong);
    background: var(--accent-soft);
  }
  .ws-fields {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .ws-input {
    flex: 1;
    min-width: 0;
    padding: 7px 9px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    font: inherit;
  }
  .ws-input.small {
    flex: none;
    font-size: 12px;
  }
  .ws-icons {
    display: grid;
    grid-template-columns: repeat(9, 1fr);
    gap: 3px;
  }
  .ws-icon-choice {
    height: 28px;
    padding: 0;
    border: 1px solid transparent;
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    font-size: 15px;
    cursor: pointer;
  }
  .ws-icon-choice:hover {
    background: var(--border);
  }
  .ws-icon-choice.selected {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .ws-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .ws-spacer {
    flex: 1;
  }
  .ws-move {
    width: 28px;
    padding: 0;
  }
  .ws-danger {
    color: var(--danger-solid);
  }
  .ws-error,
  .ws-warn {
    margin: 0;
    font-size: 12px;
  }
  .ws-error {
    color: var(--danger-solid);
  }
  .ws-warn {
    color: var(--muted);
  }
</style>
