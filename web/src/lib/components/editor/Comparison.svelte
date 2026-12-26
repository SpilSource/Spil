<script lang="ts">
  import type { Condition, JsonValue, StateKeyDecl, StateType } from '$lib/gen';
  import NumericField from './NumericField.svelte';

  type Leaf = Extract<Condition, { state: string }>;
  let {
    value,
    keys,
    initial,
    change,
  }: {
    value: Leaf;
    keys: StateKeyDecl[];
    initial: (ty: StateType) => string | number | boolean;
    change: (next: Leaf) => void;
  } = $props();

  const operators = {
    eq: 'Equals',
    ne: 'Does not equal',
    in: 'Is one of',
    exists: 'Exists',
    gt: 'Greater than',
    lt: 'Less than',
    gte: 'At least',
    lte: 'At most',
  };
  const key = $derived(keys.find((entry) => entry.key === value.state));
  const operator = $derived(Object.keys(operators).find((op) => op in value));

  function operands(leaf: Leaf): JsonValue[] {
    if ('in' in leaf) return leaf.in;
    if ('eq' in leaf) return [leaf.eq];
    if ('ne' in leaf) return [leaf.ne];
    if ('exists' in leaf) return [leaf.exists];
    if ('gt' in leaf) return [leaf.gt];
    if ('lt' in leaf) return [leaf.lt];
    if ('gte' in leaf) return [leaf.gte];
    return [leaf.lte];
  }
  const values = $derived(operands(value));

  function compatible(ty: StateType, item: JsonValue) {
    if (operator === 'exists' || ty.type === 'bool') return typeof item === 'boolean';
    if (ty.type === 'number') return typeof item === 'number';
    return typeof item === 'string' && (ty.type !== 'enum' || ty.values.includes(item));
  }

  function choose(path: string) {
    const selected = keys.find((entry) => entry.key === path);
    if (selected) change({ state: selected.key, eq: initial(selected.ty) });
  }

  function set(op: string | undefined, items: JsonValue[]) {
    if (!key) return;
    const state = key.key;
    const first = items[0] === undefined ? initial(key.ty) : items[0];
    if (op === 'eq') change({ state, eq: first });
    else if (op === 'ne') change({ state, ne: first });
    else if (op === 'in') change({ state, in: items });
    else if (op === 'exists') change({ state, exists: typeof first === 'boolean' ? first : true });
    else if (key.ty.type === 'number') {
      const number = typeof first === 'number' ? first : (key.ty.min ?? 0);
      if (op === 'gt') change({ state, gt: number });
      if (op === 'lt') change({ state, lt: number });
      if (op === 'gte') change({ state, gte: number });
      if (op === 'lte') change({ state, lte: number });
    }
  }

  function switchOperator(op: string) {
    if (!key) return;
    const reset = operator === 'exists' || op === 'exists' || !values.length;
    set(op, reset ? [initial(key.ty)] : values);
  }
</script>

<div class="fields">
  <label>
    State key
    <select
      value={value.state}
      onchange={(event) => {
        choose(event.currentTarget.value);
      }}
    >
      {#if !key}<option value={value.state} disabled>{value.state} · unavailable</option>{/if}
      {#each keys as entry (entry.key)}
        <option value={entry.key}>{entry.key}{entry.title ? ` · ${entry.title}` : ''}</option>
      {/each}
    </select>
  </label>
  {#if key}
    <label>
      Operator
      <select
        value={operator}
        onchange={(event) => {
          switchOperator(event.currentTarget.value);
        }}
      >
        {#each Object.entries(operators) as [op, title] (op)}
          {#if key.ty.type === 'number' || ['eq', 'ne', 'in', 'exists'].includes(op)}
            <option value={op}>{title}</option>
          {/if}
        {/each}
      </select>
    </label>
    {#each values as item, i (i)}
      {@const ty = key.ty}
      {@const label = operator === 'in' ? `Value ${String(i + 1)}` : 'Value'}
      {@const edit = (next: JsonValue) => {
        set(operator, values.with(i, next));
      }}
      <div class="row">
        {#if !compatible(ty, item)}
          <code>{JSON.stringify(item)}</code>
          <button
            type="button"
            class="action"
            onclick={() => {
              edit(initial(ty));
            }}
          >
            Replace {label.toLowerCase()}
          </button>
        {:else if ty.type === 'number' && typeof item === 'number'}
          <NumericField
            {label}
            value={item}
            min={ty.min}
            max={ty.max}
            change={(next: number | undefined) => {
              if (next !== undefined) edit(next);
            }}
          />
          {#if ty.unit}<span>{ty.unit}</span>{/if}
        {:else}
          <label>
            {label}
            {#if operator === 'exists' || ty.type === 'bool'}
              <select
                value={item === true ? 'true' : 'false'}
                onchange={(event) => {
                  edit(event.currentTarget.value === 'true');
                }}
              >
                <option value="true">True</option>
                <option value="false">False</option>
              </select>
            {:else if ty.type === 'enum'}
              <select
                value={item}
                onchange={(event) => {
                  edit(event.currentTarget.value);
                }}
              >
                {#each ty.values as choice (choice)}<option value={choice}>{choice}</option>{/each}
              </select>
            {:else}
              <input
                value={typeof item === 'string' ? item : ''}
                autocapitalize="off"
                spellcheck="false"
                oninput={(event) => {
                  edit(event.currentTarget.value);
                }}
              />
            {/if}
          </label>
        {/if}
        {#if operator === 'in'}
          <button
            type="button"
            class="action quiet danger"
            aria-label="Remove value {i + 1}"
            onclick={() => {
              set('in', values.toSpliced(i, 1));
            }}
          >
            Remove
          </button>
        {/if}
      </div>
    {/each}
    {#if operator === 'in'}
      {@const ty = key.ty}
      <button
        type="button"
        class="action"
        onclick={() => {
          set('in', [...values, initial(ty)]);
        }}
      >
        Add value
      </button>
    {/if}
  {:else}
    <p>State key unavailable. Choose a replacement to edit this condition.</p>
  {/if}
</div>

<style>
  .fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 10rem), 1fr));
    align-items: end;
    gap: var(--space-3);
  }
  label {
    min-width: 0;
    flex: 1 1 6rem;
  }
  .fields .row {
    align-items: end;
  }
  span {
    color: var(--text-muted);
    padding-block: var(--space-3);
  }
</style>
