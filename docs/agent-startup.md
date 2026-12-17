# Starting the desktop agent

For a hub on another computer, [pair with it](pairing.md) and start the agent
with `run --machine desk --paired`. Use that command for autostart and omit the
token and local hub steps below. Run in the same user account as pairing.

## Local preview

Run the hub and agent on the **same PC**, in your normal user account. The
agent opens an outbound WebSocket to `ws://127.0.0.1:7420/agent`. In local
preview mode, `run --hub` accepts only numeric loopback socket addresses,
such as `127.0.0.1:7420` or `[::1]:7420`. Match the hub's `--bind` if you
change it. There is no agent port to open.

Build both binaries from the repository root:

```sh
pnpm --dir web install --frozen-lockfile
pnpm --dir web build
cargo +stable build -j 4 --release --locked -p spil-agent -p spil-hub --features spil-hub/embed-web
```

Both processes need the same `SPIL_AGENT_TOKEN`: 32–128 ASCII letters or
digits. Generate it once, keep it out of command lines and source control,
and restart both processes if you rotate it. The machine ID must match a
hub `--pc-members` entry and contain 1–64 characters from `a-z`, `0-9`, `_`,
`-`. The examples use `desk`.

## Linux / Hyprland

Install the binaries and create a private environment file once:

```sh
install -Dm755 target/release/spil-agent ~/.local/bin/spil-agent
install -Dm755 target/release/spil-hub ~/.local/bin/spil-hub
mkdir -p ~/.config/spil
(umask 077; set -C; printf 'SPIL_AGENT_TOKEN=%s\n' "$(openssl rand -hex 32)" > ~/.config/spil/agent.env)
```

Start the hub in one terminal:

```sh
. ~/.config/spil/agent.env
export SPIL_AGENT_TOKEN
~/.local/bin/spil-hub --pc-members desk
```

In another terminal in your graphical session:

```sh
~/.local/bin/spil-agent capabilities --json
. ~/.config/spil/agent.env
export SPIL_AGENT_TOKEN
~/.local/bin/spil-agent run --machine desk
```

### systemd user unit

Stop the foreground agent with Ctrl+C. Save the following as
`~/.config/systemd/user/spil-agent.service`:

```ini
[Unit]
Description=Spil desktop agent
PartOf=graphical-session.target
After=graphical-session-pre.target

[Service]
Type=exec
EnvironmentFile=%h/.config/spil/agent.env
ExecStart=%h/.local/bin/spil-agent run --machine desk
Restart=on-failure
RestartSec=5s

[Install]
WantedBy=graphical-session.target
```

```sh
systemctl --user daemon-reload
systemctl --user enable --now spil-agent.service
systemctl --user status spil-agent.service
```

Use a session with a StatusNotifier tray host. The agent checks for
`playerctl` (media), `wpctl` and `pactl` (volume), `hyprctl` (focus), `wtype`
(input), `busctl` (session services) and `notify-send` (notifications) on
startup. Restart it after installing tools. If Hyprland does not activate
`graphical-session.target`, run these at compositor startup, in order:

```sh
systemctl --user import-environment WAYLAND_DISPLAY HYPRLAND_INSTANCE_SIGNATURE
systemctl --user start spil-agent.service
```

The agent reconnects if the hub starts later. Use
`journalctl --user -u spil-agent` for diagnostics and
`systemctl --user disable --now spil-agent.service` to disable autostart.

## Windows login

Use PowerShell as the signed-in desktop user. Install both executables and
create a DPAPI-protected token for this account and PC once:

```powershell
$dir = "$env:LOCALAPPDATA\Spil"
New-Item -ItemType Directory -Force $dir | Out-Null
Copy-Item target\release\spil-agent.exe,target\release\spil-hub.exe $dir
$bytes = New-Object byte[] 32
$rng = [Security.Cryptography.RandomNumberGenerator]::Create()
$rng.GetBytes($bytes)
$rng.Dispose()
$hex = [BitConverter]::ToString($bytes).Replace('-', '')
ConvertTo-SecureString $hex -AsPlainText -Force | ConvertFrom-SecureString |
    Out-File "$dir\token.dpapi" -NoClobber
Remove-Variable hex, bytes
```

