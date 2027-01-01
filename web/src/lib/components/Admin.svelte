<script lang="ts">
  import { onMount, type Snippet } from 'svelte';
  import { devices, errorMessage, passkey, supportsPasskeys } from '$lib/api/security';
  import type { DeviceInfo, SessionInfo } from '$lib/gen';
  import Brand from './Brand.svelte';
  import AssetSources from './AssetSources.svelte';
  import ConnectorPanel from './connectors/ConnectorPanel.svelte';
  import DeviceDialog from './DeviceDialog.svelte';
  import SurfaceToken from './SurfaceToken.svelte';
  import TemplatePanel from './templates/TemplatePanel.svelte';
  import McpPanel from './mcp/McpPanel.svelte';
  import Updates from './updates/Updates.svelte';

  let { session, exit }: { session: SessionInfo; exit: Snippet } = $props();
  const current = $derived(session.device?.id);
  let showTls = $state(false);
  let list = $state.raw<DeviceInfo[]>([]);
  let loading = $state(true);
  let registering = $state(false);
  let error = $state('');
  let message = $state('');
  let dialog = $state.raw<
    { mode: 'edit' | 'revoke'; device: DeviceInfo } | { mode: 'pair'; device: null }
  >();

  async function load() {
    loading = true;
    error = '';
    try {
      list = await devices();
    } catch (failure) {
      error = errorMessage(failure, 'Could not load devices. Refresh to try again.');
    } finally {
      loading = false;
    }
  }

  async function register() {
    registering = true;
    error = message = '';
    try {
      await passkey('register');
      message = 'Passkey added. You can use it the next time you sign in.';
    } catch (failure) {
      error = errorMessage(failure, 'Could not register this passkey. Try again.');
    } finally {
      registering = false;
    }
  }

  function cache(bytes: number | null) {
    if (bytes === null) return '—';
    const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB'];
    const index = Math.min(units.length - 1, Math.floor(Math.log2(Math.max(1, bytes)) / 10));
    return `${(bytes / 1024 ** index).toLocaleString(undefined, { maximumFractionDigits: 1 })} ${units[index] ?? 'B'}`;
  }

  onMount(() => {
    void load();
  });
</script>

<svelte:head>
  <title>Devices · Spil Admin</title>
</svelte:head>

