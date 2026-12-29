<script lang="ts">
  import { errorMessage, post } from '$lib/api/security';
  import type { PairOptions, SurfaceTokenInfo } from '$lib/gen';
  import Dialog from './Dialog.svelte';

  let { refresh }: { refresh: () => Promise<void> } = $props();
  let open = $state(false);
  let name = $state('');
  let profileIds = $state('');
  let buttonIds = $state('');
  let busy = $state(false);
  let error = $state('');
  let copyStatus = $state('');
  let info = $state.raw<SurfaceTokenInfo>();
  const ids = (value: string) => [...new Set(value.split(/[\s,]+/).filter(Boolean))];
  const isCurrent = (id: string) => info?.id === id;

  function focusHeading(node: HTMLElement) {
    node.focus();
  }

  function close() {
    if (busy) return;
    info = undefined;
    name = profileIds = buttonIds = error = copyStatus = '';
    open = false;
  }

  async function generate(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !name.trim()) return;
    const profiles = ids(profileIds);
    const buttons = ids(buttonIds);
    if ((profileIds.trim() && !profiles.length) || (buttonIds.trim() && !buttons.length)) {
      error = 'Enter IDs or clear the field to allow all.';
      return;
    }

    busy = true;
    error = '';
    try {
      const options: PairOptions = {
        name: name.trim(),
        profiles,
        buttons,
        scopes: ['surface:press'],
      };
      const response = await post('surfaces/token', options);
      info = (await response.json()) as SurfaceTokenInfo;
    } catch (failure) {
      error = errorMessage(failure, 'Could not generate a token. Check the name and IDs.');
      return;
    } finally {
      busy = false;
    }

    const id = info.id;
    try {
      await refresh();
    } catch {
      if (isCurrent(id)) error = 'Token created. Refresh the device list to see it.';
    }
  }

  async function copy() {
    if (!info) return;
    const id = info.id;
    try {
      await navigator.clipboard.writeText(info.token);
      if (isCurrent(id)) copyStatus = 'Token copied.';
    } catch {
      if (isCurrent(id)) copyStatus = 'Select the token and copy it manually.';
    }
  }
</script>

<button type="button" class="action" aria-haspopup="dialog" onclick={() => (open = true)}>
  New surface token
</button>

{#if open}
  <Dialog cancel={close}>
    {#if info}
      <div class="stack">
        <h2 id="dialog-title" tabindex="-1" {@attach focusHeading}>Connect {name.trim()}</h2>
        <p>This token is shown only once. Save it securely before closing.</p>
        <dl>
          <dt>Surface token</dt>
          <dd><code class="token">{info.token}</code></dd>
          <dt>WebSocket URL</dt>
          <dd><code>wss://{location.host}/surface</code></dd>
          <dt>Hub fingerprint</dt>
          <dd><code>{info.fingerprint}</code></dd>
        </dl>
        {#if error}<p role="alert">{error}</p>{/if}
        {#if copyStatus}<p role="status">{copyStatus}</p>{/if}
        <div class="row spread">
          <button class="action primary" onclick={copy}>Copy token</button>
          <button class="action" onclick={close}>Done</button>
        </div>
      </div>
    {:else}
      <form class="stack" autocomplete="off" onsubmit={generate}>
        <h2 id="dialog-title">New surface token</h2>
        <p>Allow an external surface to press buttons only (<code>surface:press</code>).</p>
        <label>
          Surface name
          <input required bind:value={name} disabled={busy} placeholder="Desk keys" />
        </label>
        <p id="filter-help">
          Separate IDs with commas or spaces. Leave a field blank to allow all profiles or all
          buttons.
        </p>
        <label>
          Profile IDs
          <input
            bind:value={profileIds}
            disabled={busy}
            aria-describedby="filter-help"
            autocapitalize="off"
            spellcheck="false"
            placeholder="studio, pc"
          />
        </label>
        <label>
          Button IDs
          <input
            bind:value={buttonIds}
            disabled={busy}
            aria-describedby="filter-help"
            autocapitalize="off"
            spellcheck="false"
            placeholder="mic, pc.play"
          />
        </label>
        {#if error}<p role="alert">{error}</p>{/if}
        <div class="row spread">
          <button type="button" class="action quiet" disabled={busy} onclick={close}>Cancel</button>
          <button class="action primary" disabled={busy || !name.trim()}>
            {busy ? 'Generating…' : 'Generate token'}
          </button>
        </div>
      </form>
    {/if}
  </Dialog>
{/if}

<style>
  #filter-help,
  dl {
    font-size: var(--text-sm);
  }
  dd + dt {
    margin-top: var(--space-3);
  }
  dd code {
    display: block;
    margin-top: var(--space-1);
    padding: var(--space-2) var(--space-3);
    background: var(--surface-2);
    border-radius: var(--radius-md);
    font-family: var(--font-mono);
    -webkit-user-select: all;
    user-select: all;
  }
  dd .token {
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  @media (height < 40rem) {
    .stack {
      gap: var(--space-3);
    }
  }
</style>
