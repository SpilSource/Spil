import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type {
  ControlContent,
  ControlRender,
  DisplayTier,
  InputEvent,
  LayoutInfo,
  Request,
  StateSnapshot,
  SurfaceDecl,
  Welcome,
} from '$lib/gen';
import { connectSimulator, connectSurface, parseSurfaceManifest } from './simulator';

const manifest: SurfaceDecl = {
  id: 'desk',
  kind: 'custom-pad',
  display: { type: 'led' },
  grid: { cols: 2, rows: 1 },
  controls: [
    { id: 'right', kind: 'button', at: { col: 1, row: 0, w: 1, h: 1 } },
    { id: 'left', kind: 'encoder', at: { col: 0, row: 0, w: 1, h: 1 } },
  ],
};
const welcome: Welcome = {
  negotiated_version: 1,
  node_id: 'node',
  hub_id: 'hub',
  hub_version: '1',
  scopes: ['surface:press'],
};
const snapshot: StateSnapshot = { stream: 'layout', seq: 0, entries: {} };
const layout: LayoutInfo = {
  profile: 'desk',
  profiles: ['desk'],
  page: 'main',
  title: 'Desk',
  pending: null,
  pinned: false,
  auto: false,
  defer: false,
  cols: 2,
  rows: 1,
  dock_cols: 0,
  dock_rows: 0,
  can_back: false,
};
const down: InputEvent = { surface: 'desk', control: 'right', event: { type: 'down' } };
const clear: ControlContent = { type: 'clear' };
const led: ControlContent = { type: 'led', on: true };
function frame(content: ControlContent = led): ControlRender[] {
  return [
    { control: 'right', content },
    { control: 'left', content: clear },
  ];
}

