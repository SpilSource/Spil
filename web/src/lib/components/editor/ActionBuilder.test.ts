import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it, vi } from 'vitest';
import type { ActionDecl, ActionStep, AudioBoard } from '$lib/gen';
import ActionBuilder from './ActionBuilder.svelte';

const mix: ActionDecl = {
  id: 'mix',
  title: 'Mix channels',
  side_effect: 'local',
  params_schema: {
    type: 'object',
    required: ['name', 'level', 'muted', 'count'],
    properties: {
      name: { type: 'string', minLength: 1, maxLength: 16 },
      level: { type: 'number', minimum: 0, maximum: 1, default: 0.5 },
      count: { type: 'integer', minimum: 1 },
      muted: { type: 'boolean' },
      mode: { type: 'string', enum: ['a', 'b'] },
    },
  },
};
const play: ActionDecl = {
  id: 'audio.play',
  title: 'Play sound',
  side_effect: 'local',
  params_schema: {
    type: 'object',
    required: ['sound'],
    properties: {
      sound: { $ref: '#/$defs/Sound' },
      route: { $ref: '#/$defs/Route', default: 'both' },
    },
    $defs: {
      Sound: { type: 'object', properties: { asset: { type: 'string' } } },
      Route: { type: 'string', enum: ['both', 'monitor', 'mic'] },
    },
  },
};
const chord: ActionDecl = {
  id: 'input.chord',
  title: 'Press key chord',
  side_effect: 'input',
  params_schema: {
    type: 'object',
    required: ['chord'],
    properties: {
      chord: {
        type: 'object',
        required: ['modifiers', 'key'],
        properties: {
          modifiers: {
            type: 'array',
            uniqueItems: true,
            items: { type: 'string', enum: ['ctrl', 'alt'] },
          },
          key: {
            type: 'object',
            minProperties: 1,
            maxProperties: 1,
            properties: {
              char: { type: 'string', maxLength: 1 },
              named: {
                oneOf: [
                  { type: 'string', enum: ['enter', 'tab'] },
                  {
                    type: 'object',
                    required: ['function'],
                    properties: { function: { type: 'integer', minimum: 1, maximum: 24 } },
                  },
                ],
              },
            },
          },
        },
      },
    },
  },
};
const actions = {
  mock: [mix, { ...mix, id: 'toggle', title: 'Toggle', params_schema: {} }],
  pc: [play, chord],
};
const sound = `sha256:${'a'.repeat(64)}`;
const board: AudioBoard = {
  machine: null,
  os: null,
  monitor: false,
  mic: false,
  settings: { monitor: 1, mic: 1, duck: false },
  pads: [{ id: 'bell', label: 'Bell', sound, route: 'both', monitor: 1, mic: 1, icon: null }],
};
const request = vi.fn<typeof fetch>();
afterEach(() => {
  vi.unstubAllGlobals();
  request.mockReset();
});

function open(value: ActionStep[] = []) {
  vi.stubGlobal('fetch', request);
  const change = vi.fn((next: ActionStep[]) => {
    void view.rerender({ value: next });
  });
  const view = render(ActionBuilder, { value, actions, pages: ['main', 'games'], change });
  return change;
}

const button = (name: string) => screen.getByRole('button', { name });
const select = (name: string, value: string) =>
  userEvent.selectOptions(screen.getByLabelText(name), value);
const input = (name: string, value: string) =>
  fireEvent.input(screen.getByLabelText(name), { target: { value } });
async function add(kind: string) {
  await select('New step', kind);
  await userEvent.click(button('Add step'));
}

