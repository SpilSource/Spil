<script lang="ts">
  import { onMount, type Snippet } from 'svelte';
  import { errorMessage, get, HubError, post } from '$lib/api/security';
  import { upload } from '$lib/api/audio';
  import type {
    Button,
    Config,
    ConfigApply,
    ConfigDraft,
    ConfigPlan,
    ConfigTest,
    ConfigUndo,
    ConfigView,
    Page,
    StateKeyDecl,
  } from '$lib/gen';
  import Brand from '../Brand.svelte';
  import ProfileEditor from '../profiles/ProfileEditor.svelte';
  import ButtonPanel from './ButtonPanel.svelte';
  import CreateDialog from './CreateDialog.svelte';
  import PageCanvas from './PageCanvas.svelte';
  import PlanDialog from './PlanDialog.svelte';
  import CatalogSearch from './CatalogSearch.svelte';
  import { invalidHash, type Selection } from './layout';

  let { exit, admin = true }: { exit: Snippet; admin?: boolean } = $props();
  let saved = $state.raw<ConfigView>();
  let draft = $state.raw<Config>({});
  let pageId = $state('');
  let selection = $state.raw<Selection>({ id: '' });
  let creating = $state<'button' | 'page'>();
  let preview = $state(false);
  let plan = $state.raw<ConfigPlan>();
  let busy = $state(false);
  let stale = $state(false);
  let failure = $state('');
  let status = $state('');
  let discovered = $state.raw<StateKeyDecl[]>([]);
  const keys = $derived([
    ...discovered,
    ...(saved?.keys ?? []).filter((entry) => !discovered.some((added) => entry.key === added.key)),
  ]);
  const buttons = $derived(draft.buttons ?? {});
  const pages = $derived(draft.pages ?? {});
  const selected = $derived(buttons[selection.id]);
  const dirty = $derived(!!saved && JSON.stringify(saved.config) !== JSON.stringify(draft));
  const invalidIcon = $derived(Object.values(buttons).find((b) => invalidHash(b.icon)));
  const canTest = $derived(
    selected && JSON.stringify(saved?.config.buttons?.[selected.id]) === JSON.stringify(selected),
  );

  function install(view: ConfigView) {
    discovered = [];
    saved = view;
    draft = view.config;
    if (!Object.hasOwn(pages, pageId)) pageId = Object.keys(pages)[0] ?? '';
    preview = false;
    selection = {
      id: Object.hasOwn(buttons, selection.id) ? selection.id : (Object.keys(buttons)[0] ?? ''),
    };
    plan = undefined;
    stale = false;
  }

  async function run(pending: string, operation: () => Promise<void>, invalid?: string) {
    if (busy) return;
    busy = true;
    failure = '';
    status = pending;
    try {
      await operation();
    } catch (error) {
      plan = undefined;
      if (error instanceof HubError && error.status === 409) {
        stale = true;
      } else if (error instanceof HubError && error.status === 422 && invalid) {
        failure = invalid;
      } else {
        failure = errorMessage(error, `${pending} failed. Check the hub and try again.`);
      }
    } finally {
      busy = false;
      if (status === pending) status = '';
    }
  }

  function reload() {
    return run('Loading configuration', async () => {
      install(await get<ConfigView>('/api/config'));
    });
  }

  function change(next: Config) {
    plan = undefined;
    draft = next;
    status = failure = '';
  }

  function editButton(button: Button) {
    change({ ...draft, buttons: { ...buttons, [button.id]: button } });
  }

  function editPage(page: Page) {
    change({ ...draft, pages: { ...pages, [page.id]: page } });
  }

  function create(id: string) {
    if (creating === 'button') {
      editButton({ id });
      selection = { id };
    } else {
      editPage({ id, grid: { cols: 4, rows: 3 } });
      showPage(id);
    }
    creating = undefined;
  }

  function showPage(id: string) {
    pageId = id;
    selection = { id: selection.id };
  }

  function uploadIcon(file: File) {
    return run(
      'Icon upload',
      async () => {
        if (!selected) return;
        if (file.size > 1024 * 1024) {
          failure = 'Choose an icon up to 1 MiB.';
          return;
        }
        const asset = await upload('icon', file);
        editButton({ ...selected, icon: { asset } });
      },
      'Choose a supported icon file up to 1 MiB.',
    );
  }

  function test() {
    if (!saved || !canTest || stale) return;
    const data: ConfigTest = { base: saved.revision, id: selection.id };
    return run(
      'Button test',
      async () => {
        await post('config/test', data);
        status = `Test sent for ${data.id}.`;
      },
      'The hub could not test this button. Check its actions and availability. Navigation requires a deck.',
    );
  }

  function review() {
    if (!saved || stale || !dirty || invalidIcon) return;
    const data: ConfigDraft = { base: saved.revision, config: draft };
    return run('Planning changes', async () => {
      const result = (await (await post('config/plan', data)).json()) as ConfigPlan;
      if (result.base !== data.base) throw new HubError(409);
      // An asynchronous builder edit can finish while the hub prepares the plan.
      if (draft === data.config) plan = result;
      else failure = 'The draft changed. Plan again to review all edits.';
    });
  }

  function apply(message: string) {
    if (!plan || plan.errors.length || stale || !message.trim()) return;
    const data: ConfigApply = {
      base: plan.base,
      token: plan.token,
      config: draft,
      message: message.trim(),
    };
    return run('Applying changes', async () => {
      install((await (await post('config/apply', data)).json()) as ConfigView);
      status = 'Changes applied.';
    });
  }

  function undo() {
    if (!saved?.undo || dirty || stale) return;
    const data: ConfigUndo = { base: saved.revision };
    return run('Undo', async () => {
      install((await (await post('config/undo', data)).json()) as ConfigView);
      status = 'Last change undone.';
    });
  }

  onMount(() => {
    void reload();
  });
