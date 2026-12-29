# Surface display tiers

Declare one `display` for the whole surface. Bitmap dimensions are **per control**.
The hub resolves labels, availability, active state and action feedback before
adapting each control. Apply the `content` in each `render.diff` by control ID.
`{"type":"clear"}` erases a previous image or turns off a light on **every** tier.

| Declaration | Content for a populated control |
|---|---|
| `{"type":"none"}` | `{"type":"clear"}`. Useful for input-only surfaces. |
| `{"type":"led"}` | `{"type":"led","on":true}` or `false`. |
| `{"type":"rgb_led"}` | `{"type":"rgb_led","rgb":[117,227,180]}`. Channels are red, green, blue, each 0–255. |
| `{"type":"bitmap","w":96,"h":64}` | `{"type":"bitmap","asset":"sha256:…"}`. The hash identifies the complete rendered PNG. |
| `{"type":"rich"}` | `{"type":"rich","label":"Mute","icon":"mic","tone":"neutral","active":false,"available":true,"activity":"idle"}`. `icon` is optional. |

## Lights

Read this table from the top. An unavailable source takes precedence over
activity, which in turn takes precedence over the toggle state.

| State | LED | RGB LED |
|---|---|---|
| Unavailable | Off | Black (off) |
| Pending | On | Amber |
| Done | On | Green |
| Failed | Off | Red |
| Idle, active | On | Full tone |
| Idle, inactive | Off | Dim tone |

The tones are neutral (cool grey), accent (violet), positive (green), warning
(amber) and danger (red). A dim RGB light distinguishes an available, inactive
button from an unreachable source.

## Bitmap controls

Both `w` and `h` must be between 1 and 256 inclusive. The hub stores an
exact-size, opaque PNG in the asset store. Fetch it from the paired hub with
`GET /assets/sha256/{hex}`, using the 64 lowercase digits after `sha256:`.
Verify the SHA-256 and cache by hash. The hash covers the PNG bytes, including
label and feedback, not just the source icon.

Native clients use `Authorization: Bearer <surface token>` on the same
pinned TLS connection origin. Keep the token out of URLs. Each active
surface grants reads of only its current bitmap and rich icon hashes.
Replacing the frame or closing the connection retires that grant. The
simulator uses the browser session cookie.

The strip along the bottom uses the RGB light colours. When space permits,
it also shows three dots for pending, a check for done, a cross for failure
or a dash for an unavailable source. Unavailable labels are greyed out.

Use short labels for small displays. The hub draws a built-in 5×7 uppercase
alphabet, digits and common punctuation. Unsupported characters become `?`.
Labels wrap to at most three lines; a final ellipsis marks clipped text where
space permits. Below 5×7 pixels the control shows just its status colour.
For full Unicode text, use a rich display.

Built-in deck and PC icons use pixel glyphs. Stored icons are read by hash and
rendered with the hub's bounded media decoder. A missing or invalid icon
leaves the label usable. The surface never loads fonts or source URLs.
