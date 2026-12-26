<script lang="ts">
  import type { ConfigPlan } from '$lib/gen';
  import Dialog from '../Dialog.svelte';

  let {
    plan,
    busy,
    apply,
    cancel,
  }: {
    plan: ConfigPlan;
    busy: boolean;
    apply: (message: string) => void;
    cancel: () => void;
  } = $props();
  let message = $state('');
  const ready = $derived(!plan.errors.length && !!plan.token && !!plan.changes.length);
  const invalid = $derived(
    new TextEncoder().encode(message.trim()).length > 256 || /\p{Cc}/u.test(message.trim()),
  );
</script>

<Dialog {cancel}>
  <div class="stack">
    <div class="row spread">
      <h2 id="dialog-title">Review changes</h2>
      <button class="action quiet" disabled={busy} onclick={cancel}>Back to editor</button>
    </div>
    {#each plan.errors as error, i (i)}
      <p role="alert">{error}</p>
    {/each}
    {#if plan.assets.length}
      <strong>Assets</strong>
      {#each plan.assets as asset, i (i)}
        <code>{asset}</code>
      {/each}
    {/if}
    {#each plan.changes as change, i (i)}
      <section>
        <strong>{change.path}</strong>
        {#if change.before !== undefined}
          <p>{change.after === undefined ? 'Removed' : 'Before'}</p>
          <pre>{JSON.stringify(change.before, null, 2)}</pre>
        {/if}
        {#if change.after !== undefined}
          <p>{change.before === undefined ? 'Added' : 'After'}</p>
          <pre class="after">{JSON.stringify(change.after, null, 2)}</pre>
        {/if}
      </section>
    {:else}
      {#if !plan.errors.length}<p>No changes to apply.</p>{/if}
    {/each}
    {#if ready}
      <label>
        Commit message
        <input
          bind:value={message}
          aria-invalid={invalid}
          disabled={busy}
          placeholder="Describe the change"
        />
      </label>
      {#if invalid}<p role="alert">Use up to 256 bytes without control characters.</p>{/if}
      <button
        class="action primary"
        disabled={busy || invalid || !message.trim()}
        onclick={() => {
          apply(message);
        }}
      >
        {busy ? 'Applying…' : 'Apply changes'}
      </button>
    {/if}
  </div>
</Dialog>

<style>
  pre {
    white-space: pre-wrap;
    margin: var(--space-1) 0;
    padding: var(--space-3);
    border-radius: var(--radius-md);
    background: var(--surface-0);
    border-left: 3px solid var(--muted);
  }
  .after {
    border-color: var(--accent-ink);
    background: var(--accent-soft);
  }
</style>
