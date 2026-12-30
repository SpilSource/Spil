import type { Config, InputField, JsonValue, TemplateInfo, TemplateRequest } from '$lib/gen';
import { object } from '../editor/actionSchema';
import { caption, iconHash } from '../editor/layout';

export function initialInputs(info: TemplateInfo, saved?: TemplateRequest['inputs']) {
  return Object.fromEntries(
    Object.entries(info.inputs).map(([name, field]) => {
      const current = saved && Object.hasOwn(saved, name) ? saved[name] : undefined;
      return [name, current ?? field.default ?? (field.kind === 'bool' ? false : null)];
    }),
  );
}

export function assetHash(value: JsonValue | undefined) {
  const hash = typeof value === 'string' ? value : object(value).asset;
  return typeof hash === 'string' && /^sha256:[a-f0-9]{64}$/.test(hash) ? hash : '';
}

export function assetOptions(config: Config) {
  const assets = new Map<string, string>();
  for (const button of Object.values(config.buttons ?? {})) {
    const icon = iconHash(button.icon);
    if (icon) assets.set(icon, `${caption(button)} · Icon`);
    const actions = [
      ...(button.actions ?? []),
      ...(button.variants ?? []).flatMap((v) => v.actions),
    ];
    for (const action of actions) {
      if (typeof action === 'string' || !('connector' in action)) continue;
      const sound = assetHash(action.params?.sound);
      if (sound) assets.set(sound, `${caption(button)} · Sound`);
    }
  }
  return assets;
}

export function valid(field: InputField, value: JsonValue | undefined) {
  switch (field.kind) {
    case 'number':
      return typeof value === 'number' && Number.isFinite(value);
    case 'bool':
      return typeof value === 'boolean';
    case 'enum':
      return typeof value === 'string' && field.choices.includes(value);
    case 'asset':
      return !!assetHash(value);
    case 'string':
      return typeof value === 'string';
    case 'entity':
      return (
        typeof value === 'string' && value.length <= 255 && /^[a-z0-9_]+\.[a-z0-9_]+$/.test(value)
      );
    case 'state':
      return typeof value === 'string' && !!value.trim();
    default:
      return false;
  }
}
