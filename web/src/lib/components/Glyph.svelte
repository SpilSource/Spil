<script lang="ts">
  import type { RichButton } from '$lib/gen';

  let { name }: { name: RichButton['icon'] } = $props();
</script>

<svg
  viewBox="0 0 32 32"
  fill="none"
  stroke="currentColor"
  stroke-width="2"
  stroke-linejoin="round"
  stroke-linecap="round"
  aria-hidden="true"
>
  {#if name === 'mic'}
    <rect x="11" y="2.5" width="10" height="17" rx="5" />
    <path d="M6 14.5a10 10 0 0 0 20 0M16 24.5V29m-4.5 0h9" />
  {:else if name === 'camera'}
    <rect x="2.5" y="7" width="18" height="18" rx="4" />
    <path d="m20.5 13 7.3-4.7a1 1 0 0 1 1.7.9v13.6a1 1 0 0 1-1.7.9L20.5 19" />
  {:else if name === 'monitor'}
    <rect x="2.5" y="4.5" width="27" height="19" rx="3" />
    <path d="M16 24v4m-5 0h10m-5-9.5V9.7m-4 4 4-4 4 4" />
  {:else if name === 'record'}
    <circle cx="16" cy="16" r="13" />
    <circle cx="16" cy="16" r="7" fill="currentColor" stroke="none" />
  {:else if name === 'sun'}
    <circle cx="16" cy="16" r="7" />
    <path d="M16 2v3m0 22v3M2 16h3m22 0h3M6 6l2.2 2.2m15.6 15.6L26 26M6 26l2.2-2.2M23.8 8.2 26 6" />
  {:else if name === 'lamp'}
    <path d="M10.5 4h11L27 17H5zM16 17v11M9 28h14m-1-11v5" />
  {:else if name === 'moon'}
    <path d="M13.5 3a13 13 0 1 0 15.4 15.4A11 11 0 0 1 13.5 3Z" />
    <path d="M23 3c0 3-1 4-4 4 3 0 4 1 4 4 0-3 1-4 4-4-3 0-4-1-4-4Z" fill="currentColor" />
  {:else if name === 'music'}
    <path d="M12 25V7l15-3.5V21m-15-9 15-3.5" />
    <ellipse cx="8" cy="25" rx="4" ry="3.5" />
    <ellipse cx="23" cy="21" rx="4" ry="3.5" />
  {:else if name === 'radio'}
    <circle cx="16" cy="16" r="3" fill="currentColor" stroke="none" />
    <path
      d="M10.2 10.2a8.2 8.2 0 0 0 0 11.6m11.6 0a8.2 8.2 0 0 0 0-11.6M6.3 6.3a13.7 13.7 0 0 0 0 19.4m19.4 0a13.7 13.7 0 0 0 0-19.4"
    />
  {:else if name === 'chat'}
    <path
      d="M9 4.5h14a6 6 0 0 1 6 6V18a6 6 0 0 1-6 6H14l-8 5v-6a6 6 0 0 1-3-5v-7.5a6 6 0 0 1 6-6Z"
    />
    <path d="M10 14.5h.1m5.9 0h.1m5.9 0h.1" stroke-width="3" />
  {:else if name === 'headphones'}
    <path d="M3.5 21v-5a12.5 12.5 0 0 1 25 0v5" />
    <rect x="3.5" y="16.5" width="7.5" height="12" rx="3" />
    <rect x="21" y="16.5" width="7.5" height="12" rx="3" />
  {:else if name === 'coffee'}
    <path d="M4 11h19v7a9.5 9.5 0 0 1-19 0zm19 1h2a4.5 4.5 0 0 1 0 9h-2.5M8 3v3m5.5-3v3M19 3v3" />
  {:else}
    <rect x="5" y="5" width="22" height="22" rx="6" />
  {/if}
</svg>

<style>
  svg {
    width: var(--glyph-size);
    height: var(--glyph-size);
  }
</style>
