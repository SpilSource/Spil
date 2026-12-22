# Asset administration on the hub

Run `spil` as the hub's local administrator, from its working directory. These
commands use local files, even if `SPIL_HUB` is set. Use `--config-dir` (default
`spil.d`) and `--security-dir` (default `spil.private`) to select the same
directories as the hub. Keep the private directory outside the checkout.
Use one writer at a time; stop the hub before destructive maintenance.

## Import and resolve offline

```sh
spil assets add ./bell.wav --kind sound
spil assets add ./mute.svg
spil assets resolve assets/mute.svg --plan
spil assets resolve assets/mute.svg --kind icon
spil assets resolve --plan
spil assets resolve
```

`add` validates the local file, copies it to `assets/<filename>` without
overwriting an existing file, vendors the bytes and prints the hash. Use that
hash for a [soundboard](soundboard.md) pad. For an existing file under
`spil.d/assets/`, use `resolve` with its repository-relative path instead.
Kinds are `sound`, `icon` and `image`; explicit sources default to sound for
`.wav`, `.ogg`, `.mp3` and `.flac`, otherwise icon. The bytes must validate
for the requested kind regardless of the extension.

Without a source, `resolve` reads button YAML and JSON recursively under
`buttons/`, including icons and `audio.play` sounds in variant actions. With
a path, URL or `sha256:…`, it selects that source and still checks all its
typed button uses. For example, `spil.d/buttons/bell.yaml`:

```yaml
id: bell
icon: https://cdn.example.org/mute.svg
actions:
  - connector: desk
    action: audio.play
    params: { sound: { path: assets/bell.wav }, route: both }
```

`--plan` inspects local files, hashes and media, and lists missing resolutions
and remote hosts without downloading or updating the lock. A locked URL with
valid vendored bytes works offline. A changed path shows the old and new
hashes. Unresolved URLs require explicit network access. A missing locked URL
blob can only be restored with matching content. An inline `sha256` must match
both the old lock and proposed bytes. A failure leaves the entire lock intact;
already staged, unreferenced blobs can be collected later.

Commit `assets.lock.yaml`, `assets/.store/sha256/` and authored sources with
the configuration. Resolution does not edit buttons or replace direct hashes.

## Approve a host and refresh

The CLI and [Admin](asset-admin.md) share `spil.private/assets-fetch.json`.
Missing policy means no host approvals. On Unix use mode `0700` for the
directory and `0600` for the file; on Windows restrict access to the hub
account. Keep this policy outside Git. Example:

```json
{
  "allow_https_public": true,
  "approved_hosts": ["cdn.example.org", "bell.local"],
  "allow_lan_hosts": [
    {"host":"bell.local","scheme":"http","port":8123,"cidr":"192.168.10.0/24"}
  ],
  "max_redirects": 3
}
```

Use only names you have reviewed. The LAN example requires both entries;
omit it and `bell.local` for public HTTPS only. Redirect destinations also
require approval. Downloads reveal the hub IP to the host. Keep credentials
out of URLs: the normalized URL goes into the committed lock.

```sh
spil assets resolve https://cdn.example.org/mute.svg --kind icon --plan
spil assets resolve https://cdn.example.org/mute.svg --kind icon --network
spil assets resolve --network
spil assets refresh https://cdn.example.org/mute.svg --network
spil assets refresh https://cdn.example.org/mute.svg --network --apply
spil assets refresh --all --network
spil assets refresh --all --network --apply
```

`--network` authorizes downloads for this invocation under the private policy.
`refresh` targets a locked URL or every locked URL (`--all`). It sends an
available ETag and reports unchanged, changed, stale or failed. By default
it previews only. `--apply` checks again and publishes the resulting lock if
every source passes. The old blobs remain available. Use Admin to bind an
apply to a particular preview hash.

## Audit, verify and reclaim space

```sh
spil audit --limit 20
spil assets scrub
spil assets gc
```

`audit` prints the newest records first as JSON lines (default 100) from
`spil.private/assets-audit.db`. Records include the actor, operation, source
without query values, fetch trace, known hashes, sizes, media and outcome.
Offline plans do not add records. `scrub` reports corrupt blobs and exits
unsuccessfully if any are found. It never removes files.

**GC is a dry run by default.** It retains every lock entry and hash in YAML
and JSON configuration, including both `sound` and `icon` in `soundboard.json`,
button references and inline pins. Broken configuration or symlinks abort the
scan. Review the candidates and back up any assets used outside these files.
Stop the hub and other writers, then run `spil assets gc --delete` to rescan
and delete unreferenced blobs.
