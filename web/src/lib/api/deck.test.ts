import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  ControlRender,
  Hello,
  LayoutInfo,
  LayoutSelect,
  NotificationMethods,
  Request,
  StateSnapshot,
  Welcome,
} from '$lib/gen';
import { connectDeck, type DeckConnection, type DeckView } from './deck';

const sockets: FakeSocket[] = [];

class FakeSocket extends EventTarget {
  static readonly OPEN = 1;
  readyState = 0;
  sent: unknown[] = [];

  constructor(readonly url: string) {
    super();
    sockets.push(this);
  }

  open() {
    this.readyState = FakeSocket.OPEN;
    this.dispatchEvent(new Event('open'));
  }

  send(text: string) {
    if (this.readyState !== FakeSocket.OPEN) throw new Error('Socket not open');
    this.sent.push(JSON.parse(text));
  }

  close() {
    this.readyState = 3;
    this.dispatchEvent(new Event('close'));
  }

  receive(message: unknown) {
    this.dispatchEvent(new MessageEvent('message', { data: JSON.stringify(message) }));
  }

  notify<M extends keyof NotificationMethods>(method: M, params: NotificationMethods[M]['params']) {
    this.receive({ jsonrpc: '2.0', method, params });
  }

  get hello() {
    return (this.sent[0] as Request).params as Hello;
  }

  get surface() {
    return this.hello.capabilities.surfaces[0]?.id ?? '';
  }

  reply(result: Welcome | StateSnapshot) {
    const { id } = this.sent.at(-1) as Request;
    this.receive({ jsonrpc: '2.0', id, result });
  }

  render(seq: number, controls = buttons()) {
    this.notify('render.diff', { surface: this.surface, seq, controls });
  }
}

const welcome: Welcome = {
  negotiated_version: 1,
  node_id: 'node',
  scopes: ['surface:press'],
  hub_id: 'hub',
  hub_version: '0.1.0',
};
const snapshot: StateSnapshot = { stream: 'mock', seq: 10, entries: {} };

function buttons(count = 12): ControlRender[] {
  return Array.from({ length: count }, (_, i) => ({
    control: `key-${String(i)}`,
    content: {
      type: 'rich',
      label: `Button ${String(i)}`,
      tone: 'neutral',
      active: false,
      available: true,
      activity: 'idle',
    },
  }));
}

let deck: DeckConnection;
let view: DeckView;
function start() {
  deck = connectDeck((next) => {
    view = next;
  });
  expect(sockets).toHaveLength(1);
  return latest();
}

function latest() {
  const ws = sockets.at(-1);
  if (!ws) throw new Error('No socket');
  return ws;
}

function synced() {
  const ws = start();
  ws.open();
  ws.reply(welcome);
  ws.reply(snapshot);
  ws.render(1);
  return ws;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('WebSocket', FakeSocket);
  vi.stubGlobal('location', new URL('http://desk.local:7420/deck?foo=bar'));
});

