<script lang="ts">
  import { onDestroy } from 'svelte';
  import { connectSimulator } from '$lib/api/simulator';
  import type { ControlRender, InputKind } from '$lib/gen';
  import { exampleJson, readManifest } from '$lib/api/surface/manifest';
  import SimulatorControl from './SimulatorControl.svelte';

  const id = $props.id();
  let source = $state(exampleJson);
  const result = $derived(readManifest(source));
  const manifest = $derived(result.manifest);
  let connection = $state.raw<ReturnType<typeof connectSimulator>>();
  type Publish = Parameters<typeof connectSimulator>[1];
  let status = $state<Parameters<Publish>[0]>('offline');
  let controls = $state.raw<ControlRender[]>([]);
  const content = $derived(new Map(controls.map((item) => [item.control, item.content])));
  let generation = 0;
  let failure = $state('');

  function connect() {
    if (!manifest || connection) return;
    const current = ++generation;
    failure = '';
    status = 'connecting';
    try {
      connection = connectSimulator(manifest, (next, renders) => {
        if (generation !== current) return;
        status = next;
        controls = renders;
      });
    } catch (error) {
      disconnect();
      failure = error instanceof Error ? error.message : 'Could not connect to the hub.';
    }
  }

  function disconnect() {
    generation++;
    connection?.close();
    connection = undefined;
    controls = [];
    status = 'offline';
  }
  onDestroy(disconnect);

  function send(control: string, event: InputKind) {
    if (manifest && status === 'online')
      connection?.input({ surface: manifest.id, control, event });
  }
</script>

<section class="account panel stack" aria-labelledby="{id}-title">
  <div class="row spread">
    <h2 id="{id}-title">Surface simulator</h2>
    <div class="row">
      <span role="status" class:online={status === 'online'}>{status}</span>
      {#if connection}
        <button type="button" class="action" onclick={disconnect}>Disconnect</button>
      {:else}
        <button type="button" class="action primary" disabled={!manifest} onclick={connect}>
          Connect
        </button>
      {/if}
    </div>
  </div>
  <p>
    Paste a surface manifest or try the example. When connected, controls send live input to the
    hub.
  </p>
  <div class="workspace">
    <div class="editor">
      <div class="row spread">
        <label for={id}>Manifest (JSON)</label>
        <button
          type="button"
          class="action quiet"
          disabled={!!connection}
          onclick={() => {
            source = exampleJson;
            failure = '';
          }}
        >
          Load example
        </button>
      </div>
      <textarea
        {id}
        bind:value={source}
        readonly={!!connection}
        aria-invalid={!!result.error}
        aria-describedby={result.error ? `${id}-error` : undefined}
        rows="14"
        spellcheck="false"
        autocapitalize="off"
        autocomplete="off"></textarea>
    </div>
    {#if manifest}
      <div class="preview">
        <p>{manifest.id} · {manifest.grid.cols} × {manifest.grid.rows} · {manifest.display.type}</p>
        <div class="viewport">
          <div
            class="grid"
            style:grid-template-columns="repeat({manifest.grid.cols}, minmax(8rem, 1fr))"
            style:grid-template-rows="repeat({manifest.grid.rows}, minmax(7.5rem, auto))"
          >
            {#each manifest.controls as item (item.id)}
              <SimulatorControl
                control={item}
                display={manifest.display}
                content={content.get(item.id)}
                online={status === 'online'}
                send={(event: InputKind) => {
                  send(item.id, event);
                }}
              />
            {/each}
          </div>
        </div>
      </div>
    {:else}
      <p role="alert" id="{id}-error">{result.error}</p>
    {/if}
  </div>
  {#if failure}<p role="alert">{failure}</p>{/if}
</section>

<style>
  section {
    min-width: 0;
    container-type: inline-size;
  }
  [role='status'] {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    text-transform: capitalize;
    color: var(--text-muted);
  }
  [role='status']::before {
    content: '';
    width: 0.6rem;
    height: 0.6rem;
    background: var(--muted);
    border-radius: 50%;
  }
  .online::before {
    background: var(--positive);
  }
  .workspace {
    display: grid;
    gap: var(--space-4);
    grid-template-columns: minmax(0, 1fr);
  }
  @container (width >= 48rem) {
    .workspace {
      grid-template-columns: minmax(18rem, 2fr) minmax(0, 3fr);
    }
  }
  .editor,
  .preview {
    min-width: 0;
  }
  textarea {
    display: block;
    width: 100%;
    resize: vertical;
    padding: var(--space-3);
    font: 1rem/1.45 var(--font-mono);
    background: var(--surface-0);
    color: var(--text);
    border-radius: var(--radius-md);
    border: 1px solid var(--muted);
  }
  .preview p {
    padding: var(--space-3) var(--space-2);
    font: var(--text-sm)/1.5 var(--font-mono);
  }
  .viewport {
    overflow: auto;
    max-height: 65dvh;
  }
  .grid {
    display: grid;
    padding: var(--space-2);
    gap: var(--space-3);
  }
</style>
