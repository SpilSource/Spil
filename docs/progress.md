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

## 2026-12-17 · Milestone 1

- **Baseline:** all eight [M0 CI jobs](https://github.com/SpilSource/Spil/actions/runs/49958910204) passed, including both native Windows test jobs. The original build prompt was supplied at M1 kickoff.
- **Scope:** handshake, SQLite-backed mock state and action history, multi-surface WebSocket broadcasts, a static 12-key Studio deck, and Rust and browser end-to-end coverage. Review after M1.
- **Work split:** five parallel agents worked on SQLite, the static deck and mock, browser transport, Svelte controls and Playwright. Integration covered the hub runtime, sessions, live Rust tests, embedded delivery, CI and documentation.
- **RED:** live surfaces failed on the missing WebSocket upgrade and Origin rejection; CLI rejected `--database`; the embedding check got 404. Seven static deck tests failed before implementation. Playwright could not find the Microphone key in M0.
- **Hub (`cb35afb`):** 362 workspace tests passed with no failures or ignores on macOS. All 31 hub tests passed with `embed-web`, including the extra embedded assets test. Workspace formatting, Clippy with warnings denied, embedded hub Clippy and codegen drift checks passed. Exercised two concurrent presses, restart recovery, forced SQLite commit failure, version negotiation, malformed traffic and multiple live clients.
- **Browser:** Playwright passed with two isolated desktop and tablet contexts, touch input, reload, forced disconnect, a missed change and automatic recovery. The embedded hub rendered all 12 keys in Chromium at 1194×834, 834×1194 and 390×844, in light and dark themes.
- **Web (`43b3732`):** reproduced acceptance of a welcome without `surface:press` and of a bundle exactly at the 250 KB limit. Both now fail validation. Frozen install, Prettier, ESLint, Svelte diagnostics, strict TypeScript, 62 tests and the production build passed. Combined gzipped JS and CSS: **22.67 KB**.
- **Release (`1253bd2` CI):** built the hub, agent and CLI in release mode locally. Verified the embedded HTML matched the final Vite build. Tapped Microphone in Chromium, stopped the hub, restarted against the same SQLite file and confirmed the same hub ID, restored toggle, sequence 1 and exactly one action history row.
- **Review:** all nine [hosted CI jobs](https://github.com/SpilSource/Spil/actions/runs/49962985510) passed. User authorized M2 and then continuous execution through M12.

## 2026-12-17 · Milestone 2

- **Kickoff:** continuing from `44512de`. Six parallel workstreams cover Linux, Windows desktop APIs, Windows tray, agent policy/dispatch, outbound sessions and the PC web deck. Integration covers the hub, machine-group routing, tests and documentation.
- **Boundary:** an explicitly enabled loopback PC deck and local approvals before M3 pairing and mTLS. The default Studio demo remains simulated.
- **RED:** reproduced invalid F0 acceptance, missing per-app mixer support, unknown `--pc-members`, missing agent route and missing PC state. A cross-machine press survived failover; an action received before approval could run afterwards. Added regression tests and fixed both races.
- **Browser and sockets:** 70 frontend tests, strict TS, Svelte diagnostics, formatting, lint, production build and both Playwright cases passed. Gzipped JS+CSS: 23.77 KB. Chromium saw `Machine offline → desk · macos → Machine offline` against the real embedded hub and macOS stub agent. All twelve actions were disabled on the stub. Rust socket tests exercised a two-member group, two surfaces, action acknowledgement/lifecycle, dropped connections, safe-integer bounds, gap recovery, stale gestures and unauthorized sessions.
- **Review:** 407 Rust tests passed (0 failed, 0 ignored) with `spil-hub/embed-web`, formatting, codegen drift and workspace Clippy passed. Linux x64 and Windows MSVC x64 agent/platform cross-target Clippy passed with warnings denied. Native interactive desktop testing remains open. See [agent startup](agent-startup.md) for reproduction. Next: M3.
- **Publication:** `9a87625`; locked release build of hub with embedded UI, CLI and agent passed.
- **Hosted CI:** [eight jobs passed](https://github.com/SpilSource/Spil/actions/runs/50088478773), including native Linux and Windows on both architectures. The Intel macOS cross-build was cancelled before a runner started; requested a rerun.

## 2026-12-17 · Milestone 3

- **Swarm:** PKI, channel-bound SPAKE2, browser sessions and passwords, discovery and agent transport, passkeys and vault, and device administration UI. Integrated TLS listener, HTTP and WebSocket gates, pairing windows, live permissions, audit and trust profile. [Setup and verification](pairing.md).
- **RED:** `/api/session` and login returned 404, TS contracts were missing, new CLI flags failed to parse, the CA profile was absent. The Ed25519 hub worked in Rust but failed a Chromium TLS handshake; reproduced with a failing signature negotiation assertion. P-256 hub credentials fixed it. Agent keys remain Ed25519.
- **Live:** the real CLI accepted `spil health --ca-cert` after exporting just the public CA. The desktop agent paired with a PIN, the hub restarted with no password environment variable and the same fingerprint, and the saved admin session saw the mTLS agent version `0.1.0`. Revoking disconnected the agent. SQLite audit sequence: `admin.login`, `pair.open`, `pair.complete`, `device.revoke`.
- **Browser:** 89 tests, production build, Svelte diagnostics, strict TS, ESLint, formatting, 36.08 KB gzip. Playwright exercised a virtual authenticator, HTTPS login, passkey registration and login, scoped QR enrollment and active revocation alongside both deck cases.
- **Rust:** locked workspace with embedded UI: 492 passed, 1 multicast test skipped by default (passed separately on loopback). Added the exclusive-window/five-attempt regression afterward and reran all five live hub security tests successfully. Formatting, warnings-denied Clippy, codegen drift and debug binary builds passed. Physical iPad trust setup remains for hardware acceptance.
