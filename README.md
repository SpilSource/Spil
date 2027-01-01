# Spil

Spil is a self-hosted control deck for browsers and PCs. **Milestone 11** adds
[signed agent updates and packaged installs](docs/distribution.md). Connect
[MCP clients](docs/mcp.md) with scoped tools and human approval for changes.
Share [Git templates](docs/templates.md) with typed inputs, action review and profile export.
Control it with
[hotkeys and desktop launchers](docs/shortcuts.md), a [surface simulator](docs/surface-test.md)
and [Rust](docs/surface-sdk.md) and [TypeScript](docs/surface-typescript.md) SDKs. Connect
[OBS, Home Assistant, webhooks, Wake-on-LAN and external connectors](docs/connectors.md).
Use [pages, profiles and automatic switching](docs/profiles.md) with the
[tablet editor](docs/editor.md) and [Git-backed configuration](docs/config-cli.md). The default is
a working Studio demo: 12 touch controls backed by a mock connector. Open two
tabs and press **Microphone** in one to see both change. The demo simulates
equipment; it doesn't access your real microphone, camera, or apps.

## Quickstart

Use Rust stable (1.94+) via rustup with `rustfmt` and `clippy`.
The web UI requires Node.js 26 or newer and pnpm 12.29.0.
Building the audio agent or testing the full workspace on Linux needs the
ALSA, PipeWire and SPA development files, libclang and `pkg-config`. On
Debian/Ubuntu install `libasound2-dev libpipewire-0.3-dev libspa-0.2-dev
libclang-dev pkg-config`. See [PC audio setup](docs/audio-platforms.md).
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

The default listener is loopback. For an iPad or PC on the LAN, follow
[the pairing guide](docs/pairing.md) to set an admin password, choose an
HTTPS origin and enroll devices. A LAN bind requires an explicit origin.
On the secured hub, open `/?admin` to test the monitor and virtual microphone
separately. Open `/?deck=audio` to use the [soundboard](docs/soundboard.md).
Review paths and approve HTTPS hosts in [Asset sources](docs/asset-admin.md)
or use the [asset CLI](docs/assets-cli.md) on the hub.
Choose **Deck editor** to create reusable controls, preview a page and review
the diff. **Test saved button** runs its configured actions. **Undo** restores
the previous configuration in a new commit.
Create a profile with a home page and open **Pages** (`/?deck=layout`).
Navigation and automatic switching are independent on each tablet.
Open **Connectors and machine groups** in HTTPS Admin to set vault secrets,
review destinations and inspect live state keys. Try the
[Rust counter example](docs/connector-sdk.md) without any external services.
Use **Surface simulator** to try [custom layouts](docs/surface-layouts.md)
or [test a manifest](docs/surface-test.md) with `spil surface test pad.json`.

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

The `capabilities` command reports platform support. Omit `--json` for plain
text. Linux/Hyprland and Windows have desktop backends. macOS remains a stub.

### PC deck (local preview)

With the web UI built, stop the demo hub, then run in one POSIX shell:

```sh
export SPIL_AGENT_TOKEN="$(openssl rand -hex 32)"
cargo +stable build -j 4 --locked -p spil-agent -p spil-hub --features spil-hub/embed-web
target/debug/spil-hub --pc-members desk-linux,desk-windows &
hub_pid=$!
target/debug/spil-agent run --machine desk-linux
kill "$hub_pid"
```

Open [PC controls](http://127.0.0.1:7420/?deck=pc) while the agent is running.
Only the selected machine's supported actions are available. Ctrl+C stops
the foreground agent. For separate computers, use [paired mode](docs/pairing.md).
See [agent startup](docs/agent-startup.md) for Windows login, a systemd user
unit, tray approvals and optional shortcuts.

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
