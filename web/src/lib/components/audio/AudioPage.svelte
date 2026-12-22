<script lang="ts">
  import { onMount, type Snippet } from 'svelte';
  import { getBoard, percent } from '$lib/api/audio';
  import { errorMessage, HubError } from '$lib/api/security';
  import type { AudioBoard, DeviceInfo } from '$lib/gen';
  import Brand from '../Brand.svelte';
  import Glyph from '../Glyph.svelte';
  import { keepScreenAwake } from '../keepScreenAwake';
  import AudioSetup from './AudioSetup.svelte';
  import SoundKey from './SoundKey.svelte';

  let {
    device,
    exit,
    renew,
    setup = false,
  }: {
    device: DeviceInfo;
    exit: Snippet;
    renew: () => Promise<void>;
    setup?: boolean;
  } = $props();
  const title = $derived(setup ? 'Audio setup' : 'Soundboard');
  const outputs = ['monitor', 'mic'] as const;
  const admin = $derived(device.scopes.includes('admin'));
  const profiles = $derived(device.profiles);
  let board = $state.raw<AudioBoard>();
  let loading = $state(false);
  let error = $state('');
  let request = 0;
  let renewed = false;

  function denied() {
    request++;
    loading = false;
    board = undefined;
    error = 'Soundboard access denied. Check this browser’s permissions.';
    if (!renewed) {
      renewed = true;
      void renew();
    }
  }

  async function load() {
    const current = ++request;
    loading = true;
    try {
      const data = await getBoard();
      if (current !== request) return;
      board = data;
      error = '';
      renewed = false;
    } catch (failure) {
      if (current !== request) return;
      if (failure instanceof HubError && (failure.status === 401 || failure.status === 403)) {
        denied();
      } else {
        error = errorMessage(
          failure,
          'Could not load audio. Check the hub connection and refresh.',
        );
      }
    } finally {
      if (current === request) loading = false;
    }
  }

  // Root replaces the device after renewing the session, including on iPad resume.
  $effect(() => {
    if (device.id) void load();
  });

  onMount(() => {
    const release = setup ? undefined : keepScreenAwake();
    const timer = window.setInterval(() => {
      if (!document.hidden && !loading && !setup) void load();
    }, 15000);
    return () => {
      request++;
      window.clearInterval(timer);
      release?.();
    };
  });
</script>

<svelte:head>
  <title>{title} · Spil{setup ? ' Admin' : ''}</title>
</svelte:head>

<main class="account stack">
  <header class="row spread">
    <Brand />
    <nav class="row">
      {#if setup}
        <a class="action quiet" href="/?admin">Devices</a>
        <a class="action" href="/?deck=audio">Soundboard</a>
      {:else}
        {#if !profiles.length || profiles.includes('studio') || profiles.includes('pc')}
          <a class="action quiet" href="/">Deck</a>
        {/if}
        {#if admin}<a class="action" href="/?admin&audio">Audio setup</a>{/if}
      {/if}
      {@render exit()}
    </nav>
  </header>
  <div class="row spread">
    <div>
      {#if setup}<span class="eyebrow">Admin</span>{/if}
      <h1>{title}</h1>
    </div>
    <button class="action" disabled={loading} aria-busy={loading} onclick={load}>
      <svg viewBox="0 0 24 24" aria-hidden="true">
        <path d="M20 5v6h-6M20 11a8 8 0 1 0-2 7" />
      </svg>
      Refresh
    </button>
  </div>
  {#if error}
    <p role="alert">{error}</p>
  {:else if !board}
    <p role="status">Loading audio…</p>
  {/if}
  {#if board}
    <div class="row outputs" role="status" aria-label="Audio outputs">
      <strong class:online={board.machine && !error}>
        {error ? 'Hub unavailable' : (board.machine ?? 'Machine offline')}
        {#if board.machine && board.os && !error}
          · {board.os}{/if}
      </strong>
      {#each outputs as channel (channel)}
        <span class="row">
          <Glyph name={channel === 'mic' ? 'mic' : 'headphones'} />
          {channel === 'mic' ? 'Mic' : 'Monitor'}
          {board.machine && board[channel] && !error
            ? percent(board.settings[channel])
            : 'unavailable'}
        </span>
      {/each}
      {#if board.settings.duck}<span>Mic ducking on</span>{/if}
    </div>
    {#if setup}
      <AudioSetup {board} reload={load} offline={!!error} />
    {:else if board.pads.length}
      <p>
        Tap a pad to play on the PC. On this device, choose “Play here” for the saved sound or
        “Listen live” for a broadcast.
      </p>
      <div class="pads">
        {#each board.pads as pad, index (pad.id)}
          {#key pad.sound}
            <SoundKey
              {pad}
              {index}
              {denied}
              available={!!board.machine &&
                !error &&
                (pad.route === 'mic' || board.monitor) &&
                (pad.route === 'monitor' || board.mic)}
            />
          {/key}
        {/each}
      </div>
    {:else}
      <div class="panel stack empty">
        <Glyph name="music" />
        <h2>No sound pads yet</h2>
        {#if admin}
          <a class="action primary" href="/?admin&audio">Set up your first pad</a>
        {:else}
          <p>Ask your administrator to add pads or check this device’s access.</p>
        {/if}
      </div>
    {/if}
  {/if}
</main>

<style>
  main.stack {
    width: min(100%, 76rem);
    margin-inline: auto;
    gap: clamp(1rem, 2.7vmin, 1.5rem);
    padding: max(env(safe-area-inset-top), var(--inset))
      max(env(safe-area-inset-right), var(--inset)) max(env(safe-area-inset-bottom), var(--space-7))
      max(env(safe-area-inset-left), var(--inset));
  }
  header {
    padding-bottom: var(--inset);
    border-bottom: 1px solid var(--border);
  }
  h1 {
    font-size: clamp(2rem, 5vmin, 2.75rem);
  }
  .eyebrow {
    font: 650 var(--text-sm) var(--font-mono);
    text-transform: uppercase;
    color: var(--accent-ink);
    letter-spacing: 0.1em;
  }
  button svg {
    width: 1.25rem;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linejoin: round;
    stroke-linecap: round;
  }
  .outputs.row {
    --glyph-size: 1.125rem;
    color: var(--text-muted);
    font-size: var(--text-sm);
    column-gap: var(--space-5);
    padding: var(--space-3) var(--space-4);
    background: var(--surface-1);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    font-variant-numeric: tabular-nums;
  }
  strong {
    color: var(--text);
    margin-right: auto;
  }
  strong::before {
    content: '';
    display: inline-block;
    width: 0.6rem;
    height: 0.6rem;
    border-radius: 50%;
    background: light-dark(var(--failure), var(--danger));
    margin-right: var(--space-2);
  }
  strong.online::before {
    background: light-dark(#08714e, var(--positive));
  }
  .empty {
    --glyph-size: 3.5rem;
    align-items: center;
    text-align: center;
  }
  .pads {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(min(100%, clamp(10rem, 25vmin, 15rem)), 1fr));
    gap: clamp(0.75rem, 2vmin, 1.375rem);
  }
  @media (width < 36rem) {
    nav .action {
      padding-inline: var(--space-2);
    }
    .pads {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
