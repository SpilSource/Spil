<script lang="ts">
  import type { Button, Cell, Page } from '$lib/gen';
  import ButtonIcon from './ButtonIcon.svelte';
  import { caption, gridSize, type Selection } from './layout';

  let {
    buttons,
    pages,
    pageId,
    showPage,
    selection,
    select,
    preview,
    add,
    change,
  }: {
    buttons: Record<string, Button>;
    pages: Record<string, Page>;
    pageId: string;
    showPage: (id: string) => void;
    selection: Selection;
    select: (next: Selection) => void;
    preview: boolean;
    add: (kind: 'button' | 'page') => void;
    change: (page: Page) => void;
  } = $props();

  const page = $derived(pages[pageId]);
  const placements = $derived(page?.placements ?? []);
  const grid = $derived(page && gridSize(page));
  const occupied = $derived(
    new Map(placements.map(({ at }, i) => [`${String(at.col)}:${String(at.row)}`, i])),
  );
  const dimensions = ['cols', 'rows'] as const;
  const sizes = Array.from({ length: 16 }, (_, i) => i + 1);
  let dragging = $state.raw<Selection>();
  let hover = $state<number>();

  function place(source: Selection, at: Cell, target: number | undefined) {
    if (!page || !buttons[source.id]) return;
    const next = [...placements];
    if (source.index === undefined) {
      if (target !== undefined) return;
      next.push({ button: source.id, at });
      select({ ...source, index: next.length - 1 });
    } else {
      const current = next[source.index];
      if (current?.button !== source.id) return;
      const swap = target === undefined ? undefined : next[target];
      if (target !== undefined && swap) next[target] = { ...swap, at: current.at };
      next[source.index] = { ...current, at };
      select(source);
    }
    change({ ...page, placements: next });
  }

  function remove() {
    if (!page) return;
    change({ ...page, placements: placements.filter((_, i) => i !== selection.index) });
    select({ id: selection.id });
  }

  function drag(event: DragEvent, source: Selection) {
    dragging = source;
    event.dataTransfer?.setData('text/plain', source.id);
  }

  function endDrag() {
    dragging = undefined;
    hover = undefined;
  }
</script>

