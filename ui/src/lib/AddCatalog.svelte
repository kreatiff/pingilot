<script lang="ts">
  // Step 1 of Add service: pick a recipe or a custom website. Fills the area right of the rail.
  import type { RecipeSummary, ServiceSummary } from './api';
  import { cardSubline, categoriesOf, categoryOf, countByRecipe, filterRecipes, CUSTOM_CATEGORY } from './catalog';

  interface Props {
    recipes: RecipeSummary[];
    /** Every service in every workspace, for the "N added" counts. */
    services: ServiceSummary[];
    onpick: (choice: RecipeSummary | 'custom') => void;
    onclose: () => void;
  }

  let { recipes, services, onpick, onclose }: Props = $props();

  let query = $state('');
  let category = $state<string | null>(null);

  const categories = $derived(categoriesOf(recipes));
  const counts = $derived(countByRecipe(services));
  const shown = $derived(filterRecipes(recipes, query, category));
  const showCustom = $derived(
    category === null && (!query.trim() || 'custom website'.includes(query.trim().toLowerCase())),
  );

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }
  function focusOnMount(node: HTMLElement) {
    node.focus();
  }
  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.preventDefault();
      onclose();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="ac-screen"
  role="region"
  aria-label="Add service"
  data-testid="add-catalog"
  tabindex="-1"
  onkeydown={onKeydown}
>
  <button type="button" class="ac-close" aria-label="Close" onclick={onclose}>
    <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" /></svg>
  </button>
  <div class="ac-scroll">
    <div class="ac-body">
      <header class="ac-head">
        <h2>Add service</h2>
        <p>Pick an app. You can fine-tune it on the next step, or add it as it is.</p>
      </header>

      <div class="ac-filters">
        <label class="ac-search">
          <svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="M20 20l-3.5-3.5" /></svg>
          <input
            type="search"
            bind:value={query}
            placeholder={`Search ${recipes.length} services, e.g. slack, outlook`}
            aria-label="Search services"
            use:focusOnMount
          />
        </label>
        <select bind:value={category} aria-label="Category" data-testid="catalog-category">
          <option value={null}>All categories</option>
          {#each categories as c (c)}
            <option value={c}>{c}</option>
          {/each}
        </select>
      </div>

      <div class="ac-grid">
        {#each shown as recipe (recipe.id)}
          <button type="button" class="ac-card" data-testid="catalog-item" onclick={() => onpick(recipe)}>
            <img class="ac-icon" src={svgDataUrl(recipe.iconSvg)} alt="" />
            <span class="ac-text">
              <span class="ac-name">{recipe.name}</span>
              <span class="ac-sub">{cardSubline(categoryOf(recipe.id), counts.get(recipe.id) ?? 0)}</span>
            </span>
            <svg class="ac-chev" viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>
          </button>
        {/each}
        {#if showCustom}
          <button type="button" class="ac-card" data-testid="catalog-custom" onclick={() => onpick('custom')}>
            <span class="ac-icon plus" aria-hidden="true">+</span>
            <span class="ac-text">
              <span class="ac-name">Custom website</span>
              <span class="ac-sub">{CUSTOM_CATEGORY}</span>
            </span>
            <svg class="ac-chev" viewBox="0 0 24 24" aria-hidden="true"><path d="M9 6l6 6-6 6" /></svg>
          </button>
        {/if}
      </div>
      {#if shown.length === 0 && !showCustom}
        <p class="ac-empty">No services match.</p>
      {/if}
    </div>
  </div>
  <footer class="ac-footer">
    <span class="ac-status">
      <span class="ac-dot" aria-hidden="true"></span>
      Choose a service. Every setting has a default, so you can add it straight away.
    </span>
    <button type="button" class="ac-ghost" onclick={onclose}>Cancel</button>
  </footer>
</div>

<style>
  .ac-screen {
    position: fixed;
    z-index: 21;
    top: 0;
    bottom: 0;
    right: 0;
    left: var(--rail-width);
    display: flex;
    flex-direction: column;
    background: var(--bg);
    color: var(--text);
    overflow: hidden;
    outline: none;
  }
  button,
  select,
  input {
    font: inherit;
  }
  svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .ac-close {
    position: absolute;
    top: 14px;
    right: 16px;
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    z-index: 1;
  }
  .ac-close:hover {
    background: var(--hover);
    color: var(--text);
  }
  .ac-close svg {
    width: 16px;
    height: 16px;
  }
  .ac-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 28px 32px;
  }
  .ac-body {
    display: flex;
    flex-direction: column;
    gap: 18px;
    max-width: 1000px;
  }
  .ac-head {
    padding-right: 40px;
  }
  .ac-head h2 {
    margin: 0;
    font-size: 22px;
    font-weight: 650;
  }
  .ac-head p {
    margin: 4px 0 0;
    color: var(--muted);
  }
  .ac-filters {
    display: flex;
    gap: 10px;
  }
  .ac-search {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 14px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--rail-bg);
    color: var(--muted);
  }
  .ac-search:focus-within {
    border-color: var(--accent);
  }
  .ac-search svg {
    width: 16px;
    height: 16px;
    flex: none;
  }
  .ac-search input {
    flex: 1;
    min-width: 0;
    padding: 11px 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--text);
  }
  select {
    min-width: 170px;
    padding: 0 12px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--rail-bg);
    color: var(--text);
  }
  .ac-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 10px;
  }
  .ac-card {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 14px;
    border: 1px solid var(--border);
    border-radius: 14px;
    background: var(--rail-bg);
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .ac-card:hover {
    background: var(--hover);
    border-color: var(--border-strong);
  }
  .ac-icon {
    width: 40px;
    height: 40px;
    flex: none;
    display: grid;
    place-items: center;
    box-sizing: border-box;
    border-radius: 12px;
  }
  .ac-icon.plus {
    background: var(--hover);
    font-size: 20px;
    font-weight: 600;
  }
  .ac-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .ac-name {
    font-weight: 650;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .ac-sub {
    font-size: 12px;
    color: var(--muted);
  }
  .ac-chev {
    width: 16px;
    height: 16px;
    flex: none;
    color: var(--muted);
  }
  .ac-empty {
    color: var(--muted);
  }
  .ac-footer {
    flex: none;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 14px 32px;
    border-top: 1px solid var(--border);
    background: var(--rail-bg);
  }
  .ac-status {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--muted);
  }
  .ac-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--border-strong);
  }
  .ac-ghost {
    padding: 9px 16px;
    border: 1px solid var(--border-strong);
    border-radius: 10px;
    background: transparent;
    color: var(--text);
    cursor: pointer;
  }
  .ac-ghost:hover {
    background: var(--hover);
  }
  .ac-card:focus-visible,
  .ac-ghost:focus-visible,
  .ac-close:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
</style>
