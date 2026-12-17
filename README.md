# Spil

Spil is a cross-platform system for configurable control decks. **Milestone 0**
defines the protocol and configuration model. You can check hub health from the
web UI or CLI and inspect the capabilities of the local machine with the agent.

## Quickstart

Use the latest Rust stable via rustup with `rustfmt` and `clippy`.
The web UI requires Node.js 26 or newer and pnpm 12.29.0.
Start each command block at the repository root.

**Start the hub** and leave it running:

```sh
cargo +stable run -j 4 -p spil-hub
```

Open [the health endpoint](http://127.0.0.1:7420/api/health) to see
`"status": "ok"` and the hub and protocol versions. The hub also serves its
[OpenAPI document](http://127.0.0.1:7420/api/openapi.json).

**Start the web UI** in a second terminal:

```sh
cd web
pnpm install --frozen-lockfile
pnpm dev
```

Open the local URL printed by Vite. The page should show **Connected** and
the hub version. Vite proxies `/api` to `http://127.0.0.1:7420`.

**Try the CLI and agent** in another terminal:

```sh
cargo +stable run -j 4 -p spil-cli -- health
cargo +stable run -j 4 -p spil-cli -- version
cargo +stable run -j 4 -p spil-agent -- capabilities --json
```

`spil health` queries the hub; `spil version` prints the local CLI version.
To change the address, use `--bind` or `SPIL_BIND` on the hub and `--hub` or
`SPIL_HUB` on the CLI. Update the proxy in [web/vite.config.ts](web/vite.config.ts)
if you move the hub.

The agent reports local capabilities and exits. Omit `--json` for plain text.
Linux and Windows support `paths` and `shell`; macOS currently reports all
capabilities as unsupported.

## Code generation

After changing Rust protocol, model, or hub API types, regenerate the TypeScript
definitions in `web/src/lib/gen/` and JSON Schemas in `schemas/`:

```sh
cargo +stable xtask codegen
```

Both directories are checked in. CI uses the `cargo +stable xtask codegen --check`
alias to detect differences without rewriting files.

## Checks

```sh
cargo +stable fmt --all --check
cargo +stable clippy -j 4 --workspace --all-targets --locked -- -D warnings
cargo +stable xtask codegen --check
cargo +stable test -j 4 --workspace --locked
```

With the web dependencies installed, run the size check after the build:

```sh
cd web
pnpm format:check
pnpm lint
pnpm check
pnpm test
pnpm build
pnpm size
```
