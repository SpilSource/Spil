# Decisions

Choices made where the spec was ambiguous or left room. Newest milestone last. Each entry: decision, then why.

## Milestone 0

### Toolchain and layout

- **`xtask` crate added to the layout** (`cargo xtask codegen [--check]`). Codegen (TS types, JSON Schemas) needs to run the Rust types; an xtask keeps that out of `build.rs` and out of the shipped crates. Deviation from the spec's repo layout.
- **Generated outputs are committed.** TS goes to `web/src/lib/gen/`, JSON Schemas to `schemas/`. CI runs `cargo xtask codegen --check` and fails on drift, so the frontend builds without a Rust toolchain and reviews show wire-type changes.
- **Release profile:** thin LTO, one codegen unit, stripped symbols. Small agent binaries matter more than release build time.

### Dependencies

All dependencies are pinned to the latest release as of 2026-12-17.

- **YAML: `serde-saphyr`.** `serde_yaml` is deprecated, `serde_yml` is unmaintained, and `serde_yaml_ng`/`serde_norway` have had no release since 2024. serde-saphyr is actively released and built on a maintained YAML 1.2 parser.
- **TS generation: `ts-rs`** over specta. specta 2 is still a release candidate; ts-rs 12 is stable and covers serde attributes we use.
- **`u64` maps to TS `number`** (`with_large_int("number")`). Sequence numbers and timestamps stay below 2^53 in practice; `bigint` would make every consumer awkward.
- **PAKE: `spake2`** (RustCrypto). `cpace` has not been released since 2020.
- **HTTP API: `rovo`** on axum. It generates OpenAPI from doc comments.
- **Two schemars versions on purpose.** rovo builds on aide, which uses schemars 0.9, so hub HTTP DTOs derive `rovo::schemars::JsonSchema`. Config, protocol and MCP schemas use schemars 1.x, which rmcp and the YAML editor schemas need. A type exposed both ways derives both.

### Security

- **Browser sessions use `session-guard`** from M3: rotating opaque tokens, reuse detection, step-up. It has no SQLite store, so the hub implements its store trait on its own SQLite database. IP and geo risk signals are noise on a LAN, so they run in Shadow mode or are turned off. Agents authenticate with mTLS. MCP clients use scoped bearer tokens and skip session-guard via `bypass_when`.
- **Post-quantum by default where it is available now:**
  - **Update signatures (M11):** Ed25519 as specified by the build contract. The original SLH-DSA proposal is superseded. Use the existing maintained AWS-LC implementation (`aws-lc-rs` 1.20.0) and a versioned [signed manifest](distribution.md). The public key is part of the build, never supplied by a mirror. A missing key disables updates. Agent handshake v1 remains compatible with the previous release. Notify is the default, approvals bind to an artifact digest and changing policy clears them.
  - **TLS:** rustls with the aws-lc-rs provider, preferring **X25519MLKEM768** hybrid key exchange.
  - **Certificates:** Ed25519 for now. Authentication cannot be harvested now and broken later, so it is less urgent. We move to ML-DSA once rustls supports it.
  - **Pairing:** SPAKE2 runs inside the post-quantum TLS channel and is bound to it with the TLS exporter and the certificate fingerprint.
  - **Secrets at rest:** XChaCha20-Poly1305 with 256-bit keys.
- **Asset sources (URL/path)** are designed in [design/asset-sources.md](design/asset-sources.md); the user approved it on 2026-12-17. In short:
  - Config may reference `url:` or `path:`, but only content hashes are ever used at runtime.
  - `apply` resolves references into a committed `assets.lock.yaml`, and the blobs are vendored in git.
  - Fetch policy is a hub-local setting, never config. Defaults: public https only; each new host approved once; LAN and plain http need an explicit allowance; metadata and loopback addresses are always blocked.
  - SVG is only ever served rasterized.
  - Refreshing is explicit.
  - MCP edits are limited to hosts already approved.
  - Agent-local file paths are not an asset source in v1.

### Platform

