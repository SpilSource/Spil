# Spil build specification

Summary of the project brief supplied at the start of M1. Spil is Dutch/Flemish for a pivot,
spindle or central axis. It is a lightweight self-hosted control deck: a browser
(primarily an iPad) triggers actions across PCs, OBS, Home Assistant and other
services. Every surface reflects the same live state.

Work one milestone at a time. Keep the repo buildable and tested. **Record a
review after each milestone** with what was built, run instructions, test
results, decisions and open questions. Choose the simplest consistent option
for ambiguities and record it in [decisions.md](decisions.md). Track work in
[progress.md](progress.md) and out-of-scope issues in [followups.md](followups.md).
The original pause after each review was superseded during M2 by the instruction
to continue through all milestones.

## Milestones

| # | Scope |
|---|---|
| 0 | Foundation: workspace, crate skeletons, protocol and model basics, TS generation, CI matrix, macOS stub. |
| 1 | Hub core + web deck: handshake, state store, action lifecycle, mock connector, static Svelte deck, SQLite, multi-surface reflection. |
| 2 | Linux/Hyprland and Windows agent: shell, media, volume, focus, tray, local approval policy and machine groups. |
| 3 | Security: discovery, QR + PAKE pairing, mTLS, scopes and device management UI. |
| 4 | Assets + audio: CAS, prefetch/sync, dual-output soundboard on both OSes and setup wizard. |
| 5 | Config as code + editor: YAML, schemas, validate/plan/apply, revisions, git auto-commit, undo, watcher and condition builder. |
| 6 | Pages, profiles and contexts: overlays, debounce, pinning, deferred switches, aliases and OS variants. |
| 7 | OBS, Home Assistant, webhook and Wake-on-LAN connectors, connector SDK and complete example. |
| 8 | Hotkeys, launcher, Rust + TypeScript surface SDKs, example, simulator and `spil surface test`. |
| 9 | Git templates: linked/ejected installation, lockfile, inputs UI, side-effect review and export. |
| 10 | MCP read/execute/edit tools with human plan approval. |
| 11 | Signed hub-mirrored updates, rollback, Docker, Linux/Windows packages and release CI. |
| 12 | Security review, backups, user setup in under ten minutes, SDK documentation. |

## Architecture

Single Rust binaries for hub and agent, no Electron. Pluggable surfaces (input
and display), connectors (actions, state and events), and platform backends use
traits so new implementations do not require changes in core. Everything is a
node speaking one protocol; built-in and external connectors use the same traits.

- **Hub:** homelab server, centralized YAML/git config, state store, router, asset
  store, SQLite history/devices/audit, embedded web UI, MCP server and update
  mirror. Runs network-reachable connectors (HA, webhook, WoL).
- **Agent:** outbound-only mTLS WSS to the hub. No inbound PC ports. Hosts
  machine-local connectors (shell, input, audio, OBS on localhost) and surfaces
  (hotkeys, launcher). Agents and surfaces retain only credentials and cache;
  config, assets and updates come from the hub.
- **Surface:** browser, hotkeys or launcher. Sends raw input, renders hub
  decisions. Navigation, gestures, layout and state-to-appearance logic stay in
  the hub. Many simultaneous surfaces and connectors.
- **Outside v1:** automations, hub-pushed plugin binaries, MIDI, ESP32, Elgato
  Stream Deck devices, real macOS backend, public template index and any
  Internet exposure.

The Cargo workspace uses Rust stable, edition 2024. `crates/spil-protocol`
owns wire types and version negotiation, `spil-model` owns canonical config,
conditions, validation, schemas and overlays. `spil-hub` is the server;
`spil-agent` wires `spil-agent-core` to `spil-platform` and OS-specific crates.
`spil-connector-sdk`, `spil-surface-sdk`, `spil-connectors` and `spil-cli` are
the extension libraries, implementations and CLI. `web/` contains the Svelte
app, `templates/example/` the example template layout, `docker/` packaging.

## Stack and quality

Verify current versions and maintenance before adding dependencies. Use Tokio,
Axum and tracing; serde/serde_json, a maintained serde YAML parser, schemars,
ts-rs or specta for generation. Use rustls and rcgen, reputable SPAKE2 or CPace,
SQLx SQLite, preferably pure Rust gix (git2 acceptable), mDNS/DNS-SD such as
mdns-sd, tray-icon, notify-rust or equivalent, cpal, obws, official rmcp,
Ed25519/minisign, self-replace style swaps and rust-embed. Svelte 5, Vite,
strict TypeScript, hand-built components, no heavy UI kit. Target **under
250 KB** gzipped JS + CSS.

- Rust: small modules, typed `thiserror` library errors, `anyhow` at binary
  edges. No `unwrap`/`expect` outside tests or truly impossible cases; no
  placeholders or `todo!()` in shipped paths. Comments explain non-obvious
  reasons. No platform or connector dependencies in core crates.
