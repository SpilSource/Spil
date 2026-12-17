<script lang="ts">
  import { getHealth } from '$lib/api/health';
  import type { ApiError } from '$lib/api/client';
  import type { HealthResponse } from '$lib/gen/HealthResponse';

  type State =
    | { phase: 'loading' }
    | { phase: 'online'; health: HealthResponse }
    | { phase: 'offline'; error: ApiError };

  let state = $state<State>({ phase: 'loading' });

  async function load(signal?: AbortSignal): Promise<void> {
    state = { phase: 'loading' };
    const result = await getHealth(signal);
    if (signal?.aborted) return;
    state = result.ok
      ? { phase: 'online', health: result.data }
      : { phase: 'offline', error: result.error };
  }

  $effect(() => {
    const ctrl = new AbortController();
    void load(ctrl.signal);
    return () => {
      ctrl.abort();
    };
  });

  function describe(error: ApiError): string {
    switch (error.kind) {
      case 'http':
        return `The hub answered with HTTP ${String(error.status)}.`;
      case 'network':
        return `Network error: ${error.message}`;
      case 'parse':
        return 'The hub sent a response we could not read.';
    }
  }
</script>

<div class="status" data-phase={state.phase} role="status" aria-live="polite">
  <span class="dot" aria-hidden="true"></span>
  <div class="text">
    {#if state.phase === 'loading'}
      <p class="title">Connecting to hub…</p>
    {:else if state.phase === 'online'}
      <p class="title">Connected</p>
      <p class="detail">Hub version {state.health.version}</p>
    {:else}
      <p class="title">Hub unreachable</p>
      <p class="detail">{describe(state.error)}</p>
      <button type="button" onclick={() => void load()}>Retry</button>
    {/if}
  </div>
</div>

<style>
  .status {
    display: flex;
    gap: var(--space-4);
    align-items: flex-start;
    padding: var(--space-5) var(--space-6);
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
  }
  .dot {
    flex: none;
    width: 0.75rem;
    height: 0.75rem;
    margin-top: 0.4em;
    border-radius: 50%;
    background: var(--muted);
  }
  [data-phase='online'] .dot {
    background: var(--positive);
  }
  [data-phase='offline'] .dot {
    background: var(--danger);
  }
  [data-phase='loading'] .dot {
    animation: pulse 1.2s var(--ease) infinite alternate;
  }
  @keyframes pulse {
    to {
      opacity: 0.3;
    }
  }
  .text {
    display: grid;
    gap: var(--space-2);
    justify-items: start;
  }
  p {
    margin: 0;
  }
  .title {
    font-weight: 600;
  }
  .detail {
    color: var(--text-muted);
    font-size: var(--text-sm);
  }
  button {
    min-height: 2.75rem;
    margin-top: var(--space-2);
    padding: 0 var(--space-5);
    font: inherit;
    font-weight: 600;
    color: var(--accent-fg);
    background: var(--accent);
    border: 0;
    border-radius: var(--radius-md);
    cursor: pointer;
    transition: background var(--dur) var(--ease);
  }
  button:hover {
    background: var(--accent-hover);
  }
  button:focus-visible {
    outline: var(--focus-ring);
    outline-offset: var(--focus-offset);
  }
</style>
