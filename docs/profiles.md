# Pages, profiles and automatic switching

Follow the [tablet editor walkthrough](editor.md) to place a **Desk light**
button on `main`. Before applying, expand **Profiles, contexts and app
aliases**, choose **Add profile**, enter `desk`, select `main` and choose
**Create profile**. Review and apply. Open **Pages** (`/?deck=layout`) on
two paired tablets. A tap changes the light on both.

## Give each screen its own navigation

1. In the editor, add `tools` and `bar` pages. Open `desk`, include `tools`,
   and choose `bar` under **Dock page**. Use a short grid for the dock,
   for example four columns and one row.
2. Put a new button on `main` with a **Navigate** step to `tools`.
   Put the desk light on `bar` so it stays visible. Place a button with
   **Back** on `tools` or use the navigation controls in the header.
3. Use **Add readout** under the light's label to append `mock.lamp`.
   A missing, unknown or null readout appears as `—`. The hub evaluates
   labels, conditions and availability.
4. Apply. Open `tools` on one tablet. The other tablet stays on `main`.
   Back retraces up to 64 subpages; Home clears that screen's history.
   The web layout supports a 16 × 16 page and a separate 16 × 16 dock.

## Try a context

Create a second profile `live` with a different home page. In that profile,
choose **Add context**, name it `on_air`, and use **Add condition** to match
`mock.lamp` equal to `true`. Choose the priority and debounce time, then
apply. Turn **Auto switch** on for one screen. With **Defer switches** on,
open `tools`, then turn on the lamp. After 1.5 seconds by default, a pending
badge appears. **Home** applies the switch. Turn the light off before
returning home to withdraw the pending switch.

The highest priority true condition wins. Ties use ascending context ID.
No match keeps the current profile; add a lower-priority return context if
you want one. Selecting a profile pins it until **Unpin**. Automatic
switching defaults off, deferral on. Reconnecting the same tab restores
these choices. A full reload starts a new session.

For inheritance, choose **Extends**. See [field overrides and removals](profile-merge.md)
for the YAML rules. The first true **Variant** replaces the default actions;
an unknown condition doesn't match. For example, match `pc.os` to `windows`
and give the variant its own action. A missing capability disables the button
or hides it according to **Unavailable controls**.

## PCs and permissions

`--pc-members linux,windows` admits those two machine IDs in priority order.
The `pc` connector uses the first synchronized member. Use a different
order or subset in `spil.d/machines.yaml`:

```yaml
- id: desk
  members: [windows, linux]
```

Use `desk` as the connector and `desk.os` or `desk.focused_app` in a
condition. A group cannot admit additional agents. App aliases compare
case-insensitively: for example `cs2: [cs2.exe, Counter-Strike 2]` in
`app-aliases.yaml` lets either name match `cs2`.

In **Admin**, use **Custom profile IDs** and **Button IDs** when pairing
or editing a device. Leave a list empty for unrestricted access in that
dimension. Restrictions use saved IDs, not grid positions. Only allowed
profiles and rendered controls go to a configured surface. A full-tree
editing device needs unrestricted access. Use distinct custom names:
`studio`, `pc` and `audio` grants select built-in decks only.

**Press policy** applies across tablets for the same reusable button. While
it runs, `ignore` discards a second press, `queue` keeps up to 16 waiting,
`restart` replaces waiting work and starts again, and `cancel` stops the
sequence. Cancellation interrupts delays and takes effect between actions.
Already dispatched actions finish once. Replacing the configuration,
switching profiles or disconnecting stops remaining steps on that screen.
