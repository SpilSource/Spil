<script lang="ts">
  import { errorMessage, getSession, login, passkey, supportsPasskeys } from '$lib/api/security';
  import type { SessionInfo } from '$lib/gen';
  import Brand from './Brand.svelte';

  let { passkeys, signedIn }: { passkeys: boolean; signedIn: (info: SessionInfo) => void } =
    $props();
  let password = $state('');
  let busy = $state(false);
  let error = $state('');

  async function signIn(usePasskey: boolean) {
    if (busy) return;
    busy = true;
    error = '';
    try {
      if (usePasskey) await passkey('login');
      else await login({ password });
      const session = await getSession();
      if (!session.device) throw new Error('Missing session');
      signedIn(session);
    } catch (failure) {
      error = errorMessage(
        failure,
        usePasskey
          ? 'Could not sign in with this passkey.'
          : 'Could not sign in. Check your password and connection.',
      );
    } finally {
      busy = false;
    }
  }
</script>

<svelte:head>
  <title>Sign in · Spil</title>
</svelte:head>

<main class="account centered">
  <Brand />
  <form
    class="panel stack"
    onsubmit={(e) => {
      e.preventDefault();
      void signIn(false);
    }}
  >
    <h1>Sign in to your hub</h1>
    <p>{location.host}</p>
    <label>
      Password
      <input type="password" autocomplete="current-password" required bind:value={password} />
    </label>
    {#if error}<p role="alert">{error}</p>{/if}
    <button class="action primary" disabled={busy}>Sign in</button>
    {#if passkeys && supportsPasskeys()}
      <button type="button" class="action" disabled={busy} onclick={() => signIn(true)}>
        Use a passkey
      </button>
    {/if}
  </form>
  <p>Pairing a new browser? Scan the QR code from Devices in Spil Admin.</p>
</main>

<style>
  form {
    width: 100%;
    text-align: left;
    box-shadow: 0 var(--space-5) var(--space-7) var(--shadow);
  }
  h1 + p {
    margin-top: calc(-1 * var(--space-2));
    font: var(--text-sm) var(--font-mono);
  }
</style>
