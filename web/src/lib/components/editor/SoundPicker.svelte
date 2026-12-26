<script lang="ts">
  import { onMount } from 'svelte';
  import { getBoard, upload } from '$lib/api/audio';
  import { errorMessage } from '$lib/api/security';
  import type { AssetHash, SoundPad } from '$lib/gen';
  import { object, type Invocation } from './actionSchema';

  let { step, change }: { step: Invocation; change: (asset: AssetHash) => void } = $props();
  let pads = $state.raw<SoundPad[]>([]);
  let failed = $state(false);
  let busy = $state(false);
  let error = $state('');
  let mounted = false;
  const sound = $derived(step.params?.sound);
  const ref = $derived(object(sound));
  const source = $derived(typeof sound === 'string' ? sound : (ref.asset ?? ref.path ?? ref.url));
  const current = $derived(typeof source === 'string' ? source : '');

  onMount(() => {
    mounted = true;
    void getBoard()
      .then((board) => {
        pads = board.pads;
      })
      .catch(() => {
        failed = true;
      });
    return () => {
      mounted = false;
    };
  });

  async function send(file: File) {
    if (file.size > 10 * 1024 * 1024) {
      error = 'Choose a sound up to 10 MiB.';
      return;
    }
    const target = step;
    error = '';
    busy = true;
    try {
      const hash = await upload('sound', file);
      if (!mounted) return;
      if (step === target) change(hash);
      else error = 'The action changed during upload. Select the file again.';
    } catch (reason) {
      error = errorMessage(reason, 'Could not upload this sound. Check the format and duration.');
    } finally {
      busy = false;
    }
  }
</script>

<label>
  Sound
  <select
    value={current}
    required
    disabled={busy}
    onchange={({ currentTarget }) => {
      const pad = pads.find((entry) => entry.sound === currentTarget.value);
      if (pad) {
        error = '';
        change(pad.sound);
      }
    }}
  >
    <option value="" disabled>Choose or upload a sound</option>
    {#if current && !pads.some((pad) => pad.sound === current)}
      <option value={current}>{current}</option>
    {/if}
    {#each pads as pad (pad.id)}
      <option value={pad.sound}>{pad.label}</option>
    {/each}
  </select>
</label>
{#if failed}<p role="status">Soundboard unavailable. You can still upload a file.</p>{/if}
<label>
  Sound file
  <input
    type="file"
    accept=".wav,.mp3,.ogg,.flac"
    disabled={busy}
    onchange={({ currentTarget }) => {
      const file = currentTarget.files?.[0];
      currentTarget.value = '';
      if (file) void send(file);
    }}
  />
</label>
<p role="status">{busy ? 'Uploading sound…' : 'WAV, MP3, OGG or FLAC · 60 seconds · 10 MiB max'}</p>
{#if error}<p role="alert">{error}</p>{/if}

<style>
  p {
    font-size: var(--text-sm);
  }
</style>
