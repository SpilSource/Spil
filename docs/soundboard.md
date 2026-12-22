# Soundboard

Start a [secured hub](pairing.md) and sign in with an administrator account.
Use `--config-dir <path>` if your configuration repository is somewhere other
than `./spil.d`. Keep the private keys in a separate directory. A browser can
play sounds without a connected PC. PC playback requires HTTPS, a member of
`--pc-members` and an agent enrolled with `spil-agent pair`.

## Set up the outputs

1. On the PC, follow the [platform instructions](audio-platforms.md) to
   prepare PipeWire or VB-Cable. Select the virtual microphone in the
   application that should receive the sounds. Start `spil-agent run
   --machine desk --paired` using the machine ID you enrolled.
2. Open `/?admin` → **Audio setup** and check the active machine. Start with a
   low volume. Run the monitor test: listen for the half-second chime on your
   headphones. Run the microphone test separately and check the receiving
   application's input meter. The source microphone should never come out
   of the headphones.
3. Use **Add pad** in Audio setup to add a sound and optional icon. Choose **Monitor**
   for local playback on the PC, **Mic** for the virtual microphone, or
   **Both** for both output paths. A missing output disables that route.
   The pad and master gains multiply: 50% on a pad and 80% globally gives
   40% for that output. Ducking is optional. Open **Soundboard** (`/?deck=audio`)
   and tap the pad to play on the PC, or **Play here** for this browser only.
4. To share the board, pair another browser in Admin. Restrict its profiles
   to `audio` and optionally restrict its buttons to the IDs of specific
   pads. Open `/?deck=audio` in that browser. Permissions apply to both
   presses and downloads. Only an administrator can upload or edit pads.

The hub writes `soundboard.json` and the referenced immutable blobs under
`assets/.store/sha256/` in the configuration directory. Keep both in backups.
The hub verifies each referenced file at startup. If a pad fails verification,
restore its original blob from a trusted backup. A scheduled integrity check
scans the store every six hours and reports corrupt digests in the hub log.
The [asset CLI](assets-cli.md) handles path and approved URL imports. A
missing PC or failed action is never automatically retried on another PC.

## Media and streaming

Short sounds are WAV, Ogg Vorbis, MP3 or FLAC, up to 10 MiB and 60 seconds.
Icons use PNG, JPEG, GIF, WebP or SVG. SVG is rasterized on the server. An
audio URL is `/assets/sha256/<64 lowercase hex digits>`. Browsers and agents
can request a single byte range, including open-ended or suffix ranges.
The regular asset API requires the current browser session or the paired
agent certificate. The hash alone does not grant access.

For longer audio, the hub supports one live channel on an existing pad.
Publishing does not start playback. Listeners choose when to join. The
channel keeps eight WAV segments in memory, each at most 2 MiB. Tap **Listen live**
to follow the channel in the browser, then **Stop live** to leave. Segments
expire after 90 seconds of inactivity, on pad removal, on publisher logout
or revocation, or when the publisher stops. A listener
that falls behind the window resumes at its oldest available segment. Each
PC segment goes through the verified `audio.play` path, so transitions
between segments can have a short gap.

An authenticated administrator can also publish from a same-origin client:

| Request | Body / response |
|---|---|
| `POST /api/audio/live/{id}/{sequence}` | A complete WAV segment. Start with 1 and increment by one. Send at playback pace. |
| `GET /api/audio/live/{id}` | Ordered `{sequence, sound}` list visible to the pad's audience. |
| `POST /api/audio/play` | `{"id":"bell"}` starts the PC on the current stream or the stored sound. |
| `POST /api/audio/live/{id}/stop` | End the stream and discard its in-memory segments. |

Supply `X-Spil-CSRF: 1` and the configured browser Origin on POSTs. A 409
means a busy output, another publisher or an unexpected sequence. A 503
means the requested PC output is unavailable. Repeating an action after a
lost response can play it twice.