Save this as `%LOCALAPPDATA%\Spil\start-agent.ps1`:

```powershell
$ErrorActionPreference = 'Stop'
$secret = Get-Content "$PSScriptRoot\token.dpapi" | ConvertTo-SecureString
$env:SPIL_AGENT_TOKEN = [PSCredential]::new('spil', $secret).GetNetworkCredential().Password
Start-Process "$PSScriptRoot\spil-agent.exe" -ArgumentList 'run --machine desk' -WindowStyle Hidden
```

Start the hub and agent from PowerShell:

```powershell
$dir = "$env:LOCALAPPDATA\Spil"
& "$dir\spil-agent.exe" capabilities --json
& "$dir\start-agent.ps1"
$secret = Get-Content "$dir\token.dpapi" | ConvertTo-SecureString
$env:SPIL_AGENT_TOKEN = [PSCredential]::new('spil', $secret).GetNetworkCredential().Password
& "$dir\spil-hub.exe" --pc-members desk
```

For automatic startup, open **Task Scheduler → Create Task**. Select your
account, **Run only when user is logged on**, and **At log on** for that
user. Choose **Start a program** → `powershell.exe` and enter these arguments,
substituting the full path to your script:

```text
-NoProfile -WindowStyle Hidden -File "C:\Users\yourname\AppData\Local\Spil\start-agent.ps1"
```

Keep the task unprivileged. The tray, focus, media and input APIs need the
interactive desktop; do not install the agent as a Windows service.

## Local controls

- `capabilities` lists platform support. `run` advertises the actions enabled
  for that session. Shell and input start disabled. Add `--allow-shell` or
  `--allow-input` individually to the agent command to opt in.
- With a supported tray, review new or changed commands locally. Approval
  does not replay a failed press: press again after approving. Use the tray
  to revoke approvals or quit. Ctrl+C and Linux SIGTERM also stop the agent.
- `--data-dir PATH` overrides local approval storage. Defaults are
  `$XDG_DATA_HOME/spil` (normally `~/.local/share/spil`) on Linux and
  `%LOCALAPPDATA%\spil\data` on Windows. The macOS stub requires an explicit
  data directory for protocol testing.

## PC controls

Visit `http://127.0.0.1:7420/?deck=pc`. The hub and selected machine have
separate indicators. Play/pause, previous, next and stop control media.
The next row changes master volume in 5-point steps, toggles master mute
and mutes the focused application when its sound session can be identified.
For a dual-boot PC, use `--pc-members desk-linux,desk-windows` and a matching
`--machine` in each OS. The first member with a current snapshot wins.
On disconnect pending work fails; it is not replayed on another member.

To configure the last four keys, pass `--pc-actions /path/to/shortcuts.json`
to the hub. Provide an array with four entries, using `null` to leave a key
unassigned. Example for Linux:

```json
[
  {"label":"Files","action":"shell.run","params":{"command":"xdg-open ~"}},
  {"label":"Find","action":"input.chord","params":{"chord":{"modifiers":["ctrl"],"key":{"char":"f"}}}},
  {"label":"Greeting","action":"input.text","params":{"text":"Hello!"}},
  {"label":"Music 30%","action":"volume.app_set","params":{"app":"spotify","level":0.3}}
]
```

Use the appropriate shell for the active OS. For review in the tray, command
and text values are limited to 48 printable ASCII characters. Each changed
action needs its own local approval. A declined request does not execute.
The approval file contains digests, not commands. The four shortcut slots
also accept `volume.app_mute` (`app`, `muted`), `volume.mute` (`muted`) and
`volume.set` (`level`, a number from 0 to 1).
