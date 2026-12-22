import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { connectDeck } from '$lib/api/deck';
import type { AudioBoard, AudioSegment, DeviceInfo, SessionInfo, SoundPad } from '$lib/gen';
import Root from './Root.svelte';

vi.mock('$lib/api/deck', () => ({ connectDeck: vi.fn() }));

const tablet: DeviceInfo = {
  id: 'ipad',
  name: 'iPad',
  scopes: ['surface:press'],
  profiles: [],
  buttons: [],
  last_seen: 0,
  version: '',
  latency_ms: null,
  cache_bytes: null,
  revoked: false,
};
const admin: DeviceInfo = { ...tablet, scopes: ['admin', 'surface:press'] };
const session: SessionInfo = {
  device: tablet,
  secured: true,
  insecure: false,
  passkeys: false,
  fingerprint: 'ab'.repeat(32),
};
const pad: SoundPad = {
  id: 'bell',
  label: 'Bell',
  sound: `sha256:${'a'.repeat(64)}`,
  icon: `sha256:${'b'.repeat(64)}`,
  route: 'both',
  monitor: 0.6,
  mic: 0.7,
};
const board: AudioBoard = {
  machine: 'desk',
  os: 'windows',
  monitor: true,
  mic: true,
  settings: { monitor: 0.8, mic: 0.9, duck: false },
  pads: [pad],
};
const request = vi.fn<typeof fetch>();
const empty = () => new Response(null, { status: 204 });
const button = (name: string) => screen.getByRole('button', { name });
const paths = () => request.mock.calls.map(([url]) => url);

async function open(path: string, device: DeviceInfo, data: AudioBoard) {
  history.replaceState(null, '', path);
  request
    .mockResolvedValueOnce(Response.json({ ...session, device }))
    .mockResolvedValueOnce(Response.json(data));
  render(Root);
  await screen.findByRole('heading', {
    name: path.includes('admin') ? 'Audio setup' : 'Soundboard',
    level: 1,
  });
  await waitFor(() => {
    expect(button('Refresh')).toBeEnabled();
  });
}

function write(path: string) {
  const options = request.mock.calls.find(([url]) => url === `/api/${path}`)?.[1];
  expect(options?.method).toBe('POST');
  expect(new Headers(options?.headers).get('X-Spil-CSRF')).toBe('1');
  return typeof options?.body === 'string' ? (JSON.parse(options.body) as unknown) : options?.body;
}

