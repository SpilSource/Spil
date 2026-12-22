<script lang="ts">
  import type { AssetHash } from '$lib/gen';
  import { asset } from '$lib/api/audio';
  import Glyph from '../Glyph.svelte';

  let { icon }: { icon: AssetHash | null } = $props();
  let broken = $state<AssetHash>();
</script>

{#if icon && icon !== broken}
  <img
    src="{asset(icon)}/128.png"
    alt=""
    draggable="false"
    onerror={() => {
      if (icon) broken = icon;
    }}
  />
{:else}
  <Glyph name="music" />
{/if}

<style>
  img {
    width: var(--glyph-size);
    height: var(--glyph-size);
    border-radius: var(--radius-md);
    object-fit: contain;
  }
</style>