<main class="account">
  <header class="row spread">
    <Brand />
    <nav class="row">
      <a class="action quiet" href="/">Deck</a>
      <a class="action" href="/?admin&editor">Deck editor</a>
      <a class="action" href="/?admin&audio">Audio setup</a>
      <a class="action" href="/?admin&simulator">Surface simulator</a>
      {#if session.passkeys && supportsPasskeys()}
        <button class="action" disabled={registering} onclick={register}>Add passkey</button>
      {/if}
      {@render exit()}
    </nav>
  </header>
  <div class="row spread heading">
    <div>
      <span class="eyebrow">Admin</span>
      <h1>Devices</h1>
    </div>
    <div class="row">
      <button
        class="action"
        disabled={loading}
        onclick={() => {
          message = '';
          void load();
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d="M20 5v6h-6M20 11a8 8 0 1 0-2 7" />
        </svg>
        Refresh
      </button>
      {#if session.secured && !session.insecure}
        <SurfaceToken refresh={load} />
      {/if}
      <button
        class="action primary"
        onclick={() => {
          dialog = { mode: 'pair', device: null };
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v16M4 12h16" /></svg>
        Pair device
      </button>
    </div>
  </div>
  {#if error}<p role="alert">{error}</p>{/if}
  {#if message}<p role="status">{message}</p>{/if}
  {#if session.secured && !session.insecure}
    <details bind:open={showTls}>
      <summary>TLS setup</summary>
      {#if showTls}
        <div class="row tls">
          <div class="stack">
            <div>
              <strong>Hub fingerprint for agent pairing</strong>
              <code>{session.fingerprint}</code>
            </div>
            <p>
              Before trusting the certificate, verify its CA SHA-256 fingerprint against the one
              printed on the hub terminal.
            </p>
            <div class="row">
              <a class="action" href="/api/ca.der">CA certificate</a>
              <a class="action" href="/api/ca.mobileconfig">iPad profile</a>
            </div>
          </div>
          <img
            src="/api/ca-qr.svg"
            alt="Scan to download the iPad profile"
            width="160"
            height="160"
          />
        </div>
      {/if}
    </details>
  {/if}
  <AssetSources />
  {#if session.secured && !session.insecure}
    <ConnectorPanel />
    <TemplatePanel />
    <McpPanel refresh={load} />
    <Updates devices={list} />
  {/if}
  <div class="devices" aria-busy={loading}>
    {#each list as device (device.id)}
      {@const agent = device.scopes.includes('agent')}
      {@const owner = device.scopes.includes('admin')}
      {@const mcp = device.scopes.some((scope) => scope.startsWith('mcp:'))}
      <article class="panel stack" class:revoked={device.revoked}>
        <div class="row identity">
          <div class="icon">
            <svg viewBox="0 0 24 24" aria-hidden="true">
              {#if owner}
                <path d="M12 2 4 5v6q0 7 8 11 8-4 8-11V5Z M9 12l2 2 4-5" />
              {:else if agent}
                <rect x="2" y="4" width="20" height="13" rx="2" /><path d="M12 17v4M8 21h8" />
              {:else}
                <rect x="4" y="2" width="16" height="20" rx="3" /><path d="M11 18h2" />
              {/if}
            </svg>
          </div>
          <div class="name">
            <h2>{device.name}</h2>
            <p>
              {owner ? 'Admin session' : agent ? 'Agent' : mcp ? 'MCP client' : 'Browser'} · {device.id.slice(
                0,
                8,
              )}
            </p>
          </div>
          {#if device.revoked}
            <span class="badge">Revoked</span>
          {:else if device.id === current}
            <span class="badge">This browser</span>
          {/if}
        </div>
        <div class="row scopes">
          {#each device.scopes as scope (scope)}
            <code>{scope}</code>
          {/each}
        </div>
        <dl>
          {#if !agent && !owner && !mcp}
            <dt>Profiles</dt>
            <dd>{device.profiles.join(', ') || 'All'}</dd>
            <dt>Buttons</dt>
            <dd>{device.buttons.join(', ') || 'All'}</dd>
          {/if}
          <dt>Last seen</dt>
          <dd>
            {device.last_seen > 0 ? new Date(device.last_seen * 1000).toLocaleString() : 'Never'}
          </dd>
          <dt>Version</dt>
          <dd>{device.version || '—'}</dd>
          <dt>Latency</dt>
          <dd>{device.latency_ms === null ? '—' : `${String(device.latency_ms)} ms`}</dd>
          <dt>Cache</dt>
          <dd>{cache(device.cache_bytes)}</dd>
        </dl>
        {#if !device.revoked && device.id !== current}
          <footer class="row">
            {#if !agent && !owner && !mcp}
              <button
                class="action"
                aria-label="Edit {device.name}"
                onclick={() => {
                  dialog = { mode: 'edit', device };
                }}
              >
                Edit access
              </button>
            {/if}
            <button
              class="action quiet danger"
              aria-label="Revoke {device.name}"
              onclick={() => {
                dialog = { mode: 'revoke', device };
              }}
            >
              Revoke
            </button>
          </footer>
        {/if}
      </article>
    {:else}
      {#if !error}<p role="status">
          {loading ? 'Loading devices…' : 'No devices yet. Pair a browser or agent to get started.'}
        </p>{/if}
    {/each}
  </div>
  {#if dialog}
    <DeviceDialog
      {...dialog}
      insecure={session.insecure}
      close={(changed) => {
        dialog = undefined;
        if (changed) {
          message = '';
          void load();
        }
      }}
    />
  {/if}
</main>

<style>
  main {
    width: min(100%, 70rem);
    margin-inline: auto;
    padding: max(env(safe-area-inset-top), var(--inset))
      max(env(safe-area-inset-right), var(--inset)) max(env(safe-area-inset-bottom), var(--space-7))
      max(env(safe-area-inset-left), var(--inset));
  }
  header {
    border-bottom: 1px solid var(--border);
    padding-bottom: var(--inset);
  }
  .heading {
    margin: var(--space-6) 0 var(--space-5);
    row-gap: var(--space-4);
  }
  .eyebrow {
    font: 650 var(--text-sm) var(--font-mono);
    text-transform: uppercase;
    letter-spacing: 0.1em;
    color: var(--accent-ink);
  }
  h1 {
    font-size: clamp(2rem, 5vmin, 2.75rem);
  }
  main > p {
    padding-bottom: var(--space-5);
  }
  details {
    margin-bottom: var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface-1);
  }
  summary {
    padding: var(--space-3) var(--inset);
    color: var(--accent-ink);
    font-weight: 600;
    cursor: pointer;
  }
  .tls {
    padding: 0 var(--inset) var(--inset);
    gap: var(--space-4);
    font-size: var(--text-sm);
  }
  .tls .stack {
    flex: 1 1 24rem;
    min-width: 0;
  }
  .tls code {
    display: block;
    width: fit-content;
    margin-top: var(--space-2);
    user-select: all;
    -webkit-user-select: all;
  }
  .tls img {
    margin-inline: auto;
    border-radius: var(--radius-md);
    background: white;
  }
  .devices {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 25rem), 1fr));
    gap: var(--space-4);
  }
  .identity {
    column-gap: var(--space-3);
  }
  .name {
    flex: 1;
    min-width: 6rem;
  }
  .name p,
  dl,
  .scopes,
  .badge {
    font-size: var(--text-sm);
  }
  .icon {
    display: grid;
    place-items: center;
    background: var(--accent-soft);
    color: var(--accent-ink);
    width: 3rem;
    height: 3rem;
    border-radius: var(--radius-lg);
  }
  svg {
    width: 1.3em;
    fill: none;
    stroke: currentColor;
    stroke-linejoin: round;
    stroke-linecap: round;
    stroke-width: 1.8;
  }
  .icon svg {
    width: 1.625rem;
  }
  code,
  .badge {
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--surface-3);
  }
  .badge {
    font-weight: 600;
    color: var(--accent-ink);
    background: var(--accent-soft);
  }
  .revoked :is(.badge, .icon) {
    background: var(--surface-3);
    color: var(--text-muted);
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--space-2) var(--space-4);
    border-top: 1px solid var(--border);
    padding-top: var(--space-4);
    font-variant-numeric: tabular-nums;
  }
  dd {
    text-align: right;
  }
  footer {
    margin-top: auto;
  }
</style>
