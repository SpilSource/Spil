<script lang="ts">
  import type { ActionDecl, AssetHash, JsonValue } from '$lib/gen';
  import {
    exclusive,
    initial,
    numeric,
    object,
    required,
    resolve,
    title,
    type Fields,
    type Invocation,
  } from './actionSchema';
  import SoundPicker from './SoundPicker.svelte';
  import NumericField from './NumericField.svelte';
  import JsonField from './JsonField.svelte';

  let {
    decl,
    step,
    change,
  }: {
    decl: ActionDecl;
    step: Invocation;
    change: (next: Invocation) => void;
  } = $props();

  const root = $derived(object(decl.params_schema));
  const audio = $derived(decl.id === 'audio.play');
  type Edit = (next: JsonValue | undefined) => void;

  function patch(fields: Fields, key: string, value: JsonValue | undefined) {
    if (value !== undefined) return { ...fields, [key]: value };
    return Object.fromEntries(Object.entries(fields).filter(([name]) => name !== key));
  }

  function set(key: string, value: JsonValue | undefined) {
    change({ ...step, params: patch(step.params ?? {}, key, value) });
  }

  function display(value: JsonValue) {
    return typeof value === 'string' ? value : JSON.stringify(value);
  }
</script>

{#snippet field(
  name: string,
  schema: Fields,
  current: JsonValue | undefined,
  needed: boolean,
  edit: Edit,
  depth: number,
)}
  {@const label = typeof schema.title === 'string' ? schema.title : title(name)}
  {@const value = current !== undefined ? current : needed ? initial(root, schema) : schema.default}
  {#if depth > 10}
    <p>{label} is too deeply nested to edit here.</p>
  {:else if (schema.type === 'object' && !schema.properties) || (!schema.type && !schema.properties && !schema.enum && !schema.oneOf)}
    <JsonField {label} {current} {edit} objectOnly={schema.type === 'object'} />
  {:else if Array.isArray(schema.oneOf)}
    {@const options = schema.oneOf.map((item) => resolve(root, item))}
    {@const selected = options.find((option) => option.type === typeof value) ?? options[0]}
    <label>
      {label} type
      <select
        value={selected?.type}
        onchange={(event) => {
          const next = options[event.currentTarget.selectedIndex];
          if (next) edit(initial(root, next));
        }}
      >
        {#each options as option, i (i)}
          {#if typeof option.type === 'string'}<option value={option.type}>
              {title(option.type)}
            </option>{/if}
        {/each}
      </select>
    </label>
    {#if selected}{@render field(name, selected, value, needed, edit, depth + 1)}{/if}
  {:else if schema.type === 'object' || schema.properties}
    {@const fields = object(value)}
    {@const properties = object(schema.properties)}
    {@const single = exclusive(schema)}
    {@const selected =
      Object.keys(properties).find((key) => Object.hasOwn(fields, key)) ??
      Object.keys(properties)[0]}
    <fieldset class="stack">
      {#if single}
        <label>
          {label}
          <select
            value={selected}
            onchange={(event) => {
              const key = event.currentTarget.value;
              edit({ [key]: initial(root, resolve(root, properties[key])) ?? null });
            }}
          >
            {#each Object.keys(properties) as key (key)}<option value={key}>
                {title(key)}
              </option>{/each}
          </select>
        </label>
      {:else}
        <legend>{label}</legend>
      {/if}
      {#each Object.entries(properties) as [key, child] (key)}
        {#if !single || key === selected}
          {@render field(
            key,
            resolve(root, child),
            fields[key],
            single || required(schema, key),
            (next) => {
              edit(patch(fields, key, next));
            },
            depth + 1,
          )}
        {/if}
      {/each}
    </fieldset>
  {:else if Array.isArray(schema.enum)}
    {@const choices = schema.enum}
    <label>
      {label}
      <select
        required={needed}
        value={value === undefined ? '' : display(value)}
        onchange={(event) => {
          edit(choices[event.currentTarget.selectedIndex - (needed ? 0 : 1)]);
        }}
      >
        {#if !needed}<option value="">Default</option>{/if}
        {#each choices as choice, i (i)}<option value={display(choice)}>
            {display(choice)}
          </option>{/each}
      </select>
    </label>
  {:else if schema.type === 'array' && schema.uniqueItems === true && Array.isArray(object(schema.items).enum)}
    {@const choices = object(schema.items).enum}
    {@const list = Array.isArray(value) ? value : []}
    <fieldset class="row">
      <legend>{label}</legend>
      {#if Array.isArray(choices)}
        {#each choices as choice, i (i)}
          <label class="row check">
            <input
              type="checkbox"
              checked={list.includes(choice)}
              onchange={(event) => {
                edit(
                  event.currentTarget.checked
                    ? [...list, choice]
                    : list.filter((item) => item !== choice),
                );
              }}
            />
            {display(choice)}
          </label>
        {/each}
      {/if}
    </fieldset>
  {:else if schema.type === 'boolean'}
    <label class="row check">
      <input
        type="checkbox"
        checked={value === true}
        onchange={(event) => {
          edit(event.currentTarget.checked);
        }}
      />
      {label}
    </label>
  {:else if schema.type === 'integer' || schema.type === 'number'}
    <NumericField
      {label}
      step={schema.type === 'integer' ? 1 : (numeric(schema.multipleOf) ?? 'any')}
      min={numeric(schema.minimum)}
      max={numeric(schema.maximum)}
      required={needed}
      value={numeric(value)}
      change={edit}
    />
  {:else if schema.type === 'string'}
    <label>
      {label}
      <input
        value={typeof value === 'string' ? value : ''}
        required={needed}
        minlength={numeric(schema.minLength)}
        maxlength={numeric(schema.maxLength)}
        pattern={typeof schema.pattern === 'string' ? schema.pattern : undefined}
        autocapitalize="off"
        spellcheck="false"
        oninput={(event) => {
          edit(event.currentTarget.value);
        }}
      />
    </label>
  {:else}
    <p>{label} uses a format that can only be edited in configuration files.</p>
  {/if}
  {#if typeof schema.description === 'string'}<p>{schema.description}</p>{/if}
{/snippet}

{#if audio}
  <SoundPicker
    {step}
    change={(asset: AssetHash) => {
      set('sound', { asset });
    }}
  />
{/if}
{#each Object.entries(object(root.properties)) as [name, schema] (name)}
  {#if !audio || name !== 'sound'}
    {@render field(
      name,
      resolve(root, schema),
      step.params?.[name],
      required(root, name),
      (next) => {
        set(name, next);
      },
      0,
    )}
  {/if}
{/each}

<style>
  fieldset {
    min-width: 0;
    padding: var(--space-2) 0 0;
    border: 0;
  }
  .check {
    min-height: 2.875rem;
  }
  input[type='checkbox'] {
    width: 1.25rem;
    height: 1.25rem;
    accent-color: var(--accent);
  }
  p {
    font-size: var(--text-sm);
  }
</style>
