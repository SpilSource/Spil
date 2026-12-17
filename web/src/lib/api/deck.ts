import type {
  ControlId,
  ControlRender,
  Notification,
  NotificationMethods,
  RenderDiff,
  Request,
  RequestMethods,
  StreamId,
  SurfaceDecl,
} from '$lib/gen';
import { version } from '../../../package.json';
import {
  isDelta,
  isObject,
  isRenderDiff,
  isSnapshot,
  knownString,
  validWelcome,
} from './deck-wire';

interface DeckView {
  status: 'connecting' | 'online' | 'offline';
  controls: ControlRender[];
  /** Omitted on Studio; null when the PC deck has no current machine. */
  pc?: { machine: string; os: string } | null;
}

interface DeckConnection {
  press: (control: ControlId) => void;
  retry: () => void;
  close: () => void;
}

export type { DeckConnection, DeckView };

const initialDelay = 500;
const maxDelay = 10000;
const syncTimeout = 10000;

function webSurface(stream: StreamId): SurfaceDecl {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  const grid = { cols: 4, rows: 3 };
  return {
    id: `web-${Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('')}`,
    kind: stream === 'pc' ? 'web-pc' : 'web',
    display: { type: 'rich' },
    grid,
    controls: Array.from({ length: grid.cols * grid.rows }, (_, i) => ({
      id: `key-${String(i)}`,
      kind: 'button',
      at: { col: i % grid.cols, row: Math.floor(i / grid.cols), w: 1, h: 1 },
    })),
  };
}

export type ReconnectCheck = (signal: AbortSignal) => Promise<boolean>;

