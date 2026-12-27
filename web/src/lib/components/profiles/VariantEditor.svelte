<script lang="ts">
  import type { ActionDecl, ActionStep, Condition, StateKeyDecl, Variant } from '$lib/gen';
  import ActionBuilder from '../editor/ActionBuilder.svelte';
  import RequiredCondition from './RequiredCondition.svelte';

  let {
    value,
    actions,
    keys,
    pages,
    change,
  }: {
    value: Variant[];
    actions: Record<string, ActionDecl[]>;
    keys: StateKeyDecl[];
    pages: string[];
    change: (value: Variant[]) => void;
  } = $props();

  function move(i: number, offset: number) {
    const item = value[i];
    if (item) change(value.toSpliced(i, 1).toSpliced(i + offset, 0, item));
  }
</script>

<section class="panel stack" aria-label="Variants">
  <h2>Variants</h2>
  <p>
    The first matching variant replaces the default actions. Use an OS state key for
    platform-specific steps.
  </p>
  {#each value as variant, i (i)}
    <fieldset class="stack">
      <legend>Variant {i + 1}</legend>
      <strong>Use when</strong>
      <RequiredCondition
        when={variant.when}
        {keys}
        change={(when: Condition) => {
          change(value.with(i, { ...variant, when }));
        }}
      />
      <strong>Replacement actions</strong>
      <ActionBuilder
        value={variant.actions}
        {actions}
        {pages}
        change={(steps: ActionStep[]) => {
          change(value.with(i, { ...variant, actions: steps }));
        }}
      />
      <div class="row">
        <button
          type="button"
          class="action"
          aria-label="Move variant {i + 1} up"
          disabled={i === 0}
          onclick={() => {
            move(i, -1);
          }}
        >
          Up
        </button>
        <button
          type="button"
          class="action"
          aria-label="Move variant {i + 1} down"
          disabled={i === value.length - 1}
          onclick={() => {
            move(i, 1);
          }}
        >
          Down
        </button>
        <button
          type="button"
          class="action quiet danger"
          aria-label="Delete variant {i + 1}"
          onclick={() => {
            change(value.toSpliced(i, 1));
          }}
        >
          Delete variant
        </button>
      </div>
    </fieldset>
  {/each}
  <button
    type="button"
    class="action"
    onclick={() => {
      change([...value, { when: { any: [] }, actions: [] }]);
    }}
  >
    Add variant
  </button>
</section>

<style>
  section,
  fieldset {
    min-width: 0;
  }
  fieldset {
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    padding: var(--space-3);
  }
  legend {
    color: var(--accent-ink);
    padding-inline: var(--space-1);
  }
</style>
