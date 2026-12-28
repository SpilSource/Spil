<script lang="ts">
  import { get, errorMessage } from '$lib/api/security';
  import type { ConnectorPage, StateKeyDecl } from '$lib/gen';
  let { ids, add }: { ids: string[]; add: (field: StateKeyDecl) => void } = $props();
  let connector = $derived(ids[0] ?? '');
  let query = $state('');
  let page = $state.raw<ConnectorPage>();
  let offset = $state(0);
  let busy = $state(false);
  let error = $state('');
  let added = $state('');

  async function search(start: number) {
    if (busy) return;
    busy = true;
    page = undefined;
    error = added = '';
    const params = new URLSearchParams({ id: connector, query, offset: String(start) });
    try {
      page = await get<ConnectorPage>(`/api/connectors/catalog?${params.toString()}`);
      offset = start;
    } catch (failure) {
      error = errorMessage(failure, 'Catalog unavailable. Check the connector and try again.');
    } finally {
      busy = false;
    }
  }
</script>

<details>
  <summary>Find connector state</summary>
  <form
    onsubmit={(e) => {
      e.preventDefault();
      void search(0);
    }}
  >
    <fieldset class="row" disabled={busy}>
      <label>
        State source
        <select bind:value={connector} onchange={() => (page = undefined)}>
          {#each ids as id (id)}<option value={id}>{id}</option>{/each}
        </select>
      </label>
      <label>
        Search state<input
          type="search"
          bind:value={query}
          maxlength="128"
          oninput={() => (page = undefined)}
        />
      </label>
      <button class="action">Search catalog</button>
    </fieldset>
  </form>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if page}
    <p>{page.total} matching keys. Add a key to the condition and readout pickers.</p>
    <div class="row">
      {#each page.keys as field (field.key)}
        <button
          class="action"
          aria-label="Use {field.key}"
          onclick={() => {
            add(field);
            added = field.key;
          }}
        >
          {field.title ? `${field.title} · ` : ''}{field.key}
        </button>
      {/each}
    </div>
    {#if page.total > 50}
      <div class="row">
        <button class="action" disabled={offset === 0} onclick={() => search(offset - 50)}>
          Previous keys
        </button>
        <button
          class="action"
          disabled={offset + 50 >= page.total}
          onclick={() => search(offset + 50)}
        >
          Next keys
        </button>
      </div>
    {/if}
  {/if}
  {#if added}<p role="status">{added} added to pickers.</p>{/if}
</details>

<style>
  summary {
    cursor: pointer;
    font-weight: 600;
    padding-block: var(--space-3);
  }
  fieldset {
    border: 0;
    padding: 0;
    min-width: 0;
    align-items: end;
  }
  .row {
    margin-bottom: var(--space-3);
  }
  button {
    overflow-wrap: anywhere;
    white-space: normal;
  }
</style>
