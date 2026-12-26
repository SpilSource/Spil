import { fireEvent, render, screen, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { Condition, StateKeyDecl } from '$lib/gen';
import ConditionBuilder from './ConditionBuilder.svelte';

const catalog: StateKeyDecl[] = [
  { key: 'mock.mic', ty: { type: 'bool' }, title: 'Mic' },
  { key: 'ha.sensor.co2', ty: { type: 'number', unit: 'ppm', min: 0 } },
  { key: 'pc.os', ty: { type: 'enum', values: ['linux', 'windows'] } },
  { key: 'pc.focused_app', ty: { type: 'string' } },
  { key: 'ha.light', ty: { type: 'entity', domain: 'light' } },
];

function open(value?: Condition, keys = catalog) {
  const change = vi.fn((next: Condition | undefined) => {
    void view.rerender({ value: next });
  });
  const view = render(ConditionBuilder, { value, keys, change });
  return change;
}

const click = (name: string) => userEvent.click(screen.getByRole('button', { name }));
const select = (name: string, value: string) =>
  userEvent.selectOptions(screen.getByLabelText(name), value);

it('creates and clears an optional rule using only qualified catalog keys and typed operators', async () => {
  const change = open();
  expect(screen.queryByRole('button', { name: 'Add condition' })).toBeEnabled();
  await click('Add condition');
  expect(change).toHaveBeenLastCalledWith({ state: 'mock.mic', eq: true });
  expect(screen.getByRole('combobox', { name: 'State key' })).toHaveValue('mock.mic');
  expect(screen.queryByRole('textbox')).toBeNull();
  expect(screen.queryByRole('option', { name: 'Greater than' })).toBeNull();
  await select('Operator', 'ne');
  await select('Value', 'false');
  expect(change).toHaveBeenLastCalledWith({ state: 'mock.mic', ne: false });
  await select('State key', 'pc.os');
  await select('Value', 'windows');
  expect(change).toHaveBeenLastCalledWith({ state: 'pc.os', eq: 'windows' });
  await select('Operator', 'exists');
  await select('Value', 'false');
  expect(change).toHaveBeenLastCalledWith({ state: 'pc.os', exists: false });
  await click('Remove condition');
  expect(change).toHaveBeenLastCalledWith(undefined);
});

it('keeps numeric comparisons and list members numeric, including fractions', async () => {
  const change = open({ state: 'ha.sensor.co2', eq: 10 });
  expect(screen.queryByRole('spinbutton', { name: 'Value' })).toHaveValue(10);
  for (const op of ['gt', 'lt', 'gte', 'lte']) {
    await select('Operator', op);
    expect(change).toHaveBeenLastCalledWith({ state: 'ha.sensor.co2', [op]: 10 });
  }
  await select('Operator', 'in');
  await click('Add value');
  await fireEvent.input(screen.getByLabelText('Value 2'), { target: { value: '12.5' } });
  expect(change).toHaveBeenLastCalledWith({ state: 'ha.sensor.co2', in: [10, 12.5] });
  await click('Remove value 1');
  expect(change).toHaveBeenLastCalledWith({ state: 'ha.sensor.co2', in: [12.5] });
});

it('wraps and edits nested groups without replacing siblings or mutating the input', async () => {
  const first = { state: 'pc.focused_app', eq: 'cs2' };
  const change = open(first);
  expect(screen.queryByLabelText('Value')).toHaveValue('cs2');
  await click('Group');
  await click('Add condition');
  const second = within(screen.getByRole('group', { name: 'Condition 2' }));
  await userEvent.click(second.getByRole('button', { name: 'Group' }));
  await userEvent.selectOptions(second.getByLabelText('Match'), 'any');
  await userEvent.click(second.getByRole('button', { name: 'Negate' }));
  await userEvent.selectOptions(second.getByLabelText('State key'), 'ha.light');
  await userEvent.type(second.getByLabelText('Value'), 'light.study');
  expect(change).toHaveBeenLastCalledWith({
    all: [first, { any: [{ not: { state: 'ha.light', eq: 'light.study' } }] }],
  });
  expect(first).toEqual({ state: 'pc.focused_app', eq: 'cs2' });
});

it('does not silently replace an unavailable key or allow typing a substitute', async () => {
  const change = open({ state: 'offline.os', eq: 'windows' });
  expect(screen.queryByLabelText('State key')).toHaveValue('offline.os');
  expect(screen.queryByRole('textbox')).toBeNull();
  expect(change).not.toHaveBeenCalled();
  await select('State key', 'mock.mic');
  expect(change).toHaveBeenLastCalledWith({ state: 'mock.mic', eq: true });
});

it('disables adding a condition when there is no catalog', () => {
  open(undefined, []);
  expect(screen.queryByRole('button', { name: 'Add condition' })).toBeDisabled();
});

it('distinguishes authored nulls from false and replaces only the selected list member', async () => {
  const change = open({ state: 'mock.mic', in: [null, false] });
  expect(screen.queryByText('null')).toBeInTheDocument();
  expect(screen.getByLabelText('Value 2')).toHaveValue('false');
  expect(change).not.toHaveBeenCalled();
  await click('Replace value 1');
  expect(change).toHaveBeenLastCalledWith({ state: 'mock.mic', in: [true, false] });
});