export function connectDeck(
  publish: (view: DeckView) => void,
  check?: ReconnectCheck,
): DeckConnection {
  const stream = new URLSearchParams(location.search).get('deck') === 'pc' ? 'pc' : 'mock';
  const surface = webSurface(stream);
  const url = `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`;
  const positions = new Map(surface.controls.map(({ id }, index) => [id, index]));
  const lifetime = new AbortController();
  let session: AbortController | undefined;
  let socket: WebSocket | undefined;
  let paused = false;
  let timer: number | undefined;
  let delay = initialDelay;
  let phase: 'hello' | 'snapshot' | 'render' | 'online' | 'offline' = 'offline';
  let requestId = 0;
  let stateSeq = 0;
  let renderSeq = 0;
  let controls: ControlRender[] = [];
  let machine: string | undefined;
  let os: string | undefined;

  function publishView(status: DeckView['status']) {
    const view: DeckView = { status, controls };
    if (stream === 'pc') {
      view.pc = status === 'online' && machine && os ? { machine, os } : null;
    }
    publish(view);
  }

  function disconnect() {
    window.clearTimeout(timer);
    session?.abort();
    socket?.close();
    socket = undefined;
    phase = 'offline';
  }

  function fail() {
    if (phase === 'offline') return;
    disconnect();
    timer = window.setTimeout(retry, delay);
    delay = Math.min(delay * 2, maxDelay);
    publishView('offline');
  }

  function retry() {
    void open(check);
  }

  async function open(beforeOpen?: ReconnectCheck) {
    if (lifetime.signal.aborted || paused) return;
    disconnect();
    phase = 'hello';
    renderSeq = 0;
    stateSeq = 0;
    session = new AbortController();
    const { signal } = session;
    try {
      if (beforeOpen) {
        const allowed = await beforeOpen(signal);
        if (signal.aborted) return;
        if (!allowed) {
          fail();
          return;
        }
      }
      socket = new WebSocket(url);
    } catch {
      if (!signal.aborted) fail();
      return;
    }
    socket.addEventListener('open', hello, { signal });
    socket.addEventListener('message', onMessage, { signal });
    socket.addEventListener('close', fail, { signal });
    socket.addEventListener('error', fail, { signal });
    timer = window.setTimeout(fail, syncTimeout);
    publishView('connecting');
  }

  function send(message: Request | Notification): boolean {
    if (socket?.readyState !== WebSocket.OPEN) {
      fail();
      return false;
    }
    try {
      socket.send(JSON.stringify(message));
      return true;
    } catch {
      fail();
      return false;
    }
  }

  function request<M extends keyof RequestMethods>(method: M, params: RequestMethods[M]['params']) {
    send({ jsonrpc: '2.0', id: ++requestId, method, params });
  }

  function hello() {
    request('session.hello', {
      role: 'surface',
      kind: surface.kind,
      protocol_version: 1,
      node_version: version,
      capabilities: { surfaces: [surface], actions: [], state: [], events: [] },
    });
  }

  function resync() {
    const wasOnline = phase === 'online';
    phase = 'snapshot';
    if (wasOnline) {
      timer = window.setTimeout(fail, syncTimeout);
      publishView('connecting');
    }
    request('state.snapshot', { stream });
  }

  function render(diff: RenderDiff) {
    if (diff.surface !== surface.id || diff.seq <= renderSeq) return;
    // The full render following a fresh snapshot can bridge missing diffs.
    const gap = diff.seq !== renderSeq + 1 && (phase === 'online' || renderSeq === 0);
    renderSeq = diff.seq;
    if (gap) {
      resync();
      return;
    }
    const next = controls.slice();
    const changed = new Set<ControlId>();
    for (const item of diff.controls) {
      const position = positions.get(item.control);
      if (position === undefined || changed.has(item.control)) {
        fail();
        return;
      }
      next[position] = item;
      changed.add(item.control);
    }
    if (phase === 'render' && changed.size !== positions.size) {
      fail();
      return;
    }
    window.clearTimeout(timer);
    delay = initialDelay;
    controls = next;
    phase = 'online';
    publishView('online');
  }

  function receive(message: unknown): boolean {
    if (!isObject(message) || message.jsonrpc !== '2.0' || 'error' in message) return false;
    if ('id' in message) {
      if (message.id !== requestId || 'method' in message) return false;
      if (phase === 'hello') {
        if (!validWelcome(message.result)) return false;
        resync();
        return true;
      }
      if (phase !== 'snapshot' || !isSnapshot(message.result, stream)) return false;
      stateSeq = message.result.seq;
      if (stream === 'pc') {
        machine = knownString(message.result.entries.machine);
        os = knownString(message.result.entries.os);
      }
      phase = 'render';
      return true;
    }

    const { method, params } = message;
    if (typeof method !== 'string' || 'result' in message) return false;
    if (phase !== 'online' && phase !== 'render') return true;
    if (method === 'state.delta') {
      if (!isDelta(params)) return false;
      if (params.stream !== stream || params.seq <= stateSeq) return true;
      if (params.seq !== stateSeq + 1) {
        resync();
        return true;
      }
      stateSeq = params.seq;
      const { changes } = params;
      if (stream === 'pc' && (changes.machine || changes.os)) {
        if (changes.machine) machine = knownString(changes.machine);
        if (changes.os) os = knownString(changes.os);
        if (phase === 'online') publishView('online');
      }
    } else if (method === 'render.diff') {
      if (!isRenderDiff(params)) return false;
      render(params);
    }
    return true;
  }

  function onMessage(event: MessageEvent<unknown>) {
    if (typeof event.data !== 'string') {
      fail();
      return;
    }
    let message: unknown;
    try {
      message = JSON.parse(event.data);
    } catch {
      fail();
      return;
    }
    if (!receive(message)) fail();
  }

  function press(control: ControlId) {
    if (phase !== 'online') return;
    const content = controls.find((item) => item.control === control)?.content;
    if (content?.type !== 'rich' || !content.available) return;
    for (const type of ['down', 'up'] as const) {
      const params: NotificationMethods['input.event']['params'] = {
        surface: surface.id,
        control,
        event: { type },
      };
      if (!send({ jsonrpc: '2.0', method: 'input.event', params })) break;
    }
  }

  function resume() {
    if (phase === 'online') resync();
    else if (phase === 'offline') retry();
  }

  const { signal } = lifetime;
  window.addEventListener('offline', fail, { signal });
  window.addEventListener('online', resume, { signal });
  document.addEventListener(
    'visibilitychange',
    () => {
      if (document.visibilityState === 'visible') resume();
    },
    { signal },
  );
  window.addEventListener(
    'pagehide',
    () => {
      paused = true;
      disconnect();
      publishView('offline');
    },
    { signal },
  );
  window.addEventListener(
    'pageshow',
    (event) => {
      if (!event.persisted) return;
      paused = false;
      resume();
    },
    { signal },
  );

  void open();
  return {
    press,
    retry,
    close() {
      lifetime.abort();
      disconnect();
    },
  };
}
