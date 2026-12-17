import { render, screen } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { connectDeck, type DeckView } from '$lib/api/deck';
import type { ControlRender, RichButton } from '$lib/gen';
import App from './App.svelte';

vi.mock('$lib/api/deck', () => ({ connectDeck: vi.fn() }));

const connection = { press: vi.fn(), retry: vi.fn(), close: vi.fn() };
let publish: (view: DeckView) => void;

beforeEach(() => {
  vi.mocked(connectDeck).mockImplementation((receive) => {
    publish = receive;
    return connection;
  });
});

afterEach(() => {
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

function key(changes: Partial<RichButton> = {}, control = 'aux-1'): ControlRender {
  return {
    control,
    content: {
      type: 'rich',
      label: 'Guest mic',
      icon: 'mic',
      active: false,
      available: true,
      tone: 'neutral',
      activity: 'idle',
      ...changes,
    },
  };
}

async function update(controls: ControlRender[], status: DeckView['status'] = 'online') {
  expect(connectDeck).toHaveBeenCalledOnce();
  publish({ status, controls });
  await tick();
}

it('identifies the simulated Studio deck, announces connection state and closes on unmount', async () => {
  const { unmount } = render(App);
  expect(screen.getByText('Spil')).toBeVisible();
  expect(screen.getByRole('heading', { name: 'Studio' })).toBeVisible();
  expect(screen.getByText(/demo/i)).toBeVisible();
  const status = screen.getByRole('status');
  expect(status).toHaveTextContent(/connecting/i);
  expect(screen.queryByRole('button')).not.toBeInTheDocument();
  await update([key()]);
  expect(status).toHaveTextContent(/connected/i);
  unmount();
  expect(connection.close).toHaveBeenCalledOnce();
});

it('announces machine availability separately from the PC deck hub connection', async () => {
  render(App);
  const controls = [key({ label: 'Play', icon: 'play', available: false })];
  publish({ status: 'online', controls, pc: null });
  await tick();
  expect(screen.getByRole('heading', { name: 'PC' })).toBeVisible();
  expect(document.title).toBe('PC · Spil');
  expect(screen.queryByText(/demo/i)).not.toBeInTheDocument();
  const machine = screen.getByRole('status', { name: 'Machine' });
  expect(machine).toHaveTextContent('Machine offline');
  expect(screen.getByRole('status', { name: 'Hub' })).toHaveTextContent(/connected/i);
  expect(screen.getByRole('button', { name: 'Play' })).toBeDisabled();
  publish({ status: 'online', controls, pc: { machine: 'desk-linux', os: 'linux' } });
  await tick();
  expect(machine).toHaveTextContent('desk-linux · linux');
  expect(screen.getByRole('button', { name: 'Play' })).toBeDisabled();
  publish({ status: 'offline', controls, pc: null });
  await tick();
  expect(machine).toHaveTextContent('Machine offline');
  expect(screen.queryByText(/desk-linux|studio/i)).not.toBeInTheDocument();
  expect(screen.getByRole('status', { name: 'Hub' })).toHaveTextContent(/offline/i);
});

it('renders hub order, labels and pressed states and removes cleared keys', async () => {
  render(App);
  const light = key({ label: 'Back light', icon: 'sun', active: true, tone: 'warning' }, 'light');
  await update([light, key()]);
  const buttons = screen.getAllByRole('button');
  expect(buttons).toHaveLength(2);
  expect(buttons[0]).toHaveAccessibleName('Back light');
  expect(buttons[0]).toHaveAttribute('aria-pressed', 'true');
  expect(buttons[1]).toHaveAccessibleName('Guest mic');
  expect(buttons[1]).toHaveAttribute('aria-pressed', 'false');
  await update([{ control: 'light', content: { type: 'clear' } }, key({ label: 'Host mic' })]);
  expect(screen.getByRole('button')).toHaveAccessibleName('Host mic');
});

it('draws a distinct decorative glyph for each Studio and PC icon supplied by the hub', async () => {
  const icons = [
    'mic',
    'camera',
    'monitor',
    'record',
    'sun',
    'lamp',
    'moon',
    'music',
    'radio',
    'chat',
    'headphones',
    'coffee',
    'play',
    'skip-back',
    'skip-forward',
    'stop',
    'volume-down',
    'volume-up',
    'mute',
    'focus',
    'terminal',
    'keyboard',
    'text',
    'sliders',
    'fallback',
  ];
  const { container } = render(App);
  await update(icons.map((icon) => key({ icon }, icon)));
  const drawings = container.querySelectorAll('button svg[aria-hidden="true"]');
  expect(drawings).toHaveLength(icons.length);
  expect(new Set(Array.from(drawings, (svg) => svg.innerHTML)).size).toBe(icons.length);
});

it('sends one press per pointer or keyboard activation, without guessing the next state', async () => {
  const user = userEvent.setup();
  render(App);
  await update([key()]);
  const mic = screen.getByRole('button', { name: 'Guest mic', pressed: false });
  await user.tab();
  expect(mic).toHaveFocus();
  await user.keyboard('{Enter}');
  expect(connection.press.mock.calls).toEqual([['aux-1']]);
  expect(mic).toHaveAttribute('aria-pressed', 'false');
  await update([key({ active: true, tone: 'positive', activity: 'done' })]);
  expect(mic).toHaveFocus();
  expect(mic).toHaveAttribute('aria-pressed', 'true');
  await user.keyboard(' ');
  await user.click(mic);
  expect(connection.press.mock.calls).toEqual([['aux-1'], ['aux-1'], ['aux-1']]);
});

it('presents activity independently of the toggle and keeps failed actions retryable', async () => {
  render(App);
  await update([key({ activity: 'pending' })]);
  const mic = screen.getByRole('button', { name: 'Guest mic', pressed: false });
  expect(mic).toHaveAttribute('aria-busy', 'true');
  expect(mic).toHaveTextContent(/pending/i);
  await update([key({ activity: 'failed' })]);
  expect(mic).toHaveAccessibleDescription(/failed/i);
  expect(mic).toHaveTextContent(/failed/i);
  await userEvent.click(mic);
  expect(connection.press).toHaveBeenCalledWith('aux-1');
  await update([key({ activity: 'done', active: true })]);
  expect(mic).toHaveTextContent(/done/i);
  expect(mic).not.toHaveAttribute('aria-busy', 'true');
  expect(mic).toHaveAccessibleName('Guest mic');
});

it('blocks unavailable and disconnected controls, then recovers via the same connection', async () => {
  render(App);
  await update([key({ available: false })]);
  const mic = screen.getByRole('button', { name: 'Guest mic' });
  expect(mic).toBeDisabled();
  expect(mic).toHaveTextContent(/unavailable/i);
  await userEvent.click(mic);
  await update([key()], 'offline');
  expect(screen.getByRole('status')).toHaveTextContent(/offline/i);
  expect(mic).toBeDisabled();
  await userEvent.click(mic);
  expect(connection.press).not.toHaveBeenCalled();
  await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
  expect(connection.retry).toHaveBeenCalledOnce();
  await update([key()]);
  expect(mic).toBeEnabled();
  expect(screen.queryByText('Retry')).not.toBeInTheDocument();
});

it('offers retry even if the first connection fails before any keys arrive', async () => {
  render(App);
  await update([], 'offline');
  await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
  expect(connection.retry).toHaveBeenCalledOnce();
});

it('renews a released screen wake lock on return and releases it on unmount', async () => {
  const release = vi.fn().mockResolvedValue(undefined);
  const lock = { released: false, release };
  const request = vi.fn().mockResolvedValue(lock);
  vi.stubGlobal('navigator', { wakeLock: { request } });
  const { unmount } = render(App);
  await tick();
  expect(request).toHaveBeenCalledWith('screen');
  lock.released = true;
  request.mockResolvedValue({ released: false, release });
  document.dispatchEvent(new Event('visibilitychange'));
  await tick();
  expect(request).toHaveBeenCalledTimes(2);
  unmount();
  expect(release).toHaveBeenCalledOnce();
  document.dispatchEvent(new Event('visibilitychange'));
  expect(request).toHaveBeenCalledTimes(2);
});
