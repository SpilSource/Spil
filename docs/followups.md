# Followups

Bugs, refactors and improvements noticed outside the task at hand. Each entry: what, where, and when it should be picked up.

## Open

- **Move to TypeScript 7.1+** (`web/`) once typescript-eslint and svelte-check support it.
- **Condition and asset deserialization error quality** (`spil-model`, M5): check the messages users see in the YAML editor and in `spil validate` output, including line and column from serde-saphyr.
- **Asset design doc example uses `agent:` instead of `connector:`** in action steps (`docs/design/asset-sources.md` §1). Align it with the model when the asset store lands.
- **Constant-time token comparison** (hub, M3): `SecretString` derives `Eq`, so the hub must not compare credentials with `==`. Use `subtle` or compare hashes.
- **Hub must call `SurfaceDecl::validate()`** (M3/M4) on `session.hello` and `surface.update`; deserializing does not validate.
- **Sequence numbers ≤ 2^53** (protocol): documented but not enforced. Decide whether the hub rejects or wraps streams before they get there.
- **`render.diff` gap detection** (M4): reuse `SequenceTracker` on surfaces if dropped diffs prove to matter.
- **Compile the generated `Message.ts`/`Response.ts` under `tsc --strict`** (M0 codegen): they come from serde `untagged`/`flatten`.
- **Windows tests have only been compiled, never run** (`spil-platform-windows`, 7 tests). The `windows-latest` and `windows-11-arm` CI jobs run them; the `cmd /C` quoting test (`quotes_reach_cmd_unescaped`) is the one to watch.
- **`SPIL_BIND` and `SPIL_HUB` are untested.** Setting env vars in-process needs `unsafe`, which the lints deny. Cover them with a subprocess test or by parsing from an injected env.
- **`NamedKey::Function(u8)` accepts any number** (M2): validate F1–F24 when real `Input` implementations land.
- **Switch the CLI default to `https://`** when the hub serves TLS.
- **rovo ergonomics, upstream feedback.** A `#[rovo]` handler without a `State<T>` extractor is bound to state `()`, and mounting it in a `Router<AppState>` fails with an opaque `IntoRouteHandler<AppState>` error; the fix is `#[rovo(state = AppState)]`. The prelude `Router` defaults `S = ()`, so `fn router() -> Router<AppState> { Router::new() }` needs `Router::<AppState>::new()`. A hint in the error, or inferring the state from the router, would help.

## Done

- **One validated `AssetHash`** (M0): moved into `spil-protocol`; `spil-model` re-exports it.
- **Hoisted crate-local dependency versions** into the workspace (`url`, `serde-saphyr`, `tower`, `http-body-util`).