- **Platform traits are synchronous and dyn-compatible** (`Send + Sync`). agent-core calls them through `spawn_blocking`; long-running work (tray, focus watching) uses callbacks or handles. OS APIs are blocking anyway, and async traits would make dyn dispatch and per-OS implementations harder.
- **`Shell` returns a `std::process::Command`** and the caller runs it, so execution, timeouts and output capture live in one place in agent-core.
- **`spil-platform` provides a generic `Unsupported` implementation.** The macOS stub is that implementation. Linux and Windows get real `Paths` and `Shell` in M0, and the rest in M2.
- **`Platform` is a bundle of trait objects** built as `Platform::unsupported().with_shell(..).with_paths(..)`. `capabilities()` lists only the slots filled with a real implementation, and that is what `spil-agent capabilities` prints.
- **Directories.** Linux follows XDG, ignoring empty or relative values; logs go to `$XDG_STATE_HOME/spil/log`. Windows puts config in `%APPDATA%\spil` (roams) and data, cache and logs in `%LOCALAPPDATA%\spil\{data,cache,log}`. With no usable base directory, `Paths` returns `Unavailable` instead of guessing.
- **Volume is an `f32` in `0.0..=1.0`;** out-of-range values (NaN included) are `InvalidArgument`. Focus watching returns a drop-to-cancel `Subscription`.
- **`spil-connectors` is a single crate** with a feature per connector. OBS runs agent-side; Home Assistant, webhook and Wake-on-LAN run hub-side.

### Hub

- **Default bind is `127.0.0.1:7420`.** It is safe by default; exposing it on the LAN is an explicit choice (`--bind 0.0.0.0:7420` or `SPIL_BIND`).
- **OpenAPI is served at `/api/openapi.json`** (and `.yaml`), generated by rovo.
- **The CLI defaults to `http://127.0.0.1:7420`,** matching the hub's default bind, until the hub serves TLS.

### Config model: conditions

- **Kleene three-valued logic.** `all([])` is True and `any([])` is False.
- **An `Unknown` state makes every operator unknown, `exists` included.** A connector being offline must never look like "absent".
- **A key that is absent but known reads as JSON null.** So `exists: false` is True and `eq: null` matches.
- **Numbers compare as f64, and `eq`/`ne`/`in` normalize numbers** (`1 == 1.0`).
- **An ordering operator on a non-number is False**, not Unknown. The state is known; it just doesn't satisfy the comparison.
- **Only True activates a binding or context.**

### Config model: shapes

- **Conditions are a recursive enum with a hand-written deserializer**, so a malformed condition gets a specific error instead of serde's "no variant matched".
- **Ids** match `^[a-z0-9][a-z0-9_-]*(\.[a-z0-9][a-z0-9_-]*)*$`, at most 128 characters.
- **A bare string `icon` is always asset shorthand;** glyphs are written `{glyph: name}`.
- **`dock` is a `PageId`.** Placements are 1×1 for now.
- **Mirror types for schema and TS** where the serde shape differs from the Rust type, so the generated JSON Schema and TS match the YAML users write.
- **One validated `AssetHash`, in `spil-protocol`** (`sha256:` plus 64 lowercase hex digits). `spil-model` re-exports it and maps `InvalidAssetHash` to `AssetRefError::BadHash`.
- **Asset lockfile v1** uses canonical `url:` and `path:` keys. Duplicate normalized keys are errors, and only URL entries can carry refresh metadata. `time` validates RFC 3339 timestamps without changing their spelling. `ActionParam` describes asset metadata (`type: asset`, `kind: sound|image|icon`) separately from the invocation's values.
- **`/api/health` reports `protocol_version`** as a plain `u32`, because hub DTOs use rovo's schemars 0.9 and `ProtocolVersion` derives schemars 1.x.

### Frontend

- **TypeScript 6.0.x, not 7.0.** typescript-eslint and svelte-check don't support TS 7.0 yet.
- **Plain CSS design tokens, no UI kit or Tailwind.** Dark first, one themeable `--accent` with variants derived via `color-mix`.

### Code generation

- **Stage Rust exports independently** with `tempfile`. This lets `xtask` name both sources of a collision before writing anything. Identical exports are shared. TypeScript output uses LF and strips trailing spaces from ts-rs field documentation.
- **The generator owns both output directories.** Normal generation removes obsolete files, while `--check` reports drift in both trees without changing them.

