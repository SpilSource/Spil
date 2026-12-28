# Write a Rust connector

The [counter example](../crates/spil-connector-sdk/examples/counter.rs) runs
as a separate process. A press calls `increment` with `{}` and updates the
live label `counter.count`. The count survives reconnects and resets to zero
when the process restarts.

## Run the example

1. Start a [secured HTTPS hub](pairing.md). Generate a separate random token
   for this connector in a password manager (at least 32 ASCII letters or
   digits). Store it in the hub's connector vault as `counter_token`. The
   authenticated admin API is `POST /api/connectors/secret`, JSON fields
   `name` and `value`, with the hub's exact `Origin` and `X-Spil-CSRF: 1`.
   Use the same token locally for `SPIL_CONNECTOR_TOKEN`. Keep the token
   out of YAML, command arguments, URLs and logs.
2. Save `spil.d/connectors/counter.yaml` on the hub:

   ```yaml
   type: external
   id: counter
   token: { secret: counter_token }
   ```

   Only the exact configured ID may use this credential. The hub resolves
   the reference locally. Use a different secret for each connector.
3. From the workspace root, in Bash, set the URL for your hub. Copy its
   **leaf** `fingerprint` from the hub terminal (64 lowercase hexadecimal
   digits, distinct from `ca_sha256`).

   ```bash
   export SPIL_CONNECTOR_URL=wss://spil.local:7420/connector
   read -rp 'Hub fingerprint: ' SPIL_CONNECTOR_PIN
   read -rsp 'Counter token: ' SPIL_CONNECTOR_TOKEN
   export SPIL_CONNECTOR_PIN SPIL_CONNECTOR_TOKEN
   cargo +stable run -j 4 -p spil-connector-sdk --example counter
   unset SPIL_CONNECTOR_TOKEN
   ```

   Leave the process running. For a development fake only, use a numeric
   loopback address such as `ws://127.0.0.1:7420/connector` and unset
   `SPIL_CONNECTOR_PIN`. A pinned connection never falls back to plaintext.
4. Save `spil.d/buttons/add-one.yaml`:

   ```yaml
   id: add-one
   label: ["Count: ", { state: counter.count }]
   actions:
     - { connector: counter, action: increment, params: {} }
   ```

   [Place the button on a page](editor.md), apply and press it. The label
   should change from **Count: 0** to **Count: 1**. Disconnect the process
   to see the value become unknown. After rotating the vault secret, restart
   the example with the new token. After changing certificates, verify the
   new fingerprint at the hub before updating the pin.

## Implement a worker

`spil_connector_sdk::Connector` is object-safe. Both a built-in worker and
a hub-side proxy for an external connector can expose `Arc<dyn Connector>`.
`ChannelConnector::new(id, capabilities, actions, state)` adapts existing
channels. The [trait](../crates/spil-connector-sdk/src/lib.rs) uses
`spil_protocol` declarations and messages throughout.

- `id()` is one lowercase source ID. `capabilities()` declares relative
  action IDs, parameter JSON Schemas, side effects, typed state keys and
  events. The hub qualifies `count` as `counter.count`.
- `actions()` returns a bounded Tokio `mpsc::Sender<ActionRequest>`.
  Each request is an `ActionInvoke` and a `oneshot::Sender<ActionPhase>`.
  Check for a closed reply before starting queued work. Validate the action
  and parameters in the worker, then reply once with `Done` or `Failed`.
- `state()` returns a watch receiver. Publish the entire current map as
  `Some(Arc<BTreeMap<String, StateValue>>)` and `None` when offline. An
  online action-only worker publishes an empty map. A watch update can
  coalesce changes; publish transient facts through `with_events` and
  a bounded Tokio broadcast channel of `ConnectorEvent` instead.
- `search(&CatalogQuery)` uses `catalog_search(&Capabilities, &CatalogQuery)`
  by default. It matches IDs and titles case-insensitively in declaration
  order, by kind, with a 256-byte search string and 1–100 results. Pass
  `next_cursor` back unchanged with the same query until absent. For large
  catalogs, advertise `CatalogInfo { searchable: true, ... }` and override
  `search` to page a local index without putting all entries in the hello.

## External transport

`Client::new(url, pin, SecretString::new(token))` validates configuration.
`client.run(&connector)` connects outbound to `/connector` using the
`spil-pki` pinned TLS client. Drop the future to stop. `ClientError` omits
peer error text, credentials and action parameters.

The SDK sends `session.hello` with `role: connector`, `kind` equal to the
configured ID and a bearer credential. A welcome must negotiate the protocol
and return that same `node_id`; no scopes are required. The hub requests
`state.snapshot` for that ID to subscribe. Only then are changed keys sent
as sequenced `state.delta` notifications. Removed keys become `Unknown`.
Another snapshot request resynchronizes the stream. Messages are limited
to 64 KiB. Declared events use `event.emit`; search uses `catalog.search`.

An `action.invoke` gets an acknowledgement, `accepted`, normally `running`,
then one terminal lifecycle notification. Up to eight calls may be pending.
A busy or offline worker, a dropped or invalid reply, or a 30-second timeout
fails the action. Worker error text stays local. A disconnect drops pending
replies; an already started effect may still complete. The SDK reconnects
with backoff and fresh state, never resends work or old events, and rejects
the last 4,096 invocation IDs across reconnects within a run. The hub must
issue unique IDs and never retry an uncertain invocation.

Run the local WebSocket and pinned TLS fakes, catalog tests and example test
without a hub or credentials:

```sh
cargo +stable test --offline -j 4 -p spil-connector-sdk --all-targets
```
