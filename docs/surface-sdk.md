# Rust surface SDK

A surface declares controls, displays the hub's render and forwards raw input.
The hub handles permissions, bindings, gestures, navigation and actions.

## Run a four-key terminal deck

Use a secured hub with configured pages. In HTTPS Admin select **New surface
token**, enter a device name and optionally restrict the profile and button
IDs. Select **Generate token** and save the token and hub fingerprint before
closing. The token grants only `surface:press`. Revoke it from Devices.
Export the token as `SPIL_SURFACE_TOKEN` from your
secret store, then from the repository root run:

```sh
export SPIL_HUB=spil.local:7420
export SPIL_FINGERPRINT='<64 lowercase hex digits>'
cargo +stable run -j 4 -p spil-surface-sdk --example terminal
```

Wait for the profile and labels. Enter `1` through `4` and press Return to
send a down/up pair. `home` and `back` request navigation; `quit` exits.
The [complete example](../crates/spil-surface-sdk/examples/terminal.rs)
uses the public SDK and Tokio. It needs no hub code or local action config.

## Integrate a surface

Add a path dependency on `crates/spil-surface-sdk` and run within a Tokio
runtime with networking and time enabled. Protocol types are re-exported
through `spil_surface_sdk::protocol`. Build a `SurfaceDecl` with a stable
surface ID, kind, grid, display tier and unique control IDs and positions.

```rust
use spil_surface_sdk::{Render, SecretString, SurfaceClient};

let client = SurfaceClient::connect(&hub, &fingerprint, SecretString::new(token), manifest)?;
let mut view = client.watch();
view.wait_for(Render::online).await?;
client.tap("1").await?;
```

- `connect` accepts `HOST:PORT`, an HTTPS origin or `wss://host:port/surface`.
  It validates configuration synchronously and starts pinned TLS in the
  background. `from_socket(socket, token, manifest)` runs a single session on
  a caller-authenticated `tokio_tungstenite::WebSocketStream<S>`.
- `watch()` returns `tokio::sync::watch::Receiver<Render>`. Read
  `borrow_and_update()` initially and after each `changed().await`. Release
  the borrow before awaiting anything else. `controls` is the accumulated
  map keyed by `ControlId`; `Clear` blanks a slot. Layout metadata may change
  independently. Use `online()` to enable input and `error` for diagnostics.
- `input(id, InputKind::Down)` and `input(id, InputKind::Up)` preserve hold
  timing. `tap(id)` sends both events in order. `select(LayoutSelect::Home)`
  and other selections affect this session. Awaiting these calls confirms a
  socket write, not delivery or action success. Use `try_input` or `try_tap`
  from synchronous callbacks; they only confirm admission to the bounded
  queue. Unknown controls, offline input and full queues return errors.
- Keep a client handle alive; dropping the last clone stops the task. After
  a disconnect, `connect` retries from 500 ms up to 10 s. Each connection
  sends a new `session.hello` and requests `state.snapshot` for `layout`.
  Sequence gaps trigger a new snapshot. Input is disabled until a full
  render arrives. Pending commands are discarded across these boundaries.
  Never retry a press on behalf of the user.
