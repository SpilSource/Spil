<script lang="ts">
  import { onMount } from 'svelte';
  import {
    errorMessage,
    getSession,
    logout,
    pairBrowser,
    refresh,
    takePairing,
  } from '$lib/api/security';
  import type { SessionInfo } from '$lib/gen';
  import Brand from '$lib/components/Brand.svelte';
  import Dialog from '$lib/components/Dialog.svelte';
  import Login from '$lib/components/Login.svelte';
  import Admin from '$lib/components/Admin.svelte';
  import SurfaceSimulator from '$lib/components/simulator/SurfaceSimulator.svelte';
  import AudioPage from '$lib/components/audio/AudioPage.svelte';
  import Editor from '$lib/components/editor/Editor.svelte';
  import App from './App.svelte';
  import '$lib/styles/account.css';

  const params = new URLSearchParams(location.search);
  const adminPage = params.has('admin');
  let audioPage = $state(false);
  let attempt = 0;
  let session = $state.raw<SessionInfo>();
  let insecure = $state(false);
  const device = $derived(session?.device);
  const admin = $derived(device?.scopes.includes('admin') ?? false);
  const canEdit = $derived(
    admin ||
      (device?.scopes.includes('surface:edit') &&
        !device.profiles.length &&
        !device.buttons.length),
  );
  const allowsAudio = $derived(!device?.profiles.length || device.profiles.includes('audio'));
  const allowsStudio = $derived(!device?.profiles.length || device.profiles.includes('studio'));
  const allowsLayout = $derived(!device?.profiles.length || device.profiles.some(custom));
  let layoutPage = $state(false);
  function custom(id: string) {
    return !['studio', 'pc', 'audio'].includes(id);
  }
  let failure = $state('');
  let notice = $state('');
  let leaving = $state(false);
  let confirming = $state(false);
  let refreshing = false;
  let timer: number | undefined;
  let disposed = false;

  function schedule(delay: number) {
    window.clearTimeout(timer);
    if (!disposed)
      timer = window.setTimeout(() => {
        void renew();
      }, delay);
  }

  function apply(info: SessionInfo, resetTimer = true) {
    if (disposed) return;
    notice = '';
    session = info;
    insecure = info.insecure;
    if (!info.secured || !info.device) {
      window.clearTimeout(timer);
      confirming = false;
      return;
    }
    const profiles = info.device.profiles;
    if (!adminPage && profiles.length) {
      const url = new URL(location.href);
      const deck = url.searchParams.get('deck');
      const current = deck === 'pc' || deck === 'audio' ? deck : 'studio';
      if (deck === 'layout' ? !profiles.some(custom) : !profiles.includes(current)) {
        if (profiles.includes('pc')) url.searchParams.set('deck', 'pc');
        else if (profiles.includes('audio')) url.searchParams.set('deck', 'audio');
        else if (profiles.includes('studio')) url.searchParams.delete('deck');
        else url.searchParams.set('deck', 'layout');
        history.replaceState(history.state, '', url);
      }
    }
    audioPage = new URLSearchParams(location.search).get('deck') === 'audio';
    layoutPage = new URLSearchParams(location.search).get('deck') === 'layout';
    if (resetTimer) schedule(240_000);
  }

  async function check(signal: AbortSignal) {
    const active = session;
    const route = location.search;
    const info = await getSession();
    if (signal.aborted || active !== session || leaving || refreshing) return false;
    if (info.secured && !info.device && active?.device) {
      await renew();
      if (notice) return false;
    } else {
      // Reading an existing cookie does not extend its lifetime.
      apply(info, active?.device?.id !== info.device?.id);
    }
    return (
      route === location.search &&
      active?.device?.id === session?.device?.id &&
      (!session?.secured || !!session.device)
    );
  }

  async function start(pair = takePairing()) {
    const request = ++attempt;
    window.clearTimeout(timer);
    session = undefined;
    confirming = false;
    notice = '';
    failure = '';
    try {
      const info = await getSession();
      if (disposed || request !== attempt) return;
      insecure = info.insecure;
      if (pair) {
        if (
          !info.secured ||
          !pair.token ||
          !pair.fingerprint ||
          pair.fingerprint !== info.fingerprint
        ) {
          failure =
            'Pairing stopped. The link or hub fingerprint does not match. Scan a new code from your hub.';
          return;
        }
        await pairBrowser(pair);
        const paired = await getSession();
        if (!paired.device) throw new Error('No paired session');
        if (request === attempt) apply(paired);
      } else {
        const next = info.secured && !info.device ? await refresh(info) : info;
        if (request === attempt) apply(next);
      }
    } catch {
      if (request !== attempt) return;
      failure = pair
        ? 'Could not pair this browser. Scan a fresh code or continue to the hub.'
        : 'Could not check your session. Check the hub connection and try again.';
    }
  }

  async function renew() {
    if (disposed || leaving || refreshing || !session?.secured || !device || failure) return;
    const active = session;
    const isCurrent = () => !disposed && !leaving && active === session;
    refreshing = true;
    window.clearTimeout(timer);
    try {
      const next = await refresh(active);
      if (isCurrent()) apply(next);
    } catch {
      if (isCurrent()) {
        notice = 'Unable to refresh your session. Retrying…';
        schedule(15_000);
      }
    } finally {
      refreshing = false;
    }
  }

  async function signOut() {
    confirming = false;
    leaving = true;
    window.clearTimeout(timer);
    try {
      await logout();
      if (session) apply({ ...session, device: null });
    } catch (error) {
      notice = errorMessage(error, 'Could not sign out. Check the connection and try again.');
      schedule(15_000);
    } finally {
      leaving = false;
    }
  }

  onMount(() => {
    void start();
    return () => {
      disposed = true;
      window.clearTimeout(timer);
    };
  });
