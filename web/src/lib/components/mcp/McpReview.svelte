<script lang="ts">
  import type { McpDecision, McpProposal } from '$lib/gen';

  let {
    proposal,
    busy,
    decide,
    back,
  }: {
    proposal: McpProposal;
    busy: boolean;
    decide: (decision: McpDecision) => void;
    back: () => void;
  } = $props();
  const plan = $derived(proposal.plan);
  let checked = $state<boolean[]>([]);
  // The hub indexes the complete call list, including unchanged effects.
  const required = $derived(proposal.effects.flatMap((effect, i) => (effect.changed ? [i] : [])));
  const ready = $derived(
    !!plan.token &&
      !!plan.changes.length &&
      !plan.errors.length &&
      required.every((i) => checked[i]),
  );

  function submit(accept: boolean) {
    if (busy || (accept && !ready)) return;
    decide({ id: proposal.id, token: plan.token, accept, approved: accept ? required : [] });
  }
</script>

<section class="stack" aria-busy={busy}>
  <div class="row spread">
    <h2>{proposal.name}</h2>
    <button class="action quiet" disabled={busy} onclick={back}>Back to proposals</button>
  </div>
  <div>
    <p>Proposal: <code>{proposal.id}</code></p>
    <p>Device: <code>{proposal.device}</code></p>
    <p>Tool: <code>{proposal.tool}</code></p>
    <p>Base revision: <code>{plan.base}</code></p>
  </div>
  {#each plan.errors as error, i (i)}
    <p role="alert">{error}</p>
  {/each}
  {#if plan.assets.length}
    <div>
      <strong>Assets</strong>
      {#each plan.assets as asset, i (i)}<p><code>{asset}</code></p>{/each}
    </div>
  {/if}
  {#each plan.changes as change, i (i)}
    <div>
      <strong>{change.path}</strong>
      {#if change.before !== undefined}
        <p>{change.after === undefined ? 'Removed' : 'Before'}</p>
        <pre>{JSON.stringify(change.before, null, 2)}</pre>
      {/if}
      {#if change.after !== undefined}
        <p>{change.before === undefined ? 'Added' : 'After'}</p>
        <pre class="after">{JSON.stringify(change.after, null, 2)}</pre>
      {/if}
    </div>
  {:else}
    <p>No changes to apply.</p>
  {/each}
  <h2>Side effects</h2>
  {#each proposal.effects as effect, i (i)}
    <div>
      <strong>
        {i + 1}. {effect.button} · {effect.side_effect} · {effect.changed
          ? 'New or changed'
          : 'Unchanged'}
      </strong>
      <pre>{JSON.stringify(effect.call, null, 2)}</pre>
      {#if effect.changed}
        <label class="row">
          <input type="checkbox" disabled={busy} bind:checked={checked[i]} />
          Approve {i + 1} · {effect.button} · {effect.call.connector} / {effect.call.action}
        </label>
      {/if}
    </div>
  {:else}
    <p>No side effects.</p>
  {/each}
  <div class="row spread">
    <button
      class="action danger"
      disabled={busy}
      onclick={() => {
        submit(false);
      }}
    >
      Reject proposal
    </button>
    <button
      class="action primary"
      disabled={busy || !ready}
      onclick={() => {
        submit(true);
      }}
    >
      Approve proposal
    </button>
  </div>
</section>

<style>
  section {
    border-top: 1px solid var(--border);
    padding-top: var(--space-4);
  }
  pre {
    white-space: pre-wrap;
    margin: var(--space-1) 0;
    padding: var(--space-3);
    border-radius: var(--radius-md);
    background: var(--surface-0);
  }
  .after {
    background: var(--accent-soft);
  }
  label {
    min-height: 2.875rem;
  }
  input {
    width: 1.25rem;
    height: 1.25rem;
    accent-color: var(--accent);
  }
</style>
