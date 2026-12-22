import { liveBytes, liveWindow } from '$lib/api/audio';
import { HubError } from '$lib/api/security';

// Resume synchronously with the tap: iPad browsers may deny playback after a fetch.
export function listenLive(id: string, finished: (played: boolean, error?: unknown) => void) {
  const context = new AudioContext();
  const controller = new AbortController();
  const { signal } = controller;
  let sequence = 0;
  let timer: number | undefined;

  function stop() {
    if (signal.aborted) return;
    controller.abort();
    window.clearTimeout(timer);
    void context.close();
  }

  function failed(error: unknown) {
    if (!signal.aborted) finished(sequence > 0, error);
  }

  function advance() {
    if (!signal.aborted) void next().catch(failed);
  }

  async function next() {
    // Re-read after each segment, so an evicted backlog is never replayed.
    const segments = await liveWindow(id, signal);
    signal.throwIfAborted();
    const latest = segments.at(-1);
    if (!latest || latest.sequence < sequence) {
      finished(sequence > 0);
      return;
    }
    let segment = segments.find((item) => item.sequence > sequence);
    if (!segment) {
      timer = window.setTimeout(advance, 500);
      return;
    }

    let bytes: ArrayBuffer;
    try {
      bytes = await liveBytes(segment, signal);
    } catch (error) {
      // The window can slide between the listing and the asset request.
      signal.throwIfAborted();
      if (!(error instanceof HubError) || ![403, 404].includes(error.status)) throw error;
      const [oldest] = await liveWindow(id, signal);
      signal.throwIfAborted();
      if (!oldest || oldest.sequence <= segment.sequence) throw error;
      segment = oldest;
      bytes = await liveBytes(segment, signal);
    }
    signal.throwIfAborted();
    const buffer = await context.decodeAudioData(bytes);
    signal.throwIfAborted();
    const source = context.createBufferSource();
    source.buffer = buffer;
    source.connect(context.destination);
    source.addEventListener('ended', advance, { once: true, signal });
    sequence = segment.sequence;
    source.start();
  }

  void context.resume().then(advance, failed);
  return stop;
}
