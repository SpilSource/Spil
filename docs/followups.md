# Followups

Bugs, refactors and improvements noticed outside the task at hand. Each entry: what, where, and when it should be picked up.

## Open

- **Move to TypeScript 7.1+** (`web/`) once typescript-eslint and svelte-check support it.
- **Condition and asset deserialization error quality** (`spil-model`, M5): check the messages users see in the YAML editor and in `spil validate` output, including line and column from serde-saphyr.
- **Constant-time token comparison** (hub, M3): `SecretString` derives `Eq`, so the hub must not compare credentials with `==`. Use `subtle` or compare hashes.
- **Hub process ownership (M5):** enforce a single running writer per database/config directory before allowing config mutations. M1 serializes presses inside one hub process.
- **Update signing (M11):** reconcile the initial SLH-DSA proposal with the build spec's Ed25519/minisign requirement and verify real signer/verifier interoperability before adopting a format.
- **Desktop acceptance:** check tray callbacks, logout, app mixer matching and input on interactive Windows and Hyprland sessions. The macOS development host can cross-check and run portable tests only.
- **Switch the CLI default to `https://`** when the hub serves TLS.
- **rovo ergonomics, upstream feedback.** A `#[rovo]` handler without a `State<T>` extractor is bound to state `()`, and mounting it in a `Router<AppState>` fails with an opaque `IntoRouteHandler<AppState>` error; the fix is `#[rovo(state = AppState)]`. The prelude `Router` defaults `S = ()`, so `fn router() -> Router<AppState> { Router::new() }` needs `Router::<AppState>::new()`. A hint in the error, or inferring the state from the router, would help.

## Done

- **M2:** validate F1–F24 and enforce safe integer limits and sequence-gap recovery on agent streams.

- **M1:** validate surface declarations on hello and update, cap outgoing sequence numbers and resync on state/render gaps.
- **Native Windows:** both Windows architectures passed [M0 CI](https://github.com/SpilSource/Spil/actions/runs/49958910204).
- **Generated protocol contracts** passed strict TypeScript checking, including flattened `Response`, untagged `Message` and method maps. See `web/src/lib/api/protocol.type-test.ts`.
- **`SPIL_BIND` and `SPIL_HUB`** defaults, overrides and flag precedence are covered in isolated subprocesses.
- **Asset design examples** use `connector:` for action steps and snake-case media types in the lockfile.
- **One validated `AssetHash`** (M0): moved into `spil-protocol`; `spil-model` re-exports it.
- **Hoisted crate-local dependency versions** into the workspace (`url`, `serde-saphyr`, `tower`, `http-body-util`).
