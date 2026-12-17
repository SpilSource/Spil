# Asset sources: hash, URL, path

Status: approved design. M0 covers the data model; resolution, storage and serving are later milestones. Crate versions verified against crates.io on 2026-12-17.

## 0. Decisions in one screen

1. **Config may say `url:` or `path:`, but only content hashes are ever executed.** `apply` resolves every URL/path to a `sha256` and records it in a committed lockfile (`assets.lock.yaml`). Runtime, surfaces and agents only ever see `sha256:`.
2. **Blobs are vendored into the config repo** (`assets/.store/sha256/<aa>/<hex>`), so a fresh clone renders the same deck with zero network access. The URL is provenance, not a dependency.
3. **Fetch policy is hub-local admin settings, not git config.** Templates, MCP agents and config edits cannot loosen it. Default: public-internet `https` only; cloud metadata and loopback blocked unconditionally; LAN and plain `http` only for explicitly listed hosts.
4. **No automatic refresh.** Refresh is an explicit admin action that produces a normal plan diff (old hash -> new hash). Never a silent change under a running deck.
5. **Never serve active content.** SVG is stored but only ever served as a server-rasterized PNG. Browsers get immutable content-addressed raster/audio URLs with `nosniff` and a locked-down CSP. Surfaces never contact third parties.

## 1. Authoring shapes

One reference type, `AssetRef`, wherever an asset is expected (icons, action params of type `asset`). Exactly one of `asset`, `url`, `path`.

```yaml
# content hash (canonical; what everything is reduced to)
icon: { asset: sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08 }

# URL (authoring). sha256 optional: if present it is a hard pin (SRI-style)
icon: { url: https://cdn.example.com/icons/mute.png }
icon: { url: https://cdn.example.com/icons/mute.png, sha256: sha256:9f86...0a08 }

# path (authoring), relative to the config repo root, must be under assets/
icon: { path: assets/icons/mute.png }

# sugar (scalar string; same grammar, normalized to the map form on write)
icon: assets/icons/mute.png
icon: https://cdn.example.com/icons/mute.png
icon: sha256:9f86...0a08
```

