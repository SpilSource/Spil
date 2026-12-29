<script lang="ts">
  import { asset, percent } from '$lib/api/audio';
  import type { ControlContent, ControlDecl, DisplayTier, InputKind } from '$lib/gen';
  import Glyph from '../Glyph.svelte';

  let {
    control,
    display,
    content,
    online,
    send,
  }: {
    control: ControlDecl;
    display: DisplayTier;
    content: ControlContent | undefined;
    online: boolean;
    send: (event: InputKind) => void;
  } = $props();

  const hash = /^sha256:[a-f0-9]{64}$/;
  const at = $derived(control.at);
  const rich = $derived(content?.type === 'rich' ? content : undefined);
  const label = $derived(rich?.label.trim() ? rich.label : control.id);
  const disabled = $derived(!online || rich?.available === false);
  let position = $state(0);
  let held = $state<number | string>();

  function down(source: number | string) {
    if (disabled || held !== undefined) return;
    held = source;
    send({ type: 'down' });
  }

  function up(source: number | string) {
    if (held !== source) return;
    held = undefined;
    send({ type: 'up' });
  }

  function release() {
    if (held !== undefined) up(held);
  }

  function pointerUp(event: PointerEvent) {
    up(event.pointerId);
  }

  $effect(() => {
    if (disabled) release();
  });
</script>

{#snippet face()}
  <span class="caption">{control.id} · {control.kind}</span>
  {#if rich}
    {#if rich.icon && hash.test(rich.icon)}
      <img src="{asset(rich.icon)}/128.png" alt="" width="32" height="32" draggable="false" />
    {:else if rich.icon}
      <Glyph name={rich.icon} />
    {/if}
    <strong>{rich.label}</strong>
    <span class="state" aria-live="polite">
      {rich.available ? (rich.active ? 'On' : 'Off') : 'Unavailable'}
      {#if rich.activity !== 'idle'}
        · {rich.activity}{/if}
    </span>
  {:else if content?.type === 'led'}
    <span
      class="lamp"
      class:lit={content.on}
      role="img"
      aria-label={content.on ? 'LED on' : 'LED off'}
    ></span>
  {:else if content?.type === 'rgb_led'}
    {@const rgb = content.rgb.join(', ')}
    <span class="lamp" role="img" aria-label="RGB {rgb}" style:background-color="rgb({rgb})"></span>
  {:else if content?.type === 'bitmap' && display.type === 'bitmap' && hash.test(content.asset)}
    <img
      src={asset(content.asset)}
      alt="{control.id} bitmap"
      width={display.w}
      height={display.h}
      draggable="false"
    />
  {/if}
{/snippet}

<div
  class="cell"
  class:disabled
  class:active={rich?.active}
  data-tone={rich?.tone}
  style:grid-column="{at.col + 1} / span {at.w}"
  style:grid-row="{at.row + 1} / span {at.h}"
>
  {#if control.kind === 'button'}
    <button
      class="key"
      class:held={held !== undefined}
      type="button"
      {disabled}
      aria-label={label}
      aria-pressed={rich?.active}
      aria-busy={rich?.activity === 'pending'}
      onpointerdown={(event) => {
        if (event.button !== 0 || held !== undefined) return;
        event.currentTarget.setPointerCapture(event.pointerId);
        down(event.pointerId);
      }}
      onpointerup={pointerUp}
      onpointercancel={pointerUp}
      onlostpointercapture={pointerUp}
      onkeydown={(event) => {
        if (event.key !== ' ' && event.key !== 'Enter') return;
        event.preventDefault();
        if (!event.repeat) down(event.key);
      }}
      onkeyup={(event) => {
        up(event.key);
      }}
      onblur={release}
      onclick={(event) => {
        // Assistive technology may activate a button without pointer or key events.
        if (event.detail === 0 && held === undefined) {
          down('click');
          up('click');
        }
      }}
    >
      {@render face()}
    </button>
  {:else}
    <div class="instrument">
      {@render face()}
      {#if control.kind === 'encoder'}
        <div class="turns">
          <button
            type="button"
            class="action"
            {disabled}
            aria-label="Decrease {label}"
            onclick={() => {
              send({ type: 'turn', delta: -1 });
            }}
          >
            −
          </button>
          <button
            type="button"
            class="action"
            {disabled}
            aria-label="Increase {label}"
            onclick={() => {
              send({ type: 'turn', delta: 1 });
            }}
          >
            +
          </button>
        </div>
      {:else}
        <span>{percent(position)}</span>
        <input
          type="range"
          min="0"
          max="1"
          step="0.01"
          {disabled}
          aria-label={label}
          aria-valuetext={percent(position)}
          value={position}
          oninput={(event) => {
            position = event.currentTarget.valueAsNumber;
            send({ type: 'value', v: position });
          }}
        />
      {/if}
    </div>
  {/if}
</div>

<style>
  .cell {
    --glyph-size: 2rem;
    --lit: var(--accent);
    display: grid;
    min-width: 0;
    overflow-wrap: anywhere;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: 0 3px 4px var(--shadow);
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
  .active {
    border-color: var(--lit);
    background: color-mix(in oklab, var(--lit) 22%, var(--surface-2));
  }
  .disabled {
    opacity: 0.65;
  }
  .key,
  .instrument {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    min-width: 0;
    gap: var(--space-2);
    padding: var(--space-3);
    text-align: center;
  }
  .key {
    background: transparent;
    border: 0;
    border-radius: inherit;
    touch-action: none;
    color: inherit;
  }
  .key:disabled {
    cursor: default;
  }
  .held {
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 2px var(--accent-ink);
  }
  .caption,
  .state {
    color: var(--text-muted);
    font: 0.8125rem/1.3 var(--font-mono);
  }
  .lamp {
    display: block;
    width: 1.5rem;
    height: 1.5rem;
    border-radius: 50%;
    background: var(--surface-0);
    border: 1px solid var(--muted);
  }
  .lit {
    background: var(--positive);
    box-shadow: 0 0 12px var(--positive);
  }
  img {
    max-width: 100%;
    max-height: 10rem;
    object-fit: contain;
  }
  .turns {
    display: flex;
    gap: var(--space-2);
  }
  .turns button {
    width: 2.875rem;
    font-size: var(--text-lg);
  }
  input {
    width: 100%;
    min-height: 2.875rem;
    accent-color: var(--accent-ink);
    touch-action: pan-y;
  }
</style>
