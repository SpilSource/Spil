<script lang="ts">
  import { untrack } from 'svelte';
  import { removePad, savePad, upload, validPadId } from '$lib/api/audio';
  import { errorMessage } from '$lib/api/security';
  import type { AudioRoute, SoundPad } from '$lib/gen';
  import Dialog from '../Dialog.svelte';
  import Levels from './Levels.svelte';

  let {
    pad,
    pads,
    remove,
    close,
  }: {
    pad: SoundPad | null;
    pads: SoundPad[];
    remove: boolean;
    close: (changed: boolean) => void;
  } = $props();
  const initial = untrack(() => pad);
  let id = $state(initial?.id ?? '');
  let label = $state(initial?.label ?? '');
  let route = $state<AudioRoute>(initial?.route ?? 'both');
  let levels = $state({ monitor: initial?.monitor ?? 1, mic: initial?.mic ?? 1 });
  let soundFile = $state<File>();
  let iconFile = $state<File>();
  let clearIcon = $state(false);
  let busy = $state(false);
  let error = $state('');

  function cancel() {
    if (!busy) close(false);
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    if (!remove) {
      if (!validPadId(id)) {
        error =
          'Start each ID segment with a lowercase letter or number. Use only a–z, 0–9, dots, underscores or hyphens.';
        return;
      }
      if (!pad && pads.some((p) => p.id === id)) {
        error = 'This ID is in use. Choose another or edit the existing pad.';
        return;
      }
      if (!label.trim() || new TextEncoder().encode(label.trim()).length > 96) {
        error = 'Enter a short label (up to 96 bytes).';
        return;
      }
      if (
        (soundFile && soundFile.size > 10 * 1024 * 1024) ||
        (iconFile && iconFile.size > 1024 * 1024)
      ) {
        error = 'Choose a sound up to 10 MiB and an icon up to 1 MiB.';
        return;
      }
    }
    busy = true;
    error = '';
    let fallback = 'Could not remove this pad. Refresh and try again.';
    try {
      if (remove) {
        await removePad({ id });
      } else {
        fallback = 'Could not upload this sound. Check the format and duration.';
        const sound = soundFile ? await upload('sound', soundFile) : pad?.sound;
        if (!sound) throw new Error('Missing sound');
        fallback = 'Could not upload this icon. Check the format and size.';
        const icon = iconFile
          ? await upload('icon', iconFile)
          : clearIcon
            ? null
            : (pad?.icon ?? null);
        fallback = 'Could not save this pad. Check your connection and try again.';
        await savePad({ id, label: label.trim(), sound, icon, route, ...levels });
      }
      close(true);
    } catch (failure) {
      error = errorMessage(failure, fallback);
    } finally {
      busy = false;
    }
  }
</script>

<Dialog {cancel}>
  <form class="stack" onsubmit={submit}>
    <div class="row spread">
      <h2 id="dialog-title">{remove ? 'Remove pad?' : pad ? 'Edit pad' : 'Add pad'}</h2>
      <button type="button" class="action quiet" disabled={busy} onclick={cancel}>Cancel</button>
    </div>
    {#if remove}
      <p>Remove {pad?.label} from the soundboard for all devices?</p>
    {:else}
      <fieldset class="stack" disabled={busy}>
        <div class="row">
          <label>
            Pad ID<input
              required
              readonly={!!pad}
              bind:value={id}
              maxlength="128"
              placeholder="doorbell"
              autocapitalize="off"
              autocomplete="off"
              spellcheck="false"
            />
          </label>
          <label>
            Label<input required bind:value={label} maxlength="96" placeholder="Doorbell" />
          </label>
        </div>
        <div>
          <label>
            Sound file<input
              required={!pad}
              type="file"
              accept=".wav,.mp3,.ogg,.flac"
              aria-describedby="sound-help"
              onchange={(event) => {
                soundFile = event.currentTarget.files?.[0];
              }}
            />
          </label>
          <p id="sound-help">WAV, MP3, OGG or FLAC · 60 seconds · 10 MiB max</p>
        </div>
        <div>
          <label>
            Icon file<input
              type="file"
              accept=".png,.jpg,.jpeg,.webp,.gif,.svg"
              aria-describedby="icon-help"
              onchange={(event) => {
                iconFile = event.currentTarget.files?.[0];
              }}
            />
          </label>
          <p id="icon-help">Optional · PNG, JPEG, WebP, GIF or SVG · 1 MiB max</p>
          {#if pad?.icon && !iconFile}
            <label class="row">
              <input type="checkbox" bind:checked={clearIcon} />Remove current icon
            </label>
          {/if}
          {#if pad}<p>Leave files blank to keep the current assets.</p>{/if}
        </div>
        <label>
          Route
          <select
            value={route}
            onchange={(event) => {
              route = event.currentTarget.value as AudioRoute;
            }}
          >
            <option value="both">Both · Monitor + mic</option>
            <option value="monitor">Monitor only</option>
            <option value="mic">Mic only</option>
          </select>
        </label>
        <Levels
          {levels}
          change={(key: 'monitor' | 'mic', value: number) => {
            levels[key] = value;
          }}
        />
      </fieldset>
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
    <button class="action" class:primary={!remove} class:destructive={remove} disabled={busy}>
      {busy ? 'Working…' : remove ? 'Remove pad' : 'Save pad'}
    </button>
  </form>
</Dialog>

<style>
  fieldset.stack {
    min-width: 0;
    border: 0;
    padding: 0;
    gap: var(--space-3);
  }
  .row label {
    min-width: 0;
    flex: 1 1 9rem;
  }
  label.row {
    min-height: 2.75rem;
  }
  fieldset p {
    margin-top: var(--space-1);
    font-weight: normal;
    font-size: var(--text-sm);
  }
</style>
