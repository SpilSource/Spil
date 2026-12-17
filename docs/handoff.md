# Handoff: Milestone 0 (in progress)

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
| `crates/spil-platform-{linux,windows,macos}` | Linux and Windows: `Paths` and `Shell`. macOS: everything Unsupported. Windows tests have never run. |
| `crates/spil-hub` | `GET /api/health` → `{status, version, protocol_version}`, OpenAPI at `/api/openapi.json`. Binary `--bind` / `SPIL_BIND`, default `127.0.0.1:7420`. |
| `crates/spil-agent` | `spil-agent capabilities [--json]`. |
| `crates/spil-cli` | `spil [--hub URL] health\|version`. |
| `crates/spil-agent-core`, `spil-connector-sdk`, `spil-connectors`, `spil-surface-sdk` | Empty skeletons (doc line only), filled in by later milestones. |
| `xtask` | **Unfinished**; see below. |
| `web/` | Svelte 5 + Vite + strict TS. Hub status component, typed fetch client, vitest tests, gzipped bundle budget script (`pnpm size`, 250 KB). |
| `.github/workflows/ci.yml` | fmt, clippy `-D warnings`, `cargo xtask codegen --check`, tests, a 6-target build matrix, and web lint/typecheck/test/build/size. |

## Status at handoff

- All crates except `xtask` pass tests, clippy (`-D warnings`) and fmt.
- **`xtask` is deliberately red.** `xtask/src/tree.rs` has 8 tests and stub bodies, 6 failing on assertions. Until codegen exists, CI's `cargo xtask codegen --check` step fails, and `mod tree` is unused, so clippy warns about dead code in the xtask.
- `web/src/lib/gen/HealthResponse.ts` is hand-written and lacks `protocol_version`. Codegen will overwrite it.
- Web checks have not been re-run since the Rust changes in this session.

## Remaining M0 work, in order

1. **Implement `xtask/src/tree.rs`** until its tests pass:
   - `merge`: union of the source trees. Identical duplicates are kept once; the dump showed protocol and model both emit `GridSize.ts` and `serde_json/JsonValue.ts`, byte-identical. A duplicate with different content is a `Collision` naming the first and second source.
   - `diff`: sorted `missing` / `stale` / `changed` lists.
   - `read`: a missing root reads as an empty tree; keys use `/` separators.
   - `write`: the directory ends up holding exactly the tree, with empty subdirectories pruned.
2. **Write `xtask/src/render.rs`, test first:**
   - `methods_ts(&[MethodTs], available: &BTreeSet<String>) -> String` renders `RequestMethods` (`{ params; result }`) and `NotificationMethods` (`{ params }`) maps keyed by method name. It adds `import type` lines for identifiers in `params_ts`/`result_ts` that exist as top-level files.
   - `barrel(&Tree) -> String` renders an `index.ts` with `export type * from "./X";` per file, nested ones included (`./serde_json/JsonValue`).
3. **Write `xtask/src/codegen.rs` and `main.rs`** (clap: `codegen [--check]`):
   - Export each source into its own temp staging dir with `ts_rs::Config::new().with_large_int("number").with_out_dir(dir)`. Sources: `spil_protocol::export_typescript`, `spil_model::schema::export_typescript`, `spil_hub::export_typescript`. Read each dir back into a tree and remove it.
   - Merge the trees, then add `methods.ts`, `index.ts` and `README.md` ("generated, do not edit") to the TS tree.
   - Build the schema tree from `spil_model::schema::json_schemas()` as `<name>.schema.json`: pretty JSON with a trailing newline.
   - The repo root is `CARGO_MANIFEST_DIR/..`. Targets are `web/src/lib/gen/` and `schemas/`.
   - Normal mode calls `tree::write`. `--check` prints the drift and exits non-zero when there is any.
   - xtask's `Cargo.toml` already depends on `spil-hub`. It may need `schemars` for the `Schema` type.
4. **Run codegen and commit its output.** Then `cd web && pnpm check` must pass with the generated files (strict, `verbatimModuleSyntax`). The untagged and flattened `Message.ts`/`Response.ts` are the ones to watch (followup).
5. **Root `README.md`:** how to run the hub, agent, CLI, web dev server and codegen.
6. **Full verification:**
   - `cargo +stable fmt --all --check`, `clippy --workspace --all-targets -D warnings` and `test --workspace`;
   - cross-checks for `x86_64-pc-windows-msvc` and `aarch64-apple-darwin` on the agent and platform crates;
   - in `web/`: `pnpm format:check lint check test build size`.
7. **M0 report and stop for review:** what was built, how to run it, test status, decisions, and open questions. A license choice is still open.

## Notes for the next agent

- Mutation checks found 4 weak tests in this session; each now has a killing test. It is worth repeating a few hand mutations after each milestone, because the subagents' RED steps were mostly compile failures.
- rovo: a handler with no `State` extractor needs `#[rovo(state = AppState)]`, and the router is built with `Router::<AppState>::new()`.
- ts-rs: no `#[ts(export)]` attributes. Export only through each crate's `export_typescript(cfg)`.