## Milestone 1

### Connection and runtime

- **Static Studio demo.** Twelve `spil-model` buttons use the same conditions, action steps and glyph names as authored config. The hub maps them in row-major order to one validated rich button surface per connection. Only a matched down/up pair fires. The mock connector only toggles its declared booleans. Hardware actions and gestures beyond taps arrive with later milestones.
- **Subscription protocol.** `/ws` accepts `session.hello` then `state.snapshot` for `mock`. The snapshot request establishes the subscription and returns both the snapshot and a full `render.diff`; subsequent renders only include changed controls. Repeat the request to resync. A changed `surface.update` must keep its ID and pass the same validation. IDs, button count, message size and handshake time are bounded.
- **Ordering and recovery.** One bounded command queue serializes snapshot/subscription creation with presses. A press gets a unique per-boot prefix and counter. Observers receive `accepted`, `running`, then `done` or `failed`. A committed success publishes the delta; a failed write preserves previous state. No retries. Slow subscribers reconnect and resnapshot. Sequence counters stop at `Number.MAX_SAFE_INTEGER` rather than wrap or lose precision.
- **SQLite.** One database per hub, holding a stable random ID, a snapshot of the mock stream and one terminal row per invocation. Both writes use one transaction. Raw parameters and free-text errors are excluded from history because they can contain sensitive data. Later real connectors must supply fresh state on connection.
- **Pre-pairing scope.** Loopback HTTP by default. Check browser Origin against Host and grant only `surface:press` on the demo. Direct `action.invoke`, credentials and non-surface roles are refused. This is not device authentication. Pairing, TLS and credentials remain M3.
- **Browser recovery.** Require `surface:press`, a snapshot and all twelve controls before enabling input. Keep the last render visible but disabled while offline. Retry with backoff from 500 ms to 10 s. Returning from the background or detecting a sequence gap requests fresh state without replaying presses.

### Dependencies and delivery

Versions checked on 2026-12-17 using the Rust and npm registries and upstream release information:

- **SQLx 0.9.1** with Tokio and bundled SQLite; no compile-time DB or external SQLite installation. Its minimum Rust version raises the workspace floor to 1.94.
- **Axum WebSockets** on the existing HTTP server. The live client test uses `tokio-tungstenite` 0.30.0 and `futures-util` 0.3.34; only Axum's own transport ships. `getrandom` 0.4.4 supplies node IDs and per-boot invocation prefixes.
- **rust-embed 8.14.0** behind `embed-web` keeps the default Rust build independent of Node. Release CI embeds the same checked Vite artifact on every target. The optional feature requires `web/dist` at compile time. `debug-embed` tests the real embedded files locally.
- **Playwright 1.66.0** in dev dependencies tests two independent browser contexts, including touch input, forced disconnect and recovery. The web deck uses the generated Rust types and native browser WebSockets.

## Milestone 2

- **Pre-pairing transport:** require explicit `--pc-members`, numeric loopback binding and a shared local bootstrap token. Enforce local Host and browser Origin; `/agent` rejects browser requests. Use `subtle` 2.6.1 for token comparison. Local desktop processes can control the PC surface. M3 replaces this bootstrap for paired deployments.
- **Machine selection:** one `MachineGroup` named `pc`, ordered by the CLI until M5. Advertise the machine ID as agent `kind`; verify the returned `node_id`. Eligibility requires a snapshot. Ignore stale deltas and request one fresh snapshot on gaps. Project the first ready member into the independently sequenced `pc` stream. Mark a disconnected machine unknown and never restore PC state from SQLite.
- **Action routing:** one PC action in flight, no retry. Hold the original target through completion; cancel gestures when the target state changes. A lost session fails its outstanding invocation. Terminal history is journaled without parameters. The transport never forwards arbitrary error messages from agents to browsers.
- **Local policy:** separate opt-ins plus an interactive tray. Hash OS, action and exact parameters using RustCrypto `sha2` 0.11.3. Bind menu decisions to a specific review and require a press received after approval. Keep local approvals in an atomically replaced file. Cap reviewed command/text values at 48 printable ASCII characters so they fit the menu. Cap replay tracking at one million invocation IDs per process, then fail closed.
- **Desktop integrations:** verified `windows` 0.101.0 for native Windows APIs, `ksni` 0.3.9 for StatusNotifier and `wayland-client` 0.31.15 for runtime input probing. Use narrow documented unsafe blocks for Windows FFI. Linux adapters probe the user session and invoke utilities with literal argument vectors. Poll shared state every 500 ms on a bounded blocking worker; publish only changed entries. Do not send window titles.

