<script lang="ts">
  import type { AudioBoard, AudioSettings, SoundPad } from '$lib/gen';
  import { percent, routes, saveSettings, testOutput } from '$lib/api/audio';
  import { errorMessage } from '$lib/api/security';
  import Glyph from '../Glyph.svelte';
  import Levels from './Levels.svelte';
  import PadIcon from './PadIcon.svelte';
  import PadDialog from './PadDialog.svelte';

  let {
    board,
    reload,
    offline,
  }: { board: AudioBoard; reload: () => Promise<void>; offline: boolean } = $props();
  let changes = $state<Partial<AudioSettings>>({});
  const mix = $derived({ ...board.settings, ...changes });
  const os = $derived(board.os?.toLowerCase());
  let busy = $state(false);
  let error = $state('');
  let message = $state('');
  let dialog = $state.raw<{ pad: SoundPad | null; remove: boolean }>();
  const outputs = ['monitor', 'mic'] as const;

  async function run(action: 'monitor' | 'mic' | 'save') {
    if (busy) return;
    busy = true;
    error = message = '';
    try {
      if (action === 'save') {
        await saveSettings(mix);
        await reload();
        changes = {};
        message = 'Audio settings saved.';
      } else {
        await testOutput({ route: action });
        message =
          action === 'monitor'
            ? 'Monitor test sent. Did you hear the tone?'
            : 'Mic test sent. Check the input meter in your voice app.';
      }
    } catch (failure) {
      error = errorMessage(
        failure,
        action === 'save'
          ? 'Could not save audio settings. Try again.'
          : `Could not test the ${action}. Check the agent and refresh.`,
      );
    } finally {
      busy = false;
    }
  }
</script>

{#if !board.machine}
  <p>Connect an agent and refresh to test PC outputs. You can still add pads and play them here.</p>
{/if}
<div class="steps">
  {#each outputs as output, index (output)}
    <section class="panel stack">
      <h2 class="row">
        <span>{index + 1}</span>
        {output === 'monitor' ? 'Check monitor' : 'Set up virtual mic'}
      </h2>
      {#if output === 'monitor'}
        <p>
          Set your speakers or headphones as the PC’s default output. Play a test tone and listen
          there.
        </p>
        <p>The monitor plays sound pads only. Your microphone stays out of the mix.</p>
      {:else}
        {#if os !== 'linux'}
          <p>
            Windows: {#if !board.mic}
              {board.machine ? 'Cable not detected.' : ''}
              <a href="https://vb-audio.com/Cable/" target="_blank" rel="noopener noreferrer">
                Install VB-Cable
              </a>, restart Windows and refresh.
            {/if}
            Choose CABLE Output as the input in your voice app.
          </p>
        {/if}
        {#if os !== 'windows'}
          <p>
            Linux: load the Spil PipeWire graph, restart the user audio session and select Spil Mic
            as your app’s input.
          </p>
        {/if}
        <p>Watch the app’s input meter for the test tone.</p>
      {/if}
      <button
        class="action test"
        disabled={busy || offline || !board.machine || !board[output]}
        onclick={() => run(output)}
      >
        <Glyph name={output === 'monitor' ? 'headphones' : 'mic'} /> Test {output}
      </button>
    </section>
  {/each}
  <section class="panel stack">
    <h2 class="row"><span>3</span> Global mix</h2>
    <Levels
      levels={mix}
      disabled={busy}
      change={(key: 'monitor' | 'mic', value: number) => {
        changes[key] = value;
      }}
    />
    <label class="row">
      <input
        type="checkbox"
        checked={mix.duck}
        disabled={busy}
        onchange={(e) => {
          changes.duck = e.currentTarget.checked;
        }}
      /> Duck mic
    </label>
    <p>Lower the mic during playback. Save levels before testing.</p>
    <button class="action primary" disabled={busy || offline} onclick={() => run('save')}>
      Save settings
    </button>
  </section>
</div>
{#if error}<p role="alert">{error}</p>{/if}
{#if message}<p role="status">{message}</p>{/if}
<div class="row spread">
  <h2>Sound pads · {board.pads.length}</h2>
  <button
    class="action primary"
    disabled={offline || board.pads.length >= 128}
    onclick={() => {
      dialog = { pad: null, remove: false };
    }}
  >
    Add pad
  </button>
</div>
{#each board.pads as pad (pad.id)}
  <article class="row panel">
    <PadIcon icon={pad.icon} />
    <div class="info">
      <strong>{pad.label}</strong> · <code>{pad.id}</code>
      <p>
        {routes[pad.route]} · {#if pad.route !== 'mic'}Monitor {percent(pad.monitor)}{/if}
        {#if pad.route !== 'monitor'}Mic {percent(pad.mic)}{/if}
      </p>
    </div>
    <div class="row">
      <button
        class="action"
        disabled={offline}
        aria-label="Edit {pad.label}"
        onclick={() => {
          dialog = { pad, remove: false };
        }}
      >
        Edit
      </button>
      <button
        class="action quiet danger"
        disabled={offline}
        aria-label="Remove {pad.label}"
        onclick={() => {
          dialog = { pad, remove: true };
        }}
      >
        Remove
      </button>
    </div>
  </article>
{:else}
  <p>Add a sound file to create the first pad. You can set the route and volume for each one.</p>
{/each}
{#if dialog}
  <PadDialog
    {...dialog}
    pads={board.pads}
    close={(changed) => {
      dialog = undefined;
      if (changed) void reload();
    }}
  />
{/if}

<style>
  .steps {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 20rem), 1fr));
    gap: var(--space-4);
  }
  h2 span {
    display: grid;
    place-items: center;
    width: 2rem;
    height: 2rem;
    border-radius: 50%;
    color: var(--accent-ink);
    background: var(--accent-soft);
    font-size: var(--text-base);
  }
  section.panel,
  article.panel {
    padding: var(--space-5);
  }
  p,
  code {
    font-size: var(--text-sm);
  }
  .test,
  .primary {
    margin-top: auto;
  }
  .test {
    --glyph-size: 1.3rem;
  }
  label {
    min-height: 2.75rem;
    cursor: pointer;
  }
  input {
    width: 1.25rem;
    height: 1.25rem;
    margin: 0;
    accent-color: var(--accent-ink);
  }
  a {
    color: var(--accent-ink);
  }
  article.panel {
    --glyph-size: 3rem;
    gap: var(--space-4);
  }
  .info {
    flex: 1 1 10rem;
  }
</style>