</script>

<svelte:document
  onvisibilitychange={() => {
    if (!document.hidden) void renew();
  }}
/>
<svelte:window
  onhashchange={() => {
    const pair = takePairing();
    if (pair) void start(pair);
  }}
  onpageshow={(event: PageTransitionEvent) => {
    if (event.persisted) void renew();
  }}
  ononline={renew}
/>

{#snippet exit()}
  <button
    class="action quiet"
    disabled={leaving}
    onclick={() => {
      if (admin) void signOut();
      else confirming = true;
    }}
  >
    Sign out
  </button>
{/snippet}

{#if insecure || notice}
  <div class="warning">
    {#if insecure}<div>
        LAN HTTP · This connection is not encrypted. Use a trusted network.
      </div>{/if}
    {#if notice}<div role="alert">{notice}</div>{/if}
  </div>
{/if}

{#if failure || !session}
  <main class="account centered">
    <Brand />
    {#if failure}
      <p role="alert">{failure}</p>
      <button
        class="action"
        onclick={() => {
          void start();
        }}
      >
        Retry
      </button>
    {:else}
      <p role="status">Connecting to the hub…</p>
    {/if}
  </main>
{:else if session.secured && !device}
  <Login passkeys={session.passkeys} signedIn={apply} />
{:else if adminPage}
  {#if session.secured && canEdit && device && params.has('editor')}
    {#key device.id}
      <Editor {exit} {admin} />
    {/key}
  {:else if session.secured && admin && device && params.has('audio')}
    {#key device.id}
      <AudioPage {device} {exit} {renew} setup />
    {/key}
  {:else if admin && device && params.has('simulator')}
    <main>
      <nav class="account row spread">
        <a class="action" href="/?admin">Admin</a>
        {@render exit()}
      </nav>
      {#key device.id}
        <SurfaceSimulator />
      {/key}
    </main>
  {:else if admin && device}
    <Admin {session} {exit} />
  {:else}
    <main class="account centered">
      <Brand />
      <h1>Admin access required</h1>
      <p>
        {session.secured
          ? 'Sign in as an administrator to manage devices.'
          : 'Enable security on the hub to manage devices.'}
      </p>
      <a class="action" href="/">Back to deck</a>
      {#if device}{@render exit()}{/if}
    </main>
  {/if}
{:else if session.secured && device && audioPage && allowsAudio}
  {#key device.id}
    <AudioPage {device} {exit} {renew} />
  {/key}
{:else}
  {#key location.search + (device?.id ?? '')}
    <App {check} secured={session.secured}>
      {#snippet account()}
        {#if session?.secured}
          {#if !layoutPage && allowsLayout}<a class="action" href="/?deck=layout">Pages</a>{/if}
          {#if layoutPage && allowsStudio}<a class="action" href="/">Studio</a>{/if}
          {#if allowsAudio}<a class="action" href="/?deck=audio">Soundboard</a>{/if}
          {#if canEdit}<a class="action" href="/?admin&editor">Deck editor</a>{/if}
          {#if admin}<a class="action" href="/?admin">Admin</a>{/if}
          {@render exit()}
        {/if}
      {/snippet}
    </App>
  {/key}
{/if}

{#if confirming}
  <Dialog
    cancel={() => {
      confirming = false;
    }}
  >
    <div class="stack">
      <h2 id="dialog-title">Sign out of {device?.name}?</h2>
      <p>
        Signing out removes this browser’s access. To reconnect, pair it again with a new QR code.
      </p>
      <button class="action destructive" onclick={signOut}>Sign out and unpair</button>
      <button
        class="action quiet"
        onclick={() => {
          confirming = false;
        }}
      >
        Cancel
      </button>
    </div>
  </Dialog>
{/if}

<style>
  .warning {
    position: sticky;
    top: 0;
    z-index: 1;
    padding: max(env(safe-area-inset-top), var(--space-2)) var(--space-4) var(--space-2);
    background: var(--warning);
    color: #281906;
    font-size: var(--text-sm);
    font-weight: 650;
    text-align: center;
  }
</style>