## Milestone 3

- **Explicit origin.** Keep the local demo and M2 token preview loopback-only. LAN requires a declared origin. TLS 1.3, X25519MLKEM768 preference, no resumption, pinned server leaf on enrollment and every agent reconnect. Client certificate optional at TLS handshake to accommodate browsers, required and checked against the paired fingerprint and machine at `/agent`. A configured hub never accepts shared bootstrap tokens. Plain HTTP is opt-in, browser-only, and prominently labeled.
- **Generated certificates:** use a P-256 CA and P-256 server leaf. Chromium failed to negotiate the originally planned Ed25519 server key (`ERR_SSL_PROTOCOL_ERROR`); Rust clients alone did not expose this. Agent keys remain Ed25519. The local CA signs client-only leaves and ignores caller-requested subject names and privileges. Changing a server leaf requires re-pairing the agent.
- **Browser identity:** WebAuthn on HTTPS DNS origins, Argon2id first-run administrator and opaque HttpOnly SameSite=Strict cookies (`__Host-` on HTTPS). Five-minute access, rotating refresh family with reuse rejection and a 30-day absolute expiry. Use the OS trust store for the browser; JS can compare the QR fingerprint with the session response but cannot independently read the TLS peer certificate. Keep discovery hints unauthenticated. Check exact Origin and Host, require a custom CSRF header on writes. Use Axum for stateful credential and upgrade handlers alongside rovo's public health router. Generate the browser DTOs with ts-rs.
- **Scope changes:** one enrollment per 180-second window, five attempts; new windows supersede older ones. No admin or MCP scopes from browser pairing. Server-side binding IDs determine input permissions, independently of surface control IDs. Revoke active sockets on device changes and force browser socket renegotiation within five minutes. Last-seen and latency are recorded on hello; latency is upgrade-to-hello elapsed time. Cache statistics start in M4.
- **Private state:** identity, encrypted password verifier, authentication sessions, audit, passkeys, encrypted vault and device registry share the private directory. Keep local approvals on each agent. Separate SQLite state for private data lets a local demo use its own deck history. After validating the browser's first sign-in, remove the first-run password from the launch environment.
- **Dependencies:** checked registry versions, upstream repositories and maintenance dates. `rcgen` 0.14.12, `rustls` 0.23.49, `tokio-rustls` 0.26.6, `hyper-util` 0.1.22, `mdns-sd` 0.23.0, `qrcode` 0.15.0, `session-guard` 0.6.0 with a SQLx store, `argon2` 0.6.0, `chacha20poly1305` 0.11.0, `webauthn-rs` 0.6.3, `base64` 0.23.1 and `uuid` 1.29.3. Use RustCrypto's latest stable `spake2` 0.4.0 with `hmac` 0.13.0 for mutual confirmation. Bind the TLS exporter, certificate fingerprint, machine, CSR and grant to the exchange.

## Milestone 4

