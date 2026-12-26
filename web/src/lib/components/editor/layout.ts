import type { Button, GridSize, Icon, Page } from '$lib/gen';

// An index identifies one placement even when the same button appears twice.
export interface Selection {
  id: string;
  index?: number;
}

export function gridSize(page: Page): GridSize {
  if (page.grid) return page.grid;
  const size = { cols: 4, rows: 3 };
  for (const { at } of page.placements ?? []) {
    size.cols = Math.max(size.cols, at.col + 1);
    size.rows = Math.max(size.rows, at.row + 1);
  }
  return size;
}

export function caption({ id, label }: Button) {
  if (!Array.isArray(label)) return label ?? id;
  return label.map((part) => (typeof part === 'string' ? part : `{${part.state}}`)).join('') || id;
}

export function iconHash(icon: Icon | undefined) {
  if (typeof icon === 'string') return icon.startsWith('sha256:') ? icon : undefined;
  return icon && 'asset' in icon ? icon.asset : undefined;
}

export function invalidHash(icon: Icon | undefined) {
  const hash = iconHash(icon);
  return hash !== undefined && !/^sha256:[a-f0-9]{64}$/.test(hash);
}
