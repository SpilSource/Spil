<script lang="ts">
  import type { JsonValue } from '$lib/gen';
  let {
    label,
    current,
    edit,
    objectOnly,
  }: {
    label: string;
    current: JsonValue | undefined;
    edit: (value: JsonValue | undefined) => void;
    objectOnly: boolean;
  } = $props();
  let text = $derived(current === undefined ? '' : JSON.stringify(current, null, 2));
  let error = $state('');

  function update(input: string) {
    text = input;
    error = '';
    if (!input.trim()) {
      edit(undefined);
      return;
    }
    let parsed: JsonValue;
    try {
      parsed = JSON.parse(input) as JsonValue;
    } catch {
      error = 'Enter valid JSON. The last valid value is still in the draft.';
      return;
    }
    if (objectOnly && (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))) {
      error = 'Enter a JSON object.';
      return;
    }
    edit(parsed);
  }
</script>

<label>
  {label} (JSON)
  <textarea
    rows="4"
    value={text}
    spellcheck="false"
    autocapitalize="off"
    aria-invalid={!!error}
    oninput={(event) => {
      update(event.currentTarget.value);
    }}></textarea>
</label>
{#if error}<p role="alert">{error}</p>{/if}
