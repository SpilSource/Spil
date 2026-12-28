<script lang="ts">
  import { errorMessage, get, HubError, post } from '$lib/api/security';
  import type {
    Config,
    ConfigApply,
    ConfigDraft,
    ConfigPlan,
    ConfigView,
    Connector,
    MachineGroup,
  } from '$lib/gen';
  import PlanDialog from '../editor/PlanDialog.svelte';
  import ConnectorStatusList from './ConnectorStatusList.svelte';
  import EntryDialog from './EntryDialog.svelte';
  import SecretDialog from './SecretDialog.svelte';
  import { connectorNames } from './connectors';

  let open = $state(false);
  let saved = $state.raw<ConfigView>();
  let draft = $state.raw<Config>({});
  let plan = $state.raw<ConfigPlan>();
  let editing = $state.raw<Connector | MachineGroup>();
  let secret = $state(false);
  let busy = $state(false);
  let stale = $state(false);
  let failure = $state('');
  let message = $state('');
  const dirty = $derived(!!saved && JSON.stringify(saved.config) !== JSON.stringify(draft));

  function install(view: ConfigView) {
    saved = view;
    draft = view.config;
    stale = false;
    plan = undefined;
  }

  async function run(operation: () => Promise<void>, fallback: string) {
    if (busy) return;
    busy = true;
    message = failure = '';
    try {
      await operation();
    } catch (error) {
      plan = undefined;
      if (error instanceof HubError && error.status === 409) stale = true;
      else failure = errorMessage(error, fallback);
    } finally {
      busy = false;
    }
  }

  function reload() {
    return run(async () => {
      install(await get<ConfigView>('/api/config'));
    }, 'Could not load configuration. Reload to try again.');
  }

  function change(entry: Connector | MachineGroup, remove = false) {
    const next = { ...draft };
    if ('type' in entry) {
      next.connectors = remove
        ? Object.fromEntries(
            Object.entries(draft.connectors ?? {}).filter(([id]) => id !== entry.id),
          )
        : { ...draft.connectors, [entry.id]: entry };
      if (!Object.keys(next.connectors).length) delete next.connectors;
    } else {
      next.machines = remove
        ? Object.fromEntries(Object.entries(draft.machines ?? {}).filter(([id]) => id !== entry.id))
        : { ...draft.machines, [entry.id]: entry };
      if (!Object.keys(next.machines).length) delete next.machines;
    }
    draft = next;
    editing = undefined;
    plan = undefined;
    failure = message = '';
  }

  function review() {
    if (!saved || stale || !dirty) return;
    const data: ConfigDraft = { base: saved.revision, config: draft };
    return run(async () => {
      const result = (await (await post('config/plan', data)).json()) as ConfigPlan;
      if (result.base !== data.base) throw new HubError(409);
      if (draft === data.config) plan = result;
    }, 'Could not plan changes. Check the connector and group settings.');
  }

  function apply(messageText: string) {
    if (!plan || plan.errors.length || stale || !messageText.trim()) return;
    const data: ConfigApply = {
      base: plan.base,
      token: plan.token,
      config: draft,
      message: messageText.trim(),
    };
    return run(async () => {
      install((await (await post('config/apply', data)).json()) as ConfigView);
      message = 'Changes applied.';
    }, 'Could not apply changes. Reload and review the configuration.');
  }
</script>

<details
  bind:open
  ontoggle={(event) => {
    if (event.currentTarget.open && !saved) void reload();
  }}
>
  <summary>Connectors and machine groups</summary>
  {#if open}
    <div class="stack content">
      <div class="row spread">
        <p>
          {#if saved}
            {dirty ? 'Unsaved draft' : 'Saved'} ·
            <code title={saved.revision}>{saved.revision.slice(0, 10)}</code>
          {:else if busy}
            Loading configuration…
          {/if}
        </p>
        <div class="row">
          <button class="action quiet" disabled={busy} onclick={reload}>
            {dirty ? 'Discard draft and reload' : 'Reload configuration'}
          </button>
          <button class="action primary" disabled={!dirty || stale || busy} onclick={review}>
            Plan changes
          </button>
        </div>
      </div>
      {#if saved?.error}<p role="alert">Using the last good configuration. {saved.error}</p>{/if}
      {#if stale}<p role="alert">
          Configuration changed on the hub. Reload before continuing.
        </p>{/if}
      {#if failure}<p role="alert">{failure}</p>{/if}
      {#if message}<p role="status">{message}</p>{/if}
      {#if saved}
        <fieldset class="stack" disabled={busy || stale}>
          <div class="row spread">
            <h2>Connectors</h2>
            <div class="row">
              <button class="action" onclick={() => (secret = true)}>Set secret</button>
              <button
                class="action"
                onclick={() =>
                  (editing = { type: 'home_assistant', id: '', url: '', token: { secret: '' } })}
              >
                Add connector
              </button>
            </div>
          </div>
          {#each Object.values(draft.connectors ?? {}) as connector (connector.id)}
            <div class="row spread entry">
              <div>
                <strong>{connector.id}</strong>
                <p>{connectorNames[connector.type]}</p>
              </div>
              {@render actions(connector, 'connector')}
            </div>
          {:else}
            <p>No connectors configured.</p>
          {/each}
          <div class="row spread">
            <h2>Machine groups</h2>
            <button class="action" onclick={() => (editing = { id: '', members: [] })}>
              Add machine group
            </button>
          </div>
          {#each Object.values(draft.machines ?? {}) as group (group.id)}
            <div class="row spread entry">
              <div>
                <strong>{group.id}</strong>
                <p>{group.members.join(' · ')}</p>
                {#if group.notes}<p>{group.notes}</p>{/if}
              </div>
              {@render actions(group, 'group')}
            </div>
          {:else}
            <p>No machine groups configured.</p>
          {/each}
        </fieldset>
        {#key saved.revision}
          <ConnectorStatusList />
        {/key}
      {/if}
    </div>
  {/if}
</details>

{#snippet actions(entry: Connector | MachineGroup, label: string)}
  <div class="row">
    <button class="action" aria-label="Edit {label} {entry.id}" onclick={() => (editing = entry)}>
      Edit
    </button>
    <button
      class="action quiet danger"
      aria-label="Delete {label} {entry.id}"
      onclick={() => {
        change(entry, true);
      }}
    >
      Delete
    </button>
  </div>
{/snippet}

{#if editing}
  <EntryDialog
    entry={editing}
    ids={Object.keys(('type' in editing ? draft.connectors : draft.machines) ?? {})}
    save={change}
    cancel={() => (editing = undefined)}
  />
{:else if secret}
  <SecretDialog
    close={(stored) => {
      secret = false;
      if (stored) message = 'Secret stored on the hub.';
    }}
  />
{:else if plan}
  <PlanDialog
    {plan}
    {busy}
    {apply}
    cancel={() => {
      if (!busy) plan = undefined;
    }}
  />
{/if}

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
    touch-action: manipulation;
  }
  .content {
    padding: 0 var(--inset) var(--inset);
  }
  fieldset {
    min-width: 0;
    border: 0;
    padding: 0;
  }
  .entry {
    border-top: 1px solid var(--border);
    padding-top: var(--space-3);
  }
</style>
