# Test a surface manifest

Save a single protocol `SurfaceDecl` as `pad.json`:

```json
{
  "id": "desk",
  "kind": "two-key",
  "grid": {"cols": 2, "rows": 1},
  "controls": [
    {"id": "left", "kind": "button", "at": {"col": 0, "row": 0}},
    {"id": "right", "kind": "button", "at": {"col": 1, "row": 0}}
  ],
  "display": {"type": "rich"}
}
```

```sh
spil surface test pad.json
```

This runs offline. It checks IDs, control kinds, zero-based grid positions,
spans (`w` and `h` default to one), overlap and display tier. Controls can be
`button`, `encoder`, `fader` or `touch`. Displays can be `none`, `led`,
`rgb_led`, `bitmap` (`w` and `h` each 1–256) or `rich`.
For a browser preview, open **Surface simulator** in Admin, paste the
manifest, then choose **Connect**. Simulator input runs real bindings.

An in-memory fixture exchanges JSON-RPC messages with the test client. It
exercises a complete render, a partial change, an undeclared control and a
sequence gap. The client must ignore unknown controls, request a fresh
snapshot and start over on reconnect. This tests the declaration and wire
contract; it doesn't drive a physical device.

## Check a running hub

Use a surface token with `surface:press` in the `SPIL_SURFACE_TOKEN`
environment variable. Obtain the serving certificate's SHA-256 fingerprint
from the hub operator (64 lowercase hex digits). With that value in
`HUB_FINGERPRINT`, run:

```sh
spil surface test pad.json --hub spil.local:7420 --fingerprint "$HUB_FINGERPRINT"
```

Use a host and port, for example `[::1]:7420`. The client checks the TLS pin
before sending the token in `session.hello` over `wss://HOST:PORT/surface`.
It requests `state.snapshot` for `layout`, then expects `layout.changed`
and a full `render.diff` for this surface. It sends a single **up** for an
ID absent from the declaration and requests another snapshot to check the
connection still works. It never sends a down, a declared input or an action
request. Finally it disconnects, authenticates again and checks a fresh
render. No live state change is required.

A failed check exits nonzero. For a TLS failure, verify the host, port and
current leaf fingerprint. For a rejected hello, check the token, its scope
and whether this hub supports native surfaces. An incomplete render means
the hub omitted a declared control; even unused controls need a `clear`
entry in a full render.
