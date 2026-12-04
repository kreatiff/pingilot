<script lang="ts">
  // One workspace in the rail: an open container holding its services, or a collapsed tile.
  import type { Snippet } from 'svelte';
  import { slide } from 'svelte/transition';
  import type { ServiceSummary } from './api';
  import { inkFor, workspaceTints } from './appearance';
  import {
    folderAriaLabel,
    folderTooltip,
    rowPosition,
    type RailFolder,
  } from './rail';
  import { countLabel, workspaceColorHex, workspaceInitial } from './workspace';

  interface Props {
    folder: RailFolder;
    focusKey: string | null;
    tile: Snippet<[ServiceSummary, number]>;
    ontoggle: () => void;
    onexpand: () => void;
    onadd: () => void;
    /** Right-click on the header or collapsed tile: open this workspace's settings. */
    onsettings: () => void;
  }

  let { folder, focusKey, tile, ontoggle, onexpand, onadd, onsettings }: Props = $props();

  let dark = $state(
    typeof matchMedia === 'function' ? matchMedia('(prefers-color-scheme: dark)').matches : true,
  );
  $effect(() => {
    if (typeof matchMedia !== 'function') return;
    const mq = matchMedia('(prefers-color-scheme: dark)');
    const update = () => (dark = mq.matches);
    mq.addEventListener('change', update);
    return () => mq.removeEventListener('change', update);
  });

  // Expand and collapse slide for ~150 ms; none with reduced motion.
  const reduceMotion = () =>
    typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
  const slideOpts = () => ({ duration: reduceMotion() ? 0 : 150 });

  const ws = $derived(folder.workspace);
  const hex = $derived(ws.color ?? workspaceColorHex(ws.id));
  const tints = $derived(workspaceTints(hex, dark));
  const vars = $derived(
    `--tint:${tints.tint};--ws:${hex}`,
  );
  const rows = $derived(folder.services.length + 2);

  function onContext(event: MouseEvent) {
    event.preventDefault();
    onsettings();
  }

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }
</script>

