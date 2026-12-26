<script lang="ts">
  import type {
    ActionDecl,
    ActionStep,
    Button,
    Condition,
    PressPolicy,
    StateKeyDecl,
  } from '$lib/gen';
  import ActionBuilder from './ActionBuilder.svelte';
  import ButtonIcon from './ButtonIcon.svelte';
  import ConditionBuilder from './ConditionBuilder.svelte';
  import { caption, iconHash, invalidHash } from './layout';

  let {
    button,
    keys,
    actions,
    pages,
    change,
    uploadIcon,
    canTest,
    test,
  }: {
    button: Button;
    keys: StateKeyDecl[];
    actions: Record<string, ActionDecl[]>;
    pages: string[];
    change: (next: Button) => void;
    uploadIcon: (file: File) => void;
    canTest: boolean;
    test: () => void;
  } = $props();

  const policies: PressPolicy[] = ['ignore', 'queue', 'restart', 'cancel'];
  const glyphs = [
    'mic',
    'camera',
    'monitor',
    'record',
    'sun',
    'lamp',
    'moon',
    'music',
    'radio',
    'chat',
    'headphones',
    'coffee',
    'play',
    'skip-back',
    'skip-forward',
    'stop',
    'volume-down',
    'volume-up',
    'mute',
    'focus',
    'terminal',
    'keyboard',
    'text',
    'sliders',
  ];
  const icon = $derived(button.icon);
  const glyph = $derived(typeof icon === 'object' && 'glyph' in icon ? icon.glyph : '');
  const hash = $derived(iconHash(icon));

  function set<K extends Exclude<keyof Button, 'id'>>(key: K, value: Button[K]) {
    if (value === undefined) {
      const { [key]: removed, ...next } = button;
      if (removed !== undefined) change({ id: button.id, ...next });
    } else {
      change({ ...button, [key]: value });
    }
  }
</script>

<aside class="stack" aria-label="Button settings">
  <section class="panel stack">
    <div class="row spread">
      <h2>Button · {button.id}</h2>
      <button class="action" disabled={!canTest} onclick={test}>Test saved button</button>
    </div>
    {#if !canTest}<p>Apply your changes before testing this button.</p>{/if}
    {#if Array.isArray(button.label)}
      <div class="row spread">
        <p>Live label: {caption(button)}</p>
        <button
          class="action"
          onclick={() => {
            set('label', '');
          }}
        >
          Replace with text
        </button>
      </div>
    {:else}
      <label>
        Button label
        <input
          value={button.label ?? ''}
          placeholder={button.id}
          oninput={(e) => {
            set('label', e.currentTarget.value || undefined);
          }}
        />
      </label>
    {/if}
    <label>
      Button notes
      <textarea
        rows="2"
        value={button.notes ?? ''}
        oninput={(e) => {
          set('notes', e.currentTarget.value || undefined);
        }}></textarea>
    </label>
    <div class="row appearance">
      <label>
        Icon glyph
        <select
          value={glyph}
          onchange={(e) => {
            set('icon', e.currentTarget.value ? { glyph: e.currentTarget.value } : undefined);
          }}
        >
          <option value="">{icon && !glyph ? 'Asset' : 'None'}</option>
          {#each glyph && !glyphs.includes(glyph) ? [glyph, ...glyphs] : glyphs as name (name)}
            <option value={name}>{name}</option>
          {/each}
        </select>
      </label>
      <ButtonIcon {icon} />
      {#if icon}
        <button
          class="action quiet"
          onclick={() => {
            set('icon', undefined);
          }}
        >
          Clear icon
        </button>
      {/if}
    </div>
    {#if icon && !glyph && hash === undefined}
      <p>
        Source: {typeof icon === 'string'
          ? icon
          : 'url' in icon
            ? icon.url
            : 'path' in icon
              ? icon.path
              : ''}
      </p>
    {/if}
    <label>
      Icon hash
      <input
        value={hash ?? ''}
        placeholder="sha256:…"
        spellcheck="false"
        autocapitalize="off"
        aria-invalid={invalidHash(icon)}
        oninput={(e) => {
          set('icon', e.currentTarget.value ? { asset: e.currentTarget.value } : undefined);
        }}
      />
    </label>
    {#if invalidHash(icon)}<p role="alert">Use sha256: followed by 64 lowercase hex digits.</p>{/if}
    <label>
      Upload icon
      <input
        type="file"
        accept=".png,.jpg,.jpeg,.webp,.gif,.svg"
        onchange={(e) => {
          const file = e.currentTarget.files?.[0];
          if (file) uploadIcon(file);
          e.currentTarget.value = '';
        }}
      />
    </label>
  </section>
  <section class="panel stack">
    <h2>Actions</h2>
    <label>
      Press policy
      <select
        value={button.press_policy ?? 'ignore'}
        onchange={(e) => {
          set(
            'press_policy',
            policies.find((policy) => policy === e.currentTarget.value),
          );
        }}
      >
        {#each policies as policy (policy)}
          <option value={policy}>{policy}</option>
        {/each}
      </select>
    </label>
    <ActionBuilder
      value={button.actions ?? []}
      {actions}
      {pages}
      change={(value: ActionStep[]) => {
        set('actions', value.length ? value : undefined);
      }}
    />
  </section>
  <section class="panel stack" aria-label="Active when">
    <h2>Active when</h2>
    <ConditionBuilder
      value={button.active_when}
      {keys}
      change={(value: Condition | undefined) => {
        set('active_when', value);
      }}
    />
  </section>
  <section class="panel stack" aria-label="Available when">
    <h2>Available when</h2>
    <ConditionBuilder
      value={button.available_when}
      {keys}
      change={(value: Condition | undefined) => {
        set('available_when', value);
      }}
    />
  </section>
</aside>

<style>
  aside,
  label,
  .panel {
    min-width: 0;
  }
  .appearance {
    --glyph-size: 2rem;
    align-items: flex-end;
  }
  .appearance label {
    flex: 1 1 8rem;
  }
</style>