- No TypeScript `any` or handwritten protocol types. Generate TS, JSON Schema,
  form and MCP schemas from canonical Rust types.
- Test-first with a failing assertion. Model tests cover three-valued
  conditions, profile merge, template conflicts, canonical YAML round trips and
  plan diffs. Protocol tests cover handshake/version, sequence gaps and lifecycle.
  Exercise press → mock action → state delta → all simulated surfaces. Use fake
  platforms for agent-core. Type-check and component-test deck and editor; run
  Playwright against a real hub with mock connectors.
- CI: format, Clippy with warnings denied, tests, every crate across Linux,
  Windows and macOS × x86_64/aarch64, frontend lint/typecheck and bundle budget.

## Wire protocol

JSON-RPC 2.0 over WSS, binary frames reserved for PNGs and asset chunks.
`session.hello` contains role (surface, connector, agent), kind, protocol
version, node version, capabilities and credential. Welcome returns negotiated
version (N or N-1), node ID and scopes. Declare actions with IDs, parameter
JSON Schemas and side effects (`none`, `local`, `shell`, `input`, `network`);
state keys with bool, number, string, enum or entity-reference types; and events.
Large catalogs must support search and paging.

Declare surface control IDs, grid positions and kinds (button, encoder, fader,
touch) and display tier (none, LED, RGB LED, bitmap with dimensions, rich). Send
per-control diffs: semantic content, server-rendered PNG or LED colour/on-off.
Hub derives tap, long press and double tap from down/up, turn delta and value
events. Each stream has a snapshot, then sequenced deltas. Request a new
snapshot on gaps. Unknown/offline is distinct from false or empty. Each action
has an invocation ID, at-most-once delivery without automatic retries, and
`accepted → running → done | failed{reason}` broadcast to subscribers.

## Configuration and templates

Hub-owned `spil.d/`: `buttons/`, `pages/`, `profiles/`, `contexts.yaml`,
`machines.yaml`, `connectors/`, `templates.yaml`, `spil.lock`. Stable IDs,
optional displayed `notes` in place of comments, language-server schema header
on each YAML file, canonical stable ordering. Only `{secret: ha_token}`
references in config; resolve from an encrypted hub-local store.

UI, file and MCP changes share validate → plan (diff) → apply. Require the
base revision, reject stale writes and commit each successful apply with a
meaningful message to support history and one-click undo. Watch files and
hot-reload valid changes. Report errors while retaining the last good config.

Conditions are structured, never a string DSL. Compare a state key via
`eq ne in gt lt gte lte exists`; combine with `all any not`. Unknown propagates
through three-valued logic. Only true activates a binding or context.

```yaml
id: airhorn
label: Airhorn
icon: { asset: "sha256:…" }
actions:
  - connector: desk-pc
    action: audio.play
    params: { sound: { asset: "sha256:…" }, route: both }
press_policy: ignore
available_when:
  all:
    - { state: desk-pc.os, eq: windows }
    - any:
        - { state: pc.focused_app, eq: cs2 }
        - { state: obs.streaming, eq: true }
```

Reusable buttons have `active_when`, `available_when`, per-OS `variants`
with `when` and actions, press policies queue/ignore/restart/cancel while
running, `delay_ms` steps, `{navigate: page_id}`, `back`, `home`, and structured
labels like `[{state: ha.sensor.co2}, " ppm"]`. Pages have placements, a shared
optional dock and per-surface navigation stack. Profiles extend other profiles
with field-level overrides by ID and `remove: true`; specify and test merge
semantics. Contexts select highest-priority true profile, per-surface opt-in,
configurable 1500 ms debounce/hysteresis, manual pin and configurable deferred
switch with badge inside sub-pages. Aliases normalize focused apps across OSes.
Machine groups route to the online member of a dual-boot PC; hide or grey out
unavailable controls per profile.

Template refs support `github:user/repo`, HTTPS/SSH git URLs, `@tag|branch|sha`
and `#subpath`. Pin commit SHA in `spil.lock`. `template.yaml` declares name,
version, connector semver requirements and typed inputs (state enum, entity,
string, number, asset, etc.). Use structural `{input: main_scene}` references
and editor pickers. Namespace IDs as `tpl.<name>.<id>`. Linked by default:
user overlay extends upstream, updates are plans, changed upstream identities
or deletions affecting overrides are conflicts. Ejection copies and detaches.
Templates are data only. Install/update plans list **every** side-effecting
action and require explicit approval for added or changed ones. UI/CLI export
suggests inputs from concrete values.

## Assets and audio