</script>

<svelte:head>
  <title>Deck editor · Spil</title>
</svelte:head>

<main class="account stack">
  <header class="row spread">
    <Brand />
    <nav class="row">
      <a class="action quiet" href="/?deck=layout">Pages</a>
      {#if admin}<a class="action" href="/?admin">Admin</a>{/if}
      {@render exit()}
    </nav>
  </header>
  <div class="row spread toolbar">
    <div>
      <h1>Deck editor</h1>
      {#if saved}
        <p>
          {dirty ? 'Unsaved draft' : 'Saved'} ·
          <code title={saved.revision}>{saved.revision.slice(0, 10)}</code>
        </p>
      {/if}
    </div>
    <div class="row">
      <button class="action quiet" disabled={busy} onclick={reload}>
        {dirty ? 'Discard draft and reload' : 'Reload'}
      </button>
      {#if saved}
        <button class="action" disabled={busy || stale || dirty || !saved.undo} onclick={undo}>
          Undo
        </button>
        <button
          class="action"
          disabled={busy || !pages[pageId]}
          onclick={() => (preview = !preview)}
        >
          {preview ? 'Edit' : 'Preview'}
        </button>
        <button
          class="action primary"
          disabled={busy || stale || !dirty || !!invalidIcon}
          onclick={review}
        >
          Plan changes
        </button>
      {/if}
    </div>
  </div>
  {#if saved?.error}<p role="alert">Using the last good configuration. {saved.error}</p>{/if}
  {#if stale}<p role="alert">Configuration changed on the hub. Reload before continuing.</p>{/if}
  {#if invalidIcon}<p role="alert">Check the icon hash for {invalidIcon.id}.</p>{/if}
  {#if failure}<p role="alert">{failure}</p>{/if}
  {#if status}<p role="status">{status}</p>{/if}
  {#if saved}
    {#if !preview}
      {#if saved.config.connectors && Object.keys(saved.config.connectors).length}
        {#key saved.revision}
          <CatalogSearch
            ids={Object.keys(saved.config.connectors)}
            add={(field: StateKeyDecl) => {
              discovered = [field, ...discovered.filter((item) => item.key !== field.key)];
            }}
          />
        {/key}
      {/if}
      <details class="settings">
        <summary>Profiles, contexts and app aliases</summary>
        <fieldset disabled={busy}>
          <ProfileEditor config={draft} {keys} {change} />
        </fieldset>
      </details>
    {/if}
    <fieldset class="workspace" class:split={!preview && selected} disabled={busy}>
      <PageCanvas
        {buttons}
        {pages}
        {pageId}
        {showPage}
        {selection}
        {preview}
        select={(next: Selection) => (selection = next)}
        add={(kind: 'button' | 'page') => (creating = kind)}
        change={editPage}
      />
      {#if !preview && selected}
        {#key selected.id}
          <ButtonPanel
            button={selected}
            actions={saved.actions}
            {keys}
            pages={Object.keys(pages)}
            change={editButton}
            {uploadIcon}
            canTest={!!canTest && !stale}
            {test}
          />
        {/key}
      {/if}
    </fieldset>
  {/if}
  {#if creating}
    <CreateDialog
      kind={creating}
      ids={Object.keys(creating === 'button' ? buttons : pages)}
      {create}
      cancel={() => (creating = undefined)}
    />
  {:else if plan}
    <PlanDialog
      {plan}
      {busy}
      {apply}
      cancel={() => {
        if (!busy) plan = undefined;
      }}
    />
  {/if}
</main>

<style>
  main {
    width: min(100%, 90rem);
    padding: var(--inset);
    margin-inline: auto;
  }
  .toolbar {
    padding-block: var(--space-4);
  }
  .settings {
    margin-bottom: var(--space-4);
  }
  .settings summary {
    padding-block: var(--space-3);
    cursor: pointer;
    font-weight: 600;
  }
  .settings fieldset {
    min-width: 0;
    padding: 0;
    border: 0;
  }
  [role='alert'],
  [role='status'] {
    margin-bottom: var(--space-3);
  }
  header {
    padding-bottom: var(--space-4);
    border-bottom: 1px solid var(--border);
  }
  .workspace {
    --inset: clamp(1rem, 2.4vmin, 1.5rem);
    display: grid;
    gap: var(--space-4);
    align-items: start;
    grid-template-columns: minmax(0, 1fr);
    padding: 0;
    border: 0;
    min-width: 0;
  }
  .workspace :global(textarea) {
    display: block;
    width: 100%;
    margin-top: var(--space-2);
    padding: var(--space-3);
    border: 1px solid var(--muted);
    border-radius: var(--radius-md);
    background: var(--surface-0);
    color: var(--text);
    font: inherit;
    font-weight: 450;
    resize: vertical;
  }
  @media (width >= 46rem) {
    .workspace.split {
      grid-template-columns: minmax(0, 1.15fr) minmax(22rem, 1fr);
    }
  }
</style>
