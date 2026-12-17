<script lang="ts">
  import HubStatus from '$lib/components/HubStatus.svelte';
</script>

<main>
  <header>
    <h1>Spil</h1>
    <p>Your decks, wherever you are.</p>
  </header>
  <HubStatus />
</main>

<style>
  main {
    display: grid;
    gap: var(--space-6);
    width: min(100% - 2 * var(--space-5), 32rem);
    margin: 0 auto;
    padding-block: var(--space-8);
  }
  h1 {
    margin: 0;
    font-size: var(--text-xl);
    letter-spacing: -0.02em;
    line-height: 1.1;
  }
  h1::after {
    content: '';
    display: block;
    width: 2.5rem;
    height: 3px;
    margin-top: var(--space-3);
    background: var(--accent);
    border-radius: 2px;
  }
  header p {
    margin: var(--space-3) 0 0;
    color: var(--text-muted);
  }
</style>
