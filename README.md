# Spil

Spil is a self-hosted control deck for browsers and PCs. **Milestone 1** includes
a working Studio demo: 12 touch controls backed by a mock connector. Open two
tabs and press **Microphone** in one to see both change. The demo simulates
equipment; it doesn't access your real microphone, camera, or apps.

## Quickstart

Use Rust stable (1.94+) via rustup with `rustfmt` and `clippy`.
The web UI requires Node.js 26 or newer and pnpm 12.29.0.
Start each command block at the repository root.

**Build and start the single-binary hub:**

```sh
pnpm --dir web install --frozen-lockfile
pnpm --dir web build
cargo +stable run -j 4 --locked -p spil-hub --features embed-web
```

Open [the Studio deck](http://127.0.0.1:7420/) in two browsers. The hub saves
the current mock state, hub ID and action history in `spil.db` in the working
directory. Pass `-- --database :memory:` to run a disposable demo. Use one
hub process per database.

The default listener is loopback. For an iPad on a trusted LAN, append
`-- --bind 192.168.1.10:7420` with your computer's LAN IP and open that
address on the iPad. M1 uses HTTP without pairing: anyone who can reach the
hub can press the simulated controls. Device authentication and TLS are M3.

Open [the health endpoint](http://127.0.0.1:7420/api/health) to see
`"status": "ok"` and the hub and protocol versions. The hub also serves its
[OpenAPI document](http://127.0.0.1:7420/api/openapi.json).

**For frontend development**, start the API-only hub with
`cargo +stable run -j 4 -p spil-hub` and run Vite in another terminal:

```sh
cd web
pnpm install --frozen-lockfile
pnpm dev
```

Open the local URL printed by Vite. Vite proxies `/api` and `/ws` to
`http://127.0.0.1:7420`. Set `SPIL_HUB` to override the dev proxy target.

**Try the CLI and agent** in another terminal:

```sh
cargo +stable run -j 4 -p spil-cli -- health
cargo +stable run -j 4 -p spil-cli -- version
cargo +stable run -j 4 -p spil-agent -- capabilities --json
```

`spil health` queries the hub; `spil version` prints the local CLI version.
To change the address, use `--bind` or `SPIL_BIND` on the hub and `--hub` or
`SPIL_HUB` on the CLI.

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
pnpm exec tsc --strict --noEmit
pnpm test
pnpm build
pnpm size
pnpm exec playwright install --only-shell chromium
pnpm test:e2e
```

The browser test starts an isolated hub and Vite on loopback ports 17420 and
15173. After `pnpm build`, run `cargo +stable test -j 4 --locked -p spil-hub
--features embed-web` from the root to check the embedded assets too.

See the [build spec](docs/build-spec.md), [decisions](docs/decisions.md) and
[progress log](docs/progress.md) for scope and verification.
