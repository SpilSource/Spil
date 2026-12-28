# Webhooks and Wake-on-LAN

Both actions run on the hub and declare the `network` side effect. The local
operator sets the destinations. Use the connector IDs from that setup in your
button's `actions` list; `doorbell` and `wol` here are examples.

## Send a webhook

Configure `doorbell` with the full endpoint, for example
`https://receiver.example.org/api/ring`. Use a separate connector for each
endpoint. Keep credentials out of the URL and button YAML. Store the complete
`Authorization` header value (including the `Bearer ` prefix if required) in
the hub vault as `doorbell_auth`.

Use [Admin](connectors.md) or save `spil.d/connectors/doorbell.yaml`:

```yaml
type: webhook
id: doorbell
url: https://receiver.example.org/api/ring
secrets: [{secret: doorbell_auth}, {secret: bell_recipient}]
```

In the button:

```yaml
actions:
  - connector: doorbell
    action: send
    params:
      method: POST
      headers:
        Authorization: {secret: doorbell_auth}
        X-Source: deck
      body:
        event: ring
        recipients:
          - token: {secret: bell_recipient}
            repeat: 2
```

`method` defaults to `POST`; use uppercase `GET`, `POST`, `PUT`, `PATCH` or
`DELETE`. `headers` is an optional map. Each value is a string or a single
`{secret: id}` object. `Authorization`, `Cookie` and `X-API-Key` require a
reference. A supplied `body` is JSON, including top-level strings
and explicit `null`. Omit it for no body. The default content type for a body
is `application/json`.

A secret reference replaces a whole header value or JSON value, including
inside arrays. JSON escaping is automatic. A string such as
`"Bearer {secret: token}"` stays literal. Objects containing a `secret` key must be exact
references with a valid Spil ID. Missing secrets fail before transmission.
Use HTTPS for secrets. HTTP allows references only on IPv4 or IPv6 loopback
or the exact name `localhost`, which the connector pins to loopback.

The hub sends directly, without proxies, redirects or retries. Only a 2xx
status succeeds. Response bodies are discarded; errors report no payload,
credentials or URL. Connection timeout is 3 seconds, total timeout 10 seconds.
The URL is limited to 2,048 bytes. Use up to 32 headers (16 KiB combined),
with distinct case-insensitive names. Routing, framing and hop-by-hop fields
such as `Host`, `Content-Length` and `Connection` are reserved. Keep JSON
within 64 KiB and 32 nesting levels. Limits apply before and after substitution.

## Wake a machine

`spil.d/connectors/wol.yaml`:

```yaml
type: wake_on_lan
id: wol
members:
  desk-pc: {mac: "02:11:22:33:44:55", destination: "192.168.1.255:9"}
```

In the button:

```yaml
actions:
  - connector: wol
    action: wake
    params: {member: desk-pc}
```

The hub looks up the member's MAC and IPv4 UDP destination locally. Use six
colon-separated hex byte pairs, for example `02:11:22:33:44:55`.
For a machine on `192.168.1.0/24`, a typical destination is the subnet
broadcast address `192.168.1.255:9`. Enable Wake-on-LAN in the machine's
firmware and network adapter. The hub must be able to reach that subnet.
Success means the hub sent one magic packet; check machine presence separately
to confirm startup.
