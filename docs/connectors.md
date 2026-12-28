# Connect a service

1. On a [secured hub](pairing.md), sign in at `/?admin` and open
   **Connectors and machine groups**. Choose **Set secret** for each credential.
   The name is a reference, for example `ha_token`. The value goes immediately
   into the encrypted vault. Replacing it reconnects affected workers and
   disconnects external clients using the old value.
2. Select **Add connector**, choose the kind and give it a unique short ID.
   Use lowercase letters, digits, hyphens and underscores. `mock`, `pc`, `obs`
   and machine group or member names are reserved. Keep credentials, queries
   and fragments out of URLs. **Save connector** stages the draft.
3. Use **Plan changes**, review the destination and secret names, enter a commit
   message and **Apply changes**. Alternatively put one YAML file per connector
   under `spil.d/connectors/`. Valid local edits take effect automatically.
4. Choose **Refresh status**. HA and external workers become online only after
   the first synchronized snapshot. For webhooks and Wake-on-LAN, online means
   configured, not confirmation that the destination will respond.
5. In **Deck editor**, add an invocation to a button. Select the connector and
   action, then set the fields. Use **Find connector state** to search beyond
   the first 50 keys. **Use** adds a key to the condition and readout pickers.
   Apply the button, then use **Test saved button** to run its real action.

| Service | Setup |
|---|---|
| [OBS Studio](obs.md) | Opt in locally with `spil-agent run --machine desk --paired --obs 127.0.0.1:4455`. No hub connector file. |
| [Home Assistant](home-assistant.md) | Use the full WebSocket endpoint with a dedicated token. |
| [Webhooks and Wake-on-LAN](webhooks.md) | One destination and secret allowlist per webhook; named MAC and UDP address per wake member. |
| [External Rust worker](connector-sdk.md) | Run the counter example against the pinned hub. |

Hub destinations are trusted administrative settings. Whole-deck editors
can author actions for configured services, including calls with the rights
of a service token. Give a tablet only the profiles and buttons it needs if
it should only press existing controls. The hub resolves webhook references
only for that destination's allowlist. Neither the editor nor the action
journal receives resolved secret values. HTTP-only mode disables connectors.
