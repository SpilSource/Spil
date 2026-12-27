<script lang="ts">
  import type { Profile } from '$lib/gen';
  import { descendants } from './profiles';

  let {
    profile,
    pages,
    profiles,
    change,
  }: {
    profile: Profile;
    pages: string[];
    profiles: Profile[];
    change: (next: Profile) => void;
  } = $props();

  const members = $derived([...new Set([...(profile.pages ?? []), profile.home])]);
  const parents = $derived(profile.extends ?? []);
  const blocked = $derived(descendants(profiles, profile.id));

  function toggle(ids: string[], id: string) {
    return ids.includes(id) ? ids.filter((item) => item !== id) : [...ids, id];
  }

  function text(field: 'title' | 'notes' | 'dock', value: string) {
    const { [field]: removed, ...rest } = profile;
    if (value) change({ ...profile, [field]: value });
    else if (removed !== undefined) change(rest);
  }

  function homePage(home: string) {
    change({ ...profile, home, pages: members });
  }

  function extend(id: string) {
    const next: Profile = { ...profile };
    const ids = toggle(parents, id);
    if (ids.length) next.extends = ids;
    else delete next.extends;
    change(next);
  }
</script>

<label>
  Profile title
  <input
    placeholder={profile.id}
    value={profile.title ?? ''}
    oninput={(e) => {
      text('title', e.currentTarget.value);
    }}
  />
</label>
<div class="row">
  <label>
    Home page
    <select
      value={profile.home}
      onchange={(e) => {
        homePage(e.currentTarget.value);
      }}
    >
      {#each pages as page (page)}<option value={page}>{page}</option>{/each}
    </select>
  </label>
  <label>
    Dock page
    <select
      value={profile.dock ?? ''}
      onchange={(e) => {
        text('dock', e.currentTarget.value);
      }}
    >
      <option value="">{parents.length ? 'Inherit' : 'None'}</option>
      {#each pages as page (page)}<option value={page}>{page}</option>{/each}
    </select>
  </label>
</div>
<fieldset>
  <legend>Pages</legend>
  <div class="row">
    {#each pages as page (page)}
      <label class="choice">
        <input
          type="checkbox"
          aria-label="Include {page}"
          checked={members.includes(page)}
          disabled={page === profile.home}
          onchange={() => {
            change({ ...profile, pages: toggle(members, page) });
          }}
        />
        {page}
      </label>
    {/each}
  </div>
</fieldset>
{#if profiles.length > 1}
  <fieldset>
    <legend>Extends</legend>
    <div class="row">
      {#each profiles as item (item.id)}
        {#if item.id !== profile.id}
          <label class="choice">
            <input
              type="checkbox"
              aria-label="Extend {item.id}"
              checked={parents.includes(item.id)}
              disabled={blocked.has(item.id)}
              onchange={() => {
                extend(item.id);
              }}
            />
            {item.id}
          </label>
        {/if}
      {/each}
    </div>
    {#if parents.length}<p>Applied in order: {parents.join(' → ')}</p>{/if}
  </fieldset>
{/if}
<label>
  Unavailable controls
  <select
    value={profile.unavailable ?? 'grey'}
    onchange={(e) => {
      change({ ...profile, unavailable: e.currentTarget.value === 'hide' ? 'hide' : 'grey' });
    }}
  >
    <option value="grey">Grey out</option>
    <option value="hide">Hide</option>
  </select>
</label>
<label>
  Profile notes
  <textarea
    rows="2"
    value={profile.notes ?? ''}
    oninput={(e) => {
      text('notes', e.currentTarget.value);
    }}></textarea>
</label>

<style>
  fieldset {
    min-width: 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0 0 var(--space-2);
  }
  .row label {
    flex: 1 1 10rem;
    min-width: 0;
  }
  .row .choice {
    display: flex;
    flex: 0 1 auto;
    align-items: center;
    gap: var(--space-2);
    min-height: 2.875rem;
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-2);
    touch-action: manipulation;
  }
  .choice:has(:checked) {
    background: var(--accent-soft);
    border-color: var(--accent-ink);
  }
  .choice:has(:disabled) {
    color: var(--text-muted);
  }
  input[type='checkbox'] {
    width: var(--space-5);
    height: var(--space-5);
    margin: 0;
    accent-color: var(--accent);
  }
  fieldset p {
    margin-top: var(--space-2);
  }
</style>
