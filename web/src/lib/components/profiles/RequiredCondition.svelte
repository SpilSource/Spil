<script lang="ts">
  import type { Condition, StateKeyDecl } from '$lib/gen';
  import ConditionBuilder from '../editor/ConditionBuilder.svelte';

  let {
    when,
    keys,
    change,
  }: {
    when: Condition;
    keys: StateKeyDecl[];
    change: (when: Condition) => void;
  } = $props();

  // Both contexts and variants require a rule. An empty disjunction never matches.
  const inactive = $derived('any' in when && !when.any.length);
</script>

{#if inactive}<p>Inactive until you add a condition.</p>{/if}
<ConditionBuilder
  value={inactive ? undefined : when}
  {keys}
  change={(next: Condition | undefined) => {
    change(next ?? { any: [] });
  }}
/>
