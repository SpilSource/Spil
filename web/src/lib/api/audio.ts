import type {
  AssetHash,
  AudioBoard,
  AudioRemove,
  AudioRoute,
  AudioSegment,
  AudioSettings,
  AudioTest,
  SoundPad,
} from '$lib/gen';
import { get, HubError, post } from './security';

export const routes = { monitor: 'Monitor', mic: 'Mic', both: 'Monitor + mic' } satisfies Record<
  AudioRoute,
  string
>;
export const percent = (gain: number) => `${String(Math.round(gain * 100))}%`;
export const asset = (hash: AssetHash) => `/assets/sha256/${hash.slice(7)}`;

function hash(value: unknown): value is AssetHash {
  return typeof value === 'string' && /^sha256:[a-f0-9]{64}$/.test(value);
}

export function validPadId(id: string) {
  return (
    typeof id === 'string' &&
    id.length <= 128 &&
    /^[a-z0-9][a-z0-9_-]*(\.[a-z0-9][a-z0-9_-]*)*$/.test(id)
  );
}

function gain(value: number) {
  return Number.isFinite(value) && value >= 0 && value <= 1;
}

export async function getBoard() {
  const board = await get<AudioBoard>('/api/audio');
  const { machine, os, settings, pads } = board;
  const ids = new Set<string>();
  if (
    (machine !== null && typeof machine !== 'string') ||
    (os !== null && typeof os !== 'string') ||
    typeof board.monitor !== 'boolean' ||
    typeof board.mic !== 'boolean' ||
    !gain(settings.monitor) ||
    !gain(settings.mic) ||
    typeof settings.duck !== 'boolean' ||
    !Array.isArray(pads)
  )
    throw new Error('Invalid audio board');
  for (const pad of pads) {
    if (
      !validPadId(pad.id) ||
      ids.has(pad.id) ||
      typeof pad.label !== 'string' ||
      !hash(pad.sound) ||
      (pad.icon !== null && !hash(pad.icon)) ||
      !Object.hasOwn(routes, pad.route) ||
      !gain(pad.monitor) ||
      !gain(pad.mic)
    )
      throw new Error('Invalid sound pad');
    ids.add(pad.id);
  }
  return board;
}

export async function liveWindow(id: string, signal: AbortSignal) {
  const segments = await get<AudioSegment[]>(`/api/audio/live/${encodeURIComponent(id)}`, signal);
  if (!Array.isArray(segments) || segments.length > 8) throw new Error('Invalid live window');
  let previous = 0;
  for (const { sequence, sound } of segments) {
    if (!Number.isSafeInteger(sequence) || sequence <= previous || !hash(sound))
      throw new Error('Invalid live segment');
    previous = sequence;
  }
  return segments;
}

export async function liveBytes(segment: AudioSegment, signal: AbortSignal) {
  const response = await fetch(asset(segment.sound), {
    mode: 'same-origin',
    cache: 'no-store',
    redirect: 'error',
    signal: AbortSignal.any([signal, AbortSignal.timeout(15_000)]),
  });
  if (!response.ok) throw new HubError(response.status);
  return response.arrayBuffer();
}

export async function upload(kind: 'sound' | 'icon', file: File) {
  const response = await post(`assets/${kind}`, file);
  const value: unknown = await response.json();
  if (!hash(value)) throw new Error('Invalid asset hash');
  return value;
}

export const play = (data: AudioRemove) => post('audio/play', data);
export const testOutput = (data: AudioTest) => post('audio/test', data);
export const saveSettings = (data: AudioSettings) => post('audio/settings', data);
export const savePad = (data: SoundPad) => post('audio/pad', data);
export const removePad = (data: AudioRemove) => post('audio/remove', data);
