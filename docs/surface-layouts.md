# Surface layouts

Use `spil.d/surfaces.yaml` to give a surface a preferred [profile](profiles.md)
or bind its controls to specific buttons. Omit the file to use automatic layout.

## Example `surfaces.yaml`

Suppose your `desk` profile has a `main` page with `mute` and `light` buttons.
Your surface manifest declares `kind: pad` and controls `F1` and `F2`. To put
the light on `F1` on one device, replace `pad-2` below with its device ID.

```yaml
# yaml-language-server: $schema=../schemas/surfaces.schema.json
"kind:pad":
  profile: desk
  pages:
    main:
      F1: mute
      F2: light
"device:pad-2":
  pages:
    main:
      F1: light
```

The hub looks for `device:<id>` first, then `kind:<manifest.kind>`. Matches
are exact and case-sensitive. A device entry replaces the entire kind entry:
`pad-2` inherits neither the `desk` preference nor the `F2` binding. Other
`pad` devices prefer `desk` and use both bindings. A device with no matching
entry uses automatic layout.

Both `profile` and `pages` are optional. Under each page ID, put the manifest
control ID on the left and the saved button ID on the right. The same control
can have a different binding on another page. Use 1–128 UTF-8 bytes for each
kind, device ID and control ID, with no surrounding whitespace or control
characters.

Run [`spil validate` and `spil plan`](config-cli.md) before applying. Validation
checks selector syntax and that every named profile, page and button exists.
It can run while devices are offline, so check control IDs against the
manifest. Layouts do not grant access to restricted profiles or buttons.

Explicit bindings use only visible buttons on the current effective page
or dock. Other controls are cleared. With no mapping for this page, the
hub fills controls in row-major order from visible placements, then the
dock. On overflow, the last control becomes **More**. Tap for the next
sheet, hold for 600 ms to go back. Both wrap. On a single-control pad,
hold to advance and tap to activate. A fader at zero acts as a hold.
Each nonzero turn or normalized value event activates the mapped button
once. A quick second tap (within 300 ms) follows the button's normal press
policy; it never schedules a third action.
