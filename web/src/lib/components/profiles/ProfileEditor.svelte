<script lang="ts">
  import { validPadId } from '$lib/api/audio';
  import type { AppAliases, Condition, Config, Context, Profile, StateKeyDecl } from '$lib/gen';
  import Dialog from '../Dialog.svelte';
  import NumericField from '../editor/NumericField.svelte';
  import AliasEditor from './AliasEditor.svelte';
  import ProfileFields from './ProfileFields.svelte';
  import RequiredCondition from './RequiredCondition.svelte';

  let {
    config,
    keys,
    change,
  }: {
    config: Config;
    keys: StateKeyDecl[];
    change: (value: Config) => void;
  } = $props();

  let profileId = $state('');
  let contextId = $state('');
  const pages = $derived(Object.keys(config.pages ?? {}));
  const profiles = $derived(Object.values(config.profiles ?? {}));
  const profile = $derived(profiles.find((item) => item.id === profileId) ?? profiles[0]);
  const children = $derived(
    profiles.filter((item) => profile && item.extends?.includes(profile.id)),
  );
  const contexts = $derived(
    Object.values(config.contexts ?? {}).filter((item) => item.profile === profile?.id),
  );
  const context = $derived(contexts.find((item) => item.id === contextId) ?? contexts[0]);

  let adding = $state<'profile' | 'context'>();
  let id = $state('');
  let home = $state('');
  const duplicate = $derived(
    Object.hasOwn((adding === 'profile' ? config.profiles : config.contexts) ?? {}, id),
  );
  const valid = $derived(validPadId(id) && !duplicate);

  function update<K extends 'profiles' | 'contexts' | 'app_aliases'>(
    field: K,
    entries: NonNullable<Config[K]>,
  ) {
    if (Object.keys(entries).length) {
      change({ ...config, [field]: entries });
    } else {
      const { [field]: removed, ...rest } = config;
      if (removed) change(rest);
    }
  }

  function editProfile(next: Profile) {
    const members = [...new Set([...(next.pages ?? []), next.home])];
    update('profiles', { ...config.profiles, [next.id]: { ...next, pages: members } });
  }

  function editContext(next: Context) {
    update('contexts', { ...config.contexts, [next.id]: next });
  }

  function add(kind: 'profile' | 'context') {
    id = '';
    home = pages[0] ?? '';
    adding = kind;
  }

  function close() {
    adding = undefined;
  }

  function create(event: SubmitEvent) {
    event.preventDefault();
    if (!valid) return;
    if (adding === 'profile' && pages.includes(home)) {
      editProfile({ id, home });
      profileId = id;
    } else if (adding === 'context' && profile) {
      editContext({ id, profile: profile.id, when: { any: [] } });
      contextId = id;
    }
    close();
  }

  function removeProfile() {
    if (!profile || contexts.length || children.length) return;
    const { [profile.id]: removed, ...remaining } = config.profiles ?? {};
    if (removed) update('profiles', remaining);
    profileId = '';
  }

  function removeContext() {
    if (!context) return;
    const { [context.id]: removed, ...remaining } = config.contexts ?? {};
    if (removed) update('contexts', remaining);
    contextId = '';
  }
</script>

