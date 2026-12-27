<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { LayoutInfo, LayoutSelect } from '$lib/gen';

  let {
    info,
    online,
    select,
    keys,
  }: {
    info: LayoutInfo;
    online: boolean;
    select: (selection: LayoutSelect) => void;
    keys: Snippet<[start: number, count: number]>;
  } = $props();

  const pageSize = $derived(info.cols * info.rows);
  const dockSize = $derived(info.dock_cols * info.dock_rows);
  let fullscreen = $state(!!document.fullscreenElement);
  let fullscreenError = $state(false);
  let auto: HTMLInputElement;
  let defer: HTMLInputElement;

  function changeSettings() {
    select({ type: 'settings', auto: auto.checked, defer: defer.checked });
  }

  async function toggleFullscreen() {
    fullscreenError = false;
    try {
      if (document.fullscreenElement) await document.exitFullscreen();
      else await document.documentElement.requestFullscreen();
    } catch {
      fullscreenError = true;
    }
  }
</script>

<svelte:document
  onfullscreenchange={() => {
    fullscreen = !!document.fullscreenElement;
  }}
/>

<div class="toolbar">
  <nav aria-label="Page navigation">
    <button
      class="action"
      disabled={!online || !info.can_back}
      onclick={() => {
        select({ type: 'back' });
      }}
    >
      Back
    </button>
    <button
      class="action"
      disabled={!online || !pageSize}
      onclick={() => {
        select({ type: 'home' });
      }}
    >
      Home
    </button>
  </nav>
  {#if info.profiles.length}
    <div class="profiles">
      <label>
        Profile
        <select
          value={info.profile}
          disabled={!online}
          title="Choose a profile to pin it"
          onchange={(event) => {
            select({ type: 'pin', profile: event.currentTarget.value });
          }}
        >
          {#if !info.profile}<option value="" disabled>Choose…</option>{/if}
          {#each info.profiles as profile (profile)}
            <option value={profile}>{profile}</option>
          {/each}
        </select>
      </label>
      <button
        class="action"
        class:pinned={info.pinned}
        disabled={!online || !info.profile}
        onclick={() => {
          select({ type: 'pin', profile: info.pinned ? null : info.profile });
        }}
      >
        {info.pinned ? 'Unpin' : 'Pin'}
      </button>
    </div>
  {/if}
  <label>
    <input
      type="checkbox"
      role="switch"
      checked={info.auto}
      disabled={!online}
      bind:this={auto}
      onchange={changeSettings}
    />
    Auto switch
  </label>
  <label>
    <input
      type="checkbox"
      role="switch"
      checked={info.defer}
      disabled={!online}
      bind:this={defer}
      onchange={changeSettings}
    />
    Defer switches
  </label>
  <button
    class="action fullscreen"
    disabled={!document.fullscreenEnabled}
    onclick={toggleFullscreen}
  >
    {fullscreen ? 'Exit fullscreen' : 'Fullscreen'}
  </button>
</div>
{#if fullscreenError}
  <span role="alert">Fullscreen is unavailable in this browser.</span>
{/if}
{#if info.pending}
  <span class="pending" role="status" aria-label="Pending profile">Pending: {info.pending}</span>
{/if}

{#if pageSize}
  {#key `${info.profile}:${info.page}`}
    <section class="page" aria-label="Page" style:--cols={info.cols} style:--rows={info.rows}>
      {@render keys(0, pageSize)}
    </section>
  {/key}
  {#if dockSize}
    <section
      class="dock"
      aria-label="Dock"
      style:--cols={info.dock_cols}
      style:--rows={info.dock_rows}
    >
      {@render keys(pageSize, dockSize)}
    </section>
  {/if}
{:else}
  <p>No layout available</p>
{/if}

<style>
  .toolbar,
  nav,
  .profiles,
  label {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  .toolbar {
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-4);
    color: var(--text-muted);
    font-weight: 600;
    font-size: var(--text-sm);
  }

  label {
    min-height: 2.875rem;
  }

  select {
    max-width: min(12rem, 38vw);
    min-height: 2.875rem;
    padding-inline: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-2);
    color: var(--text);
    font: inherit;
  }

  input {
    accent-color: var(--accent);
    width: 1.25rem;
    height: 1.25rem;
    margin: 0;
  }

  .pinned,
  .pending {
    color: var(--accent-ink);
    background: var(--accent-soft);
  }

  .pending {
    align-self: flex-start;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-md);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  .fullscreen {
    margin-left: auto;
  }

  section {
    display: grid;
    grid-template-columns: repeat(var(--cols), minmax(8rem, 1fr));
    grid-template-rows: repeat(var(--rows), 1fr);
    gap: var(--gap);
    overflow-x: auto;
    padding: var(--space-2);
    margin-inline: calc(-1 * var(--space-2));
  }

  .page {
    flex: 1 0 auto;
  }

  .dock {
    flex-shrink: 0;
    padding-top: var(--space-5);
    border-top: 1px solid var(--border);
  }

  p {
    margin: auto;
    color: var(--text-muted);
  }

  @media (prefers-reduced-motion: no-preference) {
    .page {
      animation: enter var(--dur) var(--ease);
    }
  }

  @keyframes enter {
    from {
      opacity: 0;
      transform: translateY(0.5rem);
    }
  }
</style>