Follow [the approved asset design](design/asset-sources.md). SHA-256 hub CAS,
prefetch active profile hashes, bounded node LRU, HTTP range fetch during
playback on cache miss, hub streaming to agents and web/iPad for long/live
audio. Route each sound to monitor, virtual mic or both (default); independent
global and per-sound volumes and optional mic ducking. Never monitor the user's
real mic. PipeWire: play once into `spil-soundboard`, loop back to default
output and a virtual **Spil Mic** mixing real mic and soundboard. Windows: two
WASAPI streams to VB-Cable and default output. Detect missing cable and link
installer. Wizard tests monitor and mic separately.

## Agent, connectors and surfaces

`spil-platform` capabilities: Shell, Input, Media, Volume, AudioOut,
FocusedWindow, Tray, Notify, Autostart, UpdateInstall and Paths. Every method
may return Unsupported. Two axes: OS and runtime-selected Linux desktop
(Hyprland first, allow KDE/GNOME/Sway). Use hyprctl for focus/workspace and
wtype/ydotool as needed; Windows uses foreground APIs, SendInput and Core
Audio. Agent reports supported capabilities on connect; reflect availability
in UI. Runs without a window in the user session via systemd `--user` or
Windows login, never a Windows service. Tray status and notifications.

**Shell and input are disabled by default.** Hash command and parameters.
Every new or changed command requires approval on the PC via tray/notification.
Persist approvals locally. A compromised hub must not be able to run new commands.

- PC: shell/app launch, keystrokes/text, media keys, system and per-app volume
  and mute, routed audio, focused app and OS state.
- Local OBS WebSocket v5: scenes, source visibility, mute, stream, record,
  replay buffer, virtual camera; current scene, list, streaming, recording
  and mute state.
- Hub HA WebSocket service calls, entity subscription and searchable catalog;
  structured webhook method/headers/body with secret refs; WoL group member.
  External connectors use the connector SDK with a documented complete example.
- Installable iPad web app, agent-local global hotkeys and launcher entries in
  Walker (Omarchy) and PowerToys Run or documented alternatives. Rust and
  minimal TypeScript surface SDKs and example. UI simulator accepts a manifest.
  CLI conformance checks handshake, reconnect, diffs and unknown controls.
  Layouts by kind or device; auto-fill and paginate absent layouts.

## Browser and MCP

- **Deck:** fullscreen, touch targets, immediate feedback, pending/done/failed,
  live colours, page transitions, dock, profile/context badge and pin, clear
  offline indicator, automatic reconnect/resync including iOS visibility
  changes, wake lock where supported.
- **Editor:** tablet-friendly mode toggle, drag-and-drop grid, generated action
  forms, typed state catalog condition builder without free-text keys, icon
  and sound picker/upload, notes, test button, preview, plan diff and undo.
- **Admin:** pairing/scopes/revoke, last seen/version/latency/cache, connectors,
  groups, templates, audio wizard, action log with condition traces, audit,
  updates and backup export/import of config/assets/secrets/pairing DB.
- Dark-first with light theme, one themeable accent via CSS tokens. Generous
  spacing, subtle quick motion, springs/View Transitions where useful. Respect
  reduced motion and provide contrast, focus states and accessible labels.
- Official Rust MCP SDK over streamable HTTP with separate scoped tokens.
  `mcp:read`: `get_schema`, `list_state_keys`, `get_state`, `list_actions`,
  `list_buttons`, `list_profiles`. `mcp:execute`: `press`, `run_action`,
  rate-limited and audited. `mcp:edit`: `propose_config_change` and
  `install_template` return a plan for human approval in the UI. **MCP never
  applies configuration directly.**

## Security, updates and distribution

Advertise `_spil._tcp` with hub ID, version and certificate fingerprint TXT
records; `spil.local`. Generate long-term keypair and self-signed certificate
on first run. Admin opens rate-limited pairing window (~3 minutes); QR with URL,
fingerprint and single-use token for browsers; six-digit PAKE PIN for agents
and headless nodes. Unique scoped credentials, pinned certificates on both
sides, agent mTLS. Browser options in order: Tailscale certificate, DNS-challenge
domain, installed hub CA via QR profile, or LAN HTTP with visible warning.
Short-lived revocable browser access tokens with refresh. Scopes:
`surface:press`, `surface:edit`, `agent`, `mcp:read|execute|edit`, `admin`;
per-surface profile/button restrictions. First-run admin password and passkeys
on real HTTPS origins. Encrypt secrets at rest, never send to surfaces.
WebSocket Origin checks, strict CSP, CSRF on admin routes, configured interfaces
only, no UPnP or port forwarding. Audit pairing, applies, MCP and updates.

Hub is sole update authority and mirrors signed agent releases. Agents verify
Ed25519 signatures, swap binaries (Windows rename then replace), restart,
health-check and automatically roll back failures. Auto/notify/manual policy
per device. Preserve N-1 agents during rollout. Standalone hub and Docker
image with host networking for mDNS/WoL. Surface new hub images in UI. Linux
tarball, systemd user unit and AUR PKGBUILD; Windows installer or winget
manifest. Signed CI releases.