<div class="stack profiles">
  <section class="panel stack" aria-label="Profiles">
    <div class="row spread">
      <h2>Profiles</h2>
      <button
        type="button"
        class="action"
        disabled={!pages.length}
        onclick={() => {
          add('profile');
        }}
      >
        Add profile
      </button>
    </div>
    {#if !pages.length}
      <p>Add a page to use as your profile’s home.</p>
    {:else if !profile}
      <p>Create a profile to group pages and switch layouts automatically.</p>
    {:else}
      <label>
        Profile
        <select value={profile.id} onchange={(e) => (profileId = e.currentTarget.value)}>
          {#each profiles as item (item.id)}
            <option value={item.id}>{item.title ? `${item.title} · ${item.id}` : item.id}</option>
          {/each}
        </select>
      </label>
      <ProfileFields {profile} {pages} {profiles} change={editProfile} />
      {#if children.length}
        <p>Extended by {children.map((item) => item.id).join(', ')}. Unlink before deleting.</p>
      {/if}
      {#if contexts.length}<p>Delete this profile’s contexts before deleting the profile.</p>{/if}
      <button
        type="button"
        class="action quiet danger"
        disabled={!!(children.length || contexts.length)}
        onclick={removeProfile}
      >
        Delete profile
      </button>
    {/if}
  </section>

  {#if profile}
    <section class="panel stack" aria-label="Contexts">
      <div class="row spread">
        <h2>Contexts · {profile.id}</h2>
        <button
          type="button"
          class="action"
          onclick={() => {
            add('context');
          }}
        >
          Add context
        </button>
      </div>
      <p>
        The highest priority match wins. Debounce sets how long the match must hold before
        switching.
      </p>
      {#if context}
        {@const current = context}
        <label>
          Context
          <select value={current.id} onchange={(e) => (contextId = e.currentTarget.value)}>
            {#each contexts as item (item.id)}
              <option value={item.id}>{item.id}</option>
            {/each}
          </select>
        </label>
        {#key current.id}
          <div class="row">
            <NumericField
              label="Priority"
              value={current.priority ?? 0}
              min={-2147483648}
              max={2147483647}
              step={1}
              change={(priority: number | undefined) => {
                if (priority !== undefined) editContext({ ...current, priority });
              }}
            />
            <NumericField
              label="Debounce (ms)"
              value={current.debounce_ms ?? 1500}
              min={0}
              max={4294967295}
              step={1}
              change={(ms: number | undefined) => {
                if (ms !== undefined) editContext({ ...current, debounce_ms: ms });
              }}
            />
          </div>
          <strong>Switch when</strong>
          <RequiredCondition
            {keys}
            when={current.when}
            change={(when: Condition) => {
              editContext({ ...current, when });
            }}
          />
          <label>
            Context notes
            <textarea
              rows="2"
              value={current.notes ?? ''}
              oninput={(e) => {
                const next: Context = { ...current, notes: e.currentTarget.value };
                if (!next.notes) delete next.notes;
                editContext(next);
              }}></textarea>
          </label>
          <button type="button" class="action quiet danger" onclick={removeContext}>
            Delete context
          </button>
        {/key}
      {/if}
    </section>
  {/if}

  <AliasEditor
    value={config.app_aliases ?? {}}
    change={(aliases: AppAliases) => {
      update('app_aliases', aliases);
    }}
  />

  {#if adding}
    <Dialog cancel={close}>
      <form class="stack" onsubmit={create}>
        <h2 id="dialog-title">Add {adding}</h2>
        <label>
          {adding === 'profile' ? 'Profile ID' : 'Context ID'}
          <input
            bind:value={id}
            required
            maxlength="128"
            autocomplete="off"
            autocapitalize="off"
            spellcheck="false"
            aria-describedby="profile-id-help"
          />
        </label>
        <p id="profile-id-help">
          Use lowercase letters, numbers, dots, underscores or hyphens. Start each segment with a
          letter or number.
        </p>
        {#if duplicate}<p role="alert">That ID is already in use.</p>{/if}
        {#if adding === 'profile'}
          <label>
            Initial home page
            <select value={home} onchange={(e) => (home = e.currentTarget.value)}>
              {#each pages as page (page)}<option value={page}>{page}</option>{/each}
            </select>
          </label>
        {/if}
        <div class="row spread">
          <button type="button" class="action quiet" onclick={close}>Cancel</button>
          <button class="action primary" disabled={!valid}>Create {adding}</button>
        </div>
      </form>
    </Dialog>
  {/if}
</div>

<style>
  .profiles,
  section,
  label {
    min-width: 0;
  }
  .profiles :global(textarea) {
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
</style>