afterEach(() => {
  deck.close();
  sockets.length = 0;
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('web deck', () => {
  it('advertises one unique rich, row-major surface even on insecure LAN origins', () => {
    vi.stubGlobal('crypto', { getRandomValues: crypto.getRandomValues.bind(crypto) });
    const ws = start();
    expect(view).toEqual({ status: 'connecting', controls: [] });
    expect(ws.url).toBe('ws://desk.local:7420/ws');
    expect(ws.sent).toEqual([]);
    ws.open();
    expect(ws.sent).toEqual([
      {
        jsonrpc: '2.0',
        id: expect.anything() as unknown,
        method: 'session.hello',
        params: {
          role: 'surface',
          kind: 'web',
          protocol_version: 1,
          node_version: expect.any(String) as unknown,
          capabilities: {
            actions: [],
            events: [],
            state: [],
            surfaces: [
              {
                id: expect.stringMatching(/^.+$/) as unknown,
                kind: 'web',
                display: { type: 'rich' },
                grid: { cols: 4, rows: 3 },
                controls: Array.from({ length: 12 }, (_, i) => ({
                  id: `key-${String(i)}`,
                  kind: 'button',
                  at: { col: i % 4, row: Math.floor(i / 4), w: 1, h: 1 },
                })),
              },
            ],
          },
        },
      },
    ]);
    deck.close();
    sockets.length = 0;
    vi.stubGlobal('location', new URL('https://studio.example.com/deck'));
    const second = start();
    expect(second.url).toBe('wss://studio.example.com/ws');
    second.open();
    expect(second.surface).not.toBe(ws.surface);
  });

  it('waits for welcome, snapshot and full render before sending paired input notifications', () => {
    const ws = start();
    deck.press('key-4');
    ws.open();
    deck.press('key-4');
    expect(ws.sent).toHaveLength(1);
    ws.reply(welcome);
    expect(ws.sent[1]).toEqual({
      jsonrpc: '2.0',
      id: expect.anything() as unknown,
      method: 'state.snapshot',
      params: { stream: 'mock' },
    });
    expect((ws.sent[1] as Request).id).not.toBe((ws.sent[0] as Request).id);
    deck.press('key-4');
    ws.reply(snapshot);
    deck.press('key-4');
    expect(view.status).toBe('connecting');
    ws.render(1, buttons().reverse());
    expect(view).toEqual({ status: 'online', controls: buttons() });
    deck.press('key-12');
    deck.press('key-4');
    expect(ws.sent.slice(2)).toEqual(
      ['down', 'up'].map((type) => ({
        jsonrpc: '2.0',
        method: 'input.event',
        params: { surface: ws.surface, control: 'key-4', event: { type } },
      })),
    );
  });

  it('uses only hub render content, merging changed keys without mutating earlier views', () => {
    const ws = synced();
    const before = view;
    ws.notify('state.delta', {
      stream: 'mock',
      seq: 11,
      changes: { muted: { status: 'known', value: true } },
    });
    ws.notify('action.lifecycle', { invocation: 'action', phase: { type: 'running' } });
    ws.notify('render.diff', { surface: 'another', seq: 2, controls: [] });
    expect(view).toEqual({ status: 'online', controls: buttons() });
    const expected = buttons();
    expected[10] = {
      control: 'key-10',
      content: {
        type: 'rich',
        label: 'Mute',
        icon: 'mic-off',
        tone: 'danger',
        active: true,
        available: false,
        activity: 'pending',
      },
    };
    expected[11] = { control: 'key-11', content: { type: 'clear' } };
    ws.render(2, expected.slice(10));
    expect(view.controls).toEqual(expected);
    expect(before.controls).toEqual(buttons());
    deck.press('key-10');
    deck.press('key-11');
    expect(ws.sent).toHaveLength(2);
  });

  it('drops stale deltas and requests one snapshot per state gap, ignoring queued diffs', () => {
    const ws = synced();
    for (const seq of [11, 12, 12, 10, 13]) {
      ws.notify('state.delta', { stream: 'mock', seq, changes: {} });
    }
    ws.notify('state.delta', { stream: 'other', seq: 99, changes: {} });
    expect(ws.sent).toHaveLength(2);
    for (const seq of [15, 16, 17]) {
      ws.notify('state.delta', { stream: 'mock', seq, changes: {} });
    }
    expect(ws.sent.slice(2)).toEqual([
      {
        jsonrpc: '2.0',
        id: expect.anything() as unknown,
        method: 'state.snapshot',
        params: { stream: 'mock' },
      },
    ]);
    expect((ws.sent[2] as Request).id).not.toBe((ws.sent[1] as Request).id);
    ws.render(2, [{ control: 'key-7', content: { type: 'clear' } }]);
    deck.press('key-4');
    expect(view).toEqual({ status: 'connecting', controls: buttons() });
    expect(ws.sent).toHaveLength(3);
    ws.reply({ ...snapshot, seq: 18 });
    deck.press('key-4');
    expect(ws.sent).toHaveLength(3);
    ws.render(3);
    expect(view.status).toBe('online');
    ws.notify('state.delta', { stream: 'mock', seq: 19, changes: {} });
    deck.press('key-4');
    expect(ws.sent).toHaveLength(5);
  });

  it('uses the full render after a snapshot to rebase a missing render sequence', () => {
    const ws = synced();
    const patch: ControlRender[] = [{ control: 'key-5', content: { type: 'clear' } }];
    ws.render(1, patch);
    expect(view.controls).toEqual(buttons());
    ws.render(4, patch);
    ws.render(5, patch);
    deck.press('key-4');
    expect(view).toEqual({ status: 'connecting', controls: buttons() });
    expect(ws.sent).toHaveLength(3);
    expect(ws.sent[2]).toMatchObject({ method: 'state.snapshot', params: { stream: 'mock' } });
    ws.reply(snapshot);
    ws.render(4);
    expect(view.status).toBe('connecting');
    ws.render(6);
    ws.render(7, patch);
    expect(view.status).toBe('online');
    expect(view.controls[5]).toEqual(patch[0]);
    expect(ws.sent).toHaveLength(3);
  });

  it('recovers a lost first render without treating a later patch as a full deck', () => {
    const ws = start();
    ws.open();
    ws.reply(welcome);
    ws.reply(snapshot);
    ws.render(2, buttons().slice(0, 1));
    expect(view).toEqual({ status: 'connecting', controls: [] });
    expect(ws.sent).toHaveLength(3);
    ws.reply(snapshot);
    ws.render(3);
    expect(view).toEqual({ status: 'online', controls: buttons() });
  });

  it.each([
    ['unsupported version', { ...welcome, negotiated_version: 2 }],
    ['missing press permission', { ...welcome, scopes: ['surface:edit'] }],
    ['missing fields', { negotiated_version: 1 }],
    ['wrong response id', welcome],
    ['RPC error', null],
  ] as const)('rejects a bad handshake: %s', (reason, result) => {
    const ws = start();
    ws.open();
    const id = reason === 'wrong response id' ? 'unknown' : (ws.sent[0] as Request).id;
    ws.receive({
      jsonrpc: '2.0',
      id,
      ...(result ? { result } : { error: { code: -32600, message: 'invalid' } }),
    });
    expect(ws.sent).toHaveLength(1);
    expect(view.status).toBe('offline');
    expect(ws.readyState).toBe(3);
  });

  it.each([
    { ...snapshot, stream: 'other' },
    { ...snapshot, seq: -1 },
    { ...snapshot, entries: [] },
    { ...snapshot, entries: { key: { status: 'known' } } },
  ])('rejects invalid snapshots: %j', (result) => {
    const ws = start();
    ws.open();
    ws.reply(welcome);
    ws.receive({ jsonrpc: '2.0', id: (ws.sent[1] as Request).id, result });
    expect(view.status).toBe('offline');
  });

  it('rejects an incomplete baseline even when the sequence is correct', () => {
    const ws = start();
    ws.open();
    ws.reply(welcome);
    ws.reply(snapshot);
    ws.render(1, buttons().slice(1));
    expect(view).toEqual({ status: 'offline', controls: [] });
  });

  it.each([
    null,
    { control: 'key-12', content: { type: 'clear' } },
    { control: 'key-1', content: { type: 'rich' } },
    { control: 'key-1', content: { ...buttons()[1]?.content, tone: 'invalid' } },
    { control: 'key-1', content: { ...buttons()[1]?.content, activity: 'invalid' } },
    { control: 'key-1', content: { ...buttons()[1]?.content, available: 'yes' } },
    { control: 'key-1', content: { ...buttons()[1]?.content, icon: {} } },
    { control: 'key-0', content: { type: 'clear' } },
  ])('rejects a corrupt render atomically: %j', (bad) => {
    const ws = synced();
    ws.receive({
      jsonrpc: '2.0',
      method: 'render.diff',
      params: {
        surface: ws.surface,
        seq: 2,
        controls: [{ control: 'key-0', content: { type: 'clear' } }, bad],
      },
    });
    expect(view).toEqual({ status: 'offline', controls: buttons() });
    deck.press('key-4');
    expect(ws.sent).toHaveLength(2);
  });

  it.each(['{', 'null', '[]', '{}', '123', new ArrayBuffer(4)])(
    'closes on malformed input: %j',
    (data) => {
      const ws = synced();
      ws.dispatchEvent(new MessageEvent('message', { data }));
      expect(view.status).toBe('offline');
      expect(ws.readyState).toBe(3);
    },
  );
});

describe('PC deck', () => {
  const entries = {
    machine: { status: 'known', value: 'desk-linux' },
    os: { status: 'known', value: 'linux' },
  } satisfies StateSnapshot['entries'];
  const pcSnapshot: StateSnapshot = { stream: 'pc', seq: 10, entries };

  beforeEach(() => {
    vi.stubGlobal('location', new URL('http://desk.local:7420/?deck=pc'));
  });

  function connected() {
    const ws = start();
    ws.open();
    ws.reply(welcome);
    return ws;
  }

  it('opts into a rich web-pc surface and requests the pc stream', () => {
    const ws = connected();
    expect(view.pc).toBeNull();
    expect(ws.hello.kind).toBe('web-pc');
    expect(ws.hello.capabilities.surfaces[0]).toMatchObject({
      kind: 'web-pc',
      display: { type: 'rich' },
      grid: { cols: 4, rows: 3 },
    });
    expect(ws.hello.capabilities.surfaces[0]?.controls).toHaveLength(12);
    expect(ws.sent[1]).toMatchObject({ method: 'state.snapshot', params: { stream: 'pc' } });
    ws.reply(snapshot);
    expect(view.status).toBe('offline');
  });

  it('tracks only current PC metadata while leaving controls to the hub', () => {
    const ws = connected();
    ws.reply(pcSnapshot);
    ws.render(1);
    expect(view.pc).toEqual({ machine: 'desk-linux', os: 'linux' });
    const changes = { machine: { status: 'unknown' } } satisfies StateSnapshot['entries'];
    ws.notify('state.delta', { stream: 'mock', seq: 11, changes });
    ws.notify('state.delta', { stream: 'pc', seq: 10, changes });
    expect(view.pc).toEqual({ machine: 'desk-linux', os: 'linux' });
    ws.notify('state.delta', { stream: 'pc', seq: 11, changes });
    expect(view.pc).toBeNull();
    ws.notify('state.delta', {
      stream: 'pc',
      seq: 12,
      changes: { os: { status: 'known', value: 'windows' } },
    });
    expect(view.pc).toBeNull();
    ws.notify('state.delta', {
      stream: 'pc',
      seq: 13,
      changes: { machine: { status: 'known', value: 'desk-windows' } },
    });
    expect(view.pc).toEqual({ machine: 'desk-windows', os: 'windows' });
    expect(view.controls).toEqual(buttons());
    ws.close();
    expect(view.pc).toBeNull();
    expect(view.status).toBe('offline');
  });

  it('clears the machine during resync and replaces missing entries on a new snapshot', () => {
    const ws = connected();
    ws.reply(pcSnapshot);
    ws.render(1);
    ws.notify('state.delta', { stream: 'pc', seq: 12, changes: {} });
    expect(view.status).toBe('connecting');
    expect(view.pc).toBeNull();
    expect(ws.sent[2]).toMatchObject({ method: 'state.snapshot', params: { stream: 'pc' } });
    ws.reply({ ...pcSnapshot, seq: 12, entries: { machine: entries.machine } });
    ws.render(2);
    expect(view.status).toBe('online');
    expect(view.pc).toBeNull();
  });

  it.each([
    { ...entries, machine: { status: 'known', value: 42 } },
    { ...entries, os: { status: 'known', value: null } },
    { ...entries, os: { status: 'unknown' } },
    {},
  ] satisfies StateSnapshot['entries'][])(
    'treats incomplete PC identity as offline: %j',
    (data) => {
      const ws = connected();
      ws.reply({ ...pcSnapshot, entries: data });
      ws.render(1);
      expect(view.status).toBe('online');
      expect(view.pc).toBeNull();
    },
  );
});

describe('layout deck', () => {
  const layout: LayoutInfo = {
    profile: 'desk',
    profiles: ['desk', 'game'],
    page: 'main',
    title: 'Desk',
    pending: null,
    pinned: false,
    auto: false,
    defer: false,
    cols: 2,
    rows: 1,
    dock_cols: 1,
    dock_rows: 1,
    can_back: false,
  };
  const baseline: StateSnapshot = { stream: 'layout', seq: 0, entries: {} };

  beforeEach(() => {
    vi.stubGlobal('location', new URL('https://desk.local/?deck=layout'));
  });

  function connected(ws = start()) {
    ws.open();
    ws.reply(welcome);
    ws.reply(baseline);
    return ws;
  }

  it('advertises 512 row-major keys, waits for metadata and renders the whole ordered surface', () => {
    const ws = connected();
    expect(ws.hello.kind).toBe('web-layout');
    const surface = ws.hello.capabilities.surfaces[0];
    expect(surface).toMatchObject({
      kind: 'web-layout',
      display: { type: 'rich' },
      grid: { cols: 16, rows: 32 },
    });
    expect(surface?.controls).toHaveLength(512);
    expect(surface?.controls.at(-1)).toMatchObject({ id: 'key-511', at: { col: 15, row: 31 } });
    expect(ws.sent[1]).toMatchObject({ method: 'state.snapshot', params: { stream: 'layout' } });
    ws.notify('layout.changed', layout);
    expect(view).toEqual({ status: 'connecting', layout: null, controls: [] });
    ws.render(1, buttons(512).reverse());
    expect(view).toEqual({ status: 'online', layout, controls: buttons(512) });
    ws.notify('layout.changed', { ...layout, auto: true, pending: 'game' });
    expect(view.layout).toMatchObject({ auto: true, pending: 'game' });
    ws.render(2, [{ control: 'key-2', content: { type: 'clear' } }]);
    deck.press('key-2');
    deck.press('key-3');
    deck.press('key-1');
    expect(ws.sent.slice(2)).toEqual(
      ['down', 'up'].map((type) => ({
        jsonrpc: '2.0',
        method: 'input.event',
        params: { surface: ws.surface, control: 'key-1', event: { type } },
      })),
    );
  });

  it.each(['missing metadata', 'partial render', 'raw snapshot'])(
    'rejects a bad baseline: %s',
    (reason) => {
      const ws = start();
      ws.open();
      ws.reply(welcome);
      ws.reply(
        reason === 'raw snapshot'
          ? { ...baseline, entries: { focus: { status: 'known', value: 'private' } } }
          : baseline,
      );
      if (reason !== 'missing metadata') ws.notify('layout.changed', layout);
      ws.render(1, buttons(reason === 'partial render' ? 511 : 512));
      expect(view).toEqual({ status: 'offline', layout: null, controls: [] });
    },
  );

  it('pairs page changes with their render, blocking taps on stale bindings', () => {
    const ws = connected();
    ws.notify('layout.changed', layout);
    ws.render(1, buttons(512));
    const sub = { ...layout, page: 'sub', title: 'Second page', can_back: true };
    ws.notify('layout.changed', sub);
    deck.press('key-0');
    expect(view.layout).toEqual(layout);
    expect(ws.sent).toHaveLength(2);
    ws.render(2, [{ control: 'key-0', content: { type: 'clear' } }]);
    expect(view.layout).toEqual(sub);
    expect(view.controls[0]?.content.type).toBe('clear');
    deck.press('key-1');
    expect(ws.sent).toHaveLength(4);
    ws.notify('layout.changed', layout);
    vi.advanceTimersByTime(10000);
    expect(view.status).toBe('offline');
  });

  it('accepts empty layouts and new pages without exposing state', () => {
    const ws = connected();
    const empty = {
      ...layout,
      profile: '',
      profiles: [],
      page: '',
      title: '',
      cols: 0,
      rows: 0,
      dock_cols: 0,
      dock_rows: 0,
    };
    ws.notify('layout.changed', empty);
    ws.render(1, buttons(512));
    expect(view.layout).toEqual(empty);
    deck.press('key-0');
    expect(ws.sent).toHaveLength(2);
    ws.notify('layout.changed', layout);
    ws.render(2, buttons(3));
    ws.notify('state.delta', {
      stream: 'other',
      seq: 1,
      changes: { focus: { status: 'known', value: 'private' } },
    });
    expect(view).toEqual({ status: 'online', layout, controls: buttons(512) });
  });

  it.each([
    { page: '' },
    { page: '../private' },
    { title: 2 },
    { profile: 'private' },
    { pending: 'private' },
    { profiles: ['desk', 'desk'] },
    { profiles: ['desk', false] },
    { pinned: 'false' },
    { can_back: null },
    { auto: 1 },
    { defer: undefined },
    { cols: -1 },
    { rows: 0.1 },
    { cols: 17 },
    { dock_rows: 0 },
    { rows: 17 },
    { dock_rows: 17 },
    { dock_cols: 16, dock_rows: 32 },
    { state: 'private' },
  ])('rejects invalid metadata without replacing the last good layout: %j', (bad) => {
    const ws = connected();
    ws.notify('layout.changed', layout);
    ws.render(1, buttons(512));
    ws.receive({ jsonrpc: '2.0', method: 'layout.changed', params: { ...layout, ...bad } });
    expect(view.status).toBe('offline');
    expect(view.layout).toEqual(layout);
  });

  it('sends allowed selections only online and restores preferences once per reconnect', () => {
    const ws = connected();
    const pin = { type: 'pin', profile: 'game' } satisfies LayoutSelect;
    const settings = { type: 'settings', auto: true, defer: true } satisfies LayoutSelect;
    const notification = (params: LayoutSelect) => ({
      jsonrpc: '2.0',
      method: 'layout.select',
      params,
    });
    expect(deck.select).toBeTypeOf('function');
    deck.select?.(pin);
    ws.notify('layout.changed', layout);
    ws.render(1, buttons(512));
    deck.select?.({ type: 'pin', profile: 'private' });
    deck.select?.(pin);
    deck.select?.(settings);
    deck.select?.({ type: 'home' });
    ws.close();
    deck.select?.({ type: 'pin', profile: null });
    expect(ws.sent.slice(2)).toEqual([
      notification(pin),
      notification(settings),
      notification({ type: 'home' }),
    ]);
    deck.retry();
    const next = connected(latest());
    next.notify('layout.changed', layout);
    expect(next.sent).toHaveLength(2);
    next.render(1, buttons(512));
    expect(next.sent.slice(2)).toEqual([pin, settings].map(notification));
    window.dispatchEvent(new Event('online'));
    next.reply(baseline);
    next.notify('layout.changed', { ...layout, pinned: true, profile: 'game' });
    next.render(2, buttons(512));
    expect(next.sent).toHaveLength(5);
    deck.select?.({ type: 'pin', profile: null });
    expect(next.sent.at(-1)).toEqual(notification({ type: 'pin', profile: null }));
    deck.retry();
    const again = connected(latest());
    again.notify('layout.changed', layout);
    again.render(1, buttons(512));
    expect(again.sent.slice(2)).toEqual([notification(settings)]);
  });

  it('drops pins no longer offered on a new connection', () => {
    const ws = connected();
    ws.notify('layout.changed', layout);
    ws.render(1, buttons(512));
    expect(view.status).toBe('online');
    deck.select?.({ type: 'pin', profile: 'game' });
    for (const profiles of [['desk'], layout.profiles]) {
      deck.retry();
      const next = connected(latest());
      next.notify('layout.changed', { ...layout, profiles });
      next.render(1, buttons(512));
      expect(next.sent).toHaveLength(2);
    }
  });

  it('discards revoked preferences on a visibility resync too', () => {
    const ws = connected();
    ws.notify('layout.changed', layout);
    ws.render(1, buttons(512));
    deck.select?.({ type: 'pin', profile: 'game' });
    window.dispatchEvent(new Event('online'));
    ws.reply(baseline);
    ws.notify('layout.changed', { ...layout, profiles: ['desk'] });
    ws.render(2, buttons(512));
    deck.retry();
    const next = connected(latest());
    next.notify('layout.changed', layout);
    next.render(1, buttons(512));
    expect(next.sent).toHaveLength(2);
  });
});

describe('connection lifecycle', () => {
  it('gates retries on a fresh session and ignores checks completed after close', async () => {
    const check = vi.fn().mockResolvedValueOnce(false).mockResolvedValue(true);
    deck = connectDeck((next) => {
      view = next;
    }, check);
    expect(sockets).toHaveLength(1);
    expect(check).not.toHaveBeenCalled();
    latest().close();
    await vi.advanceTimersByTimeAsync(500);
    expect(check).toHaveBeenCalledOnce();
    expect(sockets).toHaveLength(1);
    expect(view.status).toBe('offline');
    await vi.advanceTimersByTimeAsync(1000);
    expect(sockets).toHaveLength(2);
    deck.retry();
    deck.close();
    await vi.advanceTimersByTimeAsync(1000);
    expect(sockets).toHaveLength(2);
  });

  it('backs off after failures, caps the delay, and resets after a full sync', () => {
    const ws = synced();
    ws.close();
    expect(view).toEqual({ status: 'offline', controls: buttons() });
    deck.press('key-4');
    let count = sockets.length;
    for (const delay of [500, 1000, 2000, 4000, 8000, 10000, 10000]) {
      vi.advanceTimersByTime(delay - 1);
      expect(sockets).toHaveLength(count);
      vi.advanceTimersByTime(1);
      expect(sockets).toHaveLength(++count);
      expect(view.status).toBe('connecting');
      const current = latest();
      current.open();
      current.reply(welcome);
      current.reply(snapshot);
      current.dispatchEvent(new Event('error'));
      expect(current.readyState).toBe(3);
      expect(view.status).toBe('offline');
    }
    vi.advanceTimersByTime(10000);
    const next = latest();
    next.open();
    next.reply(welcome);
    next.reply({ ...snapshot, seq: 0 });
    next.render(1);
    expect(next.sent).toHaveLength(2);
    expect(view.status).toBe('online');
    next.close();
    vi.advanceTimersByTime(500);
    expect(latest()).not.toBe(next);
  });

  it('allows immediate manual retry and ignores events from replaced sockets', () => {
    const ws = synced();
    ws.close();
    deck.retry();
    expect(sockets).toHaveLength(2);
    const next = latest();
    ws.close();
    ws.render(2, [{ control: 'key-2', content: { type: 'clear' } }]);
    ws.dispatchEvent(new Event('error'));
    vi.advanceTimersByTime(1000);
    expect(sockets).toHaveLength(2);
    expect(view).toEqual({ status: 'connecting', controls: buttons() });
    next.open();
    next.reply(welcome);
    next.reply(snapshot);
    next.render(1);
    expect(view.status).toBe('online');
    vi.advanceTimersByTime(60000);
    expect(sockets).toHaveLength(2);
  });

  it.each(['open', 'welcome', 'snapshot', 'render', 'resync'])(
    'times out waiting for %s and retries',
    (stage) => {
      const ws = start();
      if (stage !== 'open') ws.open();
      if (['snapshot', 'render', 'resync'].includes(stage)) ws.reply(welcome);
      if (['render', 'resync'].includes(stage)) ws.reply(snapshot);
      if (stage === 'resync') {
        ws.render(1);
        ws.notify('state.delta', { stream: 'mock', seq: 15, changes: {} });
      }
      vi.advanceTimersByTime(10000);
      expect(ws.readyState).toBe(3);
      expect(view.status).toBe('offline');
      vi.advanceTimersByTime(500);
      expect(sockets).toHaveLength(2);
    },
  );

  it('recovers from a WebSocket constructor exception', () => {
    vi.stubGlobal('WebSocket', function UnreachableSocket() {
      throw new Error('unreachable');
    });
    const publish = vi.fn<(next: DeckView) => void>();
    expect(() => {
      deck = connectDeck(publish);
    }).not.toThrow();
    expect(publish).toHaveBeenLastCalledWith({ status: 'offline', controls: [] });
    vi.stubGlobal('WebSocket', FakeSocket);
    vi.advanceTimersByTime(500);
    expect(sockets).toHaveLength(1);
  });

  it('stops a failed press and never replays input after reconnect', () => {
    const ws = synced();
    vi.spyOn(ws, 'send').mockImplementationOnce(() => {
      throw new Error('network lost');
    });
    expect(() => {
      deck.press('key-2');
    }).not.toThrow();
    expect(view.status).toBe('offline');
    expect(ws.sent).toHaveLength(2);
    vi.advanceTimersByTime(500);
    const next = latest();
    next.open();
    next.reply(welcome);
    next.reply(snapshot);
    next.render(1);
    expect(next.sent).toHaveLength(2);
  });

  it('resyncs once when returning to the deck and blocks input until the new full render', () => {
    const ws = synced();
    const visibility = vi.spyOn(document, 'visibilityState', 'get');
    visibility.mockReturnValue('hidden');
    document.dispatchEvent(new Event('visibilitychange'));
    expect(ws.sent).toHaveLength(2);
    visibility.mockReturnValue('visible');
    document.dispatchEvent(new Event('visibilitychange'));
    document.dispatchEvent(new Event('visibilitychange'));
    expect(view.status).toBe('connecting');
    deck.press('key-4');
    expect(ws.sent).toHaveLength(3);
    expect(ws.sent[2]).toMatchObject({ method: 'state.snapshot' });
    ws.reply(snapshot);
    ws.render(2);
    expect(view.status).toBe('online');
  });

  it('suspends on pagehide, reconnects on cache restoration and handles network changes', () => {
    const ws = synced();
    window.dispatchEvent(new Event('pageshow'));
    expect(sockets).toHaveLength(1);
    expect(ws.sent).toHaveLength(2);
    window.dispatchEvent(new Event('pagehide'));
    expect(ws.readyState).toBe(3);
    vi.advanceTimersByTime(30000);
    expect(sockets).toHaveLength(1);
    window.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: true }));
    expect(sockets).toHaveLength(2);
    expect(view.status).toBe('connecting');
    window.dispatchEvent(new Event('offline'));
    expect(latest().readyState).toBe(3);
    expect(view.status).toBe('offline');
    window.dispatchEvent(new Event('online'));
    expect(sockets).toHaveLength(3);
  });

  it.each(['online', 'connecting', 'offline'])('close is final while %s', (phase) => {
    const ws = phase === 'connecting' ? start() : synced();
    if (phase === 'offline') ws.close();
    deck.close();
    const before = view;
    deck.close();
    deck.retry();
    deck.press('key-0');
    expect(ws.readyState).toBe(3);
    ws.dispatchEvent(new Event('error'));
    ws.receive(null);
    document.dispatchEvent(new Event('visibilitychange'));
    window.dispatchEvent(new Event('online'));
    window.dispatchEvent(new Event('offline'));
    window.dispatchEvent(Object.assign(new Event('pageshow'), { persisted: true }));
    expect(vi.getTimerCount()).toBe(0);
    expect(sockets).toHaveLength(1);
    expect(view).toBe(before);
  });
});
