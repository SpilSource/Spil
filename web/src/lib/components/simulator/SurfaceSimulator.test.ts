import { fireEvent, render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { beforeEach, expect, it, vi } from 'vitest';
import { connectSimulator } from '$lib/api/simulator';
import type { ControlContent, DisplayTier, InputEvent } from '$lib/gen';
import SurfaceSimulator from './SurfaceSimulator.svelte';

vi.mock('$lib/api/simulator', () => ({ connectSimulator: vi.fn() }));
const connect = vi.mocked(connectSimulator);
const input = vi.fn<(event: InputEvent) => void>();
const close = vi.fn<() => void>();
const button = (name: string) => screen.getByRole('button', { name });
const editor = () => screen.getByRole('textbox', { name: /manifest/i });
const edit = (value: string) => fireEvent.input(editor(), { target: { value } });
const pad = { id: 'key', kind: 'button', at: { col: 0, row: 0, w: 2 } };
const manifest = {
  id: 'desk',
  kind: 'simulator',
  grid: { cols: 2, rows: 1 },
  controls: [pad],
  display: { type: 'rich' },
};

beforeEach(() => {
  vi.clearAllMocks();
  connect.mockReturnValue({ input, close });
});

async function open(display: DisplayTier) {
  const view = render(SurfaceSimulator);
  await edit(JSON.stringify({ ...manifest, display }));
  await userEvent.click(button('Connect'));
  const publish = connect.mock.lastCall?.[1];
  if (!publish) throw new Error('No connection');
  const show = async (content: ControlContent) => {
    publish('online', [{ control: 'key', content }]);
    await tick();
  };
  return { ...view, publish, show };
}

it('blocks invalid JSON and invalid declarations before opening a session, then restores the example', async () => {
  render(SurfaceSimulator);
  expect(screen.queryByRole('textbox', { name: /manifest/i })).toBeInTheDocument();
  await edit('{');
  expect(screen.getByRole('alert')).toHaveTextContent(/JSON/i);
  expect(button('Connect')).toBeDisabled();
  const cases: [unknown, RegExp][] = [
    [{ id: '' }, /id/i],
    [{ grid: { cols: 0, rows: 1 } }, /cols/i],
    [{ display: { type: 'bitmap', w: 0, h: 72 } }, /bitmap/i],
    [{ display: { type: 'text' } }, /display/i],
    [{ controls: [] }, /controls/i],
    [{ controls: [{ ...pad, kind: 'invalid' }] }, /kind/i],
    [{ controls: [{ ...pad, at: { col: 0.1, row: 0 } }] }, /col/i],
    [{ controls: [{ ...pad, at: { col: 0, row: 1 } }] }, /outside/i],
    [{ controls: [pad, pad] }, /duplicate/i],
    [{ controls: [pad, { ...pad, id: 'tap', at: { col: 1, row: 0 } }] }, /overlap/i],
  ];
  for (const [invalid, error] of cases) {
    await edit(JSON.stringify(Object.assign({}, manifest, invalid)));
    expect(screen.getByRole('alert')).toHaveTextContent(error);
    expect(button('Connect')).toBeDisabled();
  }
  expect(connect).not.toHaveBeenCalled();
  await userEvent.click(button('Load example'));
  expect(screen.queryByRole('alert')).toBeNull();
  expect(button('Connect')).toBeEnabled();
});

it('uses the manifest grid and forwards one down/up pair per press, including cancellation and keyboard holds', async () => {
  const { show, publish, unmount } = await open({ type: 'rich' });
  expect(connect.mock.lastCall?.[0]).toEqual({
    ...manifest,
    controls: [{ ...pad, at: { ...pad.at, h: 1 } }],
  });
  expect(editor()).toHaveAttribute('readonly');
  expect(button('key')).toBeDisabled();
  expect(screen.getByRole('status')).toHaveTextContent(/connecting/i);
  const rich = {
    type: 'rich',
    label: 'Live',
    active: true,
    available: true,
    tone: 'danger',
    activity: 'pending',
  } satisfies ControlContent;
  await show(rich);
  const key = button('Live');
  expect(key).toHaveAttribute('aria-pressed', 'true');
  expect(key).toHaveAttribute('aria-busy', 'true');
  expect(key).toHaveTextContent(/pending/i);
  const down = { surface: 'desk', control: 'key', event: { type: 'down' } };
  const up = { ...down, event: { type: 'up' } };
  await fireEvent.pointerDown(key, { pointerId: 7, pointerType: 'touch', button: 0 });
  expect(input.mock.calls).toEqual([[down]]);
  await fireEvent.pointerUp(key, { pointerId: 8 });
  await fireEvent.pointerCancel(key, { pointerId: 7 });
  await fireEvent.lostPointerCapture(key, { pointerId: 7 });
  expect(input.mock.calls).toEqual([[down], [up]]);
  input.mockClear();
  await userEvent.click(key);
  await userEvent.keyboard('[Space>3/]');
  expect(input.mock.calls).toEqual([[down], [up], [down], [up]]);
  await show({ ...rich, available: false });
  expect(key).toBeDisabled();
  await show({ type: 'clear' });
  expect(screen.queryByText('Live')).toBeNull();
  publish('offline', []);
  await tick();
  expect(button('key')).toBeDisabled();
  await userEvent.click(button('Disconnect'));
  expect(close).toHaveBeenCalledOnce();
  await show(rich);
  expect(screen.queryByText('Live')).toBeNull();
  expect(editor()).not.toHaveAttribute('readonly');
  await userEvent.click(button('Connect'));
  unmount();
  expect(close).toHaveBeenCalledTimes(2);
});

it('sends signed encoder turns and normalized fader and touch positions without a display', async () => {
  render(SurfaceSimulator);
  const controls = ['encoder', 'fader', 'touch'].map((kind, col) => ({
    id: kind,
    kind,
    at: { col, row: 0 },
  }));
  await edit(
    JSON.stringify({
      ...manifest,
      grid: { cols: 3, rows: 1 },
      display: { type: 'none' },
      controls,
    }),
  );
  await userEvent.click(button('Connect'));
  connect.mock.lastCall?.[1]('online', []);
  await tick();
  await userEvent.click(button('Decrease encoder'));
  await userEvent.click(button('Increase encoder'));
  await fireEvent.input(screen.getByRole('slider', { name: 'fader' }), {
    target: { value: '0.75' },
  });
  await fireEvent.input(screen.getByRole('slider', { name: 'touch' }), { target: { value: '1' } });
  expect(input.mock.calls.map(([event]) => event)).toEqual([
    { surface: 'desk', control: 'encoder', event: { type: 'turn', delta: -1 } },
    { surface: 'desk', control: 'encoder', event: { type: 'turn', delta: 1 } },
    { surface: 'desk', control: 'fader', event: { type: 'value', v: 0.75 } },
    { surface: 'desk', control: 'touch', event: { type: 'value', v: 1 } },
  ]);
});

it('distinguishes a lit LED, an unlit LED and a cleared display', async () => {
  const { show } = await open({ type: 'led' });
  await show({ type: 'led', on: true });
  expect(screen.getByLabelText('LED on')).toBeInTheDocument();
  await show({ type: 'led', on: false });
  expect(screen.getByLabelText('LED off')).toBeInTheDocument();
  await show({ type: 'clear' });
  expect(screen.queryByLabelText('LED off')).toBeNull();
});

it('lights the RGB indicator with the hub colour', async () => {
  const { show } = await open({ type: 'rgb_led' });
  await show({ type: 'rgb_led', rgb: [13, 30, 45] });
  expect(screen.getByLabelText('RGB 13, 30, 45')).toHaveStyle({
    backgroundColor: 'rgb(13, 30, 45)',
  });
});

it('renders a bitmap at the declared dimensions from a local content hash', async () => {
  const { show } = await open({ type: 'bitmap', w: 72, h: 48 });
  const hex = 'af'.repeat(32);
  await show({ type: 'bitmap', asset: `sha256:${hex}` });
  const bitmap = screen.getByRole('img');
  expect(bitmap).toHaveAttribute('src', `/assets/sha256/${hex}`);
  expect(bitmap).toHaveAttribute('width', '72');
  expect(bitmap).toHaveAttribute('height', '48');
  await show({ type: 'bitmap', asset: 'https://other.invalid/image.png' });
  expect(screen.queryByRole('img')).toBeNull();
});
