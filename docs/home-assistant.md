# Home Assistant

The hub connects to Home Assistant’s [WebSocket API](https://developers.home-assistant.io/docs/api/websocket/).
Use a dedicated Home Assistant user with access to the entities and services
you want Spil to control. In that user’s profile, open **Security → Long-lived
access tokens** and create a token for the hub. Store the token as a hub
secret, for example `ha_token`. Keep it out of button YAML and URLs.

Set the trusted endpoint to the full WebSocket URL, for example
`wss://ha.example.org/api/websocket`. The hub verifies the certificate and
hostname using platform trust. For a private CA, trust it on the hub.
`ws://127.0.0.1:8123/api/websocket` also works for a local instance; `ws://`
sends the token in cleartext. The connector uses a direct connection and
rejects redirects, credentials in the URL, query strings and fragments.

Use [Admin](connectors.md) or save `spil.d/connectors/ha.yaml`:

```yaml
type: home_assistant
id: ha
url: wss://ha.example.org/api/websocket
token: {secret: ha_token}
```

## Example button

With connector ID `ha`, this button calls `light.turn_on` and reflects the
actual lamp state, including changes made outside Spil:

```yaml
id: desk-light
label: Desk light
actions:
  - connector: ha
    action: call_service
    params:
      domain: light
      service: turn_on
      target: { entity_id: light.desk }
      service_data: { brightness_pct: 65 }
active_when: { state: ha.light.desk, eq: true }
```

`domain` and `service` are required. Use lowercase letters, digits and
underscores. `target` selects one entity by `entity_id`. Omit it for an
untargeted service. `service_data` is an optional JSON object; Home Assistant
validates its fields for the chosen service. Calls have a **network** side
effect and run with the token owner’s permissions.

## State and recovery

The connector subscribes to `state_changed` before fetching `get_states`.
It merges changes received during the fetch and then publishes a live catalog
keyed by entity ID. For conditions, prefix the ID with the connector ID:
`{ state: ha.sensor.co2, gt: 1000 }`. Numeric sensor, number, counter and
zone readings become numbers. `on`/`off` and `true`/`false` become booleans
except on text and select entities. Other values stay strings. `unknown`
and `unavailable` map to unknown. Removed entities leave the catalog.
Attributes are discarded.

The catalog is offline until synchronization completes. On disconnect the
hub clears it and reconnects with delays from 1 to 30 seconds. If it stays
offline, check the endpoint, certificate trust, token and WebSocket upgrade
support on any reverse proxy. Startup has a 20-second deadline. The limit
is 20,000 entities and 16 MiB per inbound WebSocket message.

Offline calls fail immediately. Up to 32 calls can be outstanding, each at
most 64 KiB on the wire. A service reply must arrive within 15 seconds.
If the connection drops or the reply times out, Home Assistant may already
have run the service. Spil never replays it. Check the entity before trying
again.
