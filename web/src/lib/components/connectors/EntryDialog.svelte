<script lang="ts">
  import { untrack } from 'svelte';
  import { validPadId as validId } from '$lib/api/audio';
  import type { Connector, MachineGroup, SecretRef, WakeTarget } from '$lib/gen';
  import Dialog from '../Dialog.svelte';
  import { connectorNames } from './connectors';

  let {
    entry,
    ids,
    save,
    cancel,
  }: {
    entry: Connector | MachineGroup;
    ids: string[];
    save: (next: Connector | MachineGroup) => void;
    cancel: () => void;
  } = $props();

  const initial = untrack(() => entry);
  const group = !('type' in initial);
  const label = group ? 'group' : 'connector';
  let id = $state(initial.id);
  let type = $state<Connector['type']>(group ? 'home_assistant' : initial.type);
  let url = $state('url' in initial ? initial.url : '');
  let token = $state('token' in initial ? initial.token.secret : '');
  let secrets = $state<SecretRef[]>(
    'secrets' in initial ? initial.secrets.map(({ secret }) => ({ secret })) : [],
  );
  let machines = $state(group ? initial.members.join(', ') : '');
  let notes = $state(group ? (initial.notes ?? '') : '');
  const emptyTarget = () => ({ member: '', mac: '', destination: '' });
  let targets = $state(
    !group && initial.type === 'wake_on_lan'
      ? Object.entries(initial.members).map(([member, target]) => ({ member, ...target }))
      : [emptyTarget()],
  );
  const duplicate = $derived(!initial.id && ids.includes(id));
  const members = $derived(machines.split(',').map((name) => name.trim()));
  const repeatedMember = $derived.by(() => {
    const names = group ? members : targets.map((target) => target.member);
    return new Set(names).size !== names.length;
  });
  const validUrl = $derived.by(() => {
    if (!URL.canParse(url)) return false;
    const scheme = type === 'home_assistant' ? /^wss?:\/\// : /^https?:\/\//;
    if (!scheme.test(url) || /[?#\\\s]/.test(url)) return false;
    const authority = url.replace(scheme, '').split('/')[0];
    return !!authority && !authority.includes('@') && !!new URL(url).hostname;
  });
  const valid = $derived.by(() => {
    if (!validId(id) || duplicate) return false;
    if (group) return !repeatedMember && members.every(validId);
    if (id.includes('.') || ['obs', 'mock', 'pc'].includes(id)) return false;
    switch (type) {
      case 'home_assistant':
        return validUrl && validId(token);
      case 'external':
        return validId(token);
      case 'webhook':
        return validUrl && secrets.every(({ secret }) => validId(secret));
      case 'wake_on_lan':
        return (
          !repeatedMember &&
          targets.length > 0 &&
          targets.every(
            (target) =>
              validId(target.member) && !!target.mac.trim() && !!target.destination.trim(),
          )
        );
    }
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!valid) return;
    if (group) {
      save({ id, members, ...(notes && { notes }) });
      return;
    }
    switch (type) {
      case 'home_assistant':
        save({ id, type, url, token: { secret: token } });
        break;
      case 'external':
        save({ id, type, token: { secret: token } });
        break;
      case 'webhook':
        save({ id, type, url, ...(secrets.length && { secrets: $state.snapshot(secrets) }) });
        break;
      case 'wake_on_lan': {
        const members: Record<string, WakeTarget> = Object.fromEntries(
          targets.map(({ member, mac, destination }) => [
            member,
            { mac: mac.trim(), destination: destination.trim() },
          ]),
        );
        save({ id, type, members });
        break;
      }
    }
  }
</script>

<Dialog {cancel}>
  <form class="stack" onsubmit={submit} autocomplete="off" autocapitalize="off" spellcheck="false">
    <h2 id="dialog-title">{initial.id ? 'Edit' : 'Add'} {label}</h2>
    <label>
      {group ? 'Group ID' : 'Connector ID'}
      <input required maxlength="128" readonly={!!initial.id} bind:value={id} />
    </label>
    {#if duplicate}<p role="alert">That ID is already in use.</p>{/if}
    <p>
      Use lowercase letters, numbers, underscores or hyphens. Connector IDs cannot contain dots.
    </p>
    {#if group}
      <label>
        Machine IDs
        <input bind:value={machines} required placeholder="desk-linux, desk-windows" />
      </label>
      <p>Separate the machines in this group with commas, in routing order.</p>
      <label>Notes<textarea rows="2" bind:value={notes}></textarea></label>
    {:else}
      <label>
        Connector type
        <select
          value={type}
          onchange={(event) => (type = event.currentTarget.value as Connector['type'])}
        >
          {#each Object.entries(connectorNames) as [value, name] (value)}
            <option {value}>{name}</option>
          {/each}
        </select>
      </label>
      {#if type === 'home_assistant' || type === 'webhook'}
        <label>
          URL<input
            inputmode="url"
            required
            bind:value={url}
            placeholder={type === 'home_assistant'
              ? 'wss://home.example/api/websocket'
              : 'https://example.org/hook'}
          />
        </label>
        <p>
          Use {type === 'home_assistant' ? 'ws:// or wss://' : 'http:// or https://'} without credentials,
          query or fragment. URLs are saved in configuration history.
        </p>
      {/if}
      {#if type === 'home_assistant' || type === 'external'}
        <label>Token secret name<input required maxlength="128" bind:value={token} /></label>
        <p>Enter only the name. Use Set secret to store the token on the hub.</p>
      {:else if type === 'webhook'}
        <p>List the secret names this webhook can use. Store values with Set secret.</p>
        {#each secrets as ref, index (ref)}
          <div class="row">
            <label>
              Secret reference {index + 1}
              <input required maxlength="128" bind:value={ref.secret} />
            </label>
            <button
              type="button"
              class="action quiet danger"
              aria-label="Remove reference {index + 1}"
              onclick={() => secrets.splice(index, 1)}
            >
              Remove
            </button>
          </div>
        {/each}
        <button type="button" class="action" onclick={() => secrets.push({ secret: '' })}>
          Add secret reference
        </button>
      {:else}
        {#each targets as target, index (target)}
          <fieldset class="stack">
            <legend>Wake target {index + 1}</legend>
            <label>
              Member ID {index + 1}<input required maxlength="128" bind:value={target.member} />
            </label>
            <label>
              MAC address {index + 1}<input
                required
                placeholder="00:11:22:33:44:55"
                bind:value={target.mac}
              />
            </label>
            <label>
              Destination {index + 1}<input
                required
                placeholder="192.168.1.255:9"
                bind:value={target.destination}
              />
            </label>
            <button
              type="button"
              class="action quiet danger"
              disabled={targets.length === 1}
              onclick={() => targets.splice(index, 1)}
            >
              Remove wake target {index + 1}
            </button>
          </fieldset>
        {/each}
        <button type="button" class="action" onclick={() => targets.push(emptyTarget())}>
          Add wake target
        </button>
      {/if}
    {/if}
    {#if (group || type === 'wake_on_lan') && repeatedMember}
      <p role="alert">Use each member ID only once.</p>
    {/if}
    <div class="row spread">
      <button type="button" class="action quiet" onclick={cancel}>Cancel</button>
      <button class="action primary" disabled={!valid}>Save {label}</button>
    </div>
  </form>
</Dialog>

<style>
  fieldset {
    min-width: 0;
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }
  .row label {
    flex: 1 1 12rem;
    min-width: 0;
  }
  textarea {
    display: block;
    width: 100%;
    margin-top: var(--space-2);
    padding: var(--space-3);
    border: 1px solid var(--muted);
    border-radius: var(--radius-md);
    background: var(--surface-0);
    color: var(--text);
    font: inherit;
    font-weight: 450;
    resize: vertical;
  }
</style>
