# Handoff: Milestone 11

Read this first, then `docs/decisions.md` (why things are the way they are), `docs/followups.md` (known gaps) and `docs/design/asset-sources.md` (approved asset design).

## Working rules

- Build milestone by milestone (0–12) from the [build spec](build-spec.md). The user authorized continuous execution during M2: verify and record each review checkpoint, then continue.
- Strict TDD: watch a test fail on an assertion (not only on a compile error) before writing the code.
- Use the latest dependency versions, pinned in the root `Cargo.toml` `[workspace.dependencies]`. Crates use `x.workspace = true`.
- Rust: `cargo +stable ...` with `-j 4`. Do not set `CARGO_TARGET_DIR`.
- No `unwrap`/`expect` outside tests, no `todo!()`, no comments that restate code. thiserror in libraries, anyhow in binaries. Never `any` in TS.
- Core crates must not depend on platform or connector crates.
- The hub API uses `rovo`. Browser sessions use `session-guard` (from M3). Post-quantum crypto choices are listed in `decisions.md`.
- Commits use Conventional Commits.

## Layout

| Path | State |
|---|---|
| `crates/spil-protocol` | Done: JSON-RPC envelope, version negotiation, handshake, capabilities, surfaces, state stream (`SequenceTracker`), actions, input, render, `AssetHash`, method table (`methods::method_ts_signatures`), `export_typescript`. |
| `crates/spil-model` | Done: config model (ids, assets, secrets, conditions with Kleene logic, buttons, pages, profiles, contexts, machines, validation), `schema::json_schemas()`, `schema::export_typescript`. |
| `crates/spil-platform` | Done: platform traits, `Unsupported`, `Platform` bundle with `capabilities()`, `fakes` feature. |
| `crates/spil-platform-{linux,windows,macos}` | Linux and Windows: desktop media, volume, input, focus, tray, notifications, paths and shell. macOS: Unsupported by design. |
| `crates/spil-hub` | `/api/health`, `/api/openapi.json`, `/ws`, demo connector, authoritative state and SQLite journal. `--bind` / `SPIL_BIND` default `127.0.0.1:7420`, `--database` default `spil.db`. `embed-web` serves the built deck. |
| `crates/spil-agent`, `spil-agent-core` | `capabilities [--json]`, `run --machine desk`, outbound connection, local approval, dispatch and state. |
| `crates/spil-pki`, `spil-discovery`, `spil-pair` | Hub CA and pinned TLS, DNS-SD, channel-bound SPAKE2 with key confirmation. |
| `crates/spil-auth`, `spil-vault` | SQLite session-guard store, admin password, WebAuthn and encrypted hub secrets. |
| `crates/spil-assets`, `spil-fetch`, `spil-resolve` | Confined CAS, policy-checked downloads, typed source planning, reviewed resolution and audit. |
| `crates/spil-media`, `spil-audio` | Bounded decoders, hub-only visual validation, PC route detection and playback. |
| `crates/spil-config-files`, `spil-history`, `spil-config` | Bounded YAML + JSON, Git history, revision-bound plan/apply and undo. |
| `crates/spil-cli` | Hub health and version; local `assets`, `audit`, `validate`, `plan`, `apply`, `revision` and `undo`. |
| `crates/spil-connector-sdk`, `spil-connectors`, `spil-surface-sdk` | Connector workers, HA, OBS, webhook, WoL, external WSS clients and runnable counter and terminal examples. |
| `xtask` | `cargo +stable xtask codegen [--check]` generates and verifies the TS contracts and JSON Schemas. |
| `web/` | Svelte 5 + Vite + strict TS. Responsive Studio deck, WebSocket client, Vitest, Playwright and a strict gzipped JS+CSS budget below 250 KB. |
| `.github/workflows/ci.yml` | fmt, clippy `-D warnings`, codegen drift, Rust tests, six-target builds embedding one Vite artifact, frontend checks and Playwright. |

## M11 review

[Distribution](distribution.md) covers release signing, packaging and rollout.
`spil-update` owns the signed format and offline signer; `security/updates.rs`
and `spil-agent/src/update/` implement mirroring and supervised replacement.
Run `python3 scripts/test-mirror.py` before a release, then rebuild with the
release public key. The smoke test compiles a disposable verification key.

## M10 review

[MCP](mcp.md) uses `crates/spil-mcp` for SDK transport and typed dispatch,
`spil-hub/src/security/mcp.rs` for scoped tokens and `spil-hub/src/config/mcp/`
for short-lived proposals. Only the HTTPS admin decision handler can apply one.

[Templates](templates.md) share the CLI and HTTPS Admin plan/apply pipeline.
`crates/spil-templates` owns Git transport, package validation, merge, effect
review and export. The watcher only reads the local materialization. Check
`templates/example/` for the smallest end-to-end template and `spil.lock`
for a linked install's upstream baseline.

The [quickstart](../README.md) covers all three binaries, the web UI, generation and checks.
The [progress log](progress.md) records verification and implementation commits.
Try pressing a key with two browser tabs open, closing and reopening a tab, then
restarting the hub against the same SQLite file. State and hub identity persist.

The [agent guide](agent-startup.md) covers user-session startup, optional PC
controls and local policy. `/?deck=pc` selects the `pc` stream. Follow the
[pairing guide](pairing.md) for a secure deployment. `--origin` enables the
private device registry and is mandatory off loopback. `/?admin` manages
enrollment and access. Use `spil-agent run --machine desk --paired` after
enrollment. The local demo and bootstrap token are for loopback only.

On the secured hub, open **Audio setup** from Admin and follow the
[soundboard guide](soundboard.md). See [source review](asset-admin.md)
and [CLI imports](assets-cli.md) for vendoring and maintenance. Keep
`spil.private` outside `spil.d`. Follow [the editor walkthrough](editor.md)
or [CLI review](config-cli.md). The watcher keeps the last valid configuration.
Runtime actions use the hash-only revision in `Editor::active`; authoring
and Git keep the original paths, URLs and pins.

Open [Pages](profiles.md) on two paired devices. Each layout session
renders an effective profile over the shared mock and PC snapshots.
`layout/snapshot.rs` projects connector state, checks capabilities and routes
calls. `layout/navigation.rs` owns automatic switching and the page stack.
The editor and configured surfaces share the per-button scheduler.

Follow [connector setup](connectors.md) for hub workers and [OBS](obs.md)
for the PC. `connectors.rs` owns the reviewed destinations and generations.
The [SDK](connector-sdk.md) wraps Tokio workers with the same interface as
external links. `spil-hub/tests/connectors/` exercises these across real TLS.

For [custom surfaces](surface-layouts.md) try `/?admin&simulator`, the
[CLI conformance check](surface-test.md) and [desktop shortcuts](shortcuts.md).
`session/` handles manifest input, display adaptation and frame-bound asset
access. Native surfaces connect to `/surface` with a press-only bearer.

Review the six-target CI matrix after publishing. The project license is still undecided.

## Notes for the next agent

- M0 mutation checks found four weak tests, now covered. Use assertion failures, including negative paths, when changing behavior.
- rovo: a handler with no `State` extractor needs `#[rovo(state = AppState)]`, and the router is built with `Router::<AppState>::new()`.
- ts-rs: no `#[ts(export)]` attributes. Export only through each crate's `export_typescript(cfg)`.
