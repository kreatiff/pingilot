<script lang="ts">
  import { ONBOARDING_STEPS } from './onboarding';

  let { ondone }: { ondone: () => void } = $props();

  let step = $state(0);
  const last = $derived(step === ONBOARDING_STEPS.length - 1);
  const current = $derived(ONBOARDING_STEPS[step] ?? ONBOARDING_STEPS[0]!);

  function next() {
    if (last) ondone();
    else step += 1;
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.defaultPrevented) return;
    if (event.key === 'ArrowRight') next();
    else if (event.key === 'ArrowLeft' && step > 0) step -= 1;
  }
</script>

<svelte:window onkeydown={onKeydown} />

<main class="onboarding" role="region" aria-label="Welcome" data-testid="onboarding">
  <div class="card">
    <div class="art" aria-hidden="true">
      {#if step === 0}
        <svg viewBox="0 0 24 24"><path d="M12 2l2.2 6.8L21 11l-6.8 2.2L12 20l-2.2-6.8L3 11l6.8-2.2z" /></svg>
      {:else if step === 1}
        <svg viewBox="0 0 24 24"><rect x="4" y="4" width="7" height="7" rx="2" /><rect x="13" y="4" width="7" height="7" rx="2" /><rect x="4" y="13" width="7" height="7" rx="2" /><rect x="13" y="13" width="7" height="7" rx="2" /></svg>
      {:else}
        <svg viewBox="0 0 24 24"><path d="M12 3l9 5-9 5-9-5 9-5z" /><path d="M3 13l9 5 9-5" /></svg>
      {/if}
    </div>
    <h1 data-testid="onboarding-title">{current.title}</h1>
    <p>{current.body}</p>

    <div class="dots" role="img" aria-label={`Step ${step + 1} of ${ONBOARDING_STEPS.length}`}>
      {#each ONBOARDING_STEPS as _, i (i)}
        <span class="dot" class:on={i === step}></span>
      {/each}
    </div>

    <div class="actions">
      {#if !last}
        <button type="button" class="ghost" data-testid="onboarding-skip" onclick={ondone}>
          Skip
        </button>
      {/if}
      {#if step > 0}
        <button type="button" data-testid="onboarding-back" onclick={() => (step -= 1)}>
          Back
        </button>
      {/if}
      <button type="button" class="primary" data-testid="onboarding-next" onclick={next}>
        {last ? 'Add your first service' : 'Next'}
      </button>
    </div>
  </div>
</main>

<style>
  .onboarding {
    display: grid;
    place-items: center;
    padding: 24px;
    background: var(--bg);
    color: var(--muted);
  }
  .card {
    display: grid;
    justify-items: center;
    gap: 10px;
    text-align: center;
    max-width: 440px;
  }
  .art {
    width: 64px;
    height: 64px;
    border-radius: 20px;
    background: var(--accent-soft);
    display: grid;
    place-items: center;
    margin-bottom: 6px;
  }
  .art svg {
    width: 34px;
    height: 34px;
    fill: var(--accent);
    stroke: var(--accent);
    stroke-width: 1.6;
    stroke-linejoin: round;
  }
  h1 {
    margin: 0;
    color: var(--text);
    font-size: 22px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }
  p {
    margin: 0;
    font-size: 14px;
    line-height: 1.5;
  }
  .dots {
    display: flex;
    gap: 6px;
    margin-top: 8px;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--border);
  }
  .dot.on {
    background: var(--accent);
  }
  .actions {
    display: flex;
    gap: 8px;
    margin-top: 14px;
  }
  button {
    font: inherit;
    font-size: 13px;
    padding: 7px 14px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
  }
  button:hover {
    background: var(--hover);
  }
  button:focus-visible {
    outline: none;
    box-shadow: var(--ring);
  }
  button.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  button.primary:hover {
    background: var(--accent-strong);
    border-color: var(--accent-strong);
  }
  button.ghost {
    border-color: transparent;
    background: transparent;
    color: var(--muted);
  }
  button.ghost:hover {
    color: var(--text);
    background: var(--hover);
  }
</style>
