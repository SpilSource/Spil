<script lang="ts">
  import { onDestroy } from 'svelte';
  import { upload } from '$lib/api/audio';
  import { errorMessage, get } from '$lib/api/security';
  import type {
    AssetSources,
    ConfigView,
    JsonValue,
    TemplateInfo,
    TemplateRequest,
  } from '$lib/gen';
  import EntitySearch from './EntitySearch.svelte';
  import { assetHash, assetOptions, valid } from './inputs';

  let {
    info,
    view,
    draft,
    edit,
    plan,
  }: {
    info: TemplateInfo;
    view: ConfigView;
    draft: TemplateRequest;
    edit: (request: TemplateRequest) => void;
    plan: (request: TemplateRequest) => void;
  } = $props();
  const fields = $derived(Object.entries(info.inputs));
  const ready = $derived(fields.every(([key, field]) => valid(field, draft.inputs[key])));
  let sources = $state.raw<AssetSources>();
  const assets = $derived.by(() => {
    const options = assetOptions(view.config);
    for (const entry of sources?.entries ?? []) options.set(entry.hash, entry.source);
    return options;
  });
  let loading = $state(false);
  async function loadSources() {
    loading = true;
    failure = '';
    try {
      sources = await get<AssetSources>('/api/sources');
    } catch (error) {
      failure = errorMessage(error, 'Could not load asset sources.');
    } finally {
      loading = false;
    }
  }
  const connectors = $derived(Object.keys(view.config.connectors ?? {}));
  let uploading = $state(false);
  let failure = $state('');
  let disposed = false;
  onDestroy(() => {
    disposed = true;
  });

  function set(key: string, value: JsonValue) {
    failure = '';
    edit({ ...draft, inputs: { ...draft.inputs, [key]: value } });
  }

  function choose(key: string, hash: string) {
    const current = draft.inputs[key];
    set(key, current && typeof current === 'object' ? { asset: hash } : hash);
  }

  async function send(key: string, file: File) {
    uploading = true;
    failure = '';
    edit(draft);
    try {
      const kind = /\.(wav|mp3|ogg|flac)$/i.test(file.name) ? 'sound' : 'icon';
      const hash = await upload(kind, file);
      if (!disposed) choose(key, hash);
    } catch (error) {
      failure = errorMessage(error, 'Could not upload this asset. Check the file type and size.');
    } finally {
      uploading = false;
    }
  }
</script>

<fieldset class="stack" disabled={uploading}>
  <div>
    <h2>{info.name} · {info.version}</h2>
    <code>{info.commit}</code>
  </div>
  {#if Object.keys(info.connectors).length}
    <div>
      <strong>Required connectors</strong>
      {#each Object.entries(info.connectors) as [id, version] (id)}
        <p>{id} · {version}</p>
      {/each}
    </div>
  {/if}
  <label>
    Installation
    <select
      value={draft.mode}
      onchange={({ currentTarget }) => {
        edit({ ...draft, mode: currentTarget.value === 'linked' ? 'linked' : 'ejected' });
      }}
    >
      <option value="linked">Linked · pin this commit and allow updates</option>
      <option value="ejected">Ejected · install a detached copy</option>
    </select>
  </label>
  {#if fields.some(([, field]) => field.kind === 'asset')}
    <button class="action" disabled={loading} onclick={loadSources}>Load asset sources</button>
  {/if}
  <div class="fields">
    {#each fields as [key, field] (key)}
      {@const value = draft.inputs[key]}
      {@const text = typeof value === 'string' ? value : ''}
      <div>
        {#if field.kind === 'bool'}
          <label class="row check">
            <input
              type="checkbox"
              checked={value === true}
              onchange={({ currentTarget }) => {
                set(key, currentTarget.checked);
              }}
            />
            {key}
          </label>
        {:else if field.kind === 'number'}
          <label>
            {key}
            <input
              type="number"
              step="any"
              value={typeof value === 'number' ? value : ''}
              oninput={({ currentTarget }) => {
                const next = currentTarget.valueAsNumber;
                set(key, Number.isFinite(next) ? next : null);
              }}
            />
          </label>
        {:else if field.kind === 'enum' || field.kind === 'state'}
          <label>
            {key}
            <select
              value={text}
              onchange={({ currentTarget }) => {
                set(key, currentTarget.value);
              }}
            >
              <option value="" disabled>
                Choose {field.kind === 'state' ? 'a state key' : 'an option'}
              </option>
              {#if field.kind === 'state'}
                {#if text && !view.keys.some((entry) => entry.key === text)}
                  <option value={text}>{text} · Not in catalog</option>
                {/if}
                {#each view.keys as entry (entry.key)}
                  <option value={entry.key}>{entry.key} · {entry.ty.type}</option>
                {/each}
              {:else}
                {#each field.choices as choice (choice)}<option value={choice}>
                    {choice}
                  </option>{/each}
              {/if}
            </select>
          </label>
        {:else if field.kind === 'asset'}
          {@const hash = assetHash(value)}
          <label>
            {key}
            <select
              value={hash}
              onchange={({ currentTarget }) => {
                choose(key, currentTarget.value);
              }}
            >
              <option value="" disabled>Choose an asset</option>
              {#if hash && !assets.has(hash)}<option value={hash}>{hash}</option>{/if}
              {#each assets as [id, label] (id)}
                <option value={id}>{label} · {id.slice(7, 17)}</option>
              {/each}
            </select>
          </label>
          <label>
            Upload for {key}
            <input
              type="file"
              accept=".png,.jpg,.jpeg,.webp,.wav,.mp3,.ogg,.flac"
              onchange={({ currentTarget }) => {
                const file = currentTarget.files?.[0];
                currentTarget.value = '';
                if (file) void send(key, file);
              }}
            />
          </label>
        {:else if field.kind === 'string' || field.kind === 'entity'}
          <label>
            {key}
            <input
              value={text}
              autocapitalize="off"
              spellcheck="false"
              oninput={({ currentTarget }) => {
                set(key, currentTarget.value);
              }}
            />
          </label>
          {#if field.kind === 'entity' && text && !valid(field, value)}
            <p role="alert">Use domain.object_id without the connector prefix.</p>
          {/if}
          {#if field.kind === 'entity' && connectors.length}
            <EntitySearch
              {connectors}
              name={key}
              choose={(id: string) => {
                set(key, id);
              }}
            />
          {/if}
        {:else}
          <p role="alert">Unsupported input {key}: {field.kind}</p>
        {/if}
        {#if field.description}<p>{field.description}</p>{/if}
      </div>
    {/each}
  </div>
  {#if failure}<p role="alert">{failure}</p>{/if}
  {#if uploading}<p role="status">Uploading asset…</p>{/if}
  <div class="row">
    <button
      class="action primary"
      disabled={!ready}
      onclick={() => {
        plan(draft);
      }}
    >
      Plan template
    </button>
  </div>
</fieldset>

<style>
  fieldset {
    padding: var(--space-4) 0 0;
    min-width: 0;
    border: 0;
    border-top: 1px solid var(--border);
  }
  .fields {
    display: grid;
    gap: var(--space-4);
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 20rem), 1fr));
  }
  .fields > div {
    min-width: 0;
  }
  .check {
    min-height: 2.875rem;
  }
  input[type='checkbox'] {
    width: 1.25rem;
    height: 1.25rem;
    accent-color: var(--accent);
  }
  p {
    font-size: var(--text-sm);
  }
</style>
