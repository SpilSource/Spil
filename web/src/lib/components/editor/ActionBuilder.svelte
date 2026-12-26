<script lang="ts">
  import type { ActionDecl, ActionStep } from '$lib/gen';
  import { invoke, type Invocation } from './actionSchema';
  import ActionParams from './ActionParams.svelte';
  import NumericField from './NumericField.svelte';

  let {
    value,
    actions,
    pages,
    change,
  }: {
    value: ActionStep[];
    actions: Record<string, ActionDecl[]>;
    pages: string[];
    change: (value: ActionStep[]) => void;
  } = $props();

  const connectors = $derived(Object.keys(actions).filter((id) => actions[id]?.length));
  let choice = $state('');
  const kind = $derived(choice || (connectors.length ? 'invoke' : 'delay'));

  function heading(step: ActionStep) {
    if (typeof step === 'string') return step === 'back' ? 'Back' : 'Home';
    if ('delay_ms' in step) return 'Delay';
    if ('navigate' in step) return 'Navigate';
    return 'Invoke';
  }

  function add() {
    let step: ActionStep;
    switch (kind) {
      case 'invoke': {
        const id = connectors[0];
        const first = id && actions[id]?.[0];
        if (!first) return;
        step = invoke(id, first);
        break;
      }
      case 'delay':
        step = { delay_ms: 250 };
        break;
      case 'navigate': {
        if (!pages[0]) return;
        step = { navigate: pages[0] };
        break;
      }
      case 'back':
      case 'home':
        step = kind;
        break;
      default:
        return;
    }
    change([...value, step]);
  }

  function move(i: number, offset: number) {
    const step = value[i];
    if (step) change(value.toSpliced(i, 1).toSpliced(i + offset, 0, step));
  }

  function choose(i: number, connector: string, action?: string) {
    const list = actions[connector];
    const selected = action ? list?.find((entry) => entry.id === action) : list?.[0];
    if (selected) change(value.with(i, invoke(connector, selected)));
  }
</script>

<div class="stack">
  {#each value as step, i (i)}
    <fieldset class="stack">
      <legend>Step {i + 1} · {heading(step)}</legend>
      {#if typeof step !== 'string'}
        {#if 'delay_ms' in step}
          <NumericField
            label="Delay (ms)"
            min={0}
            max={4294967295}
            step={1}
            value={step.delay_ms}
            change={(ms: number | undefined) => {
              if (ms !== undefined) change(value.with(i, { delay_ms: ms }));
            }}
          />
        {:else if 'navigate' in step}
          <label>
            Page
            <select
              value={step.navigate}
              onchange={(event) => {
                const navigate = event.currentTarget.value;
                if (pages.includes(navigate)) change(value.with(i, { navigate }));
              }}
            >
              {#if !pages.includes(step.navigate)}
                <option value={step.navigate} disabled>{step.navigate} · unavailable</option>
              {/if}
              {#each pages as page (page)}<option value={page}>{page}</option>{/each}
            </select>
          </label>
        {:else}
          {@const list = connectors.includes(step.connector) ? (actions[step.connector] ?? []) : []}
          {@const decl = list.find((entry) => entry.id === step.action)}
          <div class="row">
            <label>
              Connector
              <select
                value={step.connector}
                onchange={(event) => {
                  choose(i, event.currentTarget.value);
                }}
              >
                {#if !list.length}
                  <option value={step.connector} disabled>{step.connector} · unavailable</option>
                {/if}
                {#each connectors as id (id)}<option value={id}>{id}</option>{/each}
              </select>
            </label>
            <label>
              Action
              <select
                value={step.action}
                onchange={(event) => {
                  choose(i, step.connector, event.currentTarget.value);
                }}
              >
                {#if !decl}<option value={step.action} disabled>
                    {step.action} · unavailable
                  </option>{/if}
                {#each list as entry (entry.id)}
                  <option value={entry.id}>{entry.title} · {entry.id}</option>
                {/each}
              </select>
            </label>
          </div>
          {#if decl}
            {#if decl.description}<p>{decl.description}</p>{/if}
            {#if decl.side_effect !== 'none'}<p>Side effect: {decl.side_effect}</p>{/if}
            <ActionParams
              {decl}
              {step}
              change={(next: Invocation) => {
                change(value.with(i, next));
              }}
            />
          {:else}
            <p>Action unavailable. Its parameters are preserved.</p>
          {/if}
        {/if}
      {/if}
      <div class="row">
        <button
          type="button"
          class="action"
          disabled={i === 0}
          aria-label="Move step {i + 1} up"
          onclick={() => {
            move(i, -1);
          }}
        >
          Up
        </button>
        <button
          type="button"
          class="action"
          disabled={i === value.length - 1}
          aria-label="Move step {i + 1} down"
          onclick={() => {
            move(i, 1);
          }}
        >
          Down
        </button>
        <button
          type="button"
          class="action quiet danger"
          aria-label="Remove step {i + 1}"
          onclick={() => {
            change(value.toSpliced(i, 1));
          }}
        >
          Remove
        </button>
      </div>
    </fieldset>
  {/each}
  <div class="row add">
    <label>
      New step
      <select
        value={kind}
        onchange={(event) => {
          choice = event.currentTarget.value;
        }}
      >
        <option value="invoke" disabled={!connectors.length}>Invoke</option>
        <option value="delay">Delay</option>
        <option value="navigate" disabled={!pages.length}>Navigate</option>
        <option value="back">Back</option>
        <option value="home">Home</option>
      </select>
    </label>
    <button
      type="button"
      class="action"
      disabled={(kind === 'navigate' && !pages.length) || (kind === 'invoke' && !connectors.length)}
      onclick={add}
    >
      Add step
    </button>
  </div>
</div>

<style>
  fieldset.stack {
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    gap: var(--space-3);
    padding: var(--space-3);
    min-width: 0;
  }
  legend {
    color: var(--accent-ink);
    padding-inline: var(--space-1);
  }
  .row label {
    min-width: 0;
    flex: 1 1 9rem;
  }
  .row.add {
    align-items: end;
  }
  p {
    font-size: var(--text-sm);
  }
</style>
