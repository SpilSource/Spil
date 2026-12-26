import type { ActionDecl, ActionStep, JsonValue } from '$lib/gen';

export type Invocation = Extract<ActionStep, { connector: string }>;
export type Fields = NonNullable<Invocation['params']>;

export function object(value: JsonValue | undefined): Fields {
  return value && typeof value === 'object' && !Array.isArray(value) ? value : {};
}

export function numeric(value: JsonValue | undefined) {
  return typeof value === 'number' ? value : undefined;
}

// Schemars emits local references with field-specific siblings (e.g. route's default).
export function resolve(root: Fields, schema: JsonValue | undefined): Fields {
  const field = object(schema);
  if (typeof field.$ref !== 'string' || !field.$ref.startsWith('#/')) return field;
  let target = root;
  for (const token of field.$ref.slice(2).split('/')) {
    const key = token.replaceAll('~1', '/').replaceAll('~0', '~');
    if (!Object.hasOwn(target, key)) return field;
    target = object(target[key]);
  }
  return { ...target, ...field };
}

export function required(schema: Fields, key: string) {
  return Array.isArray(schema.required) && schema.required.includes(key);
}

export function exclusive(schema: Fields) {
  return schema.minProperties === 1 && schema.maxProperties === 1;
}

export function title(key: string) {
  return key.charAt(0).toUpperCase() + key.slice(1).replaceAll('_', ' ');
}

export function initial(root: Fields, field: Fields, depth = 0): JsonValue | undefined {
  if (depth > 10) return undefined;
  if (field.default !== undefined) return field.default;
  if (field.const !== undefined) return field.const;
  if (Array.isArray(field.enum)) return field.enum[0];
  if (Array.isArray(field.oneOf)) return initial(root, resolve(root, field.oneOf[0]), depth + 1);
  if (field.type === 'boolean') return false;
  if (field.type === 'number' || field.type === 'integer')
    return numeric(field.minimum) ?? Math.min(0, numeric(field.maximum) ?? 0);
  if (field.type === 'string') return '';
  if (field.type === 'array') return [];
  if (field.type !== 'object' && !field.properties) return undefined;
  const fields: [string, JsonValue][] = [];
  for (const [key, schema] of Object.entries(object(field.properties))) {
    const child = resolve(root, schema);
    if (
      !exclusive(field) &&
      !required(field, key) &&
      child.default === undefined &&
      child.const === undefined
    )
      continue;
    const value = initial(root, child, depth + 1);
    if (value !== undefined) fields.push([key, value]);
    if (exclusive(field)) break;
  }
  return Object.fromEntries(fields);
}

export function invoke(connector: string, decl: ActionDecl): Invocation {
  const root = object(decl.params_schema);
  const params = { ...object(initial(root, root)) };
  if (decl.id === 'audio.play') delete params.sound;
  return Object.keys(params).length
    ? { connector, action: decl.id, params }
    : { connector, action: decl.id };
}
