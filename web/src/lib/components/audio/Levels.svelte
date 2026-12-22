<script lang="ts">
  import type { AudioSettings } from '$lib/gen';
  import { percent, routes } from '$lib/api/audio';

  let {
    levels,
    change,
    disabled = false,
  }: {
    levels: Pick<AudioSettings, 'monitor' | 'mic'>;
    change: (key: 'monitor' | 'mic', value: number) => void;
    disabled?: boolean;
  } = $props();
  const outputs = ['monitor', 'mic'] as const;
</script>

<div class="levels">
  {#each outputs as output (output)}
    <label>
      <span class="row spread">
        {routes[output]} volume <span aria-hidden="true">{percent(levels[output])}</span>
      </span>
      <input
        type="range"
        min="0"
        max="100"
        step="1"
        value={Math.round(levels[output] * 100)}
        {disabled}
        aria-label="{routes[output]} volume"
        aria-valuetext={percent(levels[output])}
        oninput={(event) => {
          change(output, event.currentTarget.valueAsNumber / 100);
        }}
      />
    </label>
  {/each}
</div>

<style>
  .levels {
    display: grid;
    gap: var(--space-1);
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 14rem), 1fr));
    column-gap: var(--space-5);
  }
  label {
    min-width: 0;
  }
  span span {
    color: var(--accent-ink);
    font-variant-numeric: tabular-nums;
  }
  input {
    display: block;
    width: 100%;
    height: 2.75rem;
    margin: 0;
    accent-color: var(--accent-ink);
    cursor: pointer;
  }
</style>
