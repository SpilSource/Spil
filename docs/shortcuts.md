# Global hotkeys and launcher entries

`spil-agent shortcuts` generates files for **one** saved button. Review them
and install them in your desktop session. Each activation runs `spil-agent
press --profile … --button …` once. That process reads the current user's
paired identity and sends the press over mTLS. The files contain the local
executable path and IDs, never a token, PIN, key or button action.

1. [Install the agent](agent-startup.md) and [pair](pairing.md) as the
   desktop user, using the default data directory.
2. Try the [Desk light button](editor.md) on the home page of the
   [desk profile](profiles.md). Both IDs are `desk` in these examples.
   Substitute your saved IDs, not labels or grid positions.
3. Test `press` in a terminal first. Watch the lamp on a second deck.
   Choose a free key combination; the generator runs offline and cannot
   check desktop bindings or hub permissions.

## Hyprland and Walker (Omarchy)

Run in a directory you control:

```sh
agent="$HOME/.local/bin/spil-agent"
"$agent" press --profile desk --button desk
"$agent" shortcuts hyprland --agent "$agent" --profile desk --button desk \
  --title "Desk light" --hotkey Ctrl+Alt+L
cd spil-desk-light
cat spil-desk-light.desktop spil-desk-light.conf spil-desk-light.lua
```

Install the Walker entry after review:

```sh
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$apps"
cp -i spil-desk-light.desktop "$apps/"
```

Open Walker and search for **Spil - Desk light**. If missing, check that
the desktop applications provider is enabled and refresh the launcher
index (restart Elephant if used). Another XDG applications menu works too.

For the global key, use **one** of the two bindings:

- **Omarchy / `hyprland.conf`:** paste the `.conf` line into
  `~/.config/hypr/bindings.conf` if sourced by Omarchy, or directly into
  `~/.config/hypr/hyprland.conf`.
- **`hyprland.lua`:** paste the `.lua` line into
  `~/.config/hypr/hyprland.lua`.

Run `hyprctl reload`, check `hyprctl configerrors` and press **Ctrl+Alt+L**
from another app. To uninstall, delete the binding line, reload and remove
`spil-desk-light.desktop` from the applications directory.

## Windows Start menu and PowerToys Run

Use PowerShell as the signed-in user:

```powershell
$agent = "$env:LOCALAPPDATA\Spil\spil-agent.exe"
& $agent press --profile desk --button desk
& $agent shortcuts windows --agent $agent --profile desk --button desk --title 'Desk light' --hotkey Ctrl+Alt+L
Get-Content .\spil-desk-light\install.ps1
```

After review, run `.\spil-desk-light\install.ps1`. It uses Windows Script
Host to create `Spil - Desk light.lnk` under the current user's Start menu
**Programs** folder (`shell:Programs` in Explorer). The shortcut targets
the agent directly, with separate arguments and shortcut key. If scripts
are disabled, use **New → Shortcut** in that folder with the same quoted
executable path followed by `press --profile desk --button desk`; set
**Properties → Shortcut → Shortcut key** to **Ctrl+Alt+L**.

Test from another app. If Explorer hasn't registered the key, check the
shortcut properties for conflicts and sign out and back in. Enable
**PowerToys Run → Program**, press **Alt+Space** and enter `.Spil - Desk light`
after indexing. Windows Start search is an alternative. To uninstall, delete
the `.lnk` from `shell:Programs`.

## Other buttons

Repeat with a new title and key. Generation creates `spil-<title>` in the
working directory (lowercase, spaces become hyphens) and refuses an existing
directory. You can move or delete the generated files after installation.
Regenerate if you move the executable or change IDs.

- IDs: up to 128 characters; dot-separated segments starting with a lowercase
  ASCII letter or digit, then those characters, `_` or `-`.
- Title: 1–64 ASCII letters, digits, spaces, `_` or `-`. Start with a letter
  or digit and omit trailing spaces.
- Keys: `Ctrl+Alt+` plus one ASCII letter or digit, case-insensitive.
  Hyprland also accepts `Super+` and `Super+Shift+`.
- Agent: use a trusted absolute `/…/spil-agent` or `C:\…\spil-agent.exe`
  path under 260 characters. Directory names accept ASCII letters, digits,
  spaces, `.`, `_` and `-`; avoid leading spaces, trailing spaces or dots,
  relative components and Windows device names. Use a local drive on Windows.