beforeEach(() => {
  vi.stubGlobal('fetch', request);
  vi.mocked(connectDeck).mockReturnValue({ close: vi.fn(), retry: vi.fn(), press: vi.fn() });
});
afterEach(() => {
  history.replaceState(null, '', '/');
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

const livePath = '/api/audio/live/bell';
const segment = (sequence: number, digit: string): AudioSegment => ({
  sequence,
  sound: `sha256:${digit.repeat(64)}`,
});
const wavPath = (digit: string) => `/assets/sha256/${digit.repeat(64)}`;

function livePlayer() {
  const resume = vi.fn().mockResolvedValue(undefined);
  const close = vi.fn().mockResolvedValue(undefined);
  const start = vi.fn();
  const sources: EventTarget[] = [];
  vi.stubGlobal(
    'AudioContext',
    class {
      resume = resume;
      close = close;
      destination = {};
      decodeAudioData = vi.fn().mockResolvedValue({});
      createBufferSource() {
        const source = Object.assign(new EventTarget(), { connect: vi.fn(), start });
        sources.push(source);
        return source;
      }
    },
  );
  return {
    resume,
    close,
    start,
    end() {
      const source = sources.at(-1);
      if (!source) throw new Error('No live segment started');
      source.dispatchEvent(new Event('ended'));
    },
  };
}

it('joins live only on tap, follows overlapping and sliding windows and stops polling', async () => {
  const player = livePlayer();
  await open('/?deck=audio', tablet, { ...board, machine: null, monitor: false, mic: false });
  const listen = button('Listen to Bell live');
  expect(player.resume).not.toHaveBeenCalled();
  expect(paths()).toEqual(['/api/session', '/api/audio']);
  const first = [segment(4, 'c'), segment(5, 'd')];
  request
    .mockResolvedValueOnce(Response.json(first))
    .mockResolvedValueOnce(new Response('wav'))
    .mockResolvedValueOnce(Response.json(first))
    .mockResolvedValueOnce(new Response('wav'))
    .mockResolvedValueOnce(Response.json(first))
    .mockResolvedValueOnce(Response.json([segment(12, 'e'), segment(13, 'f')]))
    .mockResolvedValueOnce(new Response('wav'));
  vi.useFakeTimers();
  listen.click();
  expect(player.resume).toHaveBeenCalledOnce();
  await vi.advanceTimersByTimeAsync(0);
  expect(paths().slice(2)).toEqual([livePath, wavPath('c')]);
  expect(player.start).toHaveBeenCalledOnce();
  player.end();
  await vi.advanceTimersByTimeAsync(0);
  expect(paths().at(-1)).toBe(wavPath('d'));
  player.end();
  await vi.advanceTimersByTimeAsync(0);
  expect(player.start).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(1000);
  expect(paths().at(-1)).toBe(wavPath('e'));
  expect(player.start).toHaveBeenCalledTimes(3);
  button('Stop Bell live').click();
  expect(player.close).toHaveBeenCalledOnce();
  player.end();
  await vi.advanceTimersByTimeAsync(2000);
  expect(paths().at(-1)).toBe(wavPath('e'));
  expect(button('Listen to Bell live')).toBeEnabled();
  expect(paths()).not.toContain('/api/audio/play');
});

it('reports an idle channel and rejects invalid live hashes and sequences before downloading', async () => {
  const player = livePlayer();
  await open('/?deck=audio', tablet, board);
  for (const list of [
    [],
    [segment(1, 'b'), { sequence: 2, sound: '../../bad' }],
    [segment(0, 'a')],
    [segment(3, 'a'), segment(2, 'b')],
  ]) {
    request.mockResolvedValueOnce(Response.json(list));
    await userEvent.click(button('Listen to Bell live'));
    expect(await screen.findByRole('alert')).toHaveTextContent(/live/i);
    expect(paths().at(-1)).toBe(livePath);
  }
  expect(player.start).not.toHaveBeenCalled();
  expect(player.close).toHaveBeenCalledTimes(4);
});

it('cancels a pending live lookup on stop and ignores late responses', async () => {
  const player = livePlayer();
  await open('/?deck=audio', tablet, board);
  let finish!: (response: Response) => void;
  request.mockReturnValueOnce(
    new Promise<Response>((resolve) => {
      finish = resolve;
    }),
  );
  await userEvent.click(button('Listen to Bell live'));
  const signal = request.mock.calls.at(-1)?.[1]?.signal;
  expect(signal?.aborted).toBe(false);
  await userEvent.click(button('Stop Bell live'));
  expect(signal?.aborted).toBe(true);
  vi.useFakeTimers();
  finish(Response.json([segment(1, 'c')]));
  await vi.advanceTimersByTimeAsync(0);
  expect(player.close).toHaveBeenCalledOnce();
  expect(paths().at(-1)).toBe(livePath);
  expect(player.start).not.toHaveBeenCalled();
});

it('releases live audio on revocation and cannot advance after unmount', async () => {
  const player = livePlayer();
  await open('/?deck=audio', tablet, board);
  request
    .mockResolvedValueOnce(Response.json([segment(1, 'c')]))
    .mockResolvedValueOnce(new Response('wav'))
    .mockResolvedValueOnce(new Response(null, { status: 401 }));
  await userEvent.click(button('Listen to Bell live'));
  expect(player.start).toHaveBeenCalledOnce();
  document.dispatchEvent(new Event('visibilitychange'));
  await screen.findByLabelText('Password');
  expect(player.close).toHaveBeenCalledOnce();
  player.end();
  expect(paths().at(-1)).toBe('/api/refresh');
});

it('skips an evicted segment and releases the output when the publisher stops', async () => {
  const player = livePlayer();
  await open('/?deck=audio', tablet, board);
  request
    .mockResolvedValueOnce(Response.json([segment(2, 'c')]))
    .mockResolvedValueOnce(new Response(null, { status: 404 }))
    .mockResolvedValueOnce(Response.json([segment(3, 'd'), segment(4, 'e')]))
    .mockResolvedValueOnce(new Response('wav'))
    .mockResolvedValueOnce(Response.json([]));
  await userEvent.click(button('Listen to Bell live'));
  expect(paths().at(-1)).toBe(wavPath('d'));
  expect(player.start).toHaveBeenCalledOnce();
  player.end();
  await screen.findByRole('button', { name: 'Listen to Bell live' });
  expect(player.close).toHaveBeenCalledOnce();
  expect(screen.queryByRole('alert')).toBeNull();
});

it('clears the board and checks the session on live access denial', async () => {
  const player = livePlayer();
  await open('/?deck=audio', tablet, board);
  request
    .mockResolvedValueOnce(new Response(null, { status: 401 }))
    .mockResolvedValueOnce(new Response(null, { status: 401 }));
  await userEvent.click(button('Listen to Bell live'));
  await screen.findByLabelText('Password');
  expect(player.close).toHaveBeenCalledOnce();
  expect(paths().slice(2)).toEqual([livePath, '/api/refresh']);
  expect(document.querySelector('audio')).toBeNull();
});

it('opens an audio-only paired surface directly and sends each remote press once', async () => {
  await open('/', { ...tablet, profiles: ['audio'] }, board);
  expect(location.search).toBe('?deck=audio');
  expect(connectDeck).not.toHaveBeenCalled();
  expect(screen.queryByRole('link', { name: 'Audio setup' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Add pad' })).toBeNull();
  const play = await screen.findByRole('button', { name: 'Play Bell' });
  expect(play.querySelector('img')).toHaveAttribute(
    'src',
    `/assets/sha256/${'b'.repeat(64)}/128.png`,
  );
  let finish!: (response: Response) => void;
  request.mockReturnValueOnce(
    new Promise<Response>((resolve) => {
      finish = resolve;
    }),
  );
  await userEvent.click(play);
  expect(play).toBeDisabled();
  await userEvent.click(play);
  finish(new Response(null, { status: 503 }));
  expect(await screen.findByRole('alert')).toHaveTextContent(/Bell/);
  expect(write('audio/play')).toEqual({ id: 'bell' });
  expect(paths()).toEqual(['/api/session', '/api/audio', '/api/audio/play']);
  request.mockResolvedValueOnce(empty());
  await userEvent.click(play);
  expect(screen.queryByRole('alert')).toBeNull();
});

it('respects disabled outputs, refreshes availability and streams locally without sending to a PC', async () => {
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue(undefined);
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => undefined);
  const monitor: SoundPad = { ...pad, id: 'ping', label: 'Ping', route: 'monitor', icon: null };
  await open('/?deck=audio', tablet, { ...board, mic: false, pads: [pad, monitor] });
  expect(await screen.findByRole('button', { name: 'Play Bell' })).toBeDisabled();
  expect(button('Play Ping')).toBeEnabled();
  await userEvent.click(button('Play Bell here'));
  expect(play).toHaveBeenCalledOnce();
  expect(play.mock.contexts[0]).toHaveAttribute('src', `/assets/sha256/${'a'.repeat(64)}`);
  await userEvent.click(button('Stop Bell here'));
  expect(pause).toHaveBeenCalled();
  play.mockRejectedValueOnce(new Error('unsupported'));
  await userEvent.click(button('Play Ping here'));
  expect(await screen.findByRole('alert')).toHaveTextContent(/this device/);
  expect(paths()).toEqual(['/api/session', '/api/audio']);
  request.mockResolvedValueOnce(Response.json(board));
  await userEvent.click(button('Refresh'));
  expect(button('Play Bell')).toBeEnabled();
  expect(screen.queryByRole('button', { name: 'Play Ping' })).toBeNull();
});

it('bounds native preloads and keeps local playback available with the agent offline', async () => {
  const pads = Array.from({ length: 10 }, (_, i) => ({
    ...pad,
    id: String(i),
    label: `Bell ${String(i)}`,
    sound: `sha256:${String(i).repeat(64)}`,
  }));
  await open('/?deck=audio', tablet, {
    ...board,
    machine: null,
    os: null,
    monitor: false,
    mic: false,
    pads,
  });
  expect(await screen.findByRole('button', { name: 'Play Bell 0' })).toBeDisabled();
  expect(button('Play Bell 9 here')).toBeEnabled();
  const preload = document.querySelectorAll('audio[preload="auto"]');
  expect(preload.length).toBeGreaterThan(0);
  expect(preload.length).toBeLessThanOrEqual(4);
});

it('rejects invalid hashes, recovers on refresh and clears audio on session revocation', async () => {
  await open('/?deck=audio', tablet, { ...board, pads: [{ ...pad, sound: '../../invalid' }] });
  expect(await screen.findByRole('alert')).toHaveTextContent(/refresh/i);
  expect(document.querySelector('audio')).toBeNull();
  request.mockResolvedValueOnce(Response.json(board));
  await userEvent.click(button('Refresh'));
  expect(button('Play Bell')).toBeEnabled();
  request.mockResolvedValueOnce(new Response(null, { status: 401 }));
  document.dispatchEvent(new Event('visibilitychange'));
  await screen.findByLabelText('Password');
  expect(document.querySelector('audio')).toBeNull();
  expect(write('refresh')).toEqual({});
});

it('shows missing VB-Cable guidance, tests outputs separately and saves independent gains and ducking', async () => {
  await open('/?admin&audio', admin, { ...board, mic: false });
  expect(await screen.findByRole('link', { name: /VB-Cable/i })).toHaveAttribute(
    'href',
    'https://vb-audio.com/Cable/',
  );
  expect(button('Test mic')).toBeDisabled();
  request
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json({ ...board, os: 'linux' }))
    .mockResolvedValueOnce(empty());
  await userEvent.click(button('Test monitor'));
  await userEvent.click(button('Refresh'));
  expect(await screen.findByText(/PipeWire/)).toHaveTextContent(/Spil Mic/);
  await userEvent.click(button('Test mic'));
  expect(
    request.mock.calls
      .filter(([url]) => url === '/api/audio/test')
      .map(([, options]) => options?.body),
  ).toEqual(['{"route":"monitor"}', '{"route":"mic"}']);
  expect(write('audio/test')).toEqual({ route: 'monitor' });
  expect(screen.getByLabelText('Monitor volume')).toHaveValue('80');
  await fireEvent.input(screen.getByLabelText('Monitor volume'), { target: { value: '30' } });
  await userEvent.click(screen.getByLabelText('Duck mic'));
  request
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(
      Response.json({ ...board, settings: { monitor: 0.3, mic: 0.9, duck: true } }),
    );
  await userEvent.click(button('Save settings'));
  expect(write('audio/settings')).toEqual({ monitor: 0.3, mic: 0.9, duck: true });
});

it('uploads raw assets, edits without re-uploading and confirms removal by ID', async () => {
  await open('/?admin&audio', admin, { ...board, pads: [] });
  await userEvent.click(await screen.findByRole('button', { name: 'Add pad' }));
  const dialog = within(screen.getByRole('dialog'));
  const sound = new File(['sound bytes'], 'bell.wav', { type: 'audio/wav' });
  const icon = new File(['icon bytes'], 'bell.png', { type: 'image/png' });
  await userEvent.type(dialog.getByLabelText('Pad ID'), pad.id);
  await userEvent.type(dialog.getByLabelText('Label'), pad.label);
  await userEvent.upload(dialog.getByLabelText('Sound file'), sound);
  await userEvent.upload(dialog.getByLabelText('Icon file'), icon);
  expect(dialog.getByLabelText('Route')).toHaveValue('both');
  await fireEvent.input(dialog.getByLabelText('Monitor volume'), { target: { value: '60' } });
  await fireEvent.input(dialog.getByLabelText('Mic volume'), { target: { value: '70' } });
  expect(button('Save pad').closest('form')).toBeValid();
  request
    .mockResolvedValueOnce(Response.json(pad.sound))
    .mockResolvedValueOnce(Response.json(pad.icon))
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json(board));
  await userEvent.click(button('Save pad'));
  expect(write('assets/sound')).toBe(sound);
  expect(write('assets/icon')).toBe(icon);
  expect(write('audio/pad')).toEqual(pad);
  await userEvent.click(await screen.findByRole('button', { name: 'Edit Bell' }));
  await userEvent.selectOptions(screen.getByLabelText('Route'), 'mic');
  request.mockClear().mockResolvedValueOnce(empty()).mockResolvedValueOnce(Response.json(board));
  await userEvent.click(button('Save pad'));
  expect(write('audio/pad')).toEqual({ ...pad, route: 'mic' });
  expect(paths()).not.toContain('/api/assets/sound');
  await userEvent.click(await screen.findByRole('button', { name: 'Remove Bell' }));
  expect(paths()).not.toContain('/api/audio/remove');
  request
    .mockResolvedValueOnce(empty())
    .mockResolvedValueOnce(Response.json({ ...board, pads: [] }));
  await userEvent.click(button('Remove pad'));
  expect(write('audio/remove')).toEqual({ id: pad.id });
  await waitFor(() => {
    expect(screen.queryByRole('button', { name: 'Edit Bell' })).toBeNull();
  });
});