it('edits open JSON objects structurally without applying broken intermediate values', async () => {
  const change = vi.fn();
  const send: ActionDecl = {
    id: 'send',
    title: 'Send',
    side_effect: 'network',
    params_schema: {
      type: 'object',
      properties: { headers: { type: 'object', additionalProperties: true }, body: {} },
    },
  };
  render(ActionBuilder, {
    value: [{ connector: 'bell', action: 'send' }],
    actions: { bell: [send] },
    pages: [],
    change,
  });
  await input('Headers (JSON)', '{');
  expect(screen.getByRole('alert')).toHaveTextContent('JSON');
  expect(change).not.toHaveBeenCalled();
  await input('Headers (JSON)', '{"X-Key":{"secret":"door"}}');
  expect(change).toHaveBeenLastCalledWith([
    { connector: 'bell', action: 'send', params: { headers: { 'X-Key': { secret: 'door' } } } },
  ]);
  await input('Body (JSON)', '{"light":false}');
  expect(change).toHaveBeenLastCalledWith([
    { connector: 'bell', action: 'send', params: { body: { light: false } } },
  ]);
});

it('adds, moves and removes ordered steps with numeric delays and page choices', async () => {
  const initial: ActionStep[] = ['home'];
  const change = open(initial);
  expect(screen.queryByRole('button', { name: 'Move step 1 up' })).toBeDisabled();
  await add('delay');
  await input('Delay (ms)', '450');
  await add('navigate');
  await select('Page', 'games');
  await add('back');
  await add('home');
  await userEvent.click(button('Move step 3 up'));
  expect(change).toHaveBeenLastCalledWith([
    'home',
    { navigate: 'games' },
    { delay_ms: 450 },
    'back',
    'home',
  ]);
  await userEvent.click(button('Move step 3 down'));
  await userEvent.click(button('Remove step 1'));
  expect(change).toHaveBeenLastCalledWith([
    { navigate: 'games' },
    'back',
    { delay_ms: 450 },
    'home',
  ]);
  expect(initial).toEqual(['home']);
});

it('renders typed parameters and resets them when changing the action', async () => {
  const change = open();
  expect(screen.queryByLabelText('New step')).toHaveValue('invoke');
  await add('invoke');
  expect(screen.getByLabelText('Level')).toHaveValue(0.5);
  expect(screen.getByLabelText('Level')).toHaveAttribute('max', '1');
  expect(screen.getByLabelText('Name')).toHaveAttribute('maxlength', '16');
  expect(screen.getByLabelText('Count')).toHaveAttribute('step', '1');
  await input('Name', 'mic');
  await input('Level', '0.75');
  await input('Count', '2');
  await userEvent.click(screen.getByLabelText('Muted'));
  await select('Mode', 'b');
  expect(change).toHaveBeenLastCalledWith([
    {
      connector: 'mock',
      action: 'mix',
      params: { name: 'mic', level: 0.75, count: 2, muted: true, mode: 'b' },
    },
  ]);
  await select('Action', 'toggle');
  expect(change).toHaveBeenLastCalledWith([{ connector: 'mock', action: 'toggle' }]);
  expect(screen.queryByLabelText('Level')).toBeNull();
  expect(request).not.toHaveBeenCalled();
});

it('edits nested key chords, including unique modifiers and named function keys', async () => {
  const change = open([{ connector: 'pc', action: 'input.chord' }]);
  expect(screen.queryByLabelText('ctrl')).toBeInTheDocument();
  await userEvent.click(screen.getByLabelText('ctrl'));
  await select('Key', 'named');
  await select('Named type', 'object');
  await input('Function', '12');
  expect(change).toHaveBeenLastCalledWith([
    {
      connector: 'pc',
      action: 'input.chord',
      params: { chord: { modifiers: ['ctrl'], key: { named: { function: 12 } } } },
    },
  ]);
});

