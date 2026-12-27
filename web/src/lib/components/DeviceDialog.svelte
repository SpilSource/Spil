<script lang="ts">
  import { untrack } from 'svelte';
  import { errorMessage, openPair, revoke, update } from '$lib/api/security';
  import type { DeviceInfo, PairWindow, Scope } from '$lib/gen';
  import PairCode from './PairCode.svelte';
  import Dialog from './Dialog.svelte';

  let {
    mode,
    device,
    close,
    insecure,
  }: {
    insecure: boolean;
    mode: 'pair' | 'edit' | 'revoke';
    device: DeviceInfo | null;
    close: (changed: boolean) => void;
  } = $props();
  const initial = untrack(() => device);
  let kind = $state('browser');
  let name = $state('');
  let editing = $state(initial?.scopes.includes('surface:edit') ?? false);
  const preset = (id: string) => ['studio', 'pc', 'audio'].includes(id);
  let presets = $state(initial?.profiles.filter(preset) ?? []);
  let profileIds = $state(initial?.profiles.filter((id) => !preset(id)).join(', ') ?? '');
  const profiles = $derived([
    ...new Set([...presets, ...profileIds.split(/[\s,]+/).filter(Boolean)]),
  ]);
  let buttonIds = $state(initial?.buttons.join(', ') ?? '');
  let busy = $state(false);
  let error = $state('');
  let pairing = $state.raw<PairWindow>();
  const buttons = $derived([...new Set(buttonIds.split(/[\s,]+/).filter(Boolean))]);
  const controls = {
    studio: [
      'mic',
      'camera',
      'monitor',
      'record',
      'sun',
      'lamp',
      'moon',
      'music',
      'radio',
      'chat',
      'headphones',
      'coffee',
    ],
    pc: [
      'pc.play',
      'pc.previous',
      'pc.next',
      'pc.stop',
      'pc.quieter',
      'pc.louder',
      'pc.mute',
      'pc.focus',
      'pc.shortcut1',
      'pc.shortcut2',
      'pc.shortcut3',
      'pc.shortcut4',
    ],
  };

  function toggle(id: string) {
    buttonIds = (buttons.includes(id) ? buttons.filter((b) => b !== id) : [...buttons, id]).join(
      ', ',
    );
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    if (mode !== 'revoke' && kind === 'browser' && profileIds.trim() && !profiles.length) {
      error = 'Enter profile IDs or clear the field for all profiles.';
      return;
    }
    if (mode !== 'revoke' && kind === 'browser' && buttonIds.trim() && !buttons.length) {
      error = 'Enter button IDs or clear the field for all buttons.';
      return;
    }
    busy = true;
    error = '';
    try {
      const scopes: Scope[] = editing ? ['surface:press', 'surface:edit'] : ['surface:press'];
      if (device) {
        if (mode === 'revoke') await revoke({ id: device.id });
        else await update({ id: device.id, scopes, profiles, buttons });
        close(true);
      } else {
        pairing = await openPair(
          kind === 'agent'
            ? { name: name.trim(), scopes: ['agent'], profiles: [], buttons: [] }
            : { name: name.trim(), scopes, profiles, buttons },
        );
      }
    } catch (failure) {
      error = errorMessage(
        failure,
        mode === 'pair'
          ? 'Could not open pairing. Check the name and permissions and try again.'
          : 'Could not change device access. Refresh devices and try again.',
      );
    } finally {
      busy = false;
    }
  }
</script>

<Dialog
  cancel={() => {
    if (!busy) close(!!pairing);
  }}
