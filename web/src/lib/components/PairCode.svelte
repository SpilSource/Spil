<script lang="ts">
  import { onMount } from 'svelte';
  import type { PairWindow } from '$lib/gen';

  let { pairing, name, done }: { pairing: PairWindow; name: string; done: () => void } = $props();
  let now = $state(Date.now());
  const seconds = $derived(Math.ceil(pairing.expires_at - now / 1000));
  const tick = () => {
    now = Date.now();
  };

  onMount(() => {
    const heading = document.getElementById('dialog-title');
    heading?.focus();
    heading?.scrollIntoView({ block: 'nearest' });
    const timer = window.setInterval(tick, 1000);
    return () => {
      window.clearInterval(timer);
    };
  });
</script>

<svelte:document onvisibilitychange={tick} />

<div class="stack">
  <h2 id="dialog-title" tabindex="-1">Pair {name}</h2>
  {#if seconds > 0}
    {#if pairing.pin}
      <p>Enter this PIN on the PC running the Spil agent.</p>
      <strong>{pairing.pin}</strong>
    {:else}
      <p>Scan this code on the device you want to pair.</p>
      {#if pairing.qr?.startsWith('data:image/svg+xml;base64,')}
        <img src={pairing.qr} alt="Single-use pairing QR code" />
      {/if}
      {#if pairing.url}
        <label>
          Single-use link
          <input
            readonly
            value={pairing.url}
            onfocus={(e) => {
              e.currentTarget.select();
            }}
          />
        </label>
      {/if}
    {/if}
    <p role="timer">
      Expires in {Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}
    </p>
  {:else}
    <p role="status">Pairing expired. Create a new code to try again.</p>
  {/if}
  <button class="action primary" onclick={done}>Done</button>
</div>

<style>
  .stack {
    text-align: center;
  }
  img {
    width: min(100%, 18rem);
    aspect-ratio: 1;
    background: white;
    border-radius: var(--radius-md);
    padding: var(--space-2);
    align-self: center;
  }
  strong {
    font: 650 clamp(2rem, 10vw, 3rem) var(--font-mono);
    letter-spacing: 0.18em;
    color: var(--accent-ink);
    background: var(--accent-soft);
    border-radius: var(--radius-lg);
    padding: var(--space-4);
  }
  [role='timer'] {
    font-variant-numeric: tabular-nums;
  }
</style>
