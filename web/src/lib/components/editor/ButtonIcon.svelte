<script lang="ts">
  import { asset } from '$lib/api/audio';
  import type { Icon } from '$lib/gen';
  import Glyph from '../Glyph.svelte';
  import { iconHash, invalidHash } from './layout';

  let { icon }: { icon: Icon | undefined } = $props();
  const hash = $derived(iconHash(icon));
</script>

{#if hash && !invalidHash(icon)}
  <img src="{asset(hash)}/128.png" alt="" draggable="false" />
{:else if icon && typeof icon !== 'string' && 'glyph' in icon}
  <Glyph name={icon.glyph} />
{/if}

<style>
  img {
    width: var(--glyph-size);
    height: var(--glyph-size);
    object-fit: contain;
  }
</style>
