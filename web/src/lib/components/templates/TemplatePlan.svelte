<script lang="ts">
  import type { TemplateRequest, TemplateReview } from '$lib/gen';

  let {
    request,
    review,
    apply,
  }: {
    request: TemplateRequest;
    review: TemplateReview;
    apply: (approved: number[]) => void;
  } = $props();
  const plan = $derived(review.plan);
  let checked = $state<boolean[]>([]);
  // Indices refer to the full ordered review, including the unchanged actions.
  const required = $derived(review.effects.flatMap((effect, i) => (effect.changed ? [i] : [])));
  const ready = $derived(
    !!plan.token &&
      !!plan.changes.length &&
      !plan.errors.length &&
      required.every((i) => checked[i]),
  );
</script>

<section class="stack">
  <h2>Review {request.name} · {request.mode}</h2>
  {#if request.mode === 'eject'}
    <p>Ejection keeps a local copy and stops tracking the linked template.</p>
  {/if}
  <p>Source: {request.source} · <code>{request.commit}</code></p>
  <p>Base revision: <code>{plan.base}</code></p>
  <div>
    <strong>Inputs</strong>
    <pre>{JSON.stringify(request.inputs, null, 2)}</pre>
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
    {#if !plan.errors.length}<p>No changes to apply.</p>{/if}
  {/each}
  <h2>Side effects</h2>
  {#each review.effects as effect, i (i)}
    <div>
      <strong>
        {i + 1}. {effect.button} · {effect.side_effect} · {effect.changed
          ? 'New or changed'
          : 'Unchanged'}
      </strong>
      <pre>{JSON.stringify(effect.call, null, 2)}</pre>
      {#if effect.changed}
        <label class="row">
          <input type="checkbox" bind:checked={checked[i]} />
          Approve {i + 1} · {effect.button} · {effect.call.connector} / {effect.call.action}
        </label>
      {/if}
    </div>
  {:else}
    <p>No side effects.</p>
  {/each}
  <button
    class="action primary"
    disabled={!ready}
    onclick={() => {
      if (ready) apply(required);
    }}
  >
    Apply template
  </button>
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
