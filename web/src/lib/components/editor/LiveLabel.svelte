<script lang="ts">
  import type { Label, StateKeyDecl } from '$lib/gen';

  let {
    value,
    keys,
    change,
  }: {
    value: Label | undefined;
    keys: StateKeyDecl[];
    change: (value: Label | undefined) => void;
  } = $props();

  const parts = $derived(Array.isArray(value) ? value : []);

  function addReadout() {
    const first = keys[0];
    if (!first) return;
    const prefix = typeof value === 'string' && value ? [value] : parts;
    change([...prefix, { state: first.key }]);
  }

  function move(i: number, offset: number) {
    const part = parts[i];
    if (part !== undefined) change(parts.toSpliced(i, 1).toSpliced(i + offset, 0, part));
  }

  function remove(i: number) {
    const next = parts.toSpliced(i, 1);
    if (next.length === 1 && typeof next[0] === 'string') change(next[0] || undefined);
    else change(next.length ? next : undefined);
  }
</script>

<div class="stack">
  {#each parts as part, i (i)}
    <div class="row part">
      {#if typeof part === 'string'}
        <label>
          Label text {i + 1}
          <input
            value={part}
            oninput={(event) => {
              change(parts.with(i, event.currentTarget.value));
            }}
          />
        </label>
      {:else}
        <label>
          Label state {i + 1}
          <select
            value={part.state}
            onchange={(event) => {
              const state = event.currentTarget.value;
              if (keys.some((entry) => entry.key === state)) change(parts.with(i, { state }));
            }}
          >
            {#if !keys.some((entry) => entry.key === part.state)}
              <option value={part.state} disabled>{part.state} · unavailable</option>
            {/if}
            {#each keys as entry (entry.key)}
              <option value={entry.key}>{entry.key}{entry.title ? ` · ${entry.title}` : ''}</option>
            {/each}
          </select>
        </label>
      {/if}
      <div class="row">
        <button
          type="button"
          class="action"
          disabled={i === 0}
          aria-label="Move label part {i + 1} up"
          onclick={() => {
            move(i, -1);
          }}
        >
          Up
        </button>
        <button
          type="button"
          class="action"
          disabled={i === parts.length - 1}
          aria-label="Move label part {i + 1} down"
          onclick={() => {
            move(i, 1);
          }}
        >
          Down
        </button>
        <button
          type="button"
          class="action quiet danger"
          aria-label="Remove label part {i + 1}"
          onclick={() => {
            remove(i);
          }}
        >
          Remove
        </button>
      </div>
    </div>
  {/each}
  <div class="row part">
    {#if parts.length}
      <button
        type="button"
        class="action"
        onclick={() => {
          change([...parts, '']);
        }}
      >
        Add text
      </button>
    {:else}
      <label>
        Button label
        <input
          value={typeof value === 'string' ? value : ''}
          oninput={(event) => {
            change(event.currentTarget.value || undefined);
          }}
        />
      </label>
    {/if}
    <button type="button" class="action" disabled={!keys.length} onclick={addReadout}>
      Add readout
    </button>
  </div>
</div>

<style>
  .row.part {
    align-items: end;
  }
  label {
    min-width: 0;
    flex: 1 1 12rem;
  }
</style>
