<script lang="ts">
  // The notification inbox: what arrived while the user was not looking.
  // Titles and bodies come from untrusted pages: render them as text only, never {@html}.
  import { onMount, tick } from 'svelte';
  import type { InboxEntry, ServiceSummary } from './api';
  import { inkFor } from './appearance';
  import { formatWhen, nextRow } from './inbox';

  interface Props {
    entries: InboxEntry[];
    services: ServiceSummary[];
    error: string | null;
    onopen: (entry: InboxEntry) => void;
    ondismiss: (entry: InboxEntry) => Promise<void>;
    onclear: () => void;
    onclose: () => void;
  }

  let { entries, services, error, onopen, ondismiss, onclear, onclose }: Props = $props();

  const byId = $derived(new Map(services.map((s) => [s.id, s])));
  let screenEl = $state<HTMLElement | null>(null);
  let listEl = $state<HTMLElement | null>(null);
  // The one row that is a tab stop.
  let focusId = $state<number | null>(null);
  const tabStop = $derived(entries.some((e) => e.id === focusId) ? focusId : entries[0]?.id);

  let now = $state(Date.now());
  onMount(() => {
    if (!focusRow(0)) screenEl?.focus();
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  function focusRow(index: number): boolean {
    const row = listEl?.querySelectorAll<HTMLElement>('.open')[index];
    row?.focus();
    return row !== undefined;
  }

  async function dismiss(entry: InboxEntry) {
    const index = entries.findIndex((e) => e.id === entry.id);
    await ondismiss(entry);
    await tick();
    // Keep the keyboard where it was: the next row, else the last one, else the screen.
    if (!focusRow(Math.min(index, entries.length - 1))) screenEl?.focus();
  }

  function clearAll() {
    onclear();
    screenEl?.focus(); // the button is about to go away
  }

  function onKeydown(event: KeyboardEvent) {
    const id = Number((event.target as HTMLElement).closest<HTMLElement>('li')?.dataset.id);
    const index = entries.findIndex((e) => e.id === id);
    const entry = entries[index];
    if (!entry || event.altKey || event.ctrlKey || event.metaKey) return;
    if (event.key === 'Delete') {
      event.preventDefault();
      void dismiss(entry);
      return;
    }
    const next = nextRow(index, entries.length, event.key);
    if (next === null) return;
    event.preventDefault();
    focusRow(next);
  }

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }
</script>

<div
  class="inbox"
  role="region"
  aria-label="Notification inbox"
  data-testid="inbox-screen"
  tabindex="-1"
  bind:this={screenEl}
>
  <div class="column">
    <header>
      <h1>Inbox</h1>
      {#if entries.length > 0}
        <button type="button" class="plain" data-testid="inbox-clear" onclick={clearAll}>
          Clear all
        </button>
      {/if}
      <button type="button" class="icon" title="Close" aria-label="Close" onclick={onclose}>
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
      </button>
    </header>

    {#if error}<p class="error" role="alert">{error}</p>{/if}

    {#if entries.length === 0}
      <div class="none" data-testid="inbox-empty">
        <p class="none-title">Nothing missed</p>
        <p>
          Notifications you miss, or that do not disturb holds back, show up here. The list clears
          when Pingilot quits.
        </p>
      </div>
    {:else}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <ul bind:this={listEl} onkeydown={onKeydown}>
        {#each entries as entry (entry.id)}
          {@const service = byId.get(entry.serviceId)}
          <li class:read={entry.read} data-id={entry.id} onfocusin={() => (focusId = entry.id)}>
            <button
              type="button"
              class="open"
              data-testid="inbox-entry"
              tabindex={tabStop === entry.id ? 0 : -1}
              onclick={() => onopen(entry)}
            >
              <span class="glyph" style:background={service?.appearance.background ?? undefined}>
                {#if service?.appearance.image}
                  <img src={service.appearance.image} alt="" />
                {:else if service?.iconSvg && !service.appearance.text}
                  <img src={svgDataUrl(service.iconSvg)} alt="" />
                {:else}
                  <span style:color={inkFor(service?.appearance.background ?? null)}>
                    {service?.appearance.text || service?.name.trim().charAt(0).toUpperCase() || '?'}
                  </span>
                {/if}
              </span>
              <span class="text">
                <span class="meta">
                  {#if !entry.read}<span class="sr">Unread,</span>{/if}
                  <span class="name">{service?.name ?? 'Service'}</span>
                  <span>{formatWhen(entry.receivedAtMs, now)}</span>
                  {#if entry.count > 1}<span>{entry.count} messages</span>{/if}
                  {#if entry.heldByDnd}<span>Held by do not disturb</span>{/if}
                </span>
                <span class="title">{entry.title}</span>
                {#if entry.body}<span class="body">{entry.body}</span>{/if}
              </span>
              {#if !entry.read}<span class="unread" aria-hidden="true"></span>{/if}
            </button>
            <button
              type="button"
              class="icon"
              title="Dismiss (Delete)"
              aria-label="Dismiss notification from {service?.name ?? 'service'}"
              tabindex={tabStop === entry.id ? 0 : -1}
              onclick={() => dismiss(entry)}
            >
              <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .inbox {
    position: fixed;
    z-index: 21;
    inset: 0 0 0 var(--rail-width);
    overflow-y: auto;
    background: var(--bg);
    color: var(--text);
    outline: none;
  }
  .column {
    max-width: 720px;
    margin: 0 auto;
    padding: 24px 24px 40px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 12px;
  }
  h1 {
    flex: 1;
    margin: 0;
    font-size: 20px;
    font-weight: 650;
  }
  button {
    font: inherit;
    color: inherit;
    border: 0;
    background: transparent;
    cursor: pointer;
  }
  button:focus-visible {
    outline: none;
    box-shadow: var(--ring);
  }
  .plain {
    padding: 6px 12px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
  }
  .plain:hover,
  .icon:hover {
    background: var(--hover);
  }
  .icon {
    flex: none;
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border-radius: var(--radius-md);
    color: var(--muted);
  }
  .icon svg {
    width: 16px;
    height: 16px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 4px;
    border-bottom: 1px solid var(--border);
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px 8px;
    border-radius: var(--radius-md);
    text-align: left;
  }
  .open:hover {
    background: var(--hover);
  }
  .glyph {
    flex: none;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 10px;
    overflow: hidden;
    font-weight: 650;
  }
  .glyph img {
    width: 28px;
    height: 28px;
    object-fit: contain;
  }
  .text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 2px 10px;
    font-size: 12px;
    color: var(--muted);
  }
  .name {
    font-weight: 600;
  }
  .title {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .body {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
    overflow-wrap: anywhere;
  }
  .read .title,
  .read .body {
    font-weight: 400;
    color: var(--muted);
  }
  .read .glyph {
    opacity: 0.6;
  }
  .unread {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent-strong);
  }
  .none {
    padding: 64px 0;
    text-align: center;
    color: var(--muted);
  }
  .none-title {
    color: var(--text);
    font-size: 16px;
    font-weight: 600;
  }
  .error {
    color: var(--danger);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