<div class="stack canvas">
  <section class="stack panel" aria-label={preview ? 'Page preview' : 'Page layout'}>
    <div class="row spread">
      {#if page}
        <select
          aria-label="Page"
          value={pageId}
          onchange={(e) => {
            showPage(e.currentTarget.value);
          }}
        >
          {#each Object.values(pages) as item (item.id)}
            <option value={item.id}>{item.title ? `${item.title} · ${item.id}` : item.id}</option>
          {/each}
        </select>
      {:else}
        <p>Create a page to place buttons.</p>
      {/if}
      {#if !preview}
        <button
          class="action"
          onclick={() => {
            add('page');
          }}
        >
          Add page
        </button>
      {/if}
    </div>
    {#if page && grid}
      {#if preview}
        <p>Layout preview · Actions are off.</p>
      {:else}
        <div class="row spread">
          <p>
            {#if selection.id}
              Tap an empty cell to {selection.index === undefined ? 'place' : 'move'}
              <strong>{selection.id}</strong>, or drag a button.
            {:else}
              Add a button to start your layout.
            {/if}
          </p>
          {#if selection.index !== undefined}
            <button class="action danger" onclick={remove}>Remove placement</button>
          {/if}
        </div>
      {/if}
      {#if grid.cols * grid.rows > 256 || !grid.cols || !grid.rows}
        <p role="alert">Choose a grid of 1–256 cells to edit the layout.</p>
      {:else}
        <div class="scroll">
          <div
            class="grid"
            class:preview
            style:grid-template-columns="repeat({grid.cols}, minmax(var(--deck-target), 1fr))"
          >
            {#each Array.from({ length: grid.cols * grid.rows }, (_, index) => index) as i (i)}
              {@const at = { col: i % grid.cols, row: Math.floor(i / grid.cols) }}
              {@const index = occupied.get(`${String(at.col)}:${String(at.row)}`)}
              {@const id = index === undefined ? undefined : placements[index]?.button}
              {@const button = id ? buttons[id] : undefined}
              {#if preview}
                <div class="tile" class:empty={!button}>
                  {#if button}
                    <ButtonIcon icon={button.icon} />
                    {caption(button)}
                  {/if}
                </div>
              {:else}
                <button
                  class="tile"
                  class:empty={!button}
                  class:over={hover === i}
                  aria-label="Row {at.row + 1}, column {at.col + 1}: {id ?? 'empty'}"
                  aria-pressed={index !== undefined && selection.index === index}
                  onclick={() => {
                    if (id && index !== undefined) select({ id, index });
                    else place(selection, at, index);
                  }}
                  draggable={!!button}
                  ondragstart={(e) => {
                    if (id && index !== undefined) drag(e, { id, index });
                  }}
                  ondragend={endDrag}
                  ondragover={(e) => {
                    if (dragging && (!button || dragging.index !== undefined)) {
                      e.preventDefault();
                      hover = i;
                    }
                  }}
                  ondragleave={() => (hover = undefined)}
                  ondrop={(e) => {
                    e.preventDefault();
                    if (dragging) place(dragging, at, index);
                    endDrag();
                  }}
                >
                  {#if button}
                    <ButtonIcon icon={button.icon} />
                    {caption(button)}
                  {:else}
                    <span aria-hidden="true">+</span>
                  {/if}
                </button>
              {/if}
            {/each}
          </div>
        </div>
      {/if}
    {/if}
  </section>
  {#if !preview}
    <section class="panel stack">
      <div class="row spread">
        <h2>Buttons</h2>
        <button
          class="action"
          onclick={() => {
            add('button');
          }}
        >
          Add button
        </button>
      </div>
      {#if Object.keys(buttons).length}
        <div class="row library">
          {#each Object.values(buttons) as item (item.id)}
            <button
              class="action"
              aria-label="Select {item.id}"
              aria-pressed={item.id === selection.id && selection.index === undefined}
              onclick={() => {
                select({ id: item.id });
              }}
              draggable="true"
              ondragstart={(e) => {
                drag(e, { id: item.id });
              }}
              ondragend={endDrag}
            >
              <ButtonIcon icon={item.icon} />
              {item.id}
            </button>
          {/each}
        </div>
      {:else}
        <p>Buttons can be reused across pages.</p>
      {/if}
    </section>
    {#if page && grid}
      <section class="panel stack">
        <h2>Page · {page.id}</h2>
        <label>
          Page title
          <input
            value={page.title ?? ''}
            oninput={(e) => {
              change({ ...page, title: e.currentTarget.value });
            }}
          />
        </label>
        <div class="row dimensions">
          {#each dimensions as key (key)}
            {@const axis = key === 'cols' ? 'col' : 'row'}
            <label>
              {key === 'cols' ? 'Columns' : 'Rows'}
              <select
                value={String(grid[key])}
                onchange={(e) => {
                  change({ ...page, grid: { ...grid, [key]: Number(e.currentTarget.value) } });
                }}
              >
                {#each sizes.includes(grid[key]) ? sizes : [...sizes, grid[key]] as n (n)}
                  <option value={String(n)} disabled={placements.some(({ at }) => at[axis] >= n)}>
                    {n}
                  </option>
                {/each}
              </select>
            </label>
          {/each}
        </div>
        <label>
          Page notes
          <textarea
            rows="2"
            value={page.notes ?? ''}
            oninput={(e) => {
              change({ ...page, notes: e.currentTarget.value });
            }}></textarea>
        </label>
      </section>
    {/if}
  {/if}
</div>

<style>
  .canvas,
  .panel,
  label {
    min-width: 0;
  }
  .canvas .row > select {
    flex: 1 1 10rem;
    width: auto;
    min-width: 0;
    margin-top: 0;
  }
  .dimensions label {
    flex: 1;
  }
  .scroll,
  .library {
    overflow: auto;
    padding: var(--space-2);
    margin: calc(-1 * var(--space-2));
  }
  .library {
    --glyph-size: 1.25rem;
    max-height: 13rem;
  }
  .grid {
    display: grid;
    gap: var(--space-2);
    grid-auto-rows: 1fr;
    --glyph-size: 1.75rem;
  }
  .tile {
    display: flex;
    align-items: center;
    flex-direction: column;
    justify-content: center;
    gap: var(--space-2);
    padding: var(--space-2);
    min-height: 5.5rem;
    border-radius: var(--radius-lg);
    border: 1px solid var(--border);
    background: var(--surface-2);
    color: var(--text);
    font-size: var(--text-sm);
    font-weight: 600;
    line-height: 1.2;
    transition:
      background var(--dur),
      border-color var(--dur);
  }
  .empty {
    background: var(--surface-0);
    color: var(--text-muted);
    border-style: dashed;
    font-size: var(--text-lg);
  }
  .preview .tile {
    --glyph-size: clamp(2rem, 6vmin, 4rem);
    min-height: clamp(8rem, 20vh, 14rem);
    font-size: var(--text-lg);
    box-shadow: 0 3px 4px var(--shadow);
  }
  .preview .empty {
    visibility: hidden;
  }
  [aria-pressed='true'],
  .tile.over {
    border-color: var(--accent-ink);
    background: var(--accent-soft);
    color: var(--accent-ink);
  }
  .tile:active {
    background: var(--surface-3);
  }
</style>
