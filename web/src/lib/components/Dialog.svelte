<script lang="ts">
  import { onMount, type Snippet } from 'svelte';

  let { cancel, children }: { cancel: () => void; children: Snippet } = $props();
  let dialog: HTMLDialogElement;

  onMount(() => {
    dialog.showModal();
    return () => {
      dialog.close();
    };
  });
</script>

<div class="account">
  <dialog
    class="panel"
    bind:this={dialog}
    aria-labelledby="dialog-title"
    oncancel={(e) => {
      e.preventDefault();
      cancel();
    }}
  >
    {@render children()}
  </dialog>
</div>

<style>
  dialog {
    width: min(29rem, calc(100vw - var(--space-6)));
    max-height: calc(100dvh - var(--space-6));
    color: var(--text);
    box-shadow: 0 var(--space-6) var(--space-8) var(--shadow);
    overscroll-behavior: contain;
  }
  dialog::backdrop {
    background: rgb(5 5 10 / 65%);
  }
</style>
