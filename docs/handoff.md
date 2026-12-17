# Handoff: Milestone 0 (ready for review)

State as of 2026-12-17. Read this first, then `docs/decisions.md` (why things are the way they are), `docs/followups.md` (known gaps) and `docs/design/asset-sources.md` (approved asset design).

## Working rules

- Build milestone by milestone (0–12) from the original build spec. Stop for review after each milestone.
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
| `crates/spil-platform-{linux,windows,macos}` | Linux and Windows: `Paths` and `Shell`. macOS: everything Unsupported. Native Windows verification is pending CI. |
| `crates/spil-hub` | `GET /api/health` → `{status, version, protocol_version}`, OpenAPI at `/api/openapi.json`. Binary `--bind` / `SPIL_BIND`, default `127.0.0.1:7420`. |
| `crates/spil-agent` | `spil-agent capabilities [--json]`. |
| `crates/spil-cli` | `spil [--hub URL] health\|version`. |
| `crates/spil-agent-core`, `spil-connector-sdk`, `spil-connectors`, `spil-surface-sdk` | Empty skeletons (doc line only), filled in by later milestones. |
| `xtask` | `cargo +stable xtask codegen [--check]` generates and verifies the TS contracts and six JSON Schemas. |
| `web/` | Svelte 5 + Vite + strict TS. Hub status component, typed fetch client, Vitest tests, gzipped bundle budget script (`pnpm size`, 250 KiB). |
| `.github/workflows/ci.yml` | fmt, clippy `-D warnings`, `cargo xtask codegen --check`, tests, a 6-target build matrix, and web lint/typecheck/test/build/size. |

## M0 review

The [quickstart](../README.md) covers all three binaries, the web UI, generation and checks.
The [progress log](progress.md) records the baseline failures and verification. The asset model
now includes lockfile v1 and typed asset parameter declarations. Storage, fetching and resolution
belong to later milestones.

- **Rust:** 341 tests passed on macOS, with formatting, Clippy (`-D warnings`) and generated-file checks clean. Agent and platform cross-checks passed for Windows x64 and macOS ARM64.
- **Web:** frozen install, formatting, lint, Svelte diagnostics, strict TypeScript, 18 tests, production build and gzip budget passed.
- **Review:** check the six-target CI matrix after publishing the commits. A project license is still undecided. The original build spec is missing from this checkout; obtain it before starting M1.

## Notes for the next agent

- Mutation checks found 4 weak tests in this session; each now has a killing test. It is worth repeating a few hand mutations after each milestone, because the subagents' RED steps were mostly compile failures.
- rovo: a handler with no `State` extractor needs `#[rovo(state = AppState)]`, and the router is built with `Router::<AppState>::new()`.
- ts-rs: no `#[ts(export)]` attributes. Export only through each crate's `export_typescript(cfg)`.
