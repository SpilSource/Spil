import { isObject } from '../deck-wire';
import type { ControlDecl, DisplayTier, GridPos, SurfaceDecl } from '../../gen';

const example: SurfaceDecl = {
  id: 'simulator',
  kind: 'simulator',
  grid: { cols: 3, rows: 2 },
  controls: [
    { id: 'a', kind: 'button', at: { col: 0, row: 0, w: 1, h: 1 } },
    { id: 'b', kind: 'button', at: { col: 1, row: 0, w: 1, h: 1 } },
    { id: 'dial', kind: 'encoder', at: { col: 2, row: 0, w: 1, h: 1 } },
    { id: 'strip', kind: 'touch', at: { col: 0, row: 1, w: 2, h: 1 } },
    { id: 'level', kind: 'fader', at: { col: 2, row: 1, w: 1, h: 1 } },
  ],
  display: { type: 'rich' },
};
export const exampleJson = JSON.stringify(example, null, 2);

function text(value: unknown, field: string) {
  if (
    typeof value !== 'string' ||
    value.length === 0 ||
    value !== value.trim() ||
    /\p{Cc}/u.test(value) ||
    new TextEncoder().encode(value).length > 128
  )
    throw new Error(`${field} must be a non-empty string of at most 128 bytes.`);
  return value;
}

function dimension(value: unknown, field: string, min = 1) {
  if (typeof value !== 'number' || !Number.isInteger(value) || value < min || value > 65535)
    throw new Error(`${field} must be an integer from ${String(min)} to 65535.`);
  return value;
}

function display(value: unknown): DisplayTier {
  if (isObject(value)) {
    const { type } = value;
    if (type === 'bitmap') {
      const w = dimension(value.w, 'Bitmap width');
      const h = dimension(value.h, 'Bitmap height');
      if (w > 256 || h > 256)
        throw new Error('Bitmap width and height must not exceed 256 pixels.');
      return { type, w, h };
    }
    if (type === 'none' || type === 'led' || type === 'rgb_led' || type === 'rich') return { type };
  }
  throw new Error('Set display.type to none, led, rgb_led, bitmap or rich.');
}

function control(value: unknown, index: number): ControlDecl {
  const field = `controls[${String(index)}]`;
  if (!isObject(value)) throw new Error(`${field} must be an object.`);
  const id = text(value.id, `${field}.id`);
  const { kind, at } = value;
  if (kind !== 'button' && kind !== 'encoder' && kind !== 'fader' && kind !== 'touch')
    throw new Error(`Set ${id} kind to button, encoder, fader or touch.`);
  if (!isObject(at)) throw new Error(`${id} needs an at position.`);
  const { col, row, w = 1, h = 1 } = at;
  return {
    id,
    kind,
    at: {
      col: dimension(col, `${id} column`, 0),
      row: dimension(row, `${id} row`, 0),
      w: dimension(w, `${id} width`),
      h: dimension(h, `${id} height`),
    },
  };
}

function overlaps(a: GridPos, b: GridPos) {
  return a.col < b.col + b.w && b.col < a.col + a.w && a.row < b.row + b.h && b.row < a.row + a.h;
}

export function parseSurfaceManifest(value: unknown): SurfaceDecl {
  if (!isObject(value)) throw new Error('The manifest must be a JSON object.');
  const id = text(value.id, 'Surface id');
  const kind = text(value.kind, 'Surface kind');
  if (!isObject(value.grid)) throw new Error('Declare a grid with cols and rows.');
  const cols = dimension(value.grid.cols, 'grid.cols');
  const rows = dimension(value.grid.rows, 'grid.rows');
  if (!Array.isArray(value.controls) || !value.controls.length || value.controls.length > 512)
    throw new Error('Declare 1 to 512 controls.');
  const controls: ControlDecl[] = [];
  for (const [index, raw] of value.controls.entries()) {
    const next = control(raw, index);
    const { col, row, w, h } = next.at;
    if (col + w > cols || row + h > rows) throw new Error(`${next.id} extends outside the grid.`);
    for (const other of controls) {
      if (next.id === other.id) throw new Error(`Duplicate control id: ${next.id}.`);
      if (overlaps(next.at, other.at)) throw new Error(`${next.id} and ${other.id} overlap.`);
    }
    controls.push(next);
  }
  return { id, kind, grid: { cols, rows }, controls, display: display(value.display) };
}

export function readManifest(source: string) {
  try {
    return { manifest: parseSurfaceManifest(JSON.parse(source)) };
  } catch (error) {
    if (error instanceof SyntaxError) return { error: `Invalid JSON: ${error.message}` };
    return { error: error instanceof Error ? error.message : 'Invalid manifest.' };
  }
}
