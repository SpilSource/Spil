# PC audio setup

Configure the signed-in desktop **locally**, then follow the
[soundboard wizard](soundboard.md). Start with low levels, headphones and
the receiving app disconnected from any call. Leave input monitoring and
sidetone off. The agent opens playback streams only. Voice mixing, if you
enable it, happens on the PC; no microphone samples go to the agent or hub.
macOS has no PC audio backend.

## Linux: PipeWire and WirePlumber

Monitor-only playback works on a running PipeWire desktop with a default
output. For **Spil Mic**, use PipeWire 1.6 or newer (the combine module must
sum overlapping channels) and WirePlumber. `pw-dump` and `wpctl` are needed
for ducking. Source builds require `pkg-config`, ALSA and PipeWire/SPA
development headers and libclang for CPAL's native PipeWire backend.

1. In `wpctl status -n`, find the physical headphones/speakers and make
   them the default **sink** in your sound settings. Keep the hardware mic
   as the default **source**. Do not select Spil Soundboard as a system
   output: it is a routing bus.
2. Save [90-spil.conf](../crates/spil-platform-linux/90-spil.conf) as
   `~/.config/pipewire/pipewire.conf.d/90-spil.conf` in your user account.
   Create the directory if needed. The supplied file makes a pads-only mic.
   To include your voice, run `wpctl inspect <source-id>` locally and
   replace `YOUR_PHYSICAL_MIC_NODE` with the exact hardware `node.name`
   (for example `alsa_input.usb-…`). Do not use a wildcard, a sink monitor,
   `spil-mic` or a default-device alias.
3. Sign out and back in, or restart the user audio session with
   `systemctl --user restart pipewire pipewire-pulse wireplumber` if those
   are your user units. This interrupts other audio. Restart the agent,
   check `wpctl status -n` and select **Spil Mic** as the input in the
   receiving app.

One four-channel CPAL stream feeds `spil-soundboard`. Its front pair
(`FL FR`) goes via `spil-listen` → `spil-monitor` to the default output.
Its rear pair (`RL RR`) goes via `spil-feed` to **Spil Mic**. Only this
virtual source mixes in the optional `spil-voice` stream. Keep the channel
order, names, sink capture and no-remix settings intact. Check links
locally with `pw-link -l` if a leg is silent. If the board exists but has
the wrong channel count or missing nodes, fix the graph before playback.
To undo, switch the receiving app back to the physical mic, remove only
the drop-in you added and restart the session and agent.

## Windows: WASAPI and VB-CABLE

1. For monitor-only sounds, set the Windows default **output** to your
   headphones or speakers. For the mic route, install the standard
   [VB-CABLE driver from VB-Audio](https://vb-audio.com/Cable/) locally
   following the vendor's instructions, then reboot if requested.
2. Check Sound settings after installation. Keep your physical default
   output. Enable **CABLE Input (VB-Audio Virtual Cable)** under playback
   and **CABLE Output** under recording. Leave their original names.
   Select **CABLE Output** as the receiving app's microphone. Leave
   **Listen to this device** off. Restart the agent.
3. Optional voice mix: use a local audio bridge with a dedicated voice-only
   playback session. Select the physical mic as its only source and
   **CABLE Input** as its only destination. Disable fallback to the default
   output and local monitoring. For ducking, set the agent's local
   `SPIL_VOICE_APP` environment variable to that bridge's executable name
   (no path) before launching the agent. Use a single bridge session.

For **Both**, one WASAPI stream plays to the default render endpoint and
one to **CABLE Input**. A missing, renamed or ambiguous cable prevents mic
playback. Making the cable the default prevents monitor playback. If the
mic route is missing, check both endpoints and the exact name; the agent
does not install drivers or redirect mic audio to speakers. To undo, stop
the bridge, restore the receiving app's input, clear `SPIL_VOICE_APP`
and use the vendor's local uninstaller if you no longer need the cable.

## Verify the routes

In **Admin → Audio setup**, check the active PC, then test each output:

| Test | Headphones | Receiving app's input meter |
|---|---|---|
| Monitor, silent room | Chime | No chime |
| Mic, silent room | Silent | Chime |
| Speak with voice mix enabled | No voice | Voice |

If voice reaches the headphones, stop and check the local graph, bridge,
hardware sidetone and receiving app's input monitoring. Route indicators
report endpoint discovery, not the receiving app's input selection.

Pad and master gains multiply independently per output. Zero disables a
route. **Duck** temporarily sets the voice stream's volume control to one
quarter of its previous value during mic playback. This requires the
optional voice mix above; leave Duck off for pads alone. It never sets
the physical mic level. Each sound or live WAV segment drains its enabled
outputs, closes the streams and restores the local mix, including on
playback errors. An intervening manual volume change wins. A disappearing
device can prevent restoration; check the bridge level after reconnecting.
Consecutive segments can have a short gap.