- **Storage and identity:** apply the approved [asset design](design/asset-sources.md). Vendored originals, explicit host approval and no PC-local path sources. The secured hub opens `--config-dir` (default `spil.d`). Until YAML editing arrives, `soundboard.json` holds up to 128 stable pad IDs, routes, gains and immutable references. A private temporary file, fsync and atomic replacement precede publication.
- **Transport:** separate authenticated HTTPS requests allow byte ranges to progress independently of the action socket. A pinned agent can connect by IP but can read only the paired group's sounds and test chime. Recheck device permissions before serving even a thumbnail, cached entry or 304. Bound the hub media cache at 32 MiB/256 entries. Return PNGs only for SVG. Cache active media privately, never for a shared HTTP proxy.
- **Long or live audio:** one sliding window of eight individually validated WAV chunks, each up to 2 MiB. Same digest and route checks as short sounds. The ephemeral bytes stay out of git. Ordered publishing, no automatic replay and no continuation on a different PC take precedence over gapless transitions. The publisher cannot cause playback by uploading.
- **Integrity:** the hub rejects overlapping private and configuration directories before generating credentials. Verify the digest and media kind of every saved pad at import, scrub the CAS every six hours and expire cached representations after six hours even when frequently accessed.
- **Review:** `assets-fetch.json` and `assets-audit.db` live beside the hub credentials. The CLI and Admin share the policy, resolver and audit. Inline pins constrain both the old lock and proposed bytes. A browser's review hash applies only to the proposed bytes, so it can approve a deliberate change. Per-endpoint `certificate_sha256` for LAN HTTPS reuses the TLS 1.3 pinned-leaf client without a client certificate.
- **PC audio:** one four-channel PipeWire bus keeps independent front/rear gains. Windows uses two WASAPI render endpoints. Only a specifically configured local voice mix can be ducked. The agent has no microphone capture stream. Store verified PC sounds in a 128 MiB / 2,048-entry LRU; use a 30-second manifest sync and 256 KiB range transfers. No live segment is added to the cache.
- **Dependencies:** rechecked registry versions and repositories for `cap-std` and `cap-fs-ext` 4.0.3, `if-addrs` 0.16.0, `ipnet` 2.12.3, `image` 0.25.10, `resvg` 0.51.0, `roxmltree` 0.21.3, `infer` 0.22.0, `symphonia` 0.6.1 and `cpal` 0.18.2. Keep the rasterizer and image decoders out of agent builds; use only the selected container/codec features.

## Milestone 5

- **Ownership:** the authenticated hub opens one standalone Git repository at the configuration root. A file lock serializes publication by the watcher, CLI, asset review and editor. Refuse dirty indexes or Git operations in progress. Never discover a parent repository. Store the actor in the commit and use first-parent undo as a new commit.
- **Review:** check the Git base and a token over the proposed model, working file hashes and offline asset preview. Preserve authored media sources; compile a separate hash-only runtime snapshot. New URLs must pass the existing asset review first. Track notes in YAML. Imports preserve raw files; explicit CLI/editor applies write canonical schema-linked YAML. File events coalesce for 350 ms with periodic recovery scans.
- **Editing:** a whole-tree editor requires administrator access or `surface:edit` with no profile or button restrictions. An allow-list must never expose other objects or grant indirect write access to them through a shared binding. The test endpoint accepts a saved ID and revision, never action parameters. Navigation has no effect outside a surface session.
- **Dependencies:** checked the registry and upstream projects for `git2` 0.22.0, `notify` 9.0.1 and `serde-saphyr` 3.1.0. Use vendored libgit2 with no network transports or Git CLI dependency. The generated editor forms consume local schema references only.

## Milestone 6

- **Surface contract:** `web-layout` subscribes to `layout`. Its empty state snapshot is followed by `layout.changed` and a full `render.diff`. Only the hub evaluates private connector state, conditions, permissions and routing. Subsequent metadata-only changes may omit the render. Grid positions are row-major, followed by a separate dock. Web capacity is two 16 × 16 grids.
- **Navigation:** use the first permitted profile in ID order on a fresh connection. Profile selection pins the surface. Automatic switching is opt-in. Time a single continuously winning context, preferring higher priority then lower ID. A lost match cancels a pending switch. Keep the current profile when no rule matches. By default defer on a subpage. A fresh revision starts on the preferred profile's home page, retaining a valid pin. See [inheritance and removal](profile-merge.md).
- **Execution:** admission is per reusable button ID across surfaces; queue depth 16, maximum 256 concurrently busy IDs. Never retry dispatched actions. New selections and configuration revisions invalidate held controls and stop outstanding sequences between steps. Bind a PC action to a specific selection generation, including when a higher-priority peer is temporarily online. CLI admission always bounds groups from YAML.
- **Media:** review every authored replacement icon and sound, including inactive variants. Only resolved hashes enter execution. Restrict icon reads to placed controls in permitted effective profiles. No new dependencies.

## Milestone 7

