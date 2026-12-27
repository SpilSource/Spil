import { render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { ActionDecl, StateKeyDecl, Variant } from '$lib/gen';
import VariantEditor from './VariantEditor.svelte';

const keys: StateKeyDecl[] = [{ key: 'pc.os', ty: { type: 'enum', values: ['linux', 'windows'] } }];
const actions: Record<string, ActionDecl[]> = {
  pc: [{ id: 'pause', title: 'Pause', params_schema: {}, side_effect: 'local' }],
};

function open(value: Variant[]) {
  const change = vi.fn((next: Variant[]) => {
    void view.rerender({ value: next });
  });
  const view = render(VariantEditor, { value, keys, actions, pages: ['main', 'tools'], change });
  return change;
}

const click = (name: string) => userEvent.click(screen.getByRole('button', { name }));
const select = (name: string, value: string) =>
  userEvent.selectOptions(screen.getByLabelText(name), value);

it('builds a typed OS condition and replacement connector and navigation steps', async () => {
  const change = open([]);
  expect(screen.queryByRole('button', { name: 'Add variant' })).toBeEnabled();
  await click('Add variant');
  await click('Add condition');
  await select('Value', 'windows');
  await click('Add step');
  await select('New step', 'navigate');
  await click('Add step');
  await select('Page', 'tools');
  const steps = [{ connector: 'pc', action: 'pause' }, { navigate: 'tools' }];
  expect(change).toHaveBeenLastCalledWith([
    { when: { state: 'pc.os', eq: 'windows' }, actions: steps },
  ]);
  await click('Remove condition');
  expect(change).toHaveBeenLastCalledWith([{ when: { any: [] }, actions: steps }]);
  await click('Delete variant 1');
  expect(change).toHaveBeenLastCalledWith([]);
});

it('changes precedence and preserves sibling actions and future fields through edits', async () => {
  const first: Variant = { when: { state: 'offline.os', eq: 'linux' }, actions: ['back'] };
  const second = {
    when: { state: 'pc.os', eq: 'windows' },
    actions: [{ delay_ms: 50 }],
    future: 7,
  };
  const change = open([first, second]);
  expect(screen.queryByRole('button', { name: 'Move variant 2 up' })).toBeEnabled();
  await click('Move variant 2 up');
  expect(change).toHaveBeenLastCalledWith([second, first]);
  const editor = within(screen.getByRole('group', { name: 'Variant 1' }));
  await userEvent.click(editor.getByRole('button', { name: 'Negate' }));
  await userEvent.click(editor.getByRole('button', { name: 'Remove step 1' }));
  expect(change).toHaveBeenLastCalledWith([
    { when: { not: second.when }, actions: [], future: 7 },
    first,
  ]);
  expect(second.actions).toEqual([{ delay_ms: 50 }]);
});
