<script lang="ts">
  import type { AppAliases } from '$lib/gen';
  import Dialog from '../Dialog.svelte';
  import { aliasConflict } from './profiles';

  let { value, change }: { value: AppAliases; change: (next: AppAliases) => void } = $props();
  let editing = $state(false);
  let original = $state<string>();
  let name = $state('');
  let names = $state('');
  const canonical = $derived(name.trim());
  const alternates = $derived(
    names
      .split('\n')
      .map((line) => line.trim())
      .filter(Boolean),
  );
  const entries = $derived(Object.entries(value));
  const others = $derived(entries.filter(([key]) => key !== original));

  const conflict = $derived(aliasConflict(others, [canonical, ...alternates]));

  function edit(key?: string) {
    original = key;
    name = key ?? '';
    names = key === undefined ? '' : (value[key]?.join('\n') ?? '');
    editing = true;
  }

  function close() {
    editing = false;
  }

  function save(event: SubmitEvent) {
    event.preventDefault();
    if (!canonical || conflict) return;
    change({ ...Object.fromEntries(others), [canonical]: alternates });
    close();
  }
</script>

<section class="panel stack" aria-label="App aliases">
  <div class="row spread">
    <h2>App aliases</h2>
    <button
      type="button"
      class="action"
      onclick={() => {
        edit();
      }}
    >
      Add alias
    </button>
  </div>
  <p>Use one name for the same focused app across machines and profiles.</p>
  {#each entries as [key, aliases] (key)}
    <div class="row spread entry">
      <div>
        <strong>{key}</strong>
        <p>{aliases.join(' · ')}</p>
      </div>
      <div class="row">
        <button
          type="button"
          class="action"
          aria-label="Edit alias {key}"
          onclick={() => {
            edit(key);
          }}
        >
          Edit
        </button>
        <button
          type="button"
          class="action quiet danger"
          aria-label="Delete alias {key}"
          onclick={() => {
            change(Object.fromEntries(entries.filter(([id]) => id !== key)));
          }}
        >
          Delete
        </button>
      </div>
    </div>
  {/each}
</section>

{#if editing}
  <Dialog cancel={close}>
    <form class="stack" onsubmit={save}>
      <h2 id="dialog-title">{original === undefined ? 'Add' : 'Edit'} alias</h2>
      <label>
        Canonical name
        <input
          bind:value={name}
          required
          autocapitalize="off"
          spellcheck="false"
          placeholder="cs2"
        />
      </label>
      <label>
        Alternate names
        <textarea
          rows="4"
          bind:value={names}
          autocapitalize="off"
          spellcheck="false"
          aria-describedby="alternate-help"
          placeholder="Counter-Strike 2&#10;cs2.exe"></textarea>
      </label>
      <p id="alternate-help">Enter one name per line. The canonical name already matches itself.</p>
      {#if conflict}<p role="alert">“{conflict}” is already in use.</p>{/if}
      <div class="row spread">
        <button type="button" class="action quiet" onclick={close}>Cancel</button>
        <button class="action primary" disabled={!canonical || !!conflict}>Save alias</button>
      </div>
    </form>
  </Dialog>
{/if}

<style>
  .entry {
    border-top: 1px solid var(--border);
    padding-top: var(--space-3);
  }
</style>
