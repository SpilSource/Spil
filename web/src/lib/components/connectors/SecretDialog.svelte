<script lang="ts">
  import { validPadId as validId } from '$lib/api/audio';
  import { errorMessage, post } from '$lib/api/security';
  import type { ConnectorSecret } from '$lib/gen';
  import Dialog from '../Dialog.svelte';

  let { close }: { close: (stored: boolean) => void } = $props();
  let name = $state('');
  let value = $state('');
  let busy = $state(false);
  let failure = $state('');
  const ready = $derived(!busy && validId(name) && !!value);

  function cancel() {
    if (!busy) close(false);
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!ready) return;
    busy = true;
    failure = '';
    try {
      const request = post('connectors/secret', { name, value } satisfies ConnectorSecret);
      value = '';
      await request;
      close(true);
    } catch (error) {
      failure = errorMessage(
        error,
        'Could not store the secret. Check the name and enter the value again.',
      );
    } finally {
      busy = false;
    }
  }
</script>

<Dialog {cancel}>
  <form class="stack" onsubmit={submit} autocomplete="off">
    <h2 id="dialog-title">Set secret</h2>
    <p>
      This immediately stores or replaces a value on the hub. Only the name goes in the
      configuration.
    </p>
    <label>
      Secret name
      <input
        bind:value={name}
        required
        maxlength="128"
        disabled={busy}
        placeholder="ha_token"
        autocapitalize="off"
        spellcheck="false"
      />
    </label>
    <label>
      Secret value
      <input type="password" bind:value required disabled={busy} autocomplete="new-password" />
    </label>
    {#if failure}<p role="alert">{failure}</p>{/if}
    <div class="row spread">
      <button type="button" class="action quiet" onclick={cancel} disabled={busy}>Cancel</button>
      <button class="action primary" disabled={!ready}>Store secret</button>
    </div>
  </form>
</Dialog>
