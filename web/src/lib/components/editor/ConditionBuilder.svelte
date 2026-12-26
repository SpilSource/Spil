<script lang="ts">
  import type { Condition, StateKeyDecl, StateType } from '$lib/gen';
  import Comparison from './Comparison.svelte';

  let {
    value,
    keys,
    change,
  }: {
    value: Condition | undefined;
    keys: StateKeyDecl[];
    change: (value: Condition | undefined) => void;
  } = $props();

  function initial(ty: StateType) {
    switch (ty.type) {
      case 'bool':
        return true;
      case 'number':
        return ty.min ?? Math.min(0, ty.max ?? 0);
      case 'enum':
        return ty.values[0] ?? '';
      default:
        return '';
    }
  }

  function add(send: (condition: Condition) => void) {
    const first = keys[0];
    if (first) send({ state: first.key, eq: initial(first.ty) });
  }
</script>

{#snippet create(send: (condition: Condition) => void)}
  <button
    type="button"
    class="action"
    disabled={!keys.length}
    onclick={() => {
      add(send);
    }}
  >
    Add condition
  </button>
  {#if !keys.length}<p>No state keys available.</p>{/if}
{/snippet}

{#snippet node(condition: Condition, send: typeof change)}
  <div class="rule">
    {#if 'not' in condition}
      <div class="row spread">
        <strong>Not</strong>
        <button
          type="button"
          class="action quiet"
          onclick={() => {
            send(condition.not);
          }}
        >
          Remove negation
        </button>
      </div>
      <fieldset>
        <legend>Negated condition</legend>
        {@render node(condition.not, (next) => {
          send(next && { not: next });
        })}
      </fieldset>
    {:else if 'state' in condition}
      <Comparison value={condition} {keys} {initial} change={send} />
      <div class="row">
        <button
          type="button"
          class="action"
          onclick={() => {
            send({ all: [condition] });
          }}
        >
          Group
        </button>
        <button
          type="button"
          class="action"
          onclick={() => {
            send({ not: condition });
          }}
        >
          Negate
        </button>
        <button
          type="button"
          class="action quiet danger"
          onclick={() => {
            send(undefined);
          }}
        >
          Remove condition
        </button>
      </div>
    {:else}
      {@const all = 'all' in condition}
      {@const items = 'all' in condition ? condition.all : condition.any}
      {@const update = (children: Condition[]) => {
        send(all ? { all: children } : { any: children });
      }}
      <div class="row">
        <label>
          Match
          <select
            value={all ? 'all' : 'any'}
            onchange={(event) => {
              send(event.currentTarget.value === 'all' ? { all: items } : { any: items });
            }}
          >
            <option value="all">All of</option>
            <option value="any">Any of</option>
          </select>
        </label>
        <button
          type="button"
          class="action"
          onclick={() => {
            send({ not: condition });
          }}
        >
          Negate group
        </button>
        {#if items.length === 1}
          <button
            type="button"
            class="action quiet"
            onclick={() => {
              send(items[0]);
            }}
          >
            Ungroup
          </button>
        {/if}
      </div>
      {#each items as item, i (i)}
        <fieldset>
          <legend>Condition {i + 1}</legend>
          {@render node(item, (next) => {
            if (next) update(items.with(i, next));
            else if (items.length === 1) send(undefined);
            else update(items.toSpliced(i, 1));
          })}
        </fieldset>
      {:else}
        <p>Empty group · {all ? 'always true' : 'always false'}</p>
      {/each}
      <div class="row">
        {@render create((next) => {
          update([...items, next]);
        })}
        <button
          type="button"
          class="action quiet danger"
          onclick={() => {
            send(undefined);
          }}
        >
          Remove group
        </button>
      </div>
    {/if}
  </div>
{/snippet}

{#if value}
  {@render node(value, change)}
{:else}
  <div class="row">{@render create(change)}</div>
{/if}

<style>
  .rule {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-3);
  }
  fieldset {
    min-width: 0;
    border: 0;
    border-inline-start: 2px solid var(--accent-ink);
    padding: var(--space-2) 0 var(--space-2) var(--space-3);
  }
  legend {
    color: var(--text-muted);
    font-size: var(--text-sm);
  }
</style>
