# Control OBS from a Spil agent

1. Run [the desktop agent](agent-startup.md) on the PC running OBS Studio.
2. In OBS **Tools → WebSocket Server Settings**, enable the v5 server. Note
   the port (default `4455`) and keep authentication enabled. Use **Show
   Connect Info** to get the password for the agent.
3. Set `SPIL_OBS_PASSWORD` in the agent's environment and add
   `--obs 127.0.0.1:4455` to `spil-agent run`. Keep the password out
   of button YAML. The connector accepts numeric loopback addresses only; a hub on another
   machine reaches OBS through the agent. OBS needs no incoming LAN rule.
4. Create two scenes in OBS and try a scene button. Change scenes manually
   in OBS too: the active indicator should follow the program output.

Use `pc` for the CLI's selected machine, or a [configured group](profiles.md).
`obs` is shorthand for the default PC's OBS connector: `obs.streaming` and
`pc.obs.streaming` refer to the same status, and `connector: obs` uses
`action: scene.switch` without a second prefix. For group `desk` and scene `Camera`:

```yaml
id: on-camera
label: Camera
actions:
  - connector: desk
    action: obs.scene.switch
    params: { scene: Camera }
active_when: { state: desk.obs.scene, eq: Camera }
```

## Actions

Names match OBS exactly. Parameters are objects; use `{}` for commands
without arguments.

| Action | Parameters |
|---|---|
| `obs.scene.switch` | `{ scene: Camera }` sets the program scene, including in Studio Mode |
| `obs.source.visibility` | `{ scene: Camera, source: Logo, visible: true }` |
| `obs.mute.set` | `{ input: "Mic/Aux", muted: true }` |
| `obs.mute.toggle` | `{ input: "Mic/Aux" }` |
| `obs.stream.start`, `obs.stream.stop`, `obs.stream.toggle` | `{}` |
| `obs.record.start`, `obs.record.stop`, `obs.record.toggle` | `{}` |
| `obs.replay.start`, `obs.replay.stop`, `obs.replay.toggle`, `obs.replay.save` | `{}` |
| `obs.virtual_camera.start`, `obs.virtual_camera.stop`, `obs.virtual_camera.toggle` | `{}` |

Visibility looks up the scene item by name each time, using OBS's first
match for duplicate sources. Configure stream destinations and recording
settings in OBS. Enable the replay buffer in OBS output settings before
starting it; saving requires a running buffer. Stream controls declare a
network side effect. Other commands declare a local side effect.

## Live state

Prefix these keys with the machine or group ID in conditions and labels.

| Key | Value |
|---|---|
| `obs.online` | Whether the enabled OBS worker completed its snapshot |
| `obs.scene` | Current program scene name |
| `obs.scenes` | String containing a JSON array of names in OBS response order, e.g. `["Intro","Camera"]` |
| `obs.streaming`, `obs.recording` | Whether each output is active |
| `obs.muted` | Mute flag of the first global **Mic/Aux** device (`mic1`), unknown if unavailable |

Mute actions can target any named input. Muting another input does not
change which microphone the indicator tracks. The scene list is a string
because the state catalog has no array type.

## Connection and failures

The connector uses [OBS WebSocket v5](https://github.com/obsproject/obs-websocket/blob/master/docs/generated/protocol.md)
JSON, RPC version 1. It answers a password challenge using OBS's two
SHA-256/base64 steps. It subscribes to changes before taking a snapshot
and rechecks the snapshot every 30 seconds. A connection or operation
that stalls for five seconds fails. Failed connects back off from half
a second to 30 seconds.

Offline output state is unknown, never `false`. Actions submitted while connecting
or offline fail. If a connection drops during an action, check OBS before
trying again: OBS might have acted before the reply was lost. Spil never
replays it. An OBS rejection reports the request name and numeric status
code; check the OBS log for details.
