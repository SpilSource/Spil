import type { ControlKind, DisplayTier, InputKind, RenderDiff } from '../../gen';
import { isObject, isRenderDiff } from '../deck-wire';
export { parseSurfaceManifest } from './manifest';

export function validInput(kind: ControlKind, event: InputKind): boolean {
  switch (event.type) {
    case 'down':
    case 'up':
      return kind !== 'fader';
    case 'turn':
      return (
        kind === 'encoder' &&
        Number.isInteger(event.delta) &&
        event.delta >= -2147483648 &&
        event.delta <= 2147483647
      );
    case 'value':
      return (
        (kind === 'fader' || kind === 'touch') &&
        Number.isFinite(event.v) &&
        event.v >= 0 &&
        event.v <= 1
      );
  }
}

export function validRender(value: unknown, tier: DisplayTier['type']): value is RenderDiff {
  if (tier === 'rich') return isRenderDiff(value);
  return (
    isObject(value) &&
    typeof value.surface === 'string' &&
    typeof value.seq === 'number' &&
    Number.isSafeInteger(value.seq) &&
    value.seq > 0 &&
    Array.isArray(value.controls) &&
    value.controls.every((item) => {
      if (!isObject(item) || typeof item.control !== 'string' || !isObject(item.content))
        return false;
      const { type, on, rgb, asset } = item.content;
      if (type === 'clear') return true;
      if (type !== tier) return false;
      switch (tier) {
        case 'led':
          return typeof on === 'boolean';
        case 'rgb_led':
          return (
            Array.isArray(rgb) &&
            rgb.length === 3 &&
            rgb.every((v) => Number.isInteger(v) && v >= 0 && v <= 255)
          );
        case 'bitmap':
          return typeof asset === 'string' && /^sha256:[0-9a-f]{64}$/.test(asset);
        case 'none':
          return false;
      }
    })
  );
}
