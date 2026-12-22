<script lang="ts">
  import { asset } from '$lib/api/audio';
  import { errorMessage, get, post } from '$lib/api/security';
  import type {
    AssetHash,
    AssetKind,
    AssetSources,
    SourceApproval,
    SourceEntry,
    SourcePlan,
    SourceRequest,
  } from '$lib/gen';
  import Dialog from './Dialog.svelte';

  let open = $state(false);
  let sources = $state.raw<AssetSources>();
  let input = $state<HTMLInputElement>();
  let text = $state('');
  let kind = $state<AssetKind>('icon');
  let approval = $state('');
  let review = $state.raw<{ request: SourceRequest; plan: SourcePlan }>();
  let result = $state.raw<SourceEntry>();
  let busy = $state(false);
  let error = $state('');
  let message = $state('');

  const source = $derived(text.trim());
  const path = $derived(source.startsWith('assets/'));
  const host = $derived(httpsHost(source));
  const approved = $derived(!!host && sources?.approved_hosts.includes(host));
  const entries = $derived.by(() => {
    const list = sources?.entries ?? [];
    return result ? [result, ...list.filter((entry) => entry.source !== result?.source)] : list;
  });
  const failures = {
    load: 'Could not load asset sources. Reload the list to try again.',
    approve: 'Could not approve this host. Only public HTTPS hosts are allowed.',
    plan: 'Could not plan this source. Check the path or URL and asset kind.',
    apply: 'Could not apply this source. Reload the source audit and plan again.',
  };

  function httpsHost(value: string) {
    if (!/^https:\/\//i.test(value) || !URL.canParse(value)) return '';
    const { username, password, hostname } = new URL(value);
    // Offer consent for public DNS names only. The hub checks the resolved addresses.
    if (
      username ||
      password ||
      value.includes('#') ||
      hostname.length > 253 ||
      !hostname.includes('.') ||
      /\.(\d+|local|localhost|lan|internal|home\.arpa)$/.test(hostname) ||
      !hostname.split('.').every((label) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/.test(label))
    )
      return '';
    return hostname;
  }

  function valid(hash: AssetHash | null) {
    return typeof hash === 'string' && /^sha256:[a-f0-9]{64}$/.test(hash);
  }

  function reset() {
    review = undefined;
    error = message = '';
  }

  async function run(operation: keyof typeof failures, action?: () => Promise<void>) {
    if (busy) return;
    reset();
    busy = true;
    let fallback = failures[operation];
    try {
      await action?.();
      if (operation === 'plan') return;
      fallback = failures.load;
      const data = await get<AssetSources>('/api/sources');
      if (
        !Array.isArray(data.entries) ||
        !Array.isArray(data.approved_hosts) ||
        !Array.isArray(data.audit)
      )
        throw new Error('Invalid asset sources');
      sources = data;
      if (operation !== 'apply') result = undefined;
    } catch (failure) {
      error = errorMessage(failure, fallback);
    } finally {
      busy = false;
    }
  }

  function approve() {
    const data: SourceApproval = { host: approval };
    approval = '';
    return run('approve', async () => {
      await post('sources/approve', data);
      message = `${data.host} approved. Plan offline to resolve the source.`;
    });
  }

  function check(refresh: boolean) {
    const request: SourceRequest = { source, kind, refresh, expected: null };
    return run('plan', async () => {
      const plan = (await (await post('sources/plan', request)).json()) as SourcePlan;
      if (
        (plan.after !== null && !valid(plan.after)) ||
        (plan.before !== null && !valid(plan.before)) ||
        typeof plan.blocked !== 'boolean'
      )
        throw new Error('Invalid source plan');
      review = { request, plan };
    });
  }

  function apply() {
    if (!review) return;
    const { request, plan } = review;
    const data: SourceRequest = { ...request, expected: plan.after };
    return run('apply', async () => {
      const entry = (await (await post('sources/apply', data)).json()) as SourceEntry;
      if (!valid(entry.hash)) throw new Error('Invalid asset hash');
      result = entry;
      message = request.refresh ? 'Refresh applied.' : 'Source resolved.';
    });
  }

  async function copy(hash: AssetHash) {
    try {
      await navigator.clipboard.writeText(hash);
      message = 'Hash copied.';
    } catch {
      message = 'Select the hash to copy it manually.';
    }
  }
</script>

<details
  bind:open
  ontoggle={(event) => {
    if (event.currentTarget.open) void run('load');
  }}
>
  <summary>Asset sources</summary>
  {#if open}
    <div class="stack content" aria-busy={busy}>
      <div class="row spread">
        <p>Use a path under assets/ on the hub or a public HTTPS URL.</p>
        <button class="action" disabled={busy} onclick={() => run('load')}>Reload list</button>
      </div>
      {#if sources}
        <div class="row fields">
          <label>
            Path or HTTPS URL
            <input
              bind:this={input}
              bind:value={text}
              oninput={reset}
              disabled={busy}
              placeholder="assets/icons/bell.svg"
              autocapitalize="off"
              autocomplete="off"
              spellcheck="false"
              maxlength="2048"
            />
          </label>
          <label>
            Asset kind
            <select
              value={kind}
              onchange={(event) => {
                kind = event.currentTarget.value as AssetKind;
                reset();
              }}
              disabled={busy}
            >
              <option value="icon">Icon</option>
              <option value="sound">Sound</option>
              <option value="image">Image</option>
            </select>
          </label>
        </div>
        <div class="row">
          <button
            class="action primary"
            disabled={busy || (!path && !host)}
            onclick={() => check(false)}
          >
            Plan offline
          </button>
          {#if approved}
            <button class="action" disabled={busy} onclick={() => check(true)}>
              Check refresh
            </button>
          {:else if host}
            <button
              class="action"
              disabled={busy}
              onclick={() => {
                approval = host;
              }}
            >
              Approve host
            </button>
          {/if}
        </div>
        {#if host}
          <p>
            Host: <strong>{host}</strong> · {approved ? 'Approved' : 'Approval required'}. Only the
            hub contacts this host when you resolve or refresh.
          </p>
        {:else if source && !path}
          <p>
            Start with assets/ or use a public HTTPS hostname without credentials or a fragment.
          </p>
        {/if}
        {#if review}
          {@const { request, plan } = review}
          <section
            class="stack plan"
            aria-label={request.refresh ? 'Refresh plan' : 'Offline plan'}
          >
            <h2>{request.refresh ? 'Refresh plan' : 'Offline plan'}</h2>
            <p>{plan.message}</p>
            <dl>
              {#if plan.host}<dt>Host</dt>
                <dd>{plan.host}</dd>{/if}
              <dt>Before</dt>
              <dd><code>{plan.before ?? 'Not locked'}</code></dd>
              <dt>After</dt>
              <dd><code>{plan.after ?? 'Unknown'}</code></dd>
              {#if plan.size !== null}<dt>Size</dt>
                <dd>{plan.size} bytes</dd>{/if}
            </dl>
            {#if !plan.blocked && (path || approved) && (!request.refresh || (plan.after && plan.after !== plan.before))}
              <div class="row">
                <button class="action primary" disabled={busy} onclick={apply}>
                  {request.refresh ? 'Apply refresh' : 'Resolve'}
                </button>
              </div>
            {/if}
          </section>
        {/if}
      {/if}
      {#if busy}<p role="status">Contacting hub…</p>{/if}
      {#if error}<p role="alert">{error}</p>{/if}
      {#if message}<p role="status">{message}</p>{/if}
      {#if sources}
        <div class="row">
          <strong>Approved hosts</strong>
          {#each sources.approved_hosts as name (name)}
            <code>{name}</code>
          {:else}
            <p>None</p>
          {/each}
        </div>
        <h2>Resolved assets</h2>
        {#each entries as entry (entry.source)}
          <article class="row">
            <div class="identity">
              <strong>{entry.source}</strong>
              <p>{entry.kind} · {entry.size} bytes</p>
              <code>{entry.hash}</code>
            </div>
            {#if valid(entry.hash)}
              {#if entry.kind === 'sound'}
                <audio
                  controls
                  preload="none"
                  src={asset(entry.hash)}
                  aria-label="Preview {entry.source}"
                ></audio>
              {:else}
                <img
                  src="{asset(entry.hash)}/128.png"
                  alt="Preview {entry.source}"
                  loading="lazy"
                  width="64"
                  height="64"
                />
              {/if}
              <button class="action" onclick={() => copy(entry.hash)}>Copy hash</button>
            {/if}
            <button
              class="action"
              disabled={busy}
              aria-label="Review {entry.source}"
              onclick={() => {
                reset();
                text = entry.source;
                kind = entry.kind;
                input?.focus();
              }}
            >
              Review
            </button>
          </article>
        {:else}
          <p>No resolved assets yet.</p>
        {/each}
        <h2>Source audit</h2>
        <div class="audit">
          {#each sources.audit as line, index (index)}
            <p>{line}</p>
          {:else}
            <p>No activity yet.</p>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</details>

{#if approval}
  <Dialog
    cancel={() => {
      approval = '';
    }}
  >
    <div class="stack">
      <h2 id="dialog-title">Approve HTTPS host?</h2>
      <strong>{approval}</strong>
      <p>
        This allows future asset downloads from this host. Each request reveals the hub’s IP address
        to the host.
      </p>
      <div class="row">
        <button
          class="action"
          onclick={() => {
            approval = '';
          }}
        >
          Cancel
        </button>
        <button class="action primary" onclick={approve}>Confirm approval</button>
      </div>
    </div>
  </Dialog>
{/if}

<style>
  details {
    margin-bottom: var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface-1);
    overflow-wrap: anywhere;
  }
  summary {
    padding: var(--space-3) var(--inset);
    color: var(--accent-ink);
    font-weight: 600;
    cursor: pointer;
    touch-action: manipulation;
  }
  .content {
    padding: 0 var(--inset) var(--inset);
  }
  .fields label:first-child,
  .identity {
    min-width: 0;
    flex: 1 1 22rem;
  }
  select {
    display: block;
    margin-top: var(--space-2);
    border: 1px solid var(--muted);
    background: var(--surface-0);
    border-radius: var(--radius-md);
    color: var(--text);
    padding: var(--space-3);
    font: inherit;
    font-weight: 450;
    min-height: 2.875rem;
  }
  .plan {
    padding: var(--space-4);
    border-radius: var(--radius-md);
    background: var(--surface-2);
  }
  dl {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: var(--space-2) var(--space-4);
  }
  article {
    border-top: 1px solid var(--border);
    padding-top: var(--space-4);
  }
  code {
    user-select: all;
    -webkit-user-select: all;
  }
  audio {
    max-width: 100%;
  }
  img {
    object-fit: contain;
  }
  .audit {
    max-height: 16rem;
    overflow: auto;
  }
  .audit,
  code {
    font: var(--text-sm)/var(--leading) var(--font-mono);
  }
</style>
