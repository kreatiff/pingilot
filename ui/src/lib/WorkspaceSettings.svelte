<script lang="ts">
  import { tick } from 'svelte';
  import {
    addWorkspace,
    listAllServices,
    moveServiceToWorkspace,
    removeService,
    removeWorkspace,
    reorderWorkspace,
    updateWorkspace,
    type ServiceSummary,
    type WorkspaceSummary,
  } from './api';
  import { SWATCHES, fileToIconDataUrl, inkFor } from './appearance';
  import IconPicker from './IconPicker.svelte';
  import { countLabel, workspaceColor, workspaceInitial } from './workspace';
  import {
    type AppearanceMode,
    dropIndex,
    initialMode,
    isDirty,
    shortcutHint,
    workspaceSubtitle,
  } from './workspaceEdit';

  interface Props {
    workspaces: WorkspaceSummary[];
    /** A workspace id, or 'new' for the creation form. */
    initialId: string;
    onclose: () => void;
    /** A workspace was added, changed, moved or removed. */
    onchanged: () => void | Promise<void>;
  }

  const MAX_WORKSPACES = 20;
  const MAX_NAME = 50;
  const MODES: [AppearanceMode, string][] = [
    ['initial', 'Initial'],
    ['icon', 'Icon'],
    ['logo', 'Logo'],
    ['upload', 'Upload'],
  ];

  let { workspaces, initialId, onclose, onchanged }: Props = $props();

  // The screen is mounted fresh for each open, so the first value is all it needs.
  // svelte-ignore state_referenced_locally
  let selectedId = $state(initialId);
  let name = $state('');
  let image = $state<string | null>(null);
  let color = $state<string | null>(null);
  let mode = $state<AppearanceMode>('initial');
  // Colour for single-colour icons; null lets the picker choose a readable one.
  let iconTint = $state<string | null>(null);
  let error = $state<string | null>(null);
  let confirmRemove = $state(false);
  // What to do with the services of the workspace being deleted.
  let removeMode = $state<'move' | 'delete'>('move');
  let moveTarget = $state('');
  let removing = $state(false);
  let saving = $state(false);
  // The action waiting on the "Discard changes?" answer, if any.
  let pending = $state<(() => void) | null>(null);
  let services = $state<ServiceSummary[]>([]);

  const isNew = $derived(selectedId === 'new');
  const selectedIndex = $derived(workspaces.findIndex((w) => w.id === selectedId));
  const saved = $derived(selectedIndex >= 0 ? (workspaces[selectedIndex] ?? null) : null);
  const dirty = $derived(isDirty({ name, image, color }, saved));
  const hint = $derived(
    isNew
      ? shortcutHint(workspaces.length)
      : shortcutHint(selectedIndex),
  );
  const members = $derived(services.filter((s) => s.workspaceId === selectedId));
  const otherWorkspaces = $derived(workspaces.filter((w) => w.id !== selectedId));
  const receiver = $derived(
    saved ? (workspaces[selectedIndex > 0 ? selectedIndex - 1 : 1] ?? null) : null,
  );

  function load(id: string) {
    selectedId = id;
    const ws = workspaces.find((w) => w.id === id) ?? null;
    name = ws?.name ?? '';
    image = ws?.image ?? null;
    color = ws?.color ?? null;
    mode = initialMode(image);
    error = null;
    confirmRemove = false;
    pending = null;
  }

  async function loadServices() {
    services = await listAllServices();
  }

  // Start on the requested workspace and fetch its services.
  // svelte-ignore state_referenced_locally
  load(initialId);
  void loadServices();

  // A workspace that vanished (removed here or elsewhere): fall back to the first one.
  $effect(() => {
    if (selectedId !== 'new' && !workspaces.some((w) => w.id === selectedId)) {
      const first = workspaces[0];
      if (first) load(first.id);
    }
  });

  /** Run `action` now, or after the user agrees to drop unsaved edits. */
  function guard(action: () => void) {
    if (dirty) pending = action;
    else action();
  }

  /** For the parent: run `action` now, or after the user agrees to drop unsaved edits. */
  export function guarded(action: () => void) {
    guard(action);
  }

  /** For the parent: show another workspace (or 'new'), asking first about unsaved edits. */
  export function show(id: string) {
    if (id !== selectedId) guard(() => load(id));
  }

  function discard() {
    load(selectedId);
  }

  async function save() {
    if (!dirty || saving) return;
    error = null;
    saving = true;
    try {
      if (isNew) {
        const id = await addWorkspace(name, { image, color });
        await onchanged();
        load(id);
      } else {
        await updateWorkspace(selectedId, name, { image, color });
        await onchanged();
      }
    } catch (err) {
      error = String(err);
    } finally {
      saving = false;
    }
  }

  async function remove() {
    if (!saved) return;
    if (saved.serviceCount > 0 && !confirmRemove) {
      removeMode = 'move';
      moveTarget = receiver?.id ?? '';
      confirmRemove = true;
      return;
    }
    error = null;
    removing = true;
    try {
      // Empty the workspace first, so deleting it never takes services along unasked.
      for (const service of members) {
        if (removeMode === 'delete') await removeService(service.id);
        else await moveServiceToWorkspace(service.id, moveTarget);
      }
      await removeWorkspace(saved.id);
      confirmRemove = false;
      await onchanged();
      await loadServices();
    } catch (err) {
      error = String(err);
      await onchanged();
      await loadServices();
    } finally {
      removing = false;
    }
  }

  async function moveService(service: ServiceSummary, target: string) {
    if (!target) return;
    error = null;
    try {
      await moveServiceToWorkspace(service.id, target);
      await loadServices();
      await onchanged();
    } catch (err) {
      error = String(err);
    }
  }

  function setMode(next: AppearanceMode) {
    mode = next;
    if (next === 'initial') image = null;
  }

  async function onPickFile(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    error = null;
    try {
      image = await fileToIconDataUrl(file);
    } catch (err) {
      error = `That file could not be used as an image (${String(err)})`;
    }
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      if (pending) pending = null;
      else if (dirty) discard();
      else onclose();
    } else if (
      event.key === 'Enter' &&
      event.target instanceof HTMLInputElement &&
      event.target.type === 'text' &&
      !event.target.matches('[data-testid="icon-search"]')
    ) {
      event.preventDefault();
      void save();
    }
  }

  // ---- Reordering the list ----------------------------------------------------
  let listEl: HTMLUListElement | undefined = $state();
  let drag = $state<{ id: string; from: number; y0: number; dy: number; mids: number[]; over: number } | null>(null);

  async function reorder(id: string, index: number) {
    error = null;
    try {
      await reorderWorkspace(id, index);
      await onchanged();
    } catch (err) {
      error = String(err);
    }
  }

  function gripDown(event: PointerEvent, id: string, from: number) {
    if (event.button !== 0 || !listEl) return;
    const mids = [...listEl.querySelectorAll<HTMLElement>('[data-row]')].map((row) => {
      const box = row.getBoundingClientRect();
      return box.top + box.height / 2;
    });
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
    drag = { id, from, y0: event.clientY, dy: 0, mids, over: from };
  }

  function gripMove(event: PointerEvent) {
    if (!drag) return;
    const dy = event.clientY - drag.y0;
    const at = (drag.mids[drag.from] ?? 0) + dy;
    drag = { ...drag, dy, over: dropIndex(drag.mids, drag.from, at) };
  }

  async function gripUp() {
    const finished = drag;
    drag = null;
    if (finished && finished.over !== finished.from) await reorder(finished.id, finished.over);
  }

  async function rowKeydown(event: KeyboardEvent, id: string, index: number) {
    if (!event.altKey || (event.key !== 'ArrowUp' && event.key !== 'ArrowDown')) return;
    event.preventDefault();
    const to = index + (event.key === 'ArrowUp' ? -1 : 1);
    if (to < 0 || to >= workspaces.length) return;
    await reorder(id, to);
    await tick();
    listEl?.querySelector<HTMLElement>(`[data-row-id="${id}"] .ws-row-pick`)?.focus();
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="ws-screen"
  tabindex="-1"
  aria-label="Workspace settings"
  data-testid="workspace-settings"
  onkeydown={onKeydown}
>
  <button
    type="button"
    class="ws-close"
    aria-label="Close workspace settings"
    onclick={() => guard(onclose)}
  >
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
  </button>

  <nav class="ws-nav" aria-label="Workspaces">
    <div class="ws-nav-header">
      <span>Workspaces</span>
      <span class="ws-count">{workspaces.length} of {MAX_WORKSPACES}</span>
    </div>
    <ul class="ws-nav-list" bind:this={listEl}>
      {#each workspaces as ws, i (ws.id)}
        <li
          class="ws-row"
          class:selected={selectedId === ws.id}
          class:dragging={drag?.id === ws.id}
          class:drop-before={drag && drag.over === i && drag.from > i}
          class:drop-after={drag && drag.over === i && drag.from < i}
          style:transform={drag?.id === ws.id ? `translateY(${drag.dy}px)` : undefined}
          data-row
          data-row-id={ws.id}
        >
          <button
            type="button"
            class="ws-grip"
            aria-label={`Drag to reorder ${ws.name}`}
            title="Drag to reorder"
            onpointerdown={(e) => gripDown(e, ws.id, i)}
            onpointermove={gripMove}
            onpointerup={gripUp}
            onpointercancel={() => (drag = null)}
            onkeydown={(e) => rowKeydown(e, ws.id, i)}
          >
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <circle cx="9" cy="6" r="1.6" /><circle cx="15" cy="6" r="1.6" />
              <circle cx="9" cy="12" r="1.6" /><circle cx="15" cy="12" r="1.6" />
              <circle cx="9" cy="18" r="1.6" /><circle cx="15" cy="18" r="1.6" />
            </svg>
          </button>
          <button
            type="button"
            class="ws-row-pick"
            aria-current={selectedId === ws.id ? 'true' : undefined}
            onclick={() => selectedId !== ws.id && guard(() => load(ws.id))}
            onkeydown={(e) => rowKeydown(e, ws.id, i)}
          >
            {@render tile(ws.id, ws.name, ws.image, ws.color, 36)}
            <span class="ws-row-text">
              <span class="ws-row-name">{ws.name}</span>
              <span class="ws-row-sub">{workspaceSubtitle(ws)}</span>
            </span>
          </button>
        </li>
      {/each}
    </ul>
    {#if workspaces.length < MAX_WORKSPACES}
      <button
        type="button"
        class="ws-new"
        class:selected={isNew}
        data-testid="workspace-new"
        onclick={() => !isNew && guard(() => load('new'))}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
        New workspace
      </button>
    {/if}
    <p class="ws-foot">Drag to reorder. The rail and Ctrl+Alt+1 to 9 follow this order.</p>
  </nav>

  <div class="ws-main">
    <div class="ws-scroll">
      <div class="ws-cards">
        <header class="ws-head">
          <h2>{isNew ? 'New workspace' : 'Edit workspace'}</h2>
          {#if hint}
            <span class="ws-pill">Switch with {hint}</span>
          {/if}
        </header>

        <section class="ws-card" aria-labelledby="ws-identity">
          <h3 id="ws-identity" class="ws-card-title">Identity</h3>
          <div class="ws-identity">
            <span class="ws-preview" data-testid="workspace-preview">
              {@render tile(selectedId, name || '?', image, color, 76)}
            </span>
            <div class="ws-identity-fields">
              <label class="ws-field">
                <span class="ws-label-row">
                  <span>Name</span>
                  <span class="ws-counter">{name.length} / {MAX_NAME}</span>
                </span>
                <!-- svelte-ignore a11y_autofocus -->
                <input
                  type="text"
                  class="ws-input"
                  placeholder="Workspace name"
                  data-testid="workspace-name"
                  maxlength={MAX_NAME}
                  autofocus
                  autocomplete="off"
                  bind:value={name}
                />
                <span class="ws-help">Shown in the rail and in the switcher</span>
              </label>
            </div>
          </div>
        </section>

        <section class="ws-card" aria-labelledby="ws-appearance">
          <h3 id="ws-appearance" class="ws-card-title">Appearance</h3>
          <div class="ws-seg" role="group" aria-label="Mark style">
            {#each MODES as [value, label] (value)}
              <button
                type="button"
                aria-pressed={mode === value}
                class:on={mode === value}
                onclick={() => setMode(value)}
              >
                {label}
              </button>
            {/each}
          </div>

          <div class="ws-colour-row">
            <div class="ws-colors" role="group" aria-label="Background colour" data-testid="workspace-colors">
              <span class="ws-label">Background colour</span>
              <div class="ws-swatches">
                <button
                  type="button"
                  class="ws-swatch none"
                  class:selected={color === null}
                  title="Automatic"
                  aria-label="Automatic background colour"
                  onclick={() => (color = null)}
                ></button>
                {#each SWATCHES as swatch (swatch)}
                  <button
                    type="button"
                    class="ws-swatch"
                    class:selected={color === swatch}
                    style:background={swatch}
                    title={swatch}
                    aria-label={`Background colour ${swatch}`}
                    onclick={() => (color = swatch)}
                  ></button>
                {/each}
                <label class="ws-swatch custom" title="Custom background colour">
                  <input
                    type="color"
                    aria-label="Custom background colour"
                    value={color ?? '#3b82f6'}
                    oninput={(e) => (color = e.currentTarget.value)}
                  />
                </label>
              </div>
            </div>
            {#if mode === 'icon' || mode === 'logo'}
              <div class="ws-colors" role="group" aria-label="Icon colour" data-testid="workspace-icon-colors">
                <span class="ws-label">Icon colour</span>
                <div class="ws-swatches">
                  <button
                    type="button"
                    class="ws-swatch auto"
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
                      class="ws-swatch"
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

          <div class="ws-mode-panel">
            {#if mode === 'initial'}
              <p class="ws-help">
                The first letter of the name is shown on the colour you pick. Choose Icon, Logo or
                Upload to use a picture instead.
              </p>
            {:else if mode === 'upload'}
              <div class="ws-upload">
                <label class="ws-ghost ws-file">
                  Choose image...
                  <input
                    type="file"
                    accept="image/png,image/jpeg,image/webp,image/gif"
                    data-testid="workspace-image-file"
                    onchange={onPickFile}
                  />
                </label>
                {#if image}
                  <button type="button" class="ws-ghost" onclick={() => (image = null)}>
                    Remove image
                  </button>
                {/if}
                <p class="ws-help">
                  PNG, JPEG, WebP or GIF. It is cropped to a square and shrunk to 96 px.
                </p>
              </div>
            {:else}
              {#key mode}
                <IconPicker
                  scope={mode === 'icon' ? 'icons' : 'logos'}
                  autofocus={false}
                  showTint={false}
                  bind:tint={iconTint}
                  background={color}
                  onpick={(picked) => {
                    image = picked;
                  }}
                />
              {/key}
            {/if}
          </div>
        </section>

        {#if saved}
          <section class="ws-card" aria-labelledby="ws-services">
            <h3 id="ws-services" class="ws-card-title">Services in this workspace</h3>
            {#if members.length === 0}
              <p class="ws-help">No services yet.</p>
            {:else}
              <ul class="ws-services">
                {#each members as service (service.id)}
                  <li>
                    {@render serviceTile(service)}
                    <span class="ws-service-name">{service.name}</span>
                    {#if service.directCount > 0}
                      <span class="ws-unread">{countLabel(service.directCount)}</span>
                    {:else if service.indirectCount > 0}
                      <span class="ws-dot" aria-label="Activity"></span>
                    {/if}
                    <select
                      class="ws-select"
                      aria-label={`Move ${service.name} to another workspace`}
                      disabled={otherWorkspaces.length === 0}
                      onchange={(e) => {
                        void moveService(service, e.currentTarget.value);
                        e.currentTarget.value = '';
                      }}
                    >
                      <option value="">Move to…</option>
                      {#each otherWorkspaces as other (other.id)}
                        <option value={other.id}>{other.name}</option>
                      {/each}
                    </select>
                  </li>
                {/each}
              </ul>
            {/if}
            <p class="ws-help">A service belongs to exactly one workspace.</p>
          </section>

          <section class="ws-card danger" aria-labelledby="ws-delete">
            <h3 id="ws-delete" class="ws-card-title">Delete workspace</h3>
            {#if confirmRemove}
              {@const count = saved.serviceCount === 1 ? '1 service' : `${saved.serviceCount} services`}
              <p class="ws-help">This workspace has {count}. What should happen to them?</p>
              <div class="ws-choices" role="radiogroup" aria-label="What to do with its services">
                <label class="ws-choice">
                  <input type="radio" name="ws-remove-mode" value="move" bind:group={removeMode} />
                  <span>Move them to</span>
                  <select
                    class="ws-select"
                    aria-label="Workspace to move the services to"
                    data-testid="workspace-remove-target"
                    disabled={removeMode !== 'move'}
                    bind:value={moveTarget}
                  >
                    {#each otherWorkspaces as other (other.id)}
                      <option value={other.id}>{other.name}</option>
                    {/each}
                  </select>
                </label>
                <label class="ws-choice">
                  <input type="radio" name="ws-remove-mode" value="delete" bind:group={removeMode} />
                  <span>Delete them too</span>
                </label>
              </div>
              {#if removeMode === 'delete'}
                <p class="ws-warn" data-testid="workspace-remove-warning">
                  {count === '1 service' ? 'That service' : 'Those services'} will be removed from
                  Pingilot and cannot be brought back.
                </p>
              {/if}
            {:else}
              <p class="ws-help">
                If it has services, you choose whether to move them to another workspace or delete
                them too.
              </p>
            {/if}
            <div class="ws-danger-row">
              <button
                type="button"
                class="ws-danger"
                data-testid="workspace-remove"
                disabled={workspaces.length < 2 || removing || (confirmRemove && removeMode === 'move' && !moveTarget)}
                onclick={remove}
              >
                {#if confirmRemove}
                  {removeMode === 'delete' ? 'Delete workspace and services' : 'Move services and delete'}
                {:else}
                  Delete workspace
                {/if}
              </button>
              {#if confirmRemove}
                <button type="button" class="ws-ghost" onclick={() => (confirmRemove = false)}>
                  Cancel
                </button>
              {/if}
              {#if workspaces.length < 2}
                <span class="ws-help">The last workspace cannot be deleted.</span>
              {/if}
            </div>
          </section>
        {/if}
      </div>
    </div>

    <footer class="ws-footer">
      {#if pending}
        <span class="ws-status" role="alert">
          <strong>Discard changes?</strong> Your edits to this workspace are not saved.
        </span>
        <button type="button" class="ws-ghost" onclick={() => (pending = null)}>
          Keep editing
        </button>
        <button
          type="button"
          class="ws-danger-solid"
          onclick={() => {
            const next = pending;
            pending = null;
            next?.();
          }}
        >
          Discard
        </button>
      {:else}
        <span class="ws-status" class:dirty role="status">
          <span class="ws-status-dot" aria-hidden="true"></span>
          {#if error}
            <span class="ws-error" role="alert">{error}</span>
          {:else}
            {dirty ? 'Unsaved changes' : 'All changes saved'}
          {/if}
        </span>
        <button
          type="button"
          class="ws-ghost"
          data-testid="workspace-discard"
          disabled={!dirty}
          onclick={discard}
        >
          Discard
        </button>
        <button
          type="button"
          class="ws-save"
          data-testid="workspace-save"
          disabled={!dirty || saving}
          onclick={save}
        >
          {isNew ? 'Create workspace' : 'Save changes'}
        </button>
      {/if}
    </footer>
  </div>
</div>

{#snippet tile(id: string, label: string, picture: string | null, fill: string | null, size: number)}
  {#if picture}
    <span
      class="ws-tile image"
      style:--size={`${size}px`}
      style:background={fill ?? undefined}
      aria-hidden="true"
    >
      <img src={picture} alt="" draggable="false" />
    </span>
  {:else}
    <span
      class="ws-tile"
      style:--size={`${size}px`}
      style:background={fill ?? workspaceColor(id)}
      style:color={inkFor(fill)}
      aria-hidden="true"
    >
      {workspaceInitial(label)}
    </span>
  {/if}
{/snippet}

{#snippet serviceTile(service: ServiceSummary)}
  <span class="ws-svc-tile" style:background={service.appearance.background ?? undefined} aria-hidden="true">
    {#if service.appearance.image}
      <img src={service.appearance.image} alt="" draggable="false" />
    {:else if service.iconSvg}
      <img
        src={`data:image/svg+xml;utf8,${encodeURIComponent(service.iconSvg)}`}
        alt=""
        draggable="false"
      />
    {:else}
      {service.name.trim().charAt(0).toUpperCase() || '?'}
    {/if}
  </span>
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
    color: var(--text);
    overflow: hidden;
    outline: none;
  }
  button,
  select {
    font: inherit;
  }
  svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  /* ---- Left list ---- */
  .ws-nav {
    width: 280px;
    flex: none;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 14px 12px;
    box-sizing: border-box;
    overflow-y: auto;
    border-right: 1px solid var(--border);
    background: var(--rail-bg);
    user-select: none;
  }
  .ws-nav-header {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: 0 6px;
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .ws-count {
    letter-spacing: 0;
    text-transform: none;
    font-weight: 500;
  }
  .ws-nav-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .ws-row {
    position: relative;
    display: flex;
    align-items: center;
    border: 1px solid transparent;
    border-radius: 12px;
  }
  .ws-row:hover {
    background: var(--hover);
  }
  .ws-row.selected {
    background: var(--accent-soft);
    border-color: var(--accent);
  }
  .ws-row.dragging {
    z-index: 2;
    background: var(--bg);
    border-color: var(--border-strong);
    box-shadow: var(--shadow);
    pointer-events: none;
  }
  .ws-row.drop-before::before,
  .ws-row.drop-after::after {
    content: '';
    position: absolute;
    left: 6px;
    right: 6px;
    height: 2px;
    border-radius: 2px;
    background: var(--accent);
  }
  .ws-row.drop-before::before {
    top: -3px;
  }
  .ws-row.drop-after::after {
    bottom: -3px;
  }
  .ws-grip {
    flex: none;
    width: 22px;
    align-self: stretch;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: 10px 0 0 10px;
    background: transparent;
    color: var(--muted);
    cursor: grab;
    touch-action: none;
  }
  .ws-grip:active {
    cursor: grabbing;
  }
  .ws-grip svg {
    width: 14px;
    height: 14px;
    fill: currentColor;
    stroke: none;
  }
  .ws-row-pick {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 8px 8px 0;
    border: 0;
    border-radius: 0 10px 10px 0;
    background: transparent;
    color: inherit;
    text-align: left;
    cursor: pointer;
  }
  .ws-row-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .ws-row-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 14px;
    font-weight: 600;
  }
  .ws-row-sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--muted);
  }
  .ws-new {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    width: 100%;
    padding: 10px;
    border: 1px dashed var(--border-strong);
    border-radius: 12px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .ws-new svg {
    width: 14px;
    height: 14px;
  }
  .ws-new:hover,
  .ws-new.selected {
    border-color: var(--accent);
    color: var(--text);
    background: var(--accent-soft);
  }
  .ws-foot {
    margin: 4px 6px 0;
    font-size: 12px;
    color: var(--muted);
  }

  /* ---- Right pane ---- */
  .ws-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .ws-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 24px 32px;
  }
  .ws-cards {
    display: flex;
    flex-direction: column;
    gap: 18px;
    max-width: 780px;
  }
  .ws-head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding-right: 36px;
  }
  .ws-head h2 {
    margin: 0;
    font-size: 20px;
    font-weight: 650;
  }
  .ws-pill {
    padding: 3px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--rail-bg);
    color: var(--muted);
    font-size: 12px;
  }
  .ws-card {
    display: flex;
    flex-direction: column;
    gap: 14px;
    padding: 20px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--bg);
  }
  .ws-card.danger {
    border-color: color-mix(in srgb, var(--danger-solid) 40%, var(--border));
    background: var(--danger-bg);
  }
  .ws-card-title {
    margin: 0;
    font-size: 14px;
    font-weight: 650;
  }
  .ws-identity {
    display: flex;
    align-items: flex-start;
    gap: 18px;
  }
  .ws-identity-fields {
    flex: 1;
    min-width: 0;
  }
  .ws-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ws-label-row {
    display: flex;
    justify-content: space-between;
    font-size: 12px;
    font-weight: 600;
  }
  .ws-counter,
  .ws-help,
  .ws-label {
    font-size: 12px;
    font-weight: 400;
    color: var(--muted);
  }
  .ws-help {
    margin: 0;
  }
  .ws-input {
    padding: 8px 10px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
  }

  /* Marks */
  .ws-tile {
    --size: 36px;
    flex: none;
    width: var(--size);
    height: var(--size);
    display: grid;
    place-items: center;
    box-sizing: border-box;
    border-radius: calc(var(--size) * 0.28);
    color: #fff;
    font-size: calc(var(--size) * 0.42);
    font-weight: 650;
  }
  .ws-tile.image {
    padding: calc(var(--size) * 0.12);
  }
  .ws-tile.image img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }

  /* Appearance */
  .ws-seg {
    display: inline-flex;
    align-self: flex-start;
    padding: 3px;
    gap: 2px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--rail-bg);
  }
  .ws-seg button {
    padding: 5px 16px;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .ws-seg button.on {
    background: var(--bg);
    color: var(--text);
    font-weight: 600;
    box-shadow: 0 0 0 1px var(--border);
  }
  .ws-colour-row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: 16px 24px;
  }
  .ws-swatch.auto {
    display: grid;
    place-items: center;
    background: var(--bg);
    color: var(--muted);
    font-size: 11px;
  }
  .ws-colors {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .ws-swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .ws-swatch {
    width: 22px;
    height: 22px;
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
    box-shadow: 0 0 0 2px var(--bg), 0 0 0 4px var(--accent-strong);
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
  .ws-upload {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
  }
  .ws-upload .ws-help {
    flex: 1 0 100%;
  }
  .ws-file {
    position: relative;
    display: inline-block;
    overflow: hidden;
  }
  .ws-file input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .ws-file:focus-within {
    box-shadow: var(--ring);
  }
  .ws-mode-panel {
    min-width: 0;
  }

  /* Services */
  .ws-services {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .ws-services li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 10px;
  }
  .ws-svc-tile {
    flex: none;
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    box-sizing: border-box;
    padding: 4px;
    border-radius: 9px;
    background: var(--hover);
    font-size: 13px;
    font-weight: 650;
    overflow: hidden;
  }
  .ws-svc-tile img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .ws-service-name {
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
    box-sizing: border-box;
    border-radius: 999px;
    background: var(--danger-solid);
    color: #fff;
    font-size: 11px;
    font-weight: 700;
    line-height: 18px;
    text-align: center;
  }
  .ws-dot {
    width: 9px;
    height: 9px;
    border-radius: 999px;
    background: var(--danger-solid);
  }
  .ws-select {
    padding: 5px 8px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
  }

  /* Delete */
  .ws-danger-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .ws-danger,
  .ws-danger-solid {
    padding: 7px 14px;
    border: 1px solid var(--danger-solid);
    border-radius: 8px;
    cursor: pointer;
  }
  .ws-danger {
    background: transparent;
    color: var(--danger);
  }
  .ws-danger:hover:not(:disabled) {
    background: var(--danger-solid);
    color: #fff;
  }
  .ws-danger-solid {
    background: var(--danger-solid);
    color: #fff;
  }
  .ws-warn {
    margin: 0;
    font-size: 13px;
    color: var(--danger);
  }
  .ws-choices {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .ws-choice {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
  }

  /* Footer */
  .ws-footer {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 32px;
    border-top: 1px solid var(--border);
    background: var(--bg);
  }
  .ws-status {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    color: var(--muted);
  }
  .ws-status-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
  }
  .ws-status.dirty .ws-status-dot {
    background: var(--accent);
  }
  .ws-error {
    color: var(--danger);
  }
  .ws-ghost,
  .ws-save {
    padding: 7px 16px;
    border-radius: 8px;
    cursor: pointer;
  }
  .ws-ghost {
    border: 1px solid var(--border);
    background: transparent;
    color: var(--text);
  }
  .ws-ghost:hover:not(:disabled) {
    background: var(--hover);
  }
  .ws-save {
    border: 1px solid var(--accent);
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .ws-close {
    position: absolute;
    top: 12px;
    right: 14px;
    z-index: 3;
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .ws-close svg {
    width: 16px;
    height: 16px;
  }
  .ws-close:hover {
    background: var(--hover);
    color: var(--text);
  }

  button:focus-visible,
  select:focus-visible,
  .ws-input:focus-visible,
  .ws-swatch.custom:focus-within {
    outline: none;
    box-shadow: var(--ring);
  }
</style>