- **Ownership:** one reviewed `connectors/<id>.yaml` per hub service. Changes to endpoints, references and undo across connector revisions require HTTPS admin access. Local filesystem writes stay trusted. Store values under `connector:<name>` in the existing vault. Webhooks resolve only explicitly permitted references, after admission, with no redirects or retries.
- **Transport:** HA and external workers share the SDK's bounded action channel and watched state interface. Replacement, resynchronization and disconnect invalidate queued routes. Search 50 keys at a time; project only the keys used by contexts, labels, conditions and variants, including profile overlays. External connections use `/connector`, a pinned server leaf and a bearer credential bound to the configured ID, with no browser scopes. Browser sessions cannot open that endpoint.
- **PC:** OBS v5 is opt-in and accepts numeric loopback addresses only. The PC owns the password. Use the existing WebSocket stack for the small JSON protocol rather than adding another client dependency (reviewed `obws` 0.15.0). `obs` aliases the selected default PC's OBS namespace. All agent actions share the same invocation reservation, including offline rejections.

## Milestone 8

- **Authentication:** HTTPS Admin issues a 256-bit bearer for `/surface` with `surface:press` only. Persist a SHA-256 digest and device permissions together. Reject browser Origins and cookies there. The simulator instead uses the existing `/ws` session. A PC shortcut uses the enrolled PC certificate, requires current machine admission and runs a placed, effective profile button via the shared scheduler. Never accept a command body from the shortcut.
- **Projection:** `surfaces.yaml` device keys match the hub-assigned ID, never the manifest ID. Device entries replace kind entries. Only mapped visible page or dock placements can be pressed. Sparse automatic layouts compact permitted cells and reserve the last control for pagination. Turn and value events each activate one static binding; no event parameters are interpolated into commands.
- **Display:** 1–512 controls, 64 KiB hello, 1–256 pixels per bitmap axis. Adapt only changed controls on bounded media workers; compare actual outputs before advancing sequence. Reuse the workspace image library and a built-in pixel alphabet. Asset grants follow the last frame of each live session and require current permissions and revision.
- **Desktop:** generate human-readable application entries and hotkeys for the current desktop user. The desktop owns registration and key conflicts. All generated entries invoke `spil-agent press`; no credentials, connector payloads or hub-provided executable paths.

## Milestone 9

- **Links:** materialize namespaced objects in the ordinary configuration tree. Save the exact upstream baseline beside the SHA in `spil.lock` so a three-way merge can distinguish local changes from upstream changes without another fetch of the old revision. Local profiles can extend installed profiles. Eject keeps IDs stable.
- **Source:** shallow Git upload-pack over HTTPS or OpenSSH, pinned to a checked public address. Use the existing vendored libgit2 object database in a temporary bare repository. Preflight pack sizes with `flate2` 1.1.11. Only data files enter the model. Git retrieval is limited to two concurrent admin requests outside the writer lock.
- **Inputs:** connector requirements describe the installed Spil connector contract version (the workspace package version), not OBS or HA product versions. Use `semver` 1.0.28. Both `semver` and `flate2` were already locked; checked crates.io versions and active upstream repositories before direct use. Only hash references can enter template assets.
- **Review:** bind approval to the request, exact ordered effects and ordinary revision/file/media plan token. Changed effects require their exact indices; reject duplicate, missing and extra approvals. No network activity from the file watcher. HTTPS Admin or the local CLI owns template changes.

## Milestone 10

- Use the official Rust MCP SDK `rmcp` 3.17.1 (crates.io and active `modelcontextprotocol/rust-sdk` checked). Stateless Streamable HTTP binds each request to a fresh bearer check. The hub validates its configured HTTPS authority before handing the request to the SDK; this permits LAN names while rejecting browser credentials and origins.
- Device credentials use 32 random bytes, with separate surface and MCP digest tables. The three MCP scopes are independent. Execute goes through normal routing, including PC-local command policy. The hub audits tool name, caller and outcome without storing arguments.
- Proposals are in memory for ten minutes, at most four per device and sixteen total. The client sees changed paths and an approval count. Only HTTPS Admin sees the full diff and can approve or reject. Decisions consume proposals once and recheck the author, base, plan and effects. MCP template imports use public HTTPS only, to avoid borrowing the host's SSH credentials.
