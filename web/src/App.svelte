<script lang="ts">
  import { onMount, type Snippet } from 'svelte';
  import {
    connectDeck,
    type DeckConnection,
    type DeckView,
    type ReconnectCheck,
  } from '$lib/api/deck';
  import Brand from '$lib/components/Brand.svelte';
  import DeckKey from '$lib/components/DeckKey.svelte';
  import LayoutDeck from '$lib/components/LayoutDeck.svelte';
  import { keepScreenAwake } from '$lib/components/keepScreenAwake';
  import type { LayoutSelect } from '$lib/gen';

  let {
    account,
    check,
    secured = false,
  }: { account?: Snippet; check?: ReconnectCheck; secured?: boolean } = $props();
  let view = $state.raw<DeckView>({ status: 'connecting', controls: [] });
  const deckName = $derived(
    view.layout !== undefined ? 'Layout' : view.pc !== undefined ? 'PC' : 'Studio',
  );
  const title = $derived(view.layout?.page ? view.layout.title || view.layout.page : deckName);
  let deck: DeckConnection;
  const statuses = { connecting: 'Connecting', online: 'Connected', offline: 'Offline' };

  onMount(() => {
    deck = connectDeck((next) => {
      view = next;
    }, check);
    return () => {
      deck.close();
    };
  });

  onMount(keepScreenAwake);
</script>

<svelte:head>
  <title>{title} · Spil</title>
</svelte:head>

{#snippet keys(start: number, count: number)}
  {#each view.controls.slice(start, start + count) as { control, content }, index (control)}
    {#if content.type === 'rich'}
      <DeckKey
        {content}
        number={start + index + 1}
        online={view.status === 'online'}
        press={() => {
          deck.press(control);
        }}
      />
    {:else}
      <div aria-hidden="true"></div>
    {/if}
  {/each}
{/snippet}

<main class:layout={view.layout !== undefined}>
  <header>
    <Brand />
    <h1>{title}</h1>
    {#if view.pc !== undefined}
      <span class="mode machine" role="status" aria-label="Machine">
        {view.pc ? `${view.pc.machine} · ${view.pc.os}` : 'Machine offline'}
      </span>
    {:else if !secured && view.layout === undefined}
      <span class="mode">Demo</span>
    {/if}
    <span role="status" aria-label="Hub" aria-live="polite" data-status={view.status}>
      {view.pc === undefined ? statuses[view.status] : `Hub ${statuses[view.status].toLowerCase()}`}
    </span>
    {@render account?.()}
  </header>

  {#if view.status === 'offline'}
    <div class="notice">
      {deckName} hub unavailable
      <button
        type="button"
        onclick={() => {
          deck.retry();
        }}
      >
        Retry
      </button>
    </div>
  {/if}

  {#if view.layout}
    <LayoutDeck
      info={view.layout}
      online={view.status === 'online'}
      select={(selection: LayoutSelect) => {
        deck.select?.(selection);
      }}
      {keys}
    />
  {:else if view.controls.length && view.layout === undefined}
    <div class="keys">
      {@render keys(0, view.controls.length)}
    </div>
  {:else if view.status === 'connecting'}
    <div class="notice">Connecting to the {title} hub…</div>
  {/if}
</main>

<style>
  main {
    --gutter: clamp(1rem, 4vmin, 3.25rem);
    --gap: clamp(0.75rem, 2vmin, 1.375rem);
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--gutter);
    width: min(100%, 84rem);
    margin-inline: auto;
    padding: max(env(safe-area-inset-top), var(--gutter))
      max(env(safe-area-inset-right), var(--gutter)) max(env(safe-area-inset-bottom), var(--gutter))
      max(env(safe-area-inset-left), var(--gutter));
  }

  .layout {
    gap: var(--space-4);
    min-width: 0;
  }

  header,
  [data-status] {
    display: flex;
    align-items: center;
    line-height: 1;
    gap: var(--space-3);
  }

  header {
    flex-wrap: wrap;
    padding-inline: var(--space-1);
  }

  h1 {
    overflow-wrap: anywhere;
    margin: 0 0 0 var(--space-3);
    padding-left: var(--space-5);
    border-left: 1px solid var(--border);
    font-size: clamp(1.125rem, 2.75vmin, 1.5rem);
    line-height: 1.2;
    font-weight: 550;
    letter-spacing: -0.03em;
  }

  .mode {
    padding: 0.4em 0.65em;
    border-radius: var(--radius-sm);
    color: var(--accent-ink);
    background: var(--accent-soft);
    font: 650 0.75rem/1 var(--font-mono);
    text-transform: uppercase;
    letter-spacing: 0.08em;
  }

  .machine {
    text-transform: none;
    overflow-wrap: anywhere;
  }

  [data-status] {
    --signal: var(--warning);
    margin-left: auto;
    color: var(--text-muted);
    font-size: clamp(0.875rem, 1.8vmin, 1rem);
    font-weight: 550;
  }

  [data-status]::before {
    content: '';
    width: 0.55em;
    height: 0.55em;
    border-radius: 50%;
    background: var(--signal);
    box-shadow: 0 0 0 0.25em color-mix(in oklab, var(--signal) 14%, transparent);
  }

  [data-status='online'] {
    --signal: var(--positive);
  }

  [data-status='offline'] {
    --signal: var(--danger);
  }

  .keys {
    flex: 1;
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    grid-auto-rows: 1fr;
    gap: var(--gap);
  }

  .notice {
    display: flex;
    margin: auto;
    align-items: center;
    gap: var(--space-4);
    color: var(--text-muted);
  }

  .notice button {
    min-height: 2.75rem;
    padding-inline: var(--space-5);
    background: var(--accent);
    color: var(--accent-fg);
    font-weight: 650;
    border: 0;
    border-radius: var(--radius-md);
  }

  .notice button:active {
    background: var(--accent-active);
  }

  @media (orientation: portrait), (width < 45rem) {
    .keys {
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }
  }

  @media (width < 35rem) {
    .keys {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }

    header,
    [data-status] {
      gap: var(--space-2);
    }

    h1 {
      margin-left: var(--space-1);
      padding-left: var(--space-3);
    }

    .mode {
      font-size: 0.625rem;
    }
  }
</style>
