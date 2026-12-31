<script lang="ts">
  import { errorMessage, post } from '$lib/api/security';
  import type { McpTokenInfo, McpTokenRequest, Scope } from '$lib/gen';
  import Dialog from '../Dialog.svelte';

  let { refresh }: { refresh: () => Promise<void> } = $props();
  const permissions = [
    ['mcp:read', 'Read state, actions, buttons and profiles'],
    ['mcp:execute', 'Press buttons and run actions'],
    ['mcp:edit', 'Propose configuration changes for human approval'],
  ] as const;
  let open = $state(false);
  let name = $state('');
  let scopes = $state<Scope[]>([]);
  let busy = $state(false);
  let refreshFailed = $state(false);
  let error = $state('');
  let copyStatus = $state('');
  let info = $state.raw<McpTokenInfo>();
  const isCurrent = (id: string) => info?.id === id;

  async function generate(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !name.trim() || !scopes.length) return;
    busy = true;
    error = '';
    try {
      const request: McpTokenRequest = { name: name.trim(), scopes };
      info = (await (await post('mcp/token', request)).json()) as McpTokenInfo;
    } catch (failure) {
      error = errorMessage(failure, 'Could not generate an MCP token. Check the name and scopes.');
    } finally {
      busy = false;
    }
  }

  async function close() {
    if (busy) return;
    const created = !!info;
    info = undefined;
    name = error = copyStatus = '';
    scopes = [];
    open = false;
    if (!created) return;
    refreshFailed = false;
    try {
      await refresh();
    } catch {
      refreshFailed = true;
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

  function focusHeading(node: HTMLElement) {
    node.focus();
  }
</script>

<button class="action" aria-haspopup="dialog" onclick={() => (open = true)}>New MCP token</button>
{#if refreshFailed}<p role="alert">Token created. Refresh Devices to see it.</p>{/if}
{#if open}
  <Dialog cancel={close}>
    {#if info}
      <div class="stack">
        <h2 id="dialog-title" tabindex="-1" {@attach focusHeading}>Connect {name.trim()}</h2>
        <p>This token is shown only once. Save it securely before closing.</p>
        <dl>
          <dt>MCP server URL</dt>
          <dd><code>https://{location.host}/mcp</code></dd>
          <dt>Bearer token</dt>
          <dd><code class="token">{info.token}</code></dd>
        </dl>
        <p>Revoke access in Devices under {name.trim()}.</p>
        {#if copyStatus}<p role="status">{copyStatus}</p>{/if}
        <div class="row spread">
          <button class="action primary" onclick={copy}>Copy token</button>
          <button class="action" onclick={close}>Done</button>
        </div>
      </div>
    {:else}
      <form class="stack" autocomplete="off" onsubmit={generate}>
        <h2 id="dialog-title">New MCP token</h2>
        <label>
          Client name
          <input required bind:value={name} disabled={busy} placeholder="Studio assistant" />
        </label>
        <fieldset disabled={busy}>
          <legend>Select one or more scopes</legend>
          {#each permissions as [scope, description] (scope)}
            <label class="row">
              <input type="checkbox" value={scope} bind:group={scopes} />
              <span><code>{scope}</code><br />{description}</span>
            </label>
          {/each}
        </fieldset>
        {#if error}<p role="alert">{error}</p>{/if}
        <div class="row spread">
          <button type="button" class="action quiet" disabled={busy} onclick={close}>Cancel</button>
          <button class="action primary" disabled={busy || !name.trim() || !scopes.length}>
            {busy ? 'Generating…' : 'Generate token'}
          </button>
        </div>
      </form>
    {/if}
  </Dialog>
{/if}

<style>
  fieldset {
    border: 0;
    min-width: 0;
    padding: 0;
  }
  fieldset label {
    min-height: 2.875rem;
    margin-top: var(--space-2);
  }
  span {
    flex: 1;
    font-size: var(--text-sm);
    font-weight: 450;
  }
  input[type='checkbox'] {
    width: 1.25rem;
    height: 1.25rem;
    accent-color: var(--accent);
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
    -webkit-user-select: all;
    user-select: all;
  }
  dd .token {
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
</style>
