# Connect an MCP client

1. Start a [secured hub](pairing.md). Trust its CA on the client and use the exact hostname and port configured by `--origin`.
2. Open `/?admin` → **MCP** → **New MCP token**. Give the client a name and select only the scopes it needs. Copy the token before closing the dialog.
3. Configure the client for Streamable HTTP at the displayed `/mcp` URL, with `Authorization: Bearer …` on every request. Keep the token in the client's secret store. To revoke it, find the client under **Devices** and choose **Revoke**. Issue a new token to change scopes.

This is a stateless, non-browser endpoint. It accepts `POST`, JSON requests and `Accept: application/json, text/event-stream`. A browser Origin, cookies, an HTTP URL, a surface token or a different Host fails authentication. Use `tools/list` to see the schemas available to the current token.

## Try a read

With `SPIL_ORIGIN` set to the HTTPS origin and `SPIL_MCP_TOKEN` set to a read token, use this diagnostic from a machine that trusts the hub:

```sh
curl --fail-with-body --silent --show-error "$SPIL_ORIGIN/mcp" \
  -H "Authorization: Bearer $SPIL_MCP_TOKEN" \
  -H 'Content-Type: application/json' \
  -H 'Accept: application/json, text/event-stream' \
  -H 'MCP-Protocol-Version: 2025-11-25' \
  --data '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_state","arguments":{"key":"mock.mic"}}}'
```

`unknown` means the source cannot currently supply a value. A known `false` is different. List tools accept optional `query` and zero-based `offset`, returning `items`, `total` and `offset` with up to 50 matches per page.

| Scope | Tool | Arguments |
|---|---|---|
| `mcp:read` | `get_schema` | `{}` → configuration schema and current `base` revision |
| | `list_state_keys`, `list_actions`, `list_buttons`, `list_profiles` | e.g. `{"query":"mic","offset":0}` |
| | `get_state` | `{"key":"mock.mic"}` |
| `mcp:execute` | `press` | `{"profile":"desk","button":"light"}` for a placed, effective button |
| | `run_action` | `{"call":{"connector":"mock","action":"toggle","params":{"key":"mic"}}}` |
| `mcp:edit` | `propose_config_change` | `base` and a complete `config` object matching the schema |
| | `install_template` | `request` with `base`, `name`, `source`, `commit`, `inputs` and `mode` |

Scopes are independent. Execute runs immediately; use a read-only token for inspection. Press uses the same scheduler as the deck. Navigation requires a surface. Shell and input stay disabled by default and each new or changed command requires local approval on the PC.

## Review a change

Provide a current snapshot when proposing a whole-tree edit: omitting an existing object proposes its removal. Template links and pins must be preserved. For [templates](templates.md), use `github:` or `https://`, the full commit from inspection, and `linked`, `ejected` or `eject` mode.

Both edit tools return a pending proposal ID, base, changed paths and number of required approvals. They cannot commit. In **Admin → MCP**, reload proposals, choose **Review proposal**, inspect the caller, diff, assets and each action including its parameters. Check every new or changed action and choose **Approve proposal**, or **Reject proposal**.

Pending reviews expire in ten minutes or on hub restart. Revocation prevents approval. A moved branch, changed files or a new revision requires a fresh review. Successful changes go through the normal Git history and [undo](editor.md).

The hub accepts up to 1 MiB per request. Shared per-minute limits are 240 reads, 60 executions and 12 edit calls. If a call times out, check the state and audit before repeating an action.
