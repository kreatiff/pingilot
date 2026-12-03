<script lang="ts">
  // One 44x44 service tile in the rail, with the corner badge system.
  import type { ServiceSummary } from './api';
  import { inkFor } from './appearance';
  import { serviceTooltip } from './rail';

  interface Props {
    service: ServiceSummary;
    /** Position in its workspace, for the Ctrl+N hint. */
    index: number;
    /** Account label shown in the tooltip (the name minus the recipe's own name). */
    label?: string;
    /** One-letter same-app marker, bottom right. */
    letter?: string | null;
    focusKey: string | null;
    dragging?: boolean;
    dropBefore?: boolean;
    dropAfter?: boolean;
    dragDy?: number;
    onclick: () => void;
    oncontextmenu: (event: MouseEvent) => void;
    onpointerdown: (event: PointerEvent) => void;
    onpointermove: (event: PointerEvent) => void;
    onpointerup: () => void;
  }

  let {
    service,
    index,
    label,
    letter = null,
    focusKey,
    dragging = false,
    dropBefore = false,
    dropAfter = false,
    dragDy = 0,
    onclick,
    oncontextmenu,
    onpointerdown,
    onpointermove,
    onpointerup,
  }: Props = $props();

  const key = $derived(`s:${service.id}`);
  const dimmed = $derived(service.state === 'unloaded' || service.state === 'suspended');
  const crashed = $derived(service.enabled && service.state === 'crashed');
  const sleeping = $derived(service.enabled && service.state === 'suspended');
  const muted = $derived(service.enabled && !service.notificationsEnabled);
  const media = $derived(service.capturingMedia ? 'mic' : service.audible ? 'sound' : null);

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }
  function initial(name: string): string {
    return name.trim().charAt(0).toUpperCase() || '?';
  }
  const aria = $derived(
    [
      label ? `${service.name}, ${label}` : service.name,
      service.directCount > 0 ? `${service.directCount} unread` : '',
      !service.enabled ? 'disabled' : '',
    ]
      .filter(Boolean)
      .join(', '),
  );
</script>

<button
  type="button"
  class="service"
  class:active={service.active}
  class:dimmed={dimmed || service.state === 'unloaded'}
  class:disabled={!service.enabled}
  class:dragging
  class:drop-before={dropBefore}
  class:drop-after={dropAfter}
  data-rail-key={key}
  data-testid="service-tile"
  style:background={service.appearance.background ?? undefined}
  style:transform={dragging ? `translateY(${dragDy}px) scale(0.96)` : undefined}
  tabindex={focusKey === key ? 0 : -1}
  title={serviceTooltip(service, index, label)}
  aria-label={aria}
  aria-current={service.active ? 'true' : undefined}
  {onclick}
  {oncontextmenu}
  {onpointerdown}
  {onpointermove}
  {onpointerup}
  onpointercancel={onpointerup}
