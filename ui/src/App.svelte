<script lang="ts">
  import { onMount } from 'svelte';
  import { appInfo, type AppInfo } from './lib/api';

  let info = $state<AppInfo | null>(null);

  onMount(async () => {
    info = await appInfo();
  });
</script>

<!--
  SPEC "UI shell": this webview fills the window and sits UNDER the service
  webviews, which cover everything right of the rail. Modals hide the active
  service webview so they can use the full window.
-->
<div class="shell">
  <nav class="rail" aria-label="Services">
    <div class="logo" title="Pingilot">
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M12 2l2.2 6.8L21 11l-6.8 2.2L12 20l-2.2-6.8L3 11l6.8-2.2z" />
      </svg>
    </div>
    <div class="services">
      <!-- M1: service icons with badges and state markers -->
    </div>
    <button class="add" type="button" title="Add service (coming in M1)" disabled>+</button>
  </nav>

  <main class="empty">
    <h1>Pingilot</h1>
    <p>No services yet. Adding services arrives in milestone M1.</p>
    {#if info}
      <p class="meta">v{info.version}</p>
    {/if}
  </main>
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--rail-width) 1fr;
    height: 100vh;
  }
  .rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    padding: 12px 0;
    background: var(--rail-bg);
    border-right: 1px solid var(--border);
  }
  .logo svg {
    width: 32px;
    height: 32px;
    fill: var(--accent);
  }
  .services {
    flex: 1;
  }
  .add {
    width: 40px;
    height: 40px;
    border-radius: 10px;
    border: 1px dashed var(--border);
    background: transparent;
    color: var(--muted);
    font-size: 22px;
  }
  .empty {
    display: grid;
    place-content: center;
    text-align: center;
    color: var(--muted);
  }
  .empty h1 {
    color: var(--text);
    margin: 0 0 8px;
  }
  .meta {
    font-size: 12px;
  }
</style>
