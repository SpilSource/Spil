<script lang="ts">
  import { errorMessage, get } from '$lib/api/security';
  import type { ConnectorPage } from '$lib/gen';

  let {
    connectors,
    name,
    choose,
  }: {
    connectors: string[];
    name: string;
    choose: (id: string) => void;
  } = $props();
  let connector = $derived(connectors[0] ?? '');
  let query = $state('');
  let page = $state.raw<ConnectorPage>();
  let offset = $state(0);
  let busy = $state(false);
  let failure = $state('');

  async function search(start: number) {
    if (busy) return;
    busy = true;
    failure = '';
    page = undefined;
    const params = new URLSearchParams({ id: connector, query, offset: String(start) });
    try {
      page = await get<ConnectorPage>(`/api/connectors/catalog?${params.toString()}`);
      offset = start;
    } catch (error) {
      failure = errorMessage(error, 'Catalog unavailable. Check the connector and try again.');
    } finally {
      busy = false;
    }
  }
</script>

<form
  aria-label="Find entity for {name}"
  onsubmit={(e) => {
    e.preventDefault();
    void search(0);
  }}
>
  <fieldset class="row" disabled={busy}>
    <label>
      Connector
      <select bind:value={connector} onchange={() => (page = undefined)}>
        {#each connectors as id (id)}<option value={id}>{id}</option>{/each}
      </select>
    </label>
    <label>
      Search entities
      <input type="search" bind:value={query} maxlength="128" oninput={() => (page = undefined)} />
    </label>
    <button class="action">Search</button>
  </fieldset>
</form>
{#if failure}<p role="alert">{failure}</p>{/if}
{#if page}
  <div class="row">
    {#each page.keys as field (field.key)}
      {@const id = field.key.startsWith(`${connector}.`)
        ? field.key.slice(connector.length + 1)
        : field.key}
      <button
        class="action"
        aria-label="Use {id}"
        onclick={() => {
          choose(id);
          page = undefined;
        }}
      >
        {field.title ? `${field.title} · ` : ''}{id}
      </button>
    {:else}
      <p>No matching entities.</p>
    {/each}
  </div>
  {#if page.total > 50}
    <div class="row">
      <button class="action" disabled={offset === 0} onclick={() => search(offset - 50)}>
        Previous
      </button>
      <button
        class="action"
        disabled={offset + 50 >= page.total}
        onclick={() => search(offset + 50)}
      >
        Next
      </button>
    </div>
  {/if}
{/if}

<style>
  fieldset.row {
    align-items: end;
    padding: var(--space-2) 0;
    min-width: 0;
    border: 0;
  }
  label {
    flex: 1 1 8rem;
    min-width: 0;
  }
</style>
