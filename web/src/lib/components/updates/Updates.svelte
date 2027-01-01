<script lang="ts">
  import { errorMessage, get, HubError, post } from '$lib/api/security';
  import type { DeviceInfo, UpdateDashboard, UpdateSetting, UpdateInstall } from '$lib/gen';
  let { devices }: { devices: DeviceInfo[] } = $props();
  let open = $state(false);
  let data = $state.raw<UpdateDashboard>();
  let manifest = $state<FileList>();
  let artifact = $state<FileList>();
  let busy = $state(false);
  let error = $state('');
  let status = $state('');
  const agents = $derived(devices.filter((d) => !d.revoked && d.scopes.includes('agent')));

  async function refresh(operation?: () => Promise<unknown>, message = '') {
    if (busy) return;
    busy = true;
    error = status = '';
    try {
      if (operation) await operation();
      data = await get<UpdateDashboard>('/api/updates');
      status = message;
    } catch (failure) {
      data = undefined;
      error =
        failure instanceof HubError && failure.status === 409
          ? 'Release changed or already mirrored. Reload to review.'
          : errorMessage(
              failure,
              'Could not verify the update. Check the release files and reload.',
            );
    } finally {
      busy = false;
    }
  }
  function setPolicy(id: string, policy: string) {
    if (policy === 'manual' || policy === 'notify' || policy === 'auto') {
      const setting: UpdateSetting = { id, policy };
      void refresh(
        () => post('updates/policy', setting),
        'Policy saved. Previous approvals cleared.',
      );
    }
  }
  function approve(input: UpdateInstall) {
    void refresh(() => post('updates/install', input), 'Approved for the next update check.');
  }
  async function upload() {
    const file = artifact?.[0],
      signature = manifest?.[0];
    if (!file || !signature || signature.size > 4096 || file.size > 128 * 1024 * 1024) {
      throw new Error('Invalid release files');
    }
    const bytes = new Uint8Array(await signature.arrayBuffer());
    const response = await fetch('/api/updates/mirror', {
      method: 'POST',
      credentials: 'same-origin',
      mode: 'same-origin',
      redirect: 'error',
      signal: AbortSignal.timeout(125000),
      headers: {
        'X-Spil-Release': btoa(String.fromCharCode(...bytes)),
        'X-Spil-CSRF': '1',
        'Content-Type': 'application/octet-stream',
      },
      body: file,
    });
    if (!response.ok) throw new HubError(response.status);
  }
</script>

<details
  bind:open
  ontoggle={(e) => {
    if (e.currentTarget.open) void refresh();
    else manifest = artifact = undefined;
  }}
>
  <summary>Updates</summary>
  {#if open}
    <div class="stack content">
      <div class="row spread">
        <h2>Release mirror</h2>
        <button class="action quiet" disabled={busy} onclick={() => refresh()}>
          Reload releases
        </button>
      </div>
      {#if error}<p role="alert">{error}</p>{/if}
      {#if status}<p role="status">{status}</p>{/if}
      {#if data}
        <p>Running hub {data.version}</p>
        {#if !data.enabled}
          <p>This build has no release key. Signed updates are disabled.</p>
        {:else}
          <fieldset class="stack" disabled={busy}>
            <label>Signed manifest<input type="file" accept=".json" bind:files={manifest} /></label>
            <label>Release file<input type="file" bind:files={artifact} /></label>
            <button
              class="action"
              disabled={!artifact?.length || !manifest?.length}
              onclick={() => refresh(upload, 'Release verified and mirrored.')}
            >
              Verify and mirror
            </button>
            {#each data.releases as release (release.kind + release.target)}
              <div>
                <strong>{release.kind} {release.version} · {release.target}</strong>
                <code>
                  {data.images[release.target] && release.kind === 'image'
                    ? data.images[release.target]
                    : release.sha256}
                </code>
              </div>
            {:else}
              <p>No releases mirrored yet.</p>
            {/each}
            <h2>Agent rollout</h2>
            <p>
              Auto installs matching releases. Notify alerts the PC first. Notify and manual both
              require approval here.
            </p>
            {#each agents as pc (pc.id)}
              <div class="row">
                <label>
                  {pc.name} · {pc.version || 'Unknown version'}
                  <select
                    aria-label="Update policy for {pc.name}"
                    value={data.policies[pc.id] ?? 'notify'}
                    onchange={(e) => {
                      setPolicy(pc.id, e.currentTarget.value);
                    }}
                  >
                    <option value="notify">Notify</option>
                    <option value="manual">Manual</option>
                    <option value="auto">Auto</option>
                  </select>
                </label>
                {#if data.policies[pc.id] !== 'auto'}
                  {#each data.releases.filter((r) => r.kind === 'agent') as r (r.target)}
                    <button
                      class="action"
                      onclick={() => {
                        approve({ id: pc.id, sha256: r.sha256 });
                      }}
                    >
                      Approve {r.version}
                      {r.target} for {pc.name}
                    </button>
                  {/each}
                {/if}
              </div>
            {:else}
              <p>Pair a PC to configure updates.</p>
            {/each}
          </fieldset>
        {/if}
      {/if}
    </div>
  {/if}
</details>

<style>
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
  .content {
    padding: 0 var(--inset) var(--inset);
  }
  fieldset {
    border: 0;
    padding: 0;
    min-width: 0;
  }
  input,
  select,
  code {
    display: block;
    max-width: 100%;
    margin-top: var(--space-2);
  }
  code {
    overflow-wrap: anywhere;
    user-select: all;
  }
</style>
