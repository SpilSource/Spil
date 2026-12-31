<script lang="ts">
  import { errorMessage, get, HubError, post } from '$lib/api/security';
  import type { McpDecision, McpProposal } from '$lib/gen';
  import McpReview from './McpReview.svelte';
  import McpToken from './McpToken.svelte';

  let { refresh }: { refresh: () => Promise<void> } = $props();
  let open = $state(false);
  let proposals = $state.raw<McpProposal[]>();
  let review = $state.raw<McpProposal>();
  let busy = $state(false);
  let error = $state('');
  let status = $state('');

  async function reload(message = '') {
    if (busy) return;
    busy = true;
    review = proposals = undefined;
    error = '';
    status = message;
    try {
      proposals = await get<McpProposal[]>('/api/mcp/proposals');
    } catch (failure) {
      error = errorMessage(failure, 'Could not load MCP proposals. Reload proposals to try again.');
    } finally {
      busy = false;
    }
  }

  async function decide(decision: McpDecision) {
    if (busy || !review) return;
    busy = true;
    error = status = '';
    try {
      await post('mcp/decide', decision);
    } catch (failure) {
      review = proposals = undefined;
      error =
        failure instanceof HubError && failure.status === 409
          ? 'The plan is out of date. Reload proposals to review again.'
          : errorMessage(failure, 'Could not confirm the decision. Reload proposals to check.');
      return;
    } finally {
      busy = false;
    }
    await reload(decision.accept ? 'Proposal approved.' : 'Proposal rejected.');
  }
</script>

<details
  bind:open
  ontoggle={(event) => {
    if (event.currentTarget.open) void reload();
    else review = undefined;
  }}
>
  <summary>MCP</summary>
  {#if open}
    <div class="stack content">
      <div class="row spread">
        <h2>Pending proposals</h2>
        <div class="row">
          <button class="action quiet" disabled={busy} onclick={() => reload()}>
            Reload proposals
          </button>
          <McpToken {refresh} />
        </div>
      </div>
      {#if error}<p role="alert">{error}</p>{/if}
      {#if status}<p role="status">{status}</p>{/if}
      {#if review}
        <McpReview proposal={review} {busy} {decide} back={() => (review = undefined)} />
      {:else if busy}
        <p role="status">Loading proposals…</p>
      {:else if proposals}
        {#each proposals as proposal (proposal.id)}
          <div class="row spread">
            <div>
              <strong>{proposal.name}</strong> · <code>{proposal.tool}</code>
              <p>Proposal: <code>{proposal.id}</code></p>
              <p>Device: <code>{proposal.device}</code></p>
            </div>
            <button
              class="action"
              onclick={() => {
                status = '';
                review = proposal;
              }}
            >
              Review proposal
            </button>
          </div>
        {:else}
          <p>No pending proposals.</p>
        {/each}
      {/if}
    </div>
  {/if}
</details>

<style>
  details {
    margin-bottom: var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface-1);
  }
  summary {
    padding: var(--space-3) var(--inset);
    color: var(--accent-ink);
    font-weight: 600;
    cursor: pointer;
    touch-action: manipulation;
  }
  .content {
    padding: 0 var(--inset) var(--inset);
  }
</style>
