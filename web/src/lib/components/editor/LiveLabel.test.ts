import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { Label, StateKeyDecl } from '$lib/gen';
import LiveLabel from './LiveLabel.svelte';

const catalog: StateKeyDecl[] = [
  { key: 'mock.mic', ty: { type: 'bool' }, title: 'Mic' },
  { key: 'ha.sensor.co2', ty: { type: 'number', unit: 'ppm' } },
];

function open(value?: Label, keys = catalog) {
  const change = vi.fn((next: Label | undefined) => {
    void view.rerender({ value: next });
  });
  const view = render(LiveLabel, { value, keys, change });
  return change;
}

const button = (name: string) => screen.getByRole('button', { name });
const click = (name: string) => userEvent.click(button(name));
const enter = (name: string, value: string) =>
  fireEvent.input(screen.getByLabelText(name), { target: { value } });

it('keeps plain text literal and clears the optional button label', async () => {
  const change = open('Studio');
  expect(screen.getByLabelText('Button label')).toHaveValue('Studio');
  await enter('Button label', '{state: mock.mic}');
  expect(change).toHaveBeenLastCalledWith('{state: mock.mic}');
  await enter('Button label', '');
  expect(change).toHaveBeenLastCalledWith(undefined);
});

it('interleaves literal text and catalog readouts, preserving spaces and order', async () => {
  const change = open('CO₂: ');
  await click('Add readout');
  expect(change).toHaveBeenLastCalledWith(['CO₂: ', { state: 'mock.mic' }]);
  await userEvent.selectOptions(screen.getByLabelText('Label state 2'), 'ha.sensor.co2');
  await click('Add text');
  await enter('Label text 3', ' ppm');
  await click('Add readout');
  expect(button('Move label part 1 up')).toBeDisabled();
  expect(button('Move label part 4 down')).toBeDisabled();
  await click('Move label part 4 up');
  expect(change).toHaveBeenLastCalledWith([
    'CO₂: ',
    { state: 'ha.sensor.co2' },
    { state: 'mock.mic' },
    ' ppm',
  ]);
  await click('Move label part 3 down');
  await click('Remove label part 4');
  await click('Remove label part 1');
  expect(change).toHaveBeenLastCalledWith([{ state: 'ha.sensor.co2' }, ' ppm']);
  await click('Remove label part 1');
  expect(change).toHaveBeenLastCalledWith(' ppm');
  expect(screen.getByLabelText('Button label')).toHaveValue(' ppm');
});

it('adds a standalone readout without an empty prefix and removes the last part', async () => {
  const change = open();
  await click('Add readout');
  expect(change).toHaveBeenLastCalledWith([{ state: 'mock.mic' }]);
  expect(screen.queryByRole('textbox')).toBeNull();
  await click('Remove label part 1');
  expect(change).toHaveBeenLastCalledWith(undefined);
  expect(screen.getByLabelText('Button label')).toHaveValue('');
});

it('preserves an unavailable key through edits until a replacement is picked', async () => {
  const initial = [{ state: 'offline.sensor' }, ' units'];
  const change = open(initial);
  expect(screen.getByLabelText('Label state 1')).toHaveValue('offline.sensor');
  expect(screen.getByRole('option', { name: 'offline.sensor · unavailable' })).toBeDisabled();
  expect(change).not.toHaveBeenCalled();
  await enter('Label text 2', ' ppm');
  expect(change).toHaveBeenLastCalledWith([{ state: 'offline.sensor' }, ' ppm']);
  await userEvent.selectOptions(screen.getByLabelText('Label state 1'), 'ha.sensor.co2');
  expect(change).toHaveBeenLastCalledWith([{ state: 'ha.sensor.co2' }, ' ppm']);
  expect(initial).toEqual([{ state: 'offline.sensor' }, ' units']);
});

it('allows editing text but disables new readouts without a catalog', async () => {
  const change = open([{ state: 'offline.sensor' }], []);
  expect(button('Add readout')).toBeDisabled();
  await click('Add text');
  await enter('Label text 2', ' units');
  expect(change).toHaveBeenLastCalledWith([{ state: 'offline.sensor' }, ' units']);
});