it('keeps authored sounds while editing a referenced route and replaces them with validated hashes', async () => {
  const path = { path: 'assets/gong.wav' };
  const step = { connector: 'pc', action: 'audio.play', params: { sound: path, route: 'both' } };
  request.mockResolvedValueOnce(Response.json(board));
  const change = open([step]);
  expect(screen.queryByLabelText('Route')).toHaveValue('both');
  await select('Route', 'mic');
  expect(change).toHaveBeenLastCalledWith([{ ...step, params: { sound: path, route: 'mic' } }]);
  await screen.findByRole('option', { name: 'Bell' });
  await select('Sound', sound);
  expect(change).toHaveBeenLastCalledWith([
    { ...step, params: { sound: { asset: sound }, route: 'mic' } },
  ]);
  const file = new File(['sound bytes'], 'chime.wav', { type: 'audio/wav' });
  const uploaded = `sha256:${'b'.repeat(64)}`;
  request
    .mockResolvedValueOnce(Response.json('bad hash'))
    .mockResolvedValueOnce(Response.json(uploaded));
  await userEvent.upload(screen.getByLabelText('Sound file'), file);
  expect(await screen.findByRole('alert')).toHaveTextContent(/upload/i);
  expect(change).toHaveBeenCalledTimes(2);
  await userEvent.upload(screen.getByLabelText('Sound file'), file);
  await waitFor(() => {
    expect(change).toHaveBeenLastCalledWith([
      { ...step, params: { sound: { asset: uploaded }, route: 'mic' } },
    ]);
  });
  expect(request.mock.calls.at(-1)?.[0]).toBe('/api/assets/sound');
  expect(request.mock.calls.at(-1)?.[1]?.body).toBe(file);
});

it('ignores a late upload after changing connector', async () => {
  let finish!: (response: Response) => void;
  const pending = new Promise<Response>((resolve) => {
    finish = resolve;
  });
  request.mockResolvedValueOnce(Response.json(board)).mockReturnValueOnce(pending);
  const change = open([{ connector: 'pc', action: 'audio.play' }]);
  expect(screen.queryByLabelText('Sound file')).toBeInTheDocument();
  await userEvent.upload(screen.getByLabelText('Sound file'), new File(['x'], 'sound.wav'));
  await select('Connector', 'mock');
  finish(Response.json(sound));
  await pending;
  await userEvent.click(screen.getByLabelText('Muted'));
  expect(change).toHaveBeenCalledTimes(2);
  expect(change).toHaveBeenLastCalledWith([
    expect.objectContaining({ connector: 'mock', action: 'mix' }),
  ]);
});

it('preserves missing catalog entries and prevents adding unavailable steps', async () => {
  const change = vi.fn();
  render(ActionBuilder, {
    value: [
      { connector: 'offline', action: 'scene.set', params: { id: 'live' } },
      { navigate: 'old' },
      { delay_ms: 100 },
    ],
    actions: { empty: [] },
    pages: [],
    change,
  });
  expect(screen.queryByLabelText('Connector')).toHaveValue('offline');
  expect(screen.getByLabelText('Action')).toHaveValue('scene.set');
  expect(screen.getByLabelText('Page')).toHaveValue('old');
  expect(screen.getByRole('option', { name: 'Invoke' })).toBeDisabled();
  expect(screen.getByRole('option', { name: 'Navigate' })).toBeDisabled();
  expect(change).not.toHaveBeenCalled();
  await input('Delay (ms)', '-50');
  await input('Delay (ms)', '1.25');
  expect(change).not.toHaveBeenCalled();
  await fireEvent.blur(screen.getByLabelText('Delay (ms)'));
  expect(screen.getByLabelText('Delay (ms)')).toHaveValue(100);
});

it('keeps out-of-range and fractional integer drafts out of the action', async () => {
  const change = open([{ connector: 'mock', action: 'mix', params: { level: 0.75, count: 2 } }]);
  await input('Level', '1.5');
  await input('Count', '2.5');
  expect(change).not.toHaveBeenCalled();
  await fireEvent.blur(screen.getByLabelText('Level'));
  await fireEvent.blur(screen.getByLabelText('Count'));
  expect(screen.getByLabelText('Level')).toHaveValue(0.75);
  expect(screen.getByLabelText('Count')).toHaveValue(2);
});
