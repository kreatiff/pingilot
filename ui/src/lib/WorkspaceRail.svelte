<script lang="ts">
  // The workspace list that opens under the chip inside the rail: one tile per
  // workspace, with edit and add buttons at the bottom of the section.
  import type { WorkspaceSummary } from './api';
  import { inkFor } from './appearance';
  import { countLabel, workspaceColor, workspaceInitial } from './workspace';

  interface Props {
    workspaces: WorkspaceSummary[];
    onswitch: (id: string) => void | Promise<void>;
    /** Edit the workspace that is on screen. */
    onedit: () => void;
    onadd: () => void;
  }

  const MAX_WORKSPACES = 20;

  let { workspaces, onswitch, onedit, onadd }: Props = $props();
</script>

<div class="wr" role="group" aria-label="Workspaces" data-testid="workspace-menu">
  <ul class="wr-list">
    {#each workspaces as ws (ws.id)}
      <li>
        <button
          type="button"
          class="wr-tile"
          class:active={ws.isActive}
          data-testid="workspace-row"
          title={ws.name}
          aria-label={ws.name}
          aria-current={ws.isActive ? 'true' : undefined}
          onclick={() => onswitch(ws.id)}
        >
          {#if ws.image}
            <span class="wr-mark image" style:background={ws.color ?? undefined} aria-hidden="true">
              <img src={ws.image} alt="" draggable="false" />
            </span>
          {:else}
            <span
              class="wr-mark"
              style:background={ws.color ?? workspaceColor(ws.id)}
              style:color={inkFor(ws.color)}
              aria-hidden="true"
            >
              {workspaceInitial(ws.name)}
            </span>
          {/if}
          {#if ws.unreadDirect > 0}
            <span class="wr-badge">{countLabel(ws.unreadDirect)}</span>
          {:else if ws.unreadIndirect > 0}
            <span class="wr-dot" aria-hidden="true"></span>
          {/if}
        </button>
      </li>
    {/each}
  </ul>
  <div class="wr-actions">
    <button
      type="button"
      class="wr-btn"
      title="Edit workspace"
      aria-label="Edit workspace"
      data-testid="workspace-edit"
      onclick={onedit}
    >
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M4 20h4L19 9a2.8 2.8 0 0 0-4-4L4 16v4zM13.5 6.5l4 4" />
      </svg>
    </button>
    {#if workspaces.length < MAX_WORKSPACES}
      <button
        type="button"
        class="wr-btn"
        title="New workspace"
        aria-label="New workspace"
        data-testid="workspace-new"
        onclick={onadd}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
      </button>
    {/if}
  </div>
</div>

<style>
  .wr {
    flex: none;
    width: 52px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    padding: 6px 0;
    box-sizing: border-box;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--hover);
    animation: wr-open var(--t-slow) ease-out;
  }
  @keyframes wr-open {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
    to {
      opacity: 1;
      transform: none;
    }
  }
  .wr-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .wr-tile {
    position: relative;
    width: 38px;
    height: 38px;
    display: grid;
    place-items: center;
    padding: 2px;
    box-sizing: border-box;
    border: 2px solid transparent;
    border-radius: 12px;
    background: transparent;
    cursor: pointer;
  }
  .wr-tile:hover {
    background: var(--hover);
  }
  .wr-tile.active {
    border-color: var(--accent);
  }
  .wr-mark {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    box-sizing: border-box;
    border-radius: 9px;
    color: #fff;
    font-size: 16px;
    font-weight: 650;
    pointer-events: none;
  }
  .wr-mark.image {
    padding: 4px;
    /* Fixed 1fr track: an auto track grows to the image's natural size and spills out of the bottom. */
    grid-template: minmax(0, 1fr) / minmax(0, 1fr);
  }
  .wr-mark.image img {
    width: 100%;
    height: 100%;
    min-height: 0;
    min-width: 0;
    object-fit: contain;
  }
  .wr-badge {
    position: absolute;
    top: -4px;
    right: -4px;
    min-width: 16px;
    height: 16px;
    padding: 0 4px;
    box-sizing: border-box;
    border-radius: 999px;
    background: var(--danger-solid);
    color: #fff;
    font-size: 10px;
    font-weight: 700;
    line-height: 16px;
    text-align: center;
  }
  .wr-dot {
    position: absolute;
    top: 0;
    right: 0;
    width: 9px;
    height: 9px;
    border-radius: 999px;
    background: var(--danger-solid);
  }
  .wr-actions {
    display: flex;
    gap: 4px;
    padding-top: 6px;
    border-top: 1px solid var(--border);
  }
  .wr-btn {
    width: 22px;
    height: 22px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .wr-btn svg {
    width: 15px;
    height: 15px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .wr-btn:hover {
    background: var(--border);
    color: var(--text);
  }
  .wr-tile:focus-visible,
  .wr-btn:focus-visible {
    outline: none;
    box-shadow: var(--ring);
  }
</style>
