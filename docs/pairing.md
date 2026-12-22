# Pair browsers and computers

Use the [local demo](../README.md) to try the deck. To use a tablet or a PC
across the LAN, start the hub with **one canonical origin** and bind it to a
local interface. Do not forward ports. The examples assume the release
binaries are on your PATH:

```sh
pnpm --dir web install --frozen-lockfile
pnpm --dir web build
cargo +stable build -j 4 --release --locked --features spil-hub/embed-web -p spil-hub -p spil-agent -p spil-cli
export PATH="$PWD/target/release:$PATH"
```

## 1. Start the server

Choose a private working directory outside the config repository. On first
start set `SPIL_ADMIN_PASSWORD` to a new password of at least 12 characters.
For example, run in Bash, substituting the LAN address of the server:

```bash
mkdir -p "$HOME/.local/share/spil-hub"
cd "$HOME/.local/share/spil-hub"
read -rs -p 'New Spil admin password: ' SPIL_ADMIN_PASSWORD
export SPIL_ADMIN_PASSWORD
spil-hub --bind 192.168.1.10:7420 --origin https://spil.local:7420 --pc-members desk-linux,desk-windows
unset SPIL_ADMIN_PASSWORD
```

Omit the password environment variable on later starts. The hub stores an
encrypted Argon2id verifier. Keep `spil.db` and `spil.private/` together and
private to the service account. `--security-dir` changes the latter location.
It contains the identity, session database, passkeys, audit and vault keys.
Keep this directory and your external TLS key outside `--config-dir` (default
`spil.d/`). The configuration and private directories cannot contain each other.
Do not delete it to troubleshoot a connection. Use `--no-discovery` to opt
out of `_spil._tcp.local.` multicast advertisement. With no mDNS on the LAN,
use a working DNS name or the server IP in `--origin` on the **first** run.
Use that exact scheme, hostname and port in every browser.

## 2. Trust HTTPS

Choose the first suitable option:

1. Use a Tailscale HTTPS certificate and the matching tailnet DNS origin.
2. Use a certificate for your own DNS name, issued via DNS challenge.
   For either option add `--tls-cert chain.pem --tls-key key.pem`. Provide
   the full chain, leaf first. Keep the private key local. These options
   change only the server certificate. Agent credentials still use the
   hub's private issuer.
3. Use the generated Spil CA. Transfer the public root from the server to
   your device via a trusted channel. Run the following in the hub directory
   to export **only** the first certificate:

   ```sh
   openssl x509 -in spil.private/identity.pem -outform DER -out spil-ca.cer
   openssl dgst -sha256 spil-ca.cer
   ```

   Compare the hash with **`ca_sha256`** in the hub terminal before trusting
   the root. Never copy `identity.pem` to a client. After installing the
   root on the first browser, use the Admin trust QR for an iPad, or transfer
   `spil-ca.cer` directly. On iPadOS, install the downloaded profile in
   Settings, verify the certificate details, then enable full trust in
   General → About → Certificate Trust Settings. A QR code alone does not
   establish trust. The public download paths are `/api/ca.der` and
   `/api/ca.mobileconfig`. Test from a CLI with a verified root:

   ```sh
   spil --hub https://spil.local:7420 --ca-cert spil-ca.cer health
   ```

4. For a browser-only deployment on a trusted LAN, use `--allow-http` with
   an `http://` origin and omit the PC members. Credentials, pairing links
   and deck traffic are visible on the network. The browser displays a warning.
   Agent connections, trust profiles and passkeys require HTTPS.

## 3. Enroll a device

Open `https://spil.local:7420/?admin` and sign in. On an HTTPS DNS origin,
use **Add passkey** to register an authenticator. Each sign-in creates a
separately revocable admin session. **Pair device** opens one window for
three minutes, with five attempts. A new window replaces the last one.

- **Browser:** enter a device name, permissions and optional profile and
  button allowlists. Scan the QR or open its single-use link on the tablet.
  The token is in the fragment, removed before the first API call. This
  checks the presented hub identity against the invitation; browsers rely
  on the OS trust store for the underlying TLS certificate. Refresh tokens
  rotate, expire within 30 days and are invalidated on reuse. Signing out of
  a surface revokes it; pair again to reconnect.
- **Agent:** select Agent and enter an ID from `--pc-members`. On the PC
  compare the discovery fingerprint to the **`fingerprint`** in the hub
  terminal, not the CA hash. Then run:

  ```sh
  spil-agent discover
  spil-agent pair --machine desk-linux --hub spil.local:7420 --fingerprint YOUR_64_HEX_DIGIT_FINGERPRINT
  spil-agent run --machine desk-linux --paired
  ```

  Enter the six-digit PIN at the prompt. Pairing uses SPAKE2 inside pinned
  TLS. The PC generates its own key. Restarting uses its stored mTLS identity;
  no shared token is needed. Use the same `--data-dir` for both commands if
  overriding the platform default. Revoke the old device before re-enrolling
  a machine, including after server leaf certificate rotation. See
  [agent startup](agent-startup.md) for tray policy and desktop dependencies.

Open `/?deck=pc` to control the highest-priority ready PC. Changing permissions
disconnects affected sockets so they renegotiate. Revocation also denies new
connections. Shell and input still require local opt-in and approval on the PC.

Empty allowlists mean unrestricted access within the granted scopes. The
current profile IDs are `studio` and `pc`. Button IDs follow hub bindings, not
browser-provided key names:

| Profile | IDs in display order |
|---|---|
| Studio | `mic`, `camera`, `monitor`, `record`, `sun`, `lamp`, `moon`, `music`, `radio`, `chat`, `headphones`, `coffee` |
| PC | `pc.play`, `pc.previous`, `pc.next`, `pc.stop`, `pc.quieter`, `pc.louder`, `pc.mute`, `pc.focus`, `pc.shortcut1` through `pc.shortcut4` |
