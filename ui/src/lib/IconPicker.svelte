<script lang="ts">
  // Searchable icon grid: brand logos plus general icons, filterable by category. Picking one rasterises it
  // to a small PNG and hands the data URL to `onpick`.
  import { SWATCHES, inkFor } from './appearance';
  import {
    type LibIcon,
    iconSvg,
    type IconScope,
    listCategories,
    loadIcons,
    rasteriseIcon,
    scopeIcons,
    searchIcons,
    svgUrl,
  } from './iconlib';

  interface Props {
    /** The box colour the icon will sit on; decides the default tint of mono logos. */
    background?: string | null;
    /** Tint for single-colour icons when there is no background colour to contrast with. */
    fallbackTint?: string;
    /** What to offer. `'all'` keeps the service Appearance tab as it was. */
    scope?: IconScope;
    /** Focus the search box on mount; turn off when embedded next to other inputs. */
    autofocus?: boolean;
    /** Icon colour for single-colour icons; `null` picks a readable one automatically. */
    tint?: string | null;
    /** Show the icon colour row here; turn off when the parent renders its own. */
    showTint?: boolean;
    onpick: (image: string) => void | Promise<void>;
  }

  const PAGE = 120;

  let {
    background = null,
    fallbackTint = '#ffffff',
    scope = 'all',
    autofocus = true,
    tint = $bindable(null),
    showTint = true,
    onpick,
  }: Props = $props();

  let icons = $state<LibIcon[] | null>(null);
  let loadError = $state<string | null>(null);
  let query = $state('');
  let category = $state('');
  let shown = $state(PAGE);
  // `null` = pick the readable ink for the background.
  let busy = $state(false);
  let error = $state<string | null>(null);

  const effectiveTint = $derived(tint ?? inkFor(background) ?? fallbackTint);
  const pool = $derived(icons ? scopeIcons(icons, scope) : []);
  // The logo sets carry no categories of their own, so that scope shows search only.
  const categories = $derived(scope === 'logos' ? [] : listCategories(pool));
  const results = $derived(searchIcons(pool, query, category, 2000));
  const visible = $derived(results.slice(0, shown));
  const hasMono = $derived(visible.some((icon) => icon.mono));

  $effect(() => {
    loadIcons().then(
      (list) => (icons = list),
      (err) => (loadError = String(err)),
    );
  });

  $effect(() => {
    void query;
    void category;
    shown = PAGE;
  });

  async function pick(icon: LibIcon) {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await onpick(await rasteriseIcon(icon, effectiveTint));
    } catch (err) {
      error = `That icon could not be used (${String(err)})`;
    } finally {
      busy = false;
    }
  }
</script>

<div class="picker" data-testid="icon-picker">
  {#if showTint && hasMono}
    <div class="picker-tints" role="group" aria-label="Icon colour">
      <span class="picker-label">Icon colour</span>
      <button
        type="button"
        class="tint auto"
        class:selected={tint === null}
        title="Automatic"
        aria-label="Automatic icon colour"
        onclick={() => (tint = null)}
      >
        A
      </button>
      {#each SWATCHES as swatch (swatch)}
        <button
          type="button"
          class="tint"
          class:selected={tint === swatch}
          style:background={swatch}
          title={swatch}
          aria-label={`Icon colour ${swatch}`}
          onclick={() => (tint = swatch)}
        ></button>
      {/each}
    </div>
  {/if}
  <div class="picker-bar">
  <!-- svelte-ignore a11y_autofocus -->
    <input
      type="search"
      class="picker-search"
      placeholder="Search icons, e.g. slack, mail, calendar"
      aria-label="Search icons"
      data-testid="icon-search"
      autocomplete="off"
      {autofocus}
      bind:value={query}
    />
    {#if categories.length > 0}
    <select
      class="picker-category"
      aria-label="Category"
      data-testid="icon-category"
      bind:value={category}
    >
      <option value="">All categories</option>
      {#each categories as cat (cat.name)}
        <option value={cat.name}>{cat.name} ({cat.count})</option>
      {/each}
    </select>
    {/if}
  </div>
  {#if loadError}
    <p class="picker-note error" role="alert">The icon library did not load ({loadError}).</p>
  {:else if !icons}
    <p class="picker-note">Loading icons...</p>
  {:else if results.length === 0}
    <p class="picker-note">No icons match.</p>
  {:else}
    <div class="picker-grid" role="listbox" aria-label="Icons">
      {#each visible as icon (icon.set + ':' + icon.name)}
        <button
          type="button"
          class="picker-item"
          style:background={background ?? undefined}
          role="option"
          aria-selected="false"
          title={icon.name}
          aria-label={icon.name}
          disabled={busy}
          onclick={() => pick(icon)}
        >
          <img
            src={svgUrl(iconSvg(icon, effectiveTint))}
            alt=""
            loading="lazy"
            draggable="false"
          />
        </button>
      {/each}
    </div>
    <div class="picker-foot">
      <span>{results.length} icons</span>
      {#if results.length > shown}
        <button type="button" onclick={() => (shown += PAGE)}>Show more</button>
      {/if}
    </div>
  {/if}
  {#if error}
    <p class="picker-note error" role="alert">{error}</p>
  {/if}
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    gap: 8px;
    min-width: 0;
  }
  .picker-bar {
    display: flex;
    gap: 8px;
  }
  .picker-search {
    flex: 1;
    min-width: 0;
    padding: 6px 8px;
    border: 1px solid var(--border);
    border-radius: 7px;
    background: var(--surface);
    color: var(--text);
    font: inherit;
  }
  .picker-category {
    flex: none;
    width: 200px;
    padding: 5px 8px;
    border: 1px solid var(--border);
    border-radius: 7px;
    background: var(--surface);
    color: var(--text);
    font: inherit;
  }
  .picker-tints {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
  }
  .picker-label {
    flex: 1 0 100%;
    font-size: 11px;
    color: var(--muted);
  }
  .tint {
    width: 18px;
    height: 18px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 50%;
    font-size: 10px;
    cursor: pointer;
  }
  .tint.auto {
    background: var(--surface);
    color: var(--muted);
  }
  .tint.selected {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .picker-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(44px, 1fr));
    gap: 4px;
    max-height: 260px;
    overflow-y: auto;
    padding: 2px;
  }
  .picker-item {
    height: 44px;
    padding: 6px;
    border: 1px solid transparent;
    border-radius: 8px;
    background: var(--border);
    cursor: pointer;
  }
  .picker-item:hover:not(:disabled) {
    border-color: var(--accent);
  }
  .picker-item img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .picker-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 11px;
    color: var(--muted);
  }
  .picker-note {
    margin: 0;
    font-size: 12px;
    color: var(--muted);
  }
  .picker-note.error {
    color: var(--danger-solid);
  }
</style>
