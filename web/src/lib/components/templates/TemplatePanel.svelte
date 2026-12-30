<script lang="ts">
  import { errorMessage, get, HubError, post } from '$lib/api/security';
  import type {
    ConfigView,
    TemplateApproval,
    TemplateInfo,
    TemplateRequest,
    TemplateReview,
  } from '$lib/gen';
  import TemplateExport from './TemplateExport.svelte';
  import TemplateInputs from './TemplateInputs.svelte';
  import TemplatePlan from './TemplatePlan.svelte';
  import { initialInputs } from './inputs';

  let open = $state(false);
  let saved = $state.raw<ConfigView>();
  let source = $state('');
  let info = $state.raw<TemplateInfo>();
  let draft = $state.raw<TemplateRequest>();
  let review = $state.raw<TemplateReview>();
  let busy = $state(false);
  let stale = $state(false);
  let failure = $state('');
  let status = $state('');

  function edit(next?: TemplateRequest) {
    draft = next;
    if (!next) info = undefined;
    review = undefined;
    failure = status = '';
  }

  async function run(pending: string, operation: () => Promise<void>, fallback: string) {
    if (busy) return;
    busy = true;
    review = undefined;
    failure = '';
    status = pending;
    try {
      await operation();
    } catch (error) {
      if (error instanceof HubError && error.status === 409) stale = true;
      else failure = errorMessage(error, fallback);
    } finally {
      if (status === pending) status = '';
      busy = false;
    }
  }

  async function load() {
    saved = await get<ConfigView>('/api/config');
    stale = false;
    edit();
    source = '';
  }

  function reload() {
    return run('Loading templates…', load, 'Could not load configuration. Reload to try again.');
  }

  function inspect(url: string, linkedName?: string) {
    if (!saved || !url || busy || stale) return;
    const view = saved;
    edit();
    source = url;
    return run(
      'Inspecting template…',
      async () => {
        const result = (await (
          await post('templates/inspect', { source: url })
        ).json()) as TemplateInfo;
        if (source !== url) return;
        if (linkedName && linkedName !== result.name) {
          failure = `Conflict: expected ${linkedName}, but the source now declares ${result.name}.`;
          return;
        }
        const link = view.config.templates?.[result.name];
        info = result;
        draft = {
          base: view.revision,
          name: result.name,
          source: url,
          commit: result.commit,
          inputs: initialInputs(result, link?.inputs),
          mode: 'linked',
        };
      },
      'Could not inspect this template. Check the Git source, ref and template.yaml.',
    );
  }

  function plan(request: TemplateRequest) {
    if (busy || stale) return;
    if (request.mode === 'eject') {
      edit();
      source = '';
      draft = request;
    }
    return run(
      'Planning template…',
      async () => {
        const result = (await (await post('templates/plan', request)).json()) as TemplateReview;
        if (result.plan.base !== request.base) throw new HubError(409);
        if (draft === request) review = result;
      },
      'Could not plan this template. Check the inputs, connector requirements and pinned commit.',
    );
  }

  function apply(approved: number[]) {
    if (!review || !draft || stale || busy) return;
    const data: TemplateApproval = { request: draft, token: review.plan.token, approved };
    return run(
      'Applying template…',
      async () => {
        await post('templates/apply', data);
        saved = undefined;
        edit();
        try {
          await load();
        } catch {
          failure = 'Could not refresh the configuration. Reload templates to continue.';
        }
        status = 'Template changes applied.';
      },
      'Could not confirm the changes. Reload templates and review the plan again.',
    );
  }
</script>

<details
  bind:open
  ontoggle={(event) => {
    if (event.currentTarget.open && !saved) void reload();
  }}
>
  <summary>Templates</summary>
  {#if open}
    <div class="stack content" aria-busy={busy}>
      <div class="row spread">
        <h2>Linked templates</h2>
        <button class="action quiet" disabled={busy} onclick={reload}>Reload templates</button>
      </div>
      {#if saved?.error}<p role="alert">Using the last good configuration. {saved.error}</p>{/if}
      {#if stale}<p role="alert">
          Conflict with the current configuration or template. Reload templates and review the
          changes again.
        </p>{/if}
      {#if failure}<p role="alert">{failure}</p>{/if}
      {#if status}<p role="status">{status}</p>{/if}
      {#if saved}
        {@const view = saved}
        <fieldset class="stack" disabled={busy || stale}>
          {#each Object.entries(view.config.templates ?? {}) as [name, link] (name)}
            {@const commit = view.config.template_locks?.[name]?.commit}
            <div class="row spread">
              <div>
                <strong>{name}</strong>
                <p>{link.source}</p>
                {#if commit}<code>{commit}</code>{:else}<p role="alert">
                    Missing lock for {name}.
                  </p>{/if}
              </div>
              <div class="row">
                <button
                  class="action"
                  aria-label="Check update for {name}"
                  onclick={() => inspect(link.source, name)}
                >
                  Check update
                </button>
                <button
                  class="action"
                  aria-label="Eject {name}"
                  disabled={!commit}
                  onclick={() => {
                    if (commit)
                      void plan({
                        base: view.revision,
                        name,
                        source: link.source,
                        inputs: link.inputs,
                        mode: 'eject',
                        commit,
                      });
                  }}
                >
                  Eject
                </button>
              </div>
            </div>
          {:else}
            <p>No linked templates.</p>
          {/each}
          <form
            class="row"
            onsubmit={(e) => {
              e.preventDefault();
              void inspect(source.trim());
            }}
          >
            <label>
              Template source
              <input
                bind:value={source}
                oninput={() => {
                  edit();
                }}
                placeholder="github:user/repo@tag#subpath"
                autocapitalize="off"
                spellcheck="false"
              />
            </label>
            <button class="action" disabled={!source.trim()}>Inspect template</button>
          </form>
          {#if info && draft}
            {#key info}
              <TemplateInputs {info} {view} {draft} {edit} {plan} />
            {/key}
          {/if}
          {#if review && draft}
            {#key review}
              <TemplatePlan {review} request={draft} {apply} />
            {/key}
          {/if}
        </fieldset>
        {#key view}
          <TemplateExport profiles={Object.keys(view.config.profiles ?? {})} />
        {/key}
      {/if}
    </div>
  {/if}
</details>

<style>
  details {
    margin-bottom: var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface-1);
  }
  summary {
    padding: var(--space-3) var(--inset);
    color: var(--accent-ink);
    font-weight: 600;
    cursor: pointer;
    touch-action: manipulation;
  }
  .content {
    padding: 0 var(--inset) var(--inset);
  }
  fieldset {
    min-width: 0;
    border: 0;
    padding: 0;
  }
  form.row {
    align-items: end;
  }
  label {
    flex: 1 1 20rem;
    min-width: 0;
  }
</style>
