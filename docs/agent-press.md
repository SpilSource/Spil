# Press a button from a desktop shortcut

[Pair the agent](pairing.md#3-enroll-a-device) first. Run the command as the
same desktop user, using the saved **profile ID** and **button ID**. For
example, the [profile walkthrough](profiles.md) puts the `desk` light button
in the `desk` profile:

```sh
spil-agent press --profile desk --button desk
```

Use the IDs from the editor, not the label or grid position. Each ID can
contain up to 128 characters. Use lowercase letters, digits, `_` and `-`,
with dots between segments. Start each segment with a letter or digit.

The command selects the only paired machine in the [agent data
directory](agent-startup.md#local-controls). If you paired several machines,
add `--machine desk-linux` to select one. If you paired with `--data-dir`,
pass the same directory here. Only the stored agent certificate, key, hub
address and certificate pin are used. No browser session, PIN or
`SPIL_AGENT_TOKEN` is needed.

## Bind a key or launcher entry

- **Hyprland:** add the following binding to your configuration, adjusting
  the executable path and IDs. Use a single-press binding without repeat.

  ```ini
  bind = SUPER SHIFT, L, exec, /home/ann/.local/bin/spil-agent press --profile desk --button desk
  ```

- **Walker:** create `~/.local/share/applications/spil-light.desktop` for
  the applications provider. Update the path, then search for **Desk light**.

  ```ini
  [Desktop Entry]
  Type=Application
  Name=Desk light
  Exec=/home/ann/.local/bin/spil-agent press --profile desk --button desk
  Terminal=false
  ```

- **Windows:** create a shortcut named **Desk light** in the Start Menu
  Programs folder (`shell:Programs`). Set its target to the installed agent,
  for example `"%LOCALAPPDATA%\Spil\spil-agent.exe" press --profile desk --button desk`.
  Launch it by name from Start or assign a **Shortcut key** in Properties.

Each invocation sends one mTLS `POST /api/agent/press` with
`{"profile":"desk","button":"desk"}`. The hub resolves the button; the
shortcut runs no local action itself. Keep the normal paired agent running
for buttons that use its PC capabilities.

Exit status zero means the hub returned HTTP 204. Other responses and
connection errors return a nonzero exit status. The connection timeout is
5 seconds, with a 10-second total request timeout. The command never follows
redirects or retries. If the reply is lost, check the deck before pressing
again: the first press may have taken effect.
