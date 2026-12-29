# TypeScript surface SDK

The source entry point is `web/src/lib/api/simulator.ts`. It uses generated
types from `web/src/lib/gen`, the existing deck wire checks, and standard
WebSocket, AbortController and timer APIs. The example uses the web app's
`$lib` import alias.

```ts
import { connectSimulator, parseSurfaceManifest } from '$lib/api/simulator';

const pad = parseSurfaceManifest({
  id: 'desk-pad', kind: 'one-key', grid: { cols: 1, rows: 1 },
  controls: [{ id: 'mute', kind: 'button', at: { col: 0, row: 0 } }],
  display: { type: 'led' },
});
const button = document.createElement('button');
document.body.append(button);
const surface = connectSimulator(pad, (status, controls) => {
  button.disabled = status !== 'online';
  const light = controls[0]?.content;
  button.textContent = light?.type === 'led' && light.on ? '● Mute' : '○ Mute';
});
button.onclick = () => {
  for (const type of ['down', 'up'] as const) {
    surface.input({ surface: pad.id, control: 'mute', event: { type } });
  }
};
// On unmount: surface.close(); button.remove();
```

`parseSurfaceManifest` accepts decoded JSON, defaults omitted spans to one
cell, and throws for invalid IDs, kinds, grid geometry, overlapping controls,
or invalid display dimensions. Connecting validates and copies the manifest
again. Its `kind` identifies the device layout. The browser implementation
advertises `simulator` separately and uses the paired current-origin `/ws`
cookie. `connectSurface(pad, publish)` additionally passes `LayoutInfo | null`
as a third callback argument.

For a non-browser client with a WebSocket implementation that sends no
Origin, use the same source through a TypeScript bundler and pass a scoped
`surface:press` bearer token from the local credential store:

```ts
import { connectSurface } from '$lib/api/simulator';

const client = connectSurface(pad, (status, controls, layout) => {
  console.log(status, layout?.page, controls.length);
}, { url: 'wss://hub.example/surface', token });
// On shutdown: client.close();
```

Trust the hub certificate in the runtime. The credential goes in
`session.hello` only. Browser callers use cookie mode. Make a new connection
when credentials or the manifest change.

The callback receives the full control list in declaration order after
the layout snapshot, page metadata and initial render. Treat it as read-only.
LED `on`, RGB `rgb`, bitmap `asset` (a SHA-256 reference), and rich content
are hub decisions. `clear` removes the previous display, including on
input-only surfaces. Send raw `down`/`up`, signed encoder `turn` deltas or
normalized fader/touch `value` events. The hub owns gestures and bindings.

Input is dropped while disconnected, resynchronizing or awaiting a page
render, and for foreign or unknown controls. It is never queued or replayed.
A sequence gap requests another layout snapshot. Invalid or incomplete
renders, including duplicate or unknown control IDs, fail atomically and
trigger reconnect with backoff. Only `online` represents current controls.
Call `close()` to cancel timers, detach listeners and close the socket.