const sockets: Socket[] = [];
class Socket extends EventTarget {
  static OPEN = 1;
  readyState = 0;
  sent: unknown[] = [];
  constructor(readonly url: string) {
    super();
    sockets.push(this);
  }
  open() {
    this.readyState = Socket.OPEN;
    this.dispatchEvent(new Event('open'));
  }
  close() {
    this.readyState = 3;
    this.dispatchEvent(new Event('close'));
  }
  send(text: string) {
    this.sent.push(JSON.parse(text));
  }
  receive(data: unknown) {
    this.dispatchEvent(new MessageEvent('message', { data: JSON.stringify(data) }));
  }
  reply(result: unknown) {
    this.receive({ jsonrpc: '2.0', id: (this.sent.at(-1) as Request).id, result });
  }
  notify(method: string, params: unknown) {
    this.receive({ jsonrpc: '2.0', method, params });
  }
  render(seq: number, controls: unknown = frame()) {
    this.notify('render.diff', { surface: manifest.id, seq, controls });
  }
  sync(content: ControlContent = led) {
    this.open();
    this.reply(welcome);
    this.reply(snapshot);
    this.notify('layout.changed', layout);
    this.render(1, frame(content).reverse());
  }
}
const publish = vi.fn<Parameters<typeof connectSimulator>[1]>();
let connection: ReturnType<typeof connectSimulator> | undefined;
function latest() {
  const ws = sockets.at(-1);
  if (!ws) throw new Error('Expected socket');
  return ws;
}
function start(surface = manifest) {
  connection = connectSimulator(surface, publish);
  return latest();
}
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('WebSocket', Socket);
  vi.stubGlobal('location', new URL('https://hub.local:7420/?deck=pc'));
});
afterEach(() => {
  connection?.close();
  sockets.length = 0;
  publish.mockClear();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it('advertises the manifest separately from the simulator implementation and gates raw input', () => {
  const ws = start();
  expect(ws.url).toBe('wss://hub.local:7420/ws');
  expect(publish).toHaveBeenLastCalledWith('connecting', []);
  ws.open();
  expect(ws.sent).toEqual([
    {
      jsonrpc: '2.0',
      id: 1,
      method: 'session.hello',
      params: {
        role: 'surface',
        kind: 'simulator',
        protocol_version: 1,
        node_version: expect.any(String) as unknown,
        capabilities: { surfaces: [manifest], actions: [], state: [], events: [] },
      },
    },
  ]);
  ws.reply(welcome);
  expect(ws.sent[1]).toEqual({
    jsonrpc: '2.0',
    id: 2,
    method: 'state.snapshot',
    params: { stream: 'layout' },
  });
  ws.reply(snapshot);
  ws.notify('layout.changed', layout);
  connection?.input(down);
  ws.render(1, frame().reverse());
  expect(publish).toHaveBeenLastCalledWith('online', frame());
  connection?.input({ ...down, control: 'unknown' });
  connection?.input({ ...down, surface: 'other' });
  connection?.input({ ...down, event: { type: 'value', v: 2 } });
  connection?.input({ ...down, control: 'left', event: { type: 'turn', delta: 0.1 } });
  const events: InputEvent[] = [
    down,
    { ...down, event: { type: 'up' } },
    { ...down, control: 'left', event: { type: 'turn', delta: -2 } },
  ];
  for (const event of events) connection?.input(event);
  expect(ws.sent.slice(2)).toEqual(
    events.map((params) => ({ jsonrpc: '2.0', method: 'input.event', params })),
  );
});

it.each([
  [{ type: 'led' }, led],
  [{ type: 'rgb_led' }, { type: 'rgb_led', rgb: [0, 7, 255] }],
  [
    { type: 'bitmap', w: 24, h: 24 },
    { type: 'bitmap', asset: `sha256:${'a'.repeat(64)}` },
  ],
  [
    { type: 'rich' },
    {
      type: 'rich',
      label: 'Mute',
      available: true,
      active: false,
      activity: 'idle',
      tone: 'neutral',
    },
  ],
  [{ type: 'none' }, clear],
] satisfies [DisplayTier, ControlContent][])(
  'merges %j in declaration order, including clear',
  (display, content) => {
    const ws = start({ ...manifest, display });
    ws.sync(content);
    expect(publish).toHaveBeenLastCalledWith('online', frame(content));
    ws.render(2, [{ control: 'left', content }]);
    ws.render(3, [{ control: 'right', content: clear }]);
    expect(publish).toHaveBeenLastCalledWith('online', [
      { control: 'right', content: clear },
      { control: 'left', content },
    ]);
    expect(publish).toHaveBeenCalledWith('online', frame(content));
  },
);

it('sends normalized values on an input-only surface', () => {
  const ws = start({
    ...manifest,
    display: { type: 'none' },
    controls: manifest.controls.map((c) => ({ ...c, kind: 'fader' })),
  });
  ws.sync(clear);
  const value: InputEvent = { ...down, event: { type: 'value', v: 0.25 } };
  connection?.input({ ...value, event: { type: 'value', v: NaN } });
  connection?.input(value);
  expect(ws.sent.slice(2)).toEqual([{ jsonrpc: '2.0', method: 'input.event', params: value }]);
});

it.each(['render', 'state'])(
  'requests one new baseline on a %s gap and drops queued input',
  (gap) => {
    const ws = start();
    ws.sync();
    ws.notify('render.diff', { surface: 'other', seq: 9, controls: [] });
    ws.render(1, frame(clear));
    expect(publish).toHaveBeenLastCalledWith('online', frame());
    if (gap === 'state') ws.notify('state.delta', { stream: 'layout', seq: 2, changes: {} });
    else ws.render(3);
    ws.render(4);
    connection?.input(down);
    expect(publish.mock.lastCall?.[0]).toBe('connecting');
    expect(ws.sent.slice(2)).toEqual([
      { jsonrpc: '2.0', id: 3, method: 'state.snapshot', params: { stream: 'layout' } },
    ]);
    ws.reply(snapshot);
    ws.notify('layout.changed', layout);
    ws.render(5, frame(clear));
    expect(publish).toHaveBeenLastCalledWith('online', frame(clear));
    expect(ws.sent).toHaveLength(3);
  },
);

it('waits for changed page bindings, but allows standalone metadata', () => {
  const ws = start();
  ws.sync();
  ws.notify('layout.changed', { ...layout, pinned: true });
  connection?.input(down);
  expect(ws.sent).toHaveLength(3);
  ws.notify('layout.changed', { ...layout, page: 'next' });
  connection?.input(down);
  expect(ws.sent).toHaveLength(3);
  ws.render(2);
  connection?.input(down);
  expect(ws.sent).toHaveLength(4);
});

it.each(['scope', 'snapshot', 'metadata', 'partial', 'duplicate', 'unknown', 'tier', 'malformed'])(
  'rejects invalid %s atomically',
  (bad) => {
    const ws = start();
    ws.open();
    ws.reply(bad === 'scope' ? { ...welcome, scopes: [] } : welcome);
    ws.reply(bad === 'snapshot' ? { ...snapshot, stream: 'mock' } : snapshot);
    if (bad !== 'metadata') ws.notify('layout.changed', layout);
    const controls = frame();
    if (bad === 'partial') controls.pop();
    if (bad === 'duplicate' || bad === 'unknown')
      controls.push({ control: bad === 'unknown' ? 'missing' : 'right', content: clear });
    if (bad === 'tier')
      controls[0] = { control: 'right', content: { type: 'rgb_led', rgb: [0, 0, 1] } };
    ws.render(
      1,
      bad === 'malformed'
        ? [{ control: 'right', content: { type: 'led', on: 1 } }, controls[1]]
        : controls,
    );
    expect(publish).toHaveBeenLastCalledWith('offline', []);
    expect(ws.readyState).toBe(3);
  },
);

it('never replays input after failed sends and detaches old sockets and timers', () => {
  const ws = start();
  ws.sync();
  vi.spyOn(ws, 'send').mockImplementationOnce(() => {
    throw new Error('gone');
  });
  connection?.input(down);
  expect(publish.mock.lastCall?.[0]).toBe('offline');
  connection?.input(down);
  vi.advanceTimersByTime(500);
  const next = latest();
  expect(next).not.toBe(ws);
  next.sync();
  ws.render(2, frame(clear));
  expect(publish).toHaveBeenLastCalledWith('online', frame());
  expect(next.sent).toHaveLength(2);
  next.close();
  connection?.close();
  connection?.close();
  vi.advanceTimersByTime(30000);
  expect(sockets).toHaveLength(2);
  expect(vi.getTimerCount()).toBe(0);
});

it('bounds handshake time and cancels an active socket on close', () => {
  const ws = start();
  vi.advanceTimersByTime(10500);
  expect(ws.readyState).toBe(3);
  const next = latest();
  expect(next).not.toBe(ws);
  connection?.close();
  next.open();
  expect(next.sent).toEqual([]);
  expect(vi.getTimerCount()).toBe(0);
});

it('validates manifest geometry and types before opening a socket', () => {
  const [a, b] = manifest.controls;
  for (const bad of [
    { id: '' },
    { controls: [] },
    { grid: { cols: 1, rows: 1 } },
    { display: { type: 'bitmap', w: 0, h: 1 } },
    { display: { type: 'bitmap', w: 1, h: 257 } },
    { id: 'key ' },
    { kind: 'mini\nkey' },
    { display: { type: 'unknown' } },
    { controls: [a, { ...b, id: a?.id }] },
    { controls: [a, { ...b, at: a?.at }] },
    { controls: [{ ...a, kind: 'keyboard' }] },
  ])
    expect(() => parseSurfaceManifest({ ...manifest, ...bad })).toThrow();
  expect(() => start({ ...manifest, controls: [] })).toThrow();
  expect(sockets).toHaveLength(0);
});

it('keeps bearer mode out of browsers and sends it only in hello over WSS /surface', () => {
  const url = 'wss://hub.local/surface';
  const external = { url, token: 'scoped' };
  expect(() => connectSurface(manifest, publish, external)).toThrow();
  vi.stubGlobal('location', undefined);
  for (const bad of [
    'ws://hub.local/surface',
    `${url}?token=t`,
    'wss://hub.local/ws',
    'wss://user@hub.local/surface',
  ]) {
    expect(() => connectSurface(manifest, publish, { ...external, url: bad })).toThrow();
  }
  expect(sockets).toHaveLength(0);
  connection = connectSurface(manifest, publish, external);
  const ws = latest();
  expect(ws.url).toBe(url);
  ws.sync();
  expect(ws.sent[0]).toMatchObject({
    params: { role: 'surface', credential: { type: 'bearer', token: external.token } },
  });
  expect(publish.mock.lastCall?.[0]).toBe('online');
});