{#snippet glyph()}
  {#if ws.image}
    <img class="g-img" src={ws.image} alt="" draggable="false" />
  {:else}
    <span class="g-letter" style:background={hex} style:color={inkFor(hex)}>
      {workspaceInitial(ws.name)}
    </span>
  {/if}
{/snippet}

{#if folder.open}
  <div
    class="folder"
    role="group"
    aria-label={ws.name}
    style={vars}
    data-testid="workspace-folder"
    transition:slide={slideOpts()}
  >
    <div class="row {rowPosition(0, rows)}">
      <button
        type="button"
        class="header"
        data-rail-key={`h:${ws.id}`}
        data-testid="workspace-header"
        tabindex={focusKey === `h:${ws.id}` ? 0 : -1}
        title={folderTooltip(folder)}
        aria-label={folderAriaLabel(folder)}
        aria-expanded="true"
        onclick={ontoggle}
        oncontextmenu={onContext}
      >
        {@render glyph()}
      </button>
    </div>
    {#each folder.services as service, i (service.id)}
      <div class="row {rowPosition(i + 1, rows)}">{@render tile(service, i)}</div>
    {/each}
    <div class="row bottom">
      <button
        type="button"
        class="add-tile"
        data-rail-key={`a:${ws.id}`}
        data-testid="folder-add"
        tabindex={focusKey === `a:${ws.id}` ? 0 : -1}
        title="Add service"
        aria-label={`Add service to ${ws.name}`}
        onclick={onadd}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
      </button>
    </div>
  </div>
{:else}
  <div class="closed" style={vars} transition:slide={slideOpts()}>
    <button
      type="button"
      class="tile"
      class:active={folder.active}
      data-rail-key={`t:${ws.id}`}
      data-testid="workspace-tile"
      tabindex={focusKey === `t:${ws.id}` ? 0 : -1}
      title={folderTooltip(folder)}
      aria-label={folderAriaLabel(folder)}
      aria-expanded="false"
      onclick={onexpand}
      oncontextmenu={onContext}
    >
      <span class="grid" aria-hidden="true">
        {#each folder.previews as s, n (n)}
          {#if s}
            <span class="mini" style:background={s.appearance.background ?? 'var(--bg)'}>
              {#if s.appearance.image}
                <img src={s.appearance.image} alt="" draggable="false" />
              {:else if s.iconSvg}
                <img src={svgDataUrl(s.iconSvg)} alt="" draggable="false" />
              {/if}
            </span>
          {:else}
            <span class="mini empty"></span>
          {/if}
        {/each}
      </span>
      {#if folder.unreadDirect > 0}
        <span class="pill">{countLabel(folder.unreadDirect)}</span>
      {:else if folder.unreadIndirect > 0}
        <span class="dot" aria-hidden="true"></span>
      {/if}
    </button>
    <span class="name" class:active={folder.active}>{ws.name}</span>
  </div>
{/if}

<style>
  /* A neutral, slightly darker inset behind the services; the workspace colour stays on its glyph. */
  .folder,
  .closed {
    --f: rgba(0, 0, 0, 0.28);
    --fs: rgba(0, 0, 0, 0.28);
    --e: var(--border);
  }
  @media (prefers-color-scheme: light) {
    .folder,
    .closed {
      --f: rgba(28, 35, 51, 0.07);
      --fs: rgba(28, 35, 51, 0.07);
    }
  }
  .folder {
    width: 56px;
    margin: 0 4px;
    display: flex;
    flex-direction: column;
  }
  .row {
    box-sizing: border-box;
    display: flex;
    justify-content: center;
    padding: 0 4px 5px;
    background: var(--f);
    border: 0 solid var(--e);
    border-left-width: 1px;
    border-right-width: 1px;
  }
  .row.top,
  .row.only {
    /* No gap above the header: its hover fill reaches the container's top border. */
    padding: 0 0 5px;
    border-top-width: 1px;
    border-radius: 18px 18px 0 0;
  }
  .row.bottom {
    padding: 0;
    border-bottom-width: 1px;
    border-radius: 0 0 18px 18px;
  }
  .header {
    width: 100%;
    height: 36px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: 17px 17px 6px 6px;
    background: transparent;
    cursor: pointer;
  }
  .header:hover {
    background: rgba(232, 235, 242, 0.07);
  }
  .g-img,
  .g-letter {
    width: 26px;
    height: 26px;
    border-radius: 4px;
    object-fit: contain;
  }
  .g-letter {
    display: grid;
    place-items: center;
    font-size: 15px;
    font-weight: 700;
    /* The tint gives the glyph a 3:1 edge against the folder fill. */
    box-shadow: 0 0 0 1px var(--tint);
  }
  /* Small bar flush with the container's bottom border. */
  .add-tile {
    width: 100%;
    height: 28px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: 6px 6px 17px 17px;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .add-tile:hover {
    color: var(--text);
    background: rgba(232, 235, 242, 0.07);
  }
  .add-tile svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
  }
  .header:focus-visible,
  .tile:focus-visible,
  .add-tile:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .closed {
    width: 64px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }
  .tile {
    position: relative;
    width: 44px;
    height: 44px;
    box-sizing: border-box;
    display: grid;
    place-items: center;
    padding: 0;
    border-radius: 14px;
    border: 1px solid var(--e);
    background: var(--fs);
    cursor: pointer;
  }
  .tile:hover {
    filter: brightness(1.15);
  }
  .tile.active {
    box-shadow:
      0 0 0 2px var(--rail-bg),
      0 0 0 4px var(--accent);
  }
  .tile.active::before {
    content: '';
    position: absolute;
    left: -10px;
    top: 50%;
    width: 4px;
    height: 24px;
    margin-top: -12px;
    border-radius: 0 4px 4px 0;
    background: var(--accent);
  }
  .grid {
    display: grid;
    grid-template-columns: 16px 16px;
    gap: 3px;
    pointer-events: none;
  }
  .mini {
    width: 16px;
    height: 16px;
    box-sizing: border-box;
    display: grid;
    place-items: center;
    border-radius: 5px;
    overflow: hidden;
  }
  .mini img {
    width: 12px;
    height: 12px;
    display: block;
  }
  .mini.empty {
    background: rgba(232, 235, 242, 0.12);
  }
  .name {
    max-width: 58px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 10.5px;
    font-weight: 600;
    color: var(--muted);
  }
  .name.active {
    font-weight: 700;
    color: var(--text);
  }
  .pill {
    position: absolute;
    top: -6px;
    right: -6px;
    min-width: 18px;
    height: 18px;
    box-sizing: border-box;
    padding: 0 5px;
    border-radius: 999px;
    border: 2px solid var(--rail-bg);
    background: var(--accent);
    color: var(--accent-ink);
    font-size: 10px;
    font-weight: 700;
    line-height: 14px;
    text-align: center;
    pointer-events: none;
  }
  .dot {
    position: absolute;
    top: -4px;
    right: -4px;
    width: 14px;
    height: 14px;
    box-sizing: border-box;
    border-radius: 999px;
    border: 3px solid var(--rail-bg);
    background: var(--accent);
    pointer-events: none;
  }
</style>
