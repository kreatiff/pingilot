<script lang="ts">
  import type { WorkspaceSummary } from './api';
  import { inkFor } from './appearance';
  import { countLabel, workspaceColor, workspaceInitial } from './workspace';
  import WorkspaceSettings from './WorkspaceSettings.svelte';

  interface Props {
    workspaces: WorkspaceSummary[];
    onclose: () => void;
    onswitch: (id: string) => void | Promise<void>;
    /** A workspace was added, changed, moved or removed. */
    onchanged: () => void | Promise<void>;
  }

  const MAX_WORKSPACES = 20;

  let { workspaces, onclose, onswitch, onchanged }: Props = $props();

  // `null` = the dropdown list, 'new' = the creation form, otherwise a workspace id
  // shown on the full workspace settings screen.
  let editing = $state<string | null>(null);
</script>

{#if editing}
  <WorkspaceSettings {workspaces} initialId={editing} {onclose} {onchanged} />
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
              {@render mark(ws.id, ws.name, ws.image, ws.color)}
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
              onclick={() => (editing = ws.id)}
            >
              ✎
            </button>
          </div>
        </li>
      {/each}
    </ul>

    {#if workspaces.length < MAX_WORKSPACES}
      <button type="button" class="ws-new" data-testid="workspace-new" onclick={() => (editing = 'new')}>
        + New workspace
      </button>
    {/if}
  </div>
{/if}

{#snippet mark(
  id: string,
  label: string,
  picture: string | null,
  tile: string | null,
)}
  {#if picture}
    <span class="ws-mark image" style:background={tile ?? undefined} aria-hidden="true">
      <img src={picture} alt="" draggable="false" />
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

<style>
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
</style>
