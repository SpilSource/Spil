<script lang="ts">
  import { onMount } from 'svelte';
  import type { SoundPad } from '$lib/gen';
  import { asset, play, routes } from '$lib/api/audio';
  import { errorMessage, HubError } from '$lib/api/security';
  import Glyph from '../Glyph.svelte';
  import PadIcon from './PadIcon.svelte';
  import { listenLive } from './live';

  let {
    pad,
    index,
    available,
    denied,
  }: { pad: SoundPad; index: number; available: boolean; denied: () => void } = $props();
  const id = $props.id();
  let audio: HTMLAudioElement;
  let playing = $state(false);
  let stopLive = $state<() => void>();
  let pending = $state(false);
  let sent = $state(false);
  let error = $state('');
  let localError = $state('');
  let timer: number | undefined;
  let attempt = 0;
  let disposed = false;

  function checkAccess(failure: unknown) {
    if (failure instanceof HubError && (failure.status === 401 || failure.status === 403)) denied();
  }

  async function send() {
    if (pending || !available) return;
    window.clearTimeout(timer);
    pending = true;
    sent = false;
    error = '';
    try {
      await play({ id: pad.id });
      if (disposed) return;
      sent = true;
      timer = window.setTimeout(() => {
        sent = false;
      }, 1200);
    } catch (failure) {
      if (disposed) return;
      checkAccess(failure);
      error = errorMessage(
        failure,
        `Could not play ${pad.label} on the PC. Refresh to check outputs.`,
      );
    } finally {
      pending = false;
    }
  }

  function toggleLive() {
    if (stopLive) {
      stopLive();
      stopLive = undefined;
      return;
    }
    localError = '';
    try {
      stopLive = listenLive(pad.id, (played, failure) => {
        stopLive?.();
        stopLive = undefined;
        if (failure) {
          checkAccess(failure);
          localError = `Could not play ${pad.label} live. Check your connection and try again.`;
        } else if (!played) {
          localError = `${pad.label} is not live right now.`;
        }
      });
    } catch {
      localError = 'Live audio is unavailable in this browser.';
    }
  }

  function failed() {
    if (!playing) return;
    playing = false;
    localError = `Could not play ${pad.label} on this device. Check the connection or audio format.`;
  }

  async function toggle() {
    const current = ++attempt;
    if (playing) {
      playing = false;
      audio.pause();
      return;
    }
    playing = true;
    localError = '';
    try {
      if (audio.error) audio.load();
      audio.currentTime = 0;
      await audio.play();
    } catch {
      if (current === attempt) failed();
    }
  }

  onMount(() => {
    const player = audio;
    return () => {
      disposed = true;
      stopLive?.();
      window.clearTimeout(timer);
      attempt++;
      player.pause();
      player.removeAttribute('src');
      player.load();
    };
  });
</script>

<div class="key">
  <button
    class="pad"
    class:sent
    aria-label="Play {pad.label}"
    aria-describedby={id}
    aria-busy={pending}
    disabled={!available || pending}
    onclick={send}
  >
    <span class="readout">
      <span aria-hidden="true">{String(index + 1).padStart(2, '0')}</span>
      <span aria-live="polite">
        {!available ? 'Unavailable' : pending ? 'Sending…' : sent ? 'Sent' : error ? 'Failed' : ''}
      </span>
    </span>
    <PadIcon icon={pad.icon} />
    <strong>{pad.label}</strong>
    <span {id}>{routes[pad.route]}</span>
  </button>
  <button
    class="local"
    aria-label="{playing ? 'Stop' : 'Play'} {pad.label} here"
    disabled={!!stopLive}
    class:playing
    onclick={toggle}
  >
    <Glyph name={playing ? 'stop' : 'play'} />
    {playing ? 'Stop here' : 'Play here'}
  </button>
  <button
    class="local live"
    aria-label="{stopLive ? 'Stop' : 'Listen to'} {pad.label} live"
    disabled={playing}
    class:playing={!!stopLive}
    onclick={toggleLive}
  >
    <Glyph name={stopLive ? 'stop' : 'radio'} />
    {stopLive ? 'Stop live' : 'Listen live'}
  </button>
  <audio
    bind:this={audio}
    preload={index < 4 ? 'auto' : 'none'}
    src={asset(pad.sound)}
    onended={() => {
      playing = false;
    }}
    onpause={() => {
      playing = false;
    }}
    onerror={failed}
  ></audio>
  {#if error || localError}<p role="alert">{localError || error}</p>{/if}
</div>

<style>
  .key {
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-xl);
    box-shadow: 0 3px 8px var(--shadow);
    background: var(--surface-1);
    border: 1px solid var(--border);
  }
  button {
    border: 0;
    color: var(--text);
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    transition:
      background var(--dur),
      transform var(--dur) var(--ease);
  }
  .pad {
    --glyph-size: clamp(2.75rem, 7vmin, 4rem);
    flex: 1;
    flex-direction: column;
    position: relative;
    padding: var(--space-7) var(--space-2) var(--space-5);
    min-height: clamp(11rem, 26vmin, 15rem);
    border-radius: var(--radius-xl) var(--radius-xl) 0 0;
    background: linear-gradient(160deg, var(--accent-soft), transparent 80%), var(--surface-2);
    color: var(--accent-ink);
    line-height: 1.2;
  }
  .readout {
    display: flex;
    justify-content: space-between;
    gap: var(--space-1);
    position: absolute;
    inset: var(--space-4) var(--space-3) auto;
    font: 600 0.75rem var(--font-mono);
    text-transform: uppercase;
    color: var(--text-muted);
  }
  strong {
    color: var(--text);
    font-size: clamp(1.125rem, 2.4vmin, 1.375rem);
    letter-spacing: -0.02em;
    max-width: 100%;
  }
  .local {
    --glyph-size: 1.125rem;
    min-height: 3.375rem;
    background: transparent;
    border-top: 1px solid var(--border);
    font-weight: 600;
  }
  .local:disabled {
    opacity: 0.55;
    cursor: default;
  }
  .live {
    border-radius: 0 0 var(--radius-xl) var(--radius-xl);
  }
  .pad > span:last-child,
  .local,
  p {
    font-size: var(--text-sm);
  }
  .pad:disabled:not([aria-busy='true']) {
    background: var(--surface-2);
    color: var(--text-muted);
    cursor: default;
  }
  .pad:disabled strong {
    color: var(--text-muted);
  }
  .sent,
  .playing,
  .pad[aria-busy='true'] {
    background: var(--accent);
    color: var(--accent-fg);
  }
  .sent :is(strong, .readout),
  .pad[aria-busy='true'] :is(strong, .readout) {
    color: inherit;
  }
  p {
    padding: 0 var(--space-3) var(--space-3);
  }
  @media (hover: hover) {
    button:enabled:hover {
      box-shadow: inset 0 0 0 2px var(--accent);
    }
  }
  @media (prefers-reduced-motion: no-preference) {
    button:enabled:active {
      transform: scale(0.96);
      transition-duration: 0s;
    }
  }
</style>
