import type {
  ControlRender,
  Hello,
  InputEvent,
  LayoutInfo,
  Notification,
  Request,
  RequestMethods,
  SurfaceDecl,
} from '../gen';
import { version } from '../../../package.json';
import { isDelta, isObject, isSnapshot, readLayout, validWelcome } from './deck-wire';
import { parseSurfaceManifest, validInput, validRender } from './surface/wire';

export { parseSurfaceManifest };
export type SurfaceStatus = 'connecting' | 'online' | 'offline';
export interface SurfaceConnection {
  input: (event: InputEvent) => void;
  close: () => void;
}
export interface ExternalSurface {
  url: string;
  token: string;
}

function endpoint(external?: ExternalSurface): string {
  if (!external) {
    if (typeof location === 'undefined' || !['https:', 'http:'].includes(location.protocol))
      throw new TypeError('A browser hub origin is required');
    return `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`;
  }
  const url = new URL(external.url);
  if (
    typeof location !== 'undefined' ||
    url.protocol !== 'wss:' ||
    url.pathname !== '/surface' ||
    url.username ||
    url.password ||
    url.search ||
    url.hash ||
    !external.token.trim()
  )
    throw new TypeError(
      'External surfaces require a non-browser WSS /surface endpoint and bearer token',
    );
  return url.href;
}

export function connectSimulator(
  manifest: SurfaceDecl,
  publish: (status: SurfaceStatus, controls: ControlRender[]) => void,
): SurfaceConnection {
  return connectSurface(manifest, (status, controls) => {
    publish(status, controls);
  });
}

export function connectSurface(
  manifest: SurfaceDecl,
  publish: (status: SurfaceStatus, controls: ControlRender[], layout: LayoutInfo | null) => void,
  external?: ExternalSurface,
): SurfaceConnection {
  const surface = parseSurfaceManifest(manifest);
  const positions = new Map(surface.controls.map(({ id }, index) => [id, index]));
  const url = endpoint(external);
  const hello: Hello = {
    role: 'surface',
    kind: external ? surface.kind : 'simulator',
    protocol_version: 1,
    node_version: version,
    capabilities: { surfaces: [surface], state: [], events: [], actions: [] },
    ...(external && { credential: { type: 'bearer', token: external.token } }),
  };
  let socket: WebSocket | undefined;
  let session: AbortController | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let delay = 500;
  let phase: 'hello' | 'snapshot' | 'render' | 'online' | 'offline' = 'offline';
  let requestId = 0;
  let stateSeq = 0;
  let renderSeq = 0;
  let controls: ControlRender[] = [];
  let layout: LayoutInfo | null = null;
  let pending: LayoutInfo | undefined;

  function close() {
    clearTimeout(timer);
    phase = 'offline';
    session?.abort();
    socket?.close();
    socket = undefined;
  }

  function fail() {
    if (phase === 'offline') return;
    close();
    timer = setTimeout(open, delay);
    delay = Math.min(delay * 2, 10000);
    publish('offline', controls, layout);
  }

  function send(message: Request | Notification) {
    if (socket?.readyState !== WebSocket.OPEN) {
      fail();
      return;
    }
    try {
      socket.send(JSON.stringify(message));
    } catch {
      fail();
    }
  }

  function request<M extends keyof RequestMethods>(method: M, params: RequestMethods[M]['params']) {
    send({ jsonrpc: '2.0', id: ++requestId, method, params });
  }

  function resync() {
    const wasOnline = phase === 'online';
    phase = 'snapshot';
    pending = undefined;
    if (wasOnline) {
      clearTimeout(timer);
      timer = setTimeout(fail, 10000);
      publish('connecting', controls, layout);
    }
    request('state.snapshot', { stream: 'layout' });
  }

  function render(value: unknown) {
    if (!validRender(value, surface.display.type)) {
      fail();
      return;
    }
    if (value.surface !== surface.id || value.seq <= renderSeq) return;
    // A replacement baseline can bridge skipped diffs; the first must start at 1.
    const gap = value.seq !== renderSeq + 1 && (phase === 'online' || renderSeq === 0);
    renderSeq = value.seq;
    if (gap) {
      resync();
      return;
    }
    const next = controls.slice();
    const seen = new Set<number>();
    for (const item of value.controls) {
      const index = positions.get(item.control);
      if (index === undefined || seen.has(index)) {
        fail();
        return;
      }
      next[index] = item;
      seen.add(index);
    }
    if (phase === 'render' && (!pending || seen.size !== positions.size)) {
      fail();
      return;
    }
    if (pending) layout = pending;
    pending = undefined;
    controls = next;
    phase = 'online';
    clearTimeout(timer);
    delay = 500;
    publish('online', controls, layout);
  }

  function receive(message: unknown) {
    if (!isObject(message) || message.jsonrpc !== '2.0' || 'error' in message) {
      fail();
      return;
    }
    if ('id' in message) {
      if (message.id !== requestId || 'method' in message) {
        fail();
        return;
      }
      if (phase === 'hello') {
        if (validWelcome(message.result)) resync();
        else fail();
        return;
      }
      if (phase !== 'snapshot' || !isSnapshot(message.result, 'layout')) {
        fail();
        return;
      }
      stateSeq = message.result.seq;
      phase = 'render';
      return;
    }
    const { method, params } = message;
    if (typeof method !== 'string' || 'result' in message) {
      fail();
      return;
    }
    if (phase !== 'render' && phase !== 'online') return;
    if (method === 'render.diff') {
      render(params);
      return;
    }
    if (method === 'state.delta') {
      if (!isDelta(params)) {
        fail();
        return;
      }
      if (params.stream !== 'layout' || params.seq <= stateSeq) return;
      if (params.seq !== stateSeq + 1) {
        resync();
        return;
      }
      stateSeq = params.seq;
    } else if (method === 'layout.changed') {
      const info = readLayout(params);
      if (!info) {
        fail();
        return;
      }
      // Settings may arrive alone. Block input until new page bindings arrive.
      if (
        phase === 'render' ||
        pending ||
        layout?.profile !== info.profile ||
        layout.page !== info.page ||
        layout.cols !== info.cols ||
        layout.rows !== info.rows ||
        layout.dock_cols !== info.dock_cols ||
        layout.dock_rows !== info.dock_rows
      ) {
        if (phase === 'online' && !pending) timer = setTimeout(fail, 10000);
        pending = info;
      } else {
        layout = info;
        publish('online', controls, layout);
      }
    }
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
    receive(message);
  }

  function open() {
    phase = 'hello';
    renderSeq = 0;
    session = new AbortController();
    const { signal } = session;
    try {
      socket = new WebSocket(url);
    } catch {
      fail();
      return;
    }
    socket.addEventListener(
      'open',
      () => {
        request('session.hello', hello);
      },
      { signal },
    );
    socket.addEventListener('message', onMessage, { signal });
    socket.addEventListener('error', fail, { signal });
    socket.addEventListener('close', fail, { signal });
    timer = setTimeout(fail, 10000);
    publish('connecting', controls, layout);
  }

  function input(params: InputEvent) {
    if (phase !== 'online' || pending || params.surface !== surface.id) return;
    const index = positions.get(params.control);
    const control = index === undefined ? undefined : surface.controls[index];
    if (!control || !validInput(control.kind, params.event)) return;
    send({ jsonrpc: '2.0', method: 'input.event', params });
  }

  open();
  return { input, close };
}