>
  {#if pairing}
    <PairCode
      {pairing}
      {name}
      done={() => {
        close(true);
      }}
    />
  {:else}
    <form class="stack" onsubmit={submit}>
      <div class="row spread">
        <h2 id="dialog-title">
          {mode === 'pair' ? 'Pair device' : mode === 'revoke' ? 'Revoke access?' : 'Edit access'}
        </h2>
        <button
          type="button"
          class="action quiet"
          disabled={busy}
          onclick={() => {
            close(false);
          }}
        >
          Cancel
        </button>
      </div>
      {#if device}
        <strong>{device.name}</strong>
      {:else}
        <fieldset>
          <legend>Device type</legend>
          <div class="row">
            <label><input type="radio" bind:group={kind} value="browser" />Browser</label>
            <label>
              <input type="radio" bind:group={kind} value="agent" disabled={insecure} />Agent
            </label>
          </div>
          {#if insecure}<p>Agents require HTTPS. Only browsers can pair over HTTP.</p>{/if}
        </fieldset>
        <label>
          {kind === 'agent' ? 'Machine ID' : 'Device name'}
          <input
            required
            bind:value={name}
            placeholder={kind === 'agent' ? 'desk-pc' : 'Studio iPad'}
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
          />
        </label>
      {/if}
      {#if mode === 'revoke'}
        <p>
          This device will lose access to the hub. {device?.scopes.includes('admin')
            ? 'Sign in again to reconnect.'
            : 'You’ll need to pair it again to reconnect.'}
        </p>
        <button disabled={busy} class="action destructive">Revoke access</button>
      {:else}
        {#if kind === 'browser'}
          <fieldset>
            <legend>Permissions</legend>
            <div class="row">
              <label><input type="checkbox" checked disabled />Press buttons</label>
              <label><input type="checkbox" bind:checked={editing} />Allow editing</label>
            </div>
            {#if editing}
              <p>
                {profiles.length || buttons.length
                  ? 'Profile or button restrictions disable the full deck editor.'
                  : 'This browser can edit, test and undo changes to the whole deck.'}
              </p>
            {/if}
          </fieldset>
          <fieldset>
            <legend>Profiles</legend>
            <div class="row">
              <label><input type="checkbox" value="studio" bind:group={presets} />Studio</label>
              <label><input type="checkbox" value="pc" bind:group={presets} />PC</label>
              <label><input type="checkbox" value="audio" bind:group={presets} />Soundboard</label>
            </div>
            <label>
              Custom profile IDs<input
                bind:value={profileIds}
                autocapitalize="off"
                autocomplete="off"
                spellcheck="false"
                placeholder="desk, gaming"
              />
            </label>
            <p>
              {profiles.length
                ? 'Only selected profiles are allowed.'
                : 'All profiles allowed. Select to restrict.'}
            </p>
          </fieldset>
          <div>
            <label>
              Button IDs
              <input
                bind:value={buttonIds}
                placeholder="mic, camera"
                autocapitalize="off"
                autocomplete="off"
                spellcheck="false"
                aria-describedby="button-help"
              />
            </label>
            <p id="button-help">
              Separate button or pad IDs with commas. Leave blank for all buttons.
            </p>
            {#if !profiles.length || profiles.includes('studio') || profiles.includes('pc')}
              <details>
                <summary>Choose buttons</summary>
                {#each Object.entries(controls) as [profile, ids] (profile)}
                  {#if !profiles.length || profiles.includes(profile)}
                    <fieldset>
                      <legend>{profile === 'pc' ? 'PC' : 'Studio'}</legend>
                      <div class="row">
                        {#each ids as id (id)}
                          <button
                            class="action"
                            type="button"
                            aria-pressed={buttons.includes(id)}
                            onclick={() => {
                              toggle(id);
                            }}
                          >
                            {id}
                          </button>
                        {/each}
                      </div>
                    </fieldset>
                  {/if}
                {/each}
              </details>
            {/if}
          </div>
        {:else}
          <p>Use the machine ID configured on your PC. This PIN grants agent access only.</p>
        {/if}
        <button disabled={busy || (!device && !name.trim())} class="action primary">
          {device ? 'Save changes' : kind === 'agent' ? 'Create PIN' : 'Create QR code'}
        </button>
      {/if}
      {#if error}<p role="alert">{error}</p>{/if}
    </form>
  {/if}
</Dialog>

<style>
  fieldset {
    min-width: 0;
    border: 0;
    padding: 0;
  }
  legend {
    padding: 0;
    margin-bottom: var(--space-2);
  }
  fieldset label {
    display: flex;
    flex: 1 1 9rem;
    align-items: center;
    gap: var(--space-2);
    min-height: 3rem;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    cursor: pointer;
    font-size: var(--text-sm);
  }
  fieldset label:has(:checked) {
    border-color: var(--accent-ink);
    background: var(--accent-soft);
  }
  fieldset label:has(:disabled) {
    cursor: default;
    border-color: var(--border);
    color: var(--text-muted);
    background: var(--surface-2);
  }
  fieldset input {
    width: 1.125rem;
    height: 1.125rem;
    margin: 0;
    accent-color: var(--accent-ink);
  }
  fieldset p,
  #button-help {
    font-size: var(--text-sm);
    margin-top: var(--space-2);
  }
  summary {
    cursor: pointer;
    padding-block: var(--space-3);
    color: var(--accent-ink);
    font-weight: 600;
  }
  details fieldset + fieldset {
    margin-top: var(--space-4);
  }
  details button {
    flex-grow: 1;
    padding-inline: var(--space-3);
    font: var(--text-sm) var(--font-mono);
  }
  details button[aria-pressed='true'] {
    background: var(--accent-soft);
    border-color: var(--accent-ink);
    color: var(--accent-ink);
  }
  @media (height < 48rem) {
    form.stack {
      gap: var(--space-3);
    }
  }
</style>