In action params (the action's param schema declares the field type `asset`, with a `kind: sound|icon|image` that is checked at resolve time after sniffing):

```yaml
- connector: studio-pc
  action: audio.play
  params:
    sound: { url: http://homeassistant.local:8123/local/doorbell.wav }   # LAN http: needs hub policy opt-in
    route: both
- connector: studio-pc
  action: audio.play
  params: { sound: { path: assets/sounds/airhorn.ogg }, route: both }
```

### Resolution model

- **Config in git keeps what the author wrote.** `url:`/`path:` stay as authored (reviewable, human intent). They are *not* rewritten into hashes. That would destroy provenance and make diffs unreadable.
- **`assets.lock.yaml`** (committed, hub-written, like `Cargo.lock`) maps each source key to its resolution:

```yaml
version: 1
entries:
  "url:https://cdn.example.com/icons/mute.png":
    sha256: sha256:9f86...0a08
    size: 4211
    media_type: png                # sniffed, never the remote header
    fetched_at: 2026-12-17T10:02:11Z
    etag: '"abc123"'               # optional, for conditional refresh
  "path:assets/icons/mute.png":
    sha256: sha256:aa11...ff00
    size: 1832
    media_type: png
```
  Blob bytes live in `assets/.store/sha256/<aa>/<hex>` in the same repo. Size caps (icon 1 MiB, sound 10 MiB) keep git sane. Path sources are already in the repo; their blob is also stored by hash so the runtime has one lookup path.
- **validate** (pure, no I/O): grammar only, plus "lock entry exists for every url/path" is a *plan* concern, not a validate one.
- **plan** (no network unless asked): every source needs a lock entry whose blob exists. Missing -> plan shows `needs resolve: url:...` and the host list. A `path:` whose file hash differs from the lock shows as a change (author edited the file). An inline `sha256` that disagrees with the lock or the file is a hard error.
- **apply**: resolves unresolved sources (fetch under policy / read via cap-std), verifies inline pins, sniffs and validates content, writes blob + lock entry atomically, then activates. Apply never partially applies: any resolve failure aborts the whole apply.
- **Fresh hub from git**: reads lock + vendored blobs, verifies each blob's hash on import into its store, no network. Missing blob with a reachable URL is a `plan` warning ("run `spil assets resolve`"), not silent fetching at boot.

### Refresh

- Default is **pinned**: lock entry is authoritative until refreshed. No `track` mode in config (a remote that can change your deck is a remote-code-execution-lite, and it breaks reproducibility).
- `spil assets refresh [<url>|--all]` / UI button (admin scope; `mcp:edit` may *request*, admin approves) re-fetches with `If-None-Match`, produces a plan: unchanged / changed (`old -> new` hash, size, preview) / failed. Applying commits a new lock + blob.
- Remote changed and author pinned `sha256` inline: refresh refuses (integrity mismatch), keeps old blob, reports loudly. Author must update the pin deliberately.
- Remote offline/4xx/5xx/blocked: the old blob keeps serving; refresh reports `stale`. Never fails a running deck. Old blobs are retained until GC finds no reference (GC dry-run first).

## 2. Threat model

Fetch policy lives in hub settings (`hub.toml` / admin UI, audited), **not** in the config repo:

```toml
[assets.fetch]
allow_https_public = true          # default: any public https host, after host approval (below)
approved_hosts   = ["cdn.example.com"]   # hosts allowed to be fetched at all (empty = prompt on first use)
allow_lan_hosts  = [               # explicit opt-in; scheme/port per entry
  { host = "homeassistant.local", port = 8123, scheme = "http", cidr = "192.168.1.0/24" },
]
max_redirects = 3
```

Always blocked, not overridable: `169.254.0.0/16` and `fd00:ec2::254` (cloud metadata/link-local), `0.0.0.0/8`, loopback (`127/8`, `::1`) and the hub's own listen addresses, multicast/broadcast, IPv4-mapped IPv6 forms of all of these, `100.64.0.0/10` unless explicitly listed. RFC1918, ULA, `.local` are blocked by default and reachable only via an `allow_lan_hosts` entry that also pins the CIDR the name must resolve into.

| Threat | Mitigation |
|---|---|
| SSRF to LAN / metadata / localhost admin ports | Deny-by-default IP policy above, applied to the *resolved address* (not the hostname). LAN requires explicit host+port+CIDR entry in hub settings. Metadata/loopback/own-port never allowed. Ports: public hosts any port allowed only with `https`; LAN entries must name the port. |
| DNS rebinding / TOCTOU on DNS | Custom resolver resolves once, filters every address through the policy, and the connector dials exactly those addresses (reqwest `dns_resolver`). IP-literal hosts are checked before the request. No second lookup. Env proxies disabled (`no_proxy`), otherwise the proxy resolves for us. |
| Redirects | Auto-redirect off; manual loop, max 3 hops. Each hop re-parsed and re-run through scheme, host-approval and IP policy. https->http downgrade refused. A redirect to a new host needs that host approved (else fail with the host named). Credentials/headers never forwarded cross-host. |
| Schemes | `https` default. `http` only for `allow_lan_hosts` entries that say so. Everything else (`file:`, `ftp:`, `data:`, `gopher:`) rejected at parse. No userinfo, no fragment, length <= 2048. |
| Size / time / slow-loris | Streamed read with hard byte cap per kind (icon 1 MiB, image 8 MiB, sound 10 MiB; a declared `Content-Length` over cap aborts early, absence of it does not exempt). Connect 5 s, TLS 5 s, first byte 10 s, per-chunk idle 5 s, total 30 s, minimum throughput (e.g. 8 KiB/s after 5 s). `Accept-Encoding: identity` (no transparent decompression of the body, removes gzip bombs). Global concurrency cap (4) and per-host cap (1). |
| Content-type confusion | Remote `Content-Type` is ignored for decisions. Allowlist by magic-byte sniff: png, jpeg, webp, gif (still frame only), svg (text sniff), wav, ogg, mp3, flac. Must match what the consumer wants (`kind`). Extension is advisory. Anything else rejected. |
| Decompression / pixel bombs | Header-only dimension probe first; reject > 2048x2048 (icons) / 8192x8192 (images) or > 4M px for icons; decode with `image::Limits` (max_alloc 64 MiB). Animated GIF/WebP: first frame only, frame count cap. Decode happens in a blocking task with a timeout. Decoded only to *validate* and to produce bitmap-surface PNGs; stored bytes are the original. |
| SVG scripting / XSS / external loads | SVG is **never served**. Store source (hash identity), serve only a server-rasterized PNG derived by `resvg` with: no external resource loading (images, fonts, `use` hrefs), no system fonts, `<script>`/`foreignObject`/event handlers ignored by the renderer, size cap 256 KiB, node cap, render timeout, output <= 1024px. Derived PNGs are cached by `(hash, size)`. Never rendered in the browser from user bytes. |
| Audio parsing on agents | Hub validates container by sniff, caps size (10 MiB) and duration (e.g. 60 s, probed with symphonia on the hub). Agent decodes in-process with pure-Rust `symphonia` only (no ffmpeg/gstreamer/system codecs), on a dedicated thread with decoded-sample and wall-time caps; panic/timeout = action error, agent survives. Agent does not follow URLs or paths ever. |
| Path traversal / symlinks / TOCTOU (path sources) | `path:` is resolved **on the hub only**, relative to the config repo, only under `assets/`. Grammar rejects `..`, absolute, backslash, `:`, NUL, hidden segments. Opened through a `cap-std` `Dir` rooted at `assets/` (no escape via `..` or symlinks; additionally reject symlinks outright), open once, read from that fd with size cap, hash the bytes actually read. Never "check then open". Agent filesystems are never read by the hub and agent paths are not an asset source (see Q3). |
| Untrusted template adds URL sources | Template import is a staged plan, never auto-applied. Consent screen lists: every remote host (grouped, with count and sizes), every path source (bundled files), any LAN/http host requested. Nothing is fetched before approval. Templates can carry bundled blobs (`asset: sha256:` + bytes in the archive, verified) and `path:` into their own bundle only (extracted under `assets/imported/<template>/`); path escapes in the archive are rejected. Templates cannot carry fetch policy. Strongly encouraged: templates ship with inline `sha256` pins. |
| MCP agent introduces URL sources | `mcp:edit` may add `url:` sources to **already approved hosts** (still subject to size/IP policy); a URL on a not-yet-approved host makes the plan `blocked: host approval`, approvable only by a human admin session (not via MCP). `mcp:edit` cannot change fetch policy, approve hosts, or add LAN entries. `mcp:execute`/`mcp:read` can't trigger fetches. All fetch attempts are audit-logged. |
| Audit | Every resolve/refresh/denial logs: actor (user/token id/template), source, normalized URL, resolved IP, redirect chain, sha256, size, sniffed type, outcome, reason. Append-only table, surfaced in UI and `spil audit`. |
| Privacy / tracking | Browsers and surfaces never load third-party URLs: UI CSP `img-src 'self' data:`, `media-src 'self'`. Hub fetches once at resolve time, caches by hash. Outbound requests send generic `User-Agent: spil-hub` only, no cookies, no referer, no instance id. Hub IP is exposed to the remote host; the consent screen says so. |
| Cache poisoning / integrity mismatch | Store is content-addressed: write = hash bytes, compare, atomic rename; name is the hash. Read path re-verifies on import from git and during periodic scrub. Inline `sha256` mismatch at resolve = hard error, blob discarded, nothing written. Lock vs blob mismatch = plan error. No HTTP cache semantics are honored (no `max-age` trust); conditional refresh is only an optimization. |
| Agents fetching assets | Agents fetch only `GET /assets/sha256/<hex>` (or the protocol equivalent) from their paired hub over the existing mTLS channel; agent verifies the sha256 of the bytes before caching/playing and refuses mismatches. Action params carry a hash, never a URL/path. Agents have no outbound fetch code for assets. |
| Credentialed remotes (e.g. HA token) | Not in M-first. Later: `auth: { bearer: { secret: ha_token } }` on a url source, sent only to that exact host over the pinned connection, never forwarded on redirects, and the secret is hub-side. URLs with credentials in userinfo/query token-like keys are rejected or warned (git history leak). |
| Outbound TLS and post-quantum | Fetcher uses the same rustls + aws-lc-rs provider as the rest of Spil, so X25519MLKEM768 is *offered* to remote servers and negotiated when they support it, with normal fallback to classical (the remote decides; we cannot require PQ from third parties). Roots via the platform/webpki roots; no `danger_accept_invalid_certs`. Self-signed LAN `https` is handled by a per-host certificate-fingerprint pin in `allow_lan_hosts`, never a global insecure flag. |

## 3. Serving to browsers

- URL: `/assets/sha256/<64hex>` (png/jpeg/webp/gif/audio) and `/assets/sha256/<64hex>/<size>.png` for SVG-derived or resized icons. Hash in the URL means no cache invalidation problem.
- Headers on every asset response: `Cache-Control: private, max-age=31536000, immutable` (`private` because the endpoint is session-authenticated), `X-Content-Type-Options: nosniff`, `Content-Type` from our own sniffed type (never the upstream header), `Content-Security-Policy: default-src 'none'; sandbox`, `Cross-Origin-Resource-Policy: same-origin`, `Content-Disposition: inline` for raster images and audio, `attachment; filename="<hash>.<ext>"` for anything else. `ETag` = the hash.
- Only the formats above are ever served; `image/svg+xml`, `text/html`, `application/*` never are. With that, a **separate origin is not needed** (LAN-first deployments can't practically do wildcard certs/subdomains). Rule for the future: if user-supplied active content (SVG, HTML, PDF) is ever served directly, it must move to a separate cookieless origin first.
- Range requests supported for audio only. Auth is the same as the rest of the UI API; surfaces' tokens may read assets only if referenced by their deck.
- Bitmap surfaces: the hub renders PNG itself from the stored blob/derived PNG; no URL ever reaches the device.

## 4. Rust types for `spil-model`

Pure data + validation, no I/O. Deps: `serde`, `schemars`, `thiserror` (already in workspace) plus `url` for parsing/normalization. Hashing/IO is not in `spil-model`.

```rust
/// "sha256:" + exactly 64 lowercase hex digits.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String", regex(pattern = r"^sha256:[0-9a-f]{64}$"))]
pub struct AssetHash([u8; 32]);          // store raw; Display/Into<String> render canonical
impl TryFrom<String> for AssetHash { type Error = AssetRefError; /* rejects uppercase, wrong length, other algo */ }
impl AssetHash { pub fn hex(&self) -> String; pub fn from_digest(d: [u8; 32]) -> Self; }

/// Absolute https/http URL, normalized (lowercase host, default port dropped,
/// dot-segments resolved, no userinfo, no fragment, len <= 2048).
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String", url, length(max = 2048))]
pub struct AssetUrl(url::Url);           // scheme must be https or http; policy (not model) decides http

/// Repo-relative path under assets/. Grammar below.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String", regex(pattern = r"^assets/([A-Za-z0-9_-][A-Za-z0-9._-]*/)*[A-Za-z0-9_-][A-Za-z0-9._-]*\.(png|jpe?g|webp|gif|svg|wav|ogg|mp3|flac)$"))]
pub struct AssetPath(String);

/// Authoring form: what appears in config YAML. Exactly one source.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum AssetRef {
    Hash { asset: AssetHash },
    Url  { url: AssetUrl,   sha256: Option<AssetHash> },
    Path { path: AssetPath, sha256: Option<AssetHash> },
}
```

Serde for `AssetRef`: custom `Deserialize` via an internal raw struct so errors are good and bare-string sugar works.

```rust
#[derive(Deserialize)]
#[serde(untagged)]
enum AssetRefInput {                      // order matters: Map first
    Map(AssetRefMap),
    Sugar(String),                        // "sha256:..." | "https://..." | "http://..." | "assets/..."
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetRefMap {
    asset: Option<AssetHash>, url: Option<AssetUrl>, path: Option<AssetPath>, sha256: Option<AssetHash>,
}
```
Plain `untagged` swallows messages ("data did not match any variant"), so implement `Deserialize for AssetRef` by hand (visitor with `visit_str` + `visit_map`) and produce `AssetRefError`:

- `NoSource`: "asset reference needs one of `asset`, `url` or `path`"
- `MultipleSources`: "asset reference has more than one of `asset`, `url`, `path`; use exactly one"
- `Sha256WithAsset`: "`sha256` is only valid next to `url` or `path` (`asset` already is a hash)"
- `BadHash`: "expected `sha256:` followed by 64 lowercase hex digits"
- `BadUrl(reason)`, `BadPath(reason)` (reason names the rule: `contains ..`, `must start with assets/`, `userinfo not allowed`, ...)
- `UnknownScheme`: sugar string that is none of `sha256:`, `http(s)://`, `assets/`.

`Serialize` always emits the canonical map form (`{asset: ...}` / `{url, sha256?}` / `{path, sha256?}`), skipping `None`. `JsonSchema` is implemented manually as `oneOf` of three `additionalProperties: false` objects (required `asset` | `url` (+optional `sha256`) | `path` (+optional `sha256`)) plus the sugar `string` alternative, so editors get completion and a precise error.

Validation rules (in the newtype `TryFrom<String>`):
- `AssetHash`: `^sha256:[0-9a-f]{64}$`, nothing else. No uppercase, no `sha-256`, no base64 (one spelling = one canonical form).
- `AssetUrl`: parses with `url::Url`; scheme in {`https`,`http`}; has host; `username()==""` and `password()==None`; no fragment; `as_str().len() <= 2048`; stored in `url`'s normalized form; query string allowed. Do **not** resolve or check IPs in the model (policy is hub-side); literal-IP hosts are allowed by grammar.
- `AssetPath`: starts with `assets/`; `/`-separated; each segment non-empty, `<= 255` bytes, matches `[A-Za-z0-9_-][A-Za-z0-9._-]*` (no leading dot, so no `.`/`..`/hidden, no spaces, no `\`, `:`, NUL, no non-ASCII); total `<= 512`; final extension (case-sensitive, lowercase) in the allowlist; no Windows reserved basenames (`con`, `nul`, `com1`...); the reserved subtree `assets/.store/` and `assets/imported/` is writable only by the hub (the leading-dot/segment rule already excludes `.store`). Extension is advisory; content is sniffed later.

Canonical vs authoring:
- **Authoring-only** (config files, templates, MCP edits): `AssetRef` and its three variants, the sugar forms.
- **Canonical / runtime**: `AssetHash` only. Compiled/planned config holds `ResolvedAsset { hash: AssetHash, media_type: MediaType, size: u64 }` produced by `plan` using the lock. Everything below `plan` (surfaces, agents protocol, renderers) takes `AssetHash`, never `AssetRef`.
- **Lockfile types** (also `spil-model`, serde only):

```rust
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetLockFile { pub version: u8 /* == 1 */, pub entries: BTreeMap<AssetSourceKey, AssetLockEntry> }

/// "url:<normalized url>" | "path:<assets/...>"; serde via String; BTreeMap keeps diffs stable.
pub enum AssetSourceKey { Url(AssetUrl), Path(AssetPath) }

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AssetLockEntry {
    pub sha256: AssetHash,
    pub size: u64,
    pub media_type: MediaType,                  // enum: Png, Jpeg, Webp, Gif, Svg, Wav, Ogg, Mp3, Flac (snake-case)
    #[serde(skip_serializing_if = "Option::is_none")] pub fetched_at: Option<String>, // RFC 3339, url only
    #[serde(skip_serializing_if = "Option::is_none")] pub etag: Option<String>,
}
```
Helpers (pure): `AssetRef::source_key() -> Option<AssetSourceKey>`, `AssetRef::pin() -> Option<&AssetHash>`, `AssetRef::remote_host() -> Option<&str>` (used by consent screens and policy), `AssetKind { Icon, Sound, Image }` with `fn accepts(MediaType) -> bool`.

M0 tests: round-trip each shape, each error message above, schema snapshot, sugar normalization, rejection corpus for hashes/URLs/paths.

## 5. Crates (versions verified 2026-12-17)

| Need | Pick | Why / note |
|---|---|---|
| Parsing in model | `url` 2.5.9 | Only I/O-free dep added to `spil-model`; WHATWG normalization gives stable lock keys. |
| Hash | `sha2` 0.11.3 | Pure Rust, used by store/fetcher, not the model. (Check feature parity with the rest of the workspace's RustCrypto set.) |
| HTTP client | `reqwest` 0.13.5, `default-features = false`, rustls feature with the aws-lc-rs provider, `stream` | Supports the pluggable `dns_resolver` and custom redirect policy needed for pinned-IP checks; avoids hand-rolling hyper pool/TLS/decode. Disable gzip/brotli/deflate features. Re-verify exact feature names at implementation (they changed in 0.13). Raw hyper rejected: more code on the security-critical path for no gain. |
| IP checks | std `IpAddr` + ~40 lines of own blocklist; `ipnet` 2.12.3 for operator CIDRs | `IpAddr::is_global` is still unstable, so own table; `ipnet` for `allow_lan_hosts` CIDR containment (tiny, likely already in the dep graph via reqwest). |
| DNS | tokio `lookup_host` (system resolver) wrapped in a custom `Resolve` | Honors `/etc/hosts`, mDNS (`homeassistant.local`), split DNS. `hickory-resolver` 0.26.4 rejected: heavy, bypasses system config; the pin-and-filter logic is identical either way. |
| Sniffing | `infer` 0.22.0 | Zero-dep, covers image + audio containers; one API for both. |
| Image decode | `image` 0.25.10, `default-features = false`, features `png jpeg webp gif` | `Limits` for dimensions/alloc; header-only dimension probe. Hub only. |
| SVG | `resvg` 0.51.0 (+ `usvg`, same release) | Pure Rust, no scripting engine, resource loading can be disabled. Hub only; behind a cargo feature so agents/CLI don't pull it. |
| Audio decode (agent milestone) | `symphonia` 0.6.1 (only needed codecs: wav, ogg/vorbis, mp3, flac) | Pure Rust, memory-safe, avoids system codec attack surface. Playback crate is a separate agent-milestone choice. |
| FS confinement | `cap-std` 4.0.3 | Maintained capability FS; kills `..`/symlink-escape and TOCTOU classes by construction on Linux and Windows. Hub only. |

Skipped on purpose: `hickory`, `mime`/`mime_guess` (not trusting extensions), `tower-http` fs serving (assets served from our own handler to control headers), `sanitize-svg` libs (we never serve SVG).

## 6. Milestone mapping

- **M0 (spil-model, no I/O):** `AssetHash`, `AssetUrl`, `AssetPath`, `AssetRef` (+ sugar, errors, JSON Schema), `MediaType`, `AssetKind`, lockfile types, `remote_host()`/`source_key()`. Validation and snapshot tests only. Config schema fields use `AssetRef` for icons; action param type `asset` declared. Agent protocol carries `AssetHash` only.
- **Hub asset store + fetcher milestone:** CAS store and scrub/GC, `assets.lock.yaml` read/write, vendoring into the repo, the fetch policy settings, resolver/connector/redirect loop, sniff + decode limits + resvg rasterization, path reading via `cap-std`, `plan`/`apply` integration (host approval gate, unresolved sources), audit log, serving endpoint + headers, `spil assets resolve|refresh|gc`.
- **Agent audio milestone:** asset sync over mTLS by hash with verification, local hash-keyed cache, symphonia decode with caps, `audio.play` `sound` param resolution to hash.
- **Template import milestone:** staged import plan, consent UI listing remote hosts and bundled paths, archive extraction hardening (path escapes, size/count limits), bundled-blob verification, inline-pin recommendation/lint, MCP gating (approved hosts only, human approval for new hosts).
- **Later:** credentialed sources (`auth: { bearer: { secret } }`), per-host TLS fingerprint pins, `image` kind, optional scheduled `refresh --check` that only *reports* drift.

## 7. Open questions

1. **Vendor blobs into the git repo, or keep them only in the hub store and re-fetch from URL on a fresh hub?** Recommend vendor (default on, with the size caps): it is the only way "fresh clone renders the same deck" survives link rot. Offer `assets.vendor = false` for people with big repos, accepting URL dependence.
2. **Should hosts need explicit approval on first use, or is any public https host fine by default?** Recommend explicit approval on first use per host (one click in plan/consent, remembered in hub settings). It is the single control that makes template and MCP URL sources safe, and it costs almost nothing for hand-authored configs.
3. **Do we ever allow agent-local file paths (a sound already on the PC)?** Recommend no for v1: sounds are distributed by hash from the hub, and users `spil assets add ./file` (copies into `assets/`). Agent-local paths would need per-agent allowlisted directories and are a separate, later feature.
