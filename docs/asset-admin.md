# Asset sources in Admin

Sign in to a [secured hub](pairing.md) at `/?admin` and open **Asset sources**.
Only administrators can view sources, approve hosts or resolve assets.

1. Enter a path such as `assets/icons/bell.svg` relative to the hub's
   configuration directory (`spil.d` by default), or a public HTTPS URL.
   Choose **Icon**, **Image** or **Sound**. Use **Plan offline** to check
   local bytes, the lock and any authored pins. This never contacts the host.
2. For a new URL, check the exact host before choosing **Approve host**.
   Approval permits future HTTPS downloads from that name. Each download
   discloses the hub's IP address to the remote server. Redirects to other
   hosts need their own approvals. Approval itself makes no request.
3. Plan again and choose **Resolve**. The hub validates and stores the bytes
   and records their hash in `assets.lock.yaml`. A locked URL reuses its
   vendored bytes. A path is read again, so local edits can be resolved.
4. To update a locked URL, choose **Review**, then **Check refresh**. This
   contacts the host and shows the old and proposed hashes. **Apply refresh**
   checks the bytes again and publishes only the reviewed hash. If the file
   changed again, plan a new refresh. A failed refresh keeps the old lock.

Copy the `sha256:…` hash to use the resolved asset. Updating a lock does
not rewrite button YAML or change a [soundboard](soundboard.md) pad that
already names a hash. An inline `sha256` on a button icon or `audio.play`
sound, including variant actions, must match. Review and edit the author's
pin deliberately before resolving a different file.

## Files and audit

Commit `assets.lock.yaml` and the blobs under `assets/.store/sha256/` with
the configuration. Keep credentials out of URLs: the lock records the
normalized URL. Admin displays query-bearing sources with a `?spil-source=`
digest so **Review** can select the exact lock entry without exposing the
query. The digest is a hub-local lookup key, not a URL to share.

The hub and [asset CLI](assets-cli.md) share `assets-fetch.json` under
`--security-dir` (default `spil.private`), outside the configuration tree.
Admin can add public DNS names only. LAN exceptions and other operator
settings cannot be added through this API. To revoke access, remove the
name from the private policy and any matching LAN rules. The hub reads the
policy on each operation.

For a self-signed LAN server, set `certificate_sha256` on its HTTPS
`allow_lan_hosts` entry. Use the SHA-256 digest of the DER leaf certificate
as 64 lowercase hex characters, verified on that server. This requires
TLS 1.3 and the exact certificate, including after a renewal. The rule
only applies to its host, port and CIDR; each redirect is checked separately.
Without a pin, HTTPS uses normal certificate validation.

**Source audit** shows the last 100 resolution records, newest first,
including failed attempts. Host approvals are recorded separately in the
hub's device audit. Offline planning writes neither blobs nor lock entries.

## HTTP contract

Use the admin session cookie and send the configured `Origin`,
`X-Spil-CSRF: 1` and `Content-Type: application/json` with POST requests.

| Endpoint | Request and result |
|---|---|
| `GET /api/sources` | Approved hosts, locked entries and recent audit lines. |
| `POST /api/sources/approve` | `{"host":"cdn.example.org"}` → 204. |
| `POST /api/sources/plan` | `{"source":"assets/icons/bell.svg","kind":"icon","refresh":false,"expected":null}` → `before`, `after`, `size`, `host`, `message`, `blocked`. Set `refresh` to `true` to check a remote change. |
| `POST /api/sources/apply` | Same request. For refresh set `expected` to the plan's `after` hash. Returns `source`, `kind`, `hash` and `size`. On 409, check the audit and plan again. |
