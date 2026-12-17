# Spil progress log

## 2026-12-17 · Milestone 0

- **Baseline:** `1c26f3f` on `main`, clean checkout. [CI run 49956189745](https://github.com/SpilSource/Spil/actions/runs/49956189745) failed on `xtask` visibility and dead code, a macOS-only unused import, and pnpm's frozen lockfile check.
- **Audit:** the handoff's remaining codegen, frontend and documentation work also needs the lockfile model and asset parameter declaration from the approved asset design.
- **Work split:** six parallel agents handled tree operations, TS rendering, asset types, platform/CLI coverage, web tooling and the quickstart. Integration covered codegen, committed artifacts and final verification.
- **Assertion failures reproduced:** missing `HealthResponse.ts`, successful checks on absent output, silently accepted `--chek`, and incorrect action asset descriptor shape. Implemented the generator and CLI against those cases.
- **Codegen:** 13 tree tests and 3 renderer tests passed after 11 and 3 assertion failures respectively. Generation, drift checks and CLI tests passed. Removed trailing whitespace from ts-rs output after reproducing it in `ActionDecl.ts`. Regenerated 84 TypeScript modules and 6 schemas; `cargo +stable xtask codegen --check` passed.
- **Host and CLI:** fixed the macOS test import. Agent and platform checks passed on `x86_64-pc-windows-msvc` and `aarch64-apple-darwin`. Tests now cover both environment variables, CLI precedence and defaults. Ran the hub on an ephemeral loopback port and verified CLI health, `/api/health`, `/api/openapi.json`, agent capabilities, version and graceful shutdown.
- **Web:** restored the frozen pnpm install on Node 26.12.1 and pnpm 12.29.0. Strict protocol type checks passed. Reproduced a false “Connected” state on incomplete JSON; the UI now offers retry. Formatting, lint, Svelte, TypeScript, 18 tests, production build and gzip budget passed (16.39 KB of 256 KB).
- **Assets:** implemented lockfile v1, normalized key parsing, duplicate detection and asset parameter declarations. Replaced an overly permissive timestamp parser after observing an invalid leap second pass validation. All 11 lockfile tests passed.
- **Final verification:** 341 Rust tests passed (0 failed, 0 ignored); workspace formatting, Clippy with warnings denied, and generated-file checks passed. M0 is ready for review. The hosted matrix still needs to run on these changes.

Implementation commits: `e5b92b8` (generator and outputs), `6063ac0` (platform/CI and CLI tests), `d59f844` (web), `d4bbab2` (asset model).
