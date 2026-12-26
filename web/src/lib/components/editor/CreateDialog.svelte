<script lang="ts">
  import { validPadId } from '$lib/api/audio';
  import Dialog from '../Dialog.svelte';

  let {
    kind,
    ids,
    create,
    cancel,
  }: {
    kind: 'page' | 'button';
    ids: string[];
    create: (id: string) => void;
    cancel: () => void;
  } = $props();
  let id = $state('');
  const duplicate = $derived(ids.includes(id));
  const valid = $derived(validPadId(id) && !duplicate);
</script>

<Dialog {cancel}>
  <form
    class="stack"
    onsubmit={(e) => {
      e.preventDefault();
      if (valid) create(id);
    }}
  >
    <h2 id="dialog-title">Add {kind}</h2>
    <label>
      {kind === 'page' ? 'Page ID' : 'Button ID'}
      <input
        bind:value={id}
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        maxlength="128"
        required
        aria-describedby="id-help"
      />
    </label>
    <p id="id-help">
      Use lowercase letters, numbers, dots, underscores or hyphens. Start each segment with a letter
      or number.
    </p>
    {#if duplicate}<p role="alert">That ID is already in use.</p>{/if}
    <div class="row spread">
      <button class="action quiet" type="button" onclick={cancel}>Cancel</button>
      <button class="action primary" disabled={!valid}>Create {kind}</button>
    </div>
  </form>
</Dialog>
