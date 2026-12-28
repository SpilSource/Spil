<script lang="ts">
  import { onMount } from 'svelte';
  import { errorMessage, get } from '$lib/api/security';
  import type { ConnectorPage, ConnectorStatus } from '$lib/gen';
  import Dialog from '../Dialog.svelte';

  const pageSize = 50;
  let list = $state.raw<ConnectorStatus[]>([]);
  let loading = $state(false);
  let failure = $state('');
  let selected = $state('');
  let search = $state('');
  let query = $state('');
  let offset = $state(0);
  let page = $state.raw<ConnectorPage>();
  let pageError = $state('');
  let pending = $state.raw<AbortController>();

  async function refresh() {
    loading = true;
    failure = '';
    try {
      list = await get<ConnectorStatus[]>('/api/connectors');
    } catch (error) {
      list = [];
      failure = errorMessage(error, 'Could not load connector status. Refresh to try again.');
    } finally {
      loading = false;
    }
  }

  async function load(start: number, text: string) {
    const request = new AbortController();
    pending = request;
    page = undefined;
    pageError = '';
    const params = new URLSearchParams({ id: selected, query: text, offset: String(start) });
    try {
      const result = await get<ConnectorPage>(
        `/api/connectors/catalog?${params.toString()}`,
        request.signal,
      );
      if (request.signal.aborted) return;
      page = result;
      offset = start;
      query = text;
    } catch (error) {
      if (!request.signal.aborted) {
        pageError = errorMessage(error, 'Could not load the catalog. Search again to retry.');
      }
    } finally {
      if (pending === request) pending = undefined;
    }
  }

  function close() {
    pending?.abort();
    pending = undefined;
    selected = search = '';
    page = undefined;
  }

  onMount(() => {
    void refresh();
    return () => pending?.abort();
  });
</script>

<section class="stack" aria-label="Connector status" aria-busy={loading}>
  <div class="row spread">
    <h2>Connector status</h2>
    <button class="action" disabled={loading} onclick={refresh}>Refresh status</button>
  </div>
  {#if failure}
    <p role="alert">{failure}</p>
  {:else}
    {#each list as status (status.id)}
      <div class="row spread">
        <div>
          <strong>{status.id}</strong>
          <p>
            {status.online ? 'Online' : 'Offline'} · {status.actions} actions · {status.keys} keys
            {#if status.last_event}
              · Last event: {status.last_event}{/if}
          </p>
        </div>
        <button
          class="action"
          aria-label="Catalog for {status.id}"
          onclick={() => {
            selected = status.id;
            void load(0, '');
          }}
        >
          Catalog
        </button>
      </div>
    {:else}
      <p>{loading ? 'Loading status…' : 'No connectors reported.'}</p>
    {/each}
  {/if}
</section>

{#if selected}
  <Dialog cancel={close}>
    <div class="stack">
      <div class="row spread">
        <h2 id="dialog-title">Catalog · {selected}</h2>
        <button class="action quiet" onclick={close}>Close</button>
      </div>
      <form
        class="row"
        onsubmit={(event) => {
          event.preventDefault();
          if (!pending) void load(0, search);
        }}
      >
        <label>
          Search entities
          <input type="search" bind:value={search} autocapitalize="off" spellcheck="false" />
        </label>
        <button class="action primary" disabled={!!pending}>Search</button>
      </form>
      {#if pending}<p role="status">Loading entities…</p>{/if}
      {#if pageError}<p role="alert">{pageError}</p>{/if}
      {#if page}
        <div class="row spread">
          <button
            class="action"
            disabled={!!pending || offset === 0}
            onclick={() => load(offset - pageSize, query)}
          >
            Previous
          </button>
          <span>{page.total ? offset + 1 : 0}–{offset + page.keys.length} of {page.total}</span>
          <button
            class="action"
            disabled={!!pending || offset + pageSize >= page.total}
            onclick={() => load(offset + pageSize, query)}
          >
            Next
          </button>
        </div>
        <div class="stack results">
          {#each page.keys as key (key.key)}
            <div>
              <code>{key.key}</code>
              <p>{key.title ? `${key.title} · ` : ''}{key.ty.type}</p>
            </div>
          {:else}
            <p>No matching entities.</p>
          {/each}
        </div>
      {/if}
    </div>
  </Dialog>
{/if}

<style>
  form.row {
    align-items: flex-end;
  }
  label {
    flex: 1 1 12rem;
    min-width: 0;
  }
  .results {
    max-height: 45dvh;
    overflow: auto;
  }
  code {
    -webkit-user-select: all;
    user-select: all;
  }
</style>