>
  {#if service.appearance.image}
    <img class="glyph custom" src={service.appearance.image} alt="" draggable="false" />
  {:else if service.appearance.text}
    <span class="avatar" style:color={inkFor(service.appearance.background)}>
      {service.appearance.text}
    </span>
  {:else if service.iconSvg}
    <img class="glyph" src={svgDataUrl(service.iconSvg)} alt="" draggable="false" />
  {:else}
    <span class="avatar" style:color={inkFor(service.appearance.background)}>
      {initial(service.name)}
    </span>
  {/if}

  {#if service.directCount > 0}
    <span class="pill">{service.unreadLabel || service.directCount}</span>
  {:else if service.indirectCount > 0}
    <span class="dot" aria-hidden="true"></span>
  {/if}

  {#if crashed}
    <span class="corner tl danger" aria-hidden="true">
      <svg viewBox="0 0 24 24"><path d="M12 4l9 16H3z" /><path d="M12 10v4M12 17.5v.5" /></svg>
    </span>
  {:else if sleeping}
    <span class="corner tl" aria-hidden="true">
      <svg viewBox="0 0 24 24"><path d="M20 14.5A8 8 0 0 1 9.5 4 8 8 0 1 0 20 14.5z" /></svg>
    </span>
  {/if}
  {#if media}
    <span class="corner bl" aria-hidden="true">
      <svg viewBox="0 0 24 24">
        {#if media === 'mic'}
          <rect x="9" y="3" width="6" height="11" rx="3" /><path d="M5 11a7 7 0 0 0 14 0M12 18v3" />
        {:else}
          <path d="M4 9v6h4l5 4V5L8 9zM16 9a4 4 0 0 1 0 6" />
        {/if}
      </svg>
    </span>
  {:else if muted}
    <span class="corner bl" aria-hidden="true">
      <svg viewBox="0 0 24 24">
        <path d="M6 9a6 6 0 0 1 12 0c0 6 2 7.5 2 7.5H4S6 15 6 9z" /><path d="M4 4l16 16" />
      </svg>
    </span>
  {/if}
  {#if letter}
    <span class="corner br letter" aria-hidden="true">{letter}</span>
  {/if}
</button>

<style>
  .service {
    position: relative;
    flex: none;
    width: 44px;
    height: 44px;
    box-sizing: border-box;
    border-radius: 13px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 0;
    touch-action: none;
    user-select: none;
    transition:
      background-color var(--t) ease,
      transform var(--t) ease,
      opacity var(--t) ease;
  }
  .service:hover {
    background: var(--hover);
  }
  .service.active {
    box-shadow:
      0 0 0 2px var(--rail-bg),
      0 0 0 4px var(--accent);
  }
  /* Active bar on the rail's left edge: the tile sits 10px in, so reach back 10px. */
  .service.active::before {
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
  .service.dimmed {
    opacity: 0.55;
  }
  .service.dimmed:hover {
    opacity: 0.85;
  }
  .service.disabled {
    filter: grayscale(1);
    opacity: 0.55;
    cursor: default;
  }
  .service:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .service.dragging {
    opacity: 0.85;
    cursor: grabbing;
    z-index: 2;
    box-shadow: var(--shadow);
    transition: none;
  }
  .service.drop-before::after,
  .service.drop-after::after {
    content: '';
    position: absolute;
    left: 2px;
    right: 2px;
    height: 3px;
    border-radius: 3px;
    background: var(--accent-strong);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }
  .service.drop-before::after {
    top: -5px;
  }
  .service.drop-after::after {
    bottom: -5px;
  }
  .glyph {
    width: 26px;
    height: 26px;
    display: block;
    /* The button must be the pointer target: a draggable <img> starts a native drag. */
    pointer-events: none;
    -webkit-user-drag: none;
  }
  .glyph.custom {
    width: 32px;
    height: 32px;
    border-radius: 8px;
    object-fit: cover;
  }
  .avatar {
    pointer-events: none;
    font-weight: 700;
    font-size: 17px;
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
  .corner {
    position: absolute;
    width: 18px;
    height: 18px;
    box-sizing: border-box;
    display: grid;
    place-items: center;
    border-radius: 999px;
    border: 2px solid var(--rail-bg);
    background: var(--rail-bg);
    color: var(--text);
    pointer-events: none;
  }
  .corner.tl {
    top: -6px;
    left: -6px;
  }
  .corner.bl {
    bottom: -6px;
    left: -6px;
  }
  .corner.br {
    bottom: -6px;
    right: -6px;
    background: var(--text);
    color: var(--rail-bg);
    font-size: 10px;
    font-weight: 700;
    line-height: 1;
  }
  .corner.danger {
    background: var(--danger);
    color: var(--rail-bg);
  }
  .corner svg {
    width: 11px;
    height: 11px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2.2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  @media (prefers-reduced-motion: reduce) {
    .service {
      transition: none;
    }
  }
</style>
