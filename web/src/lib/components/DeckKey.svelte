<script lang="ts">
  import { asset } from '$lib/api/audio';
  import type { AssetHash, RichButton } from '$lib/gen';
  import Glyph from './Glyph.svelte';

  let {
    content,
    number,
    online,
    press,
  }: {
    content: RichButton;
    number: number;
    online: boolean;
    press: () => void;
  } = $props();

  const id = $props.id();
  const feedback = { idle: '', pending: 'Pending', done: 'Done', failed: 'Failed' };
  const activity = $derived(feedback[content.activity]);
  let broken = $state<AssetHash>();
  const icon = $derived(content.icon);
</script>

<button
  type="button"
  aria-label={content.label}
  aria-pressed={content.active}
  aria-busy={content.activity === 'pending'}
  aria-describedby={id}
  disabled={!online || !content.available}
  data-tone={content.tone}
  data-activity={content.activity}
  onclick={press}
>
  <span class="readout">
    {#if !activity && content.available}
      <span class="index" aria-hidden="true">{String(number).padStart(2, '0')}</span>
    {/if}
    <span {id} aria-live="polite">
      {activity || (!content.available ? 'Unavailable' : '')}
    </span>
    {#if content.available}
      <span class="state" aria-hidden="true">{content.active ? 'On' : 'Off'}</span>
    {/if}
  </span>
  {#if icon && icon !== broken && /^sha256:[a-f0-9]{64}$/.test(icon)}
    <img
      src="{asset(icon)}/128.png"
      alt=""
      draggable="false"
      onerror={() => {
        broken = icon;
      }}
    />
  {:else}
    <Glyph name={icon} />
  {/if}
  <span class="label">{content.label}</span>
</button>

<style>
  img {
    width: var(--glyph-size);
    height: var(--glyph-size);
    object-fit: contain;
    border-radius: var(--radius-md);
  }

  button {
    --glyph-size: clamp(2.5rem, 7vmin, 4.25rem);
    --inset: clamp(0.75rem, 2.3vmin, 1.5rem);
    --face: var(--surface-2);
    --ink: var(--text);
    --detail: var(--text-muted);
    --lit: var(--accent);
    --travel: 3px;
    position: relative;
    display: flex;
    flex-direction: column;
    justify-content: center;
    align-items: center;
    gap: clamp(0.5rem, 1.65vmin, 1rem);
    min-height: var(--deck-target);
    padding: calc(var(--inset) + 1.4rem) var(--space-2) var(--inset);
    font-size: clamp(1rem, 2.4vmin, 1.375rem);
    line-height: 1.2;
    font-weight: 600;
    letter-spacing: -0.025em;
    border-radius: clamp(1rem, 2.9vmin, 1.75rem);
    border: 1px solid color-mix(in oklab, var(--ink) 10%, var(--face));
    color: var(--ink);
    background: linear-gradient(165deg, rgb(255 255 255 / 5%), transparent 75%), var(--face);
    box-shadow:
      inset 0 1px 0 rgb(255 255 255 / 10%),
      0 var(--travel) 0 color-mix(in oklab, var(--face) 74%, var(--surface-0)),
      0 4px 8px var(--shadow);
    transition:
      transform var(--dur) var(--ease),
      filter var(--dur) var(--ease);
  }

  [data-tone='positive'] {
    --lit: var(--positive);
  }
  [data-tone='warning'] {
    --lit: var(--warning);
  }
  [data-tone='danger'] {
    --lit: var(--danger);
  }

  [aria-pressed='true'] {
    --face: var(--lit);
    --ink: color-mix(in oklab, var(--lit) 19%, black);
    --detail: color-mix(in oklab, var(--ink) 75%, var(--face));
  }

  .readout {
    position: absolute;
    inset: var(--inset) var(--inset) auto;
    display: flex;
    align-items: center;
    font: 600 clamp(0.6875rem, 1.45vmin, 0.8125rem)/1.1 var(--font-mono);
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--detail);
  }

  .index {
    font-weight: 500;
    color: color-mix(in oklab, var(--detail) 85%, var(--face));
  }

  .state {
    display: flex;
    align-items: center;
    margin-left: auto;
    gap: 0.5em;
  }

  .state::before {
    content: '';
    width: 0.72em;
    height: 0.72em;
    border-radius: 50%;
    border: 1.5px solid currentColor;
  }

  [aria-pressed='true'] .state::before {
    background: currentColor;
  }

  .label {
    max-width: 100%;
    overflow-wrap: anywhere;
  }

  [data-activity='pending'] [aria-live] {
    animation: pulse 0.65s ease-in-out infinite alternate;
  }

  @keyframes pulse {
    to {
      opacity: 0.6;
    }
  }

  [data-activity='failed'] [aria-live],
  [data-activity='done'] [aria-live] {
    color: var(--ink);
  }

  [data-activity='failed'] [aria-live] {
    border-radius: var(--radius-sm);
    background: var(--failure);
    box-shadow: 0 0 0 0.3em var(--failure);
    color: white;
  }

  button:disabled {
    cursor: default;
    filter: saturate(0.2);
    opacity: 0.68;
  }

  @media (hover: hover) {
    button:enabled:hover {
      border-color: color-mix(in oklab, var(--ink) 30%, var(--face));
      filter: brightness(1.06);
    }
  }

  button:enabled:active {
    transform: translateY(var(--travel));
    box-shadow: inset 0 2px 6px var(--shadow);
    transition-duration: 0s;
    filter: brightness(0.94);
  }

  @media (prefers-reduced-motion: reduce) {
    button:enabled:active {
      transform: none;
    }
  }
</style>
