<script lang="ts">
  import { errorMessage, post } from '$lib/api/security';

  let { profiles }: { profiles: string[] } = $props();
  let profile = $derived(profiles[0] ?? '');
  let name = $state('');
  let busy = $state(false);
  let failure = $state('');
  let files = $state.raw<Record<string, string>>();

  function reset() {
    files = undefined;
    failure = '';
  }

  async function generate() {
    if (busy || !profile || !name.trim()) return;
    busy = true;
    reset();
    try {
      const response = await post('templates/export', { profile, name: name.trim() });
      files = (await response.json()) as Record<string, string>;
    } catch (error) {
      failure = errorMessage(
        error,
        'Could not export this profile. Check the template name and profile.',
      );
    } finally {
      busy = false;
    }
  }
</script>

<details>
  <summary>Export profile</summary>
  {#if profiles.length}
    <form
      onsubmit={(e) => {
        e.preventDefault();
        void generate();
      }}
    >
      <fieldset class="row" disabled={busy}>
        <label>
          Profile
          <select bind:value={profile} onchange={reset}>
            {#each profiles as id (id)}<option value={id}>{id}</option>{/each}
          </select>
        </label>
        <label>
          Export name<input
            bind:value={name}
            oninput={reset}
            autocapitalize="off"
            spellcheck="false"
          />
        </label>
        <button class="action" disabled={!name.trim()}>Export template</button>
      </fieldset>
    </form>
  {:else}
    <p>No profiles to export.</p>
  {/if}
  {#if failure}<p role="alert">{failure}</p>{/if}
  {#if files}
    <p>Review suggested inputs in template.yaml. Save each file at the path shown.</p>
    {#each Object.entries(files) as [path, yaml] (path)}
      <div class="row spread">
        <code>{path}</code>
        <a
          class="action"
          aria-label="Download {path}"
          download={path.split('/').at(-1)}
          href="data:application/yaml;charset=utf-8,{encodeURIComponent(yaml)}"
        >
          Download
        </a>
      </div>
      <pre>{yaml}</pre>
    {:else}
      <p>No files returned.</p>
    {/each}
  {/if}
</details>

<style>
  summary {
    cursor: pointer;
    font-weight: 600;
    padding-block: var(--space-3);
    border-top: 1px solid var(--border);
  }
  fieldset.row {
    align-items: end;
    min-width: 0;
    border: 0;
    padding: 0 0 var(--space-3);
  }
  label {
    min-width: 0;
    flex: 1 1 12rem;
  }
  pre {
    white-space: pre-wrap;
    padding: var(--space-3);
    background: var(--surface-0);
    border-radius: var(--radius-md);
  }
</style>
