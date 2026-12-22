# The desktop app

Ripple Workspace for Windows is the same app as the browser's, playing through your audio interface with its ASIO driver. It also hosts VST3 plug-ins, outboard gear and control voltages.

## Install

Download `ripple-workspace-windows.zip` from the latest release, unzip it anywhere, and run `ripple-workspace.exe`. Keep the `web` folder next to it.

The download also carries a preview of the new native UI: **Ripple Workspace (new native UI, preview)** in the Start menu, or `ripple-workspace-native.exe` in the same folder. It plays the same songs on the same engine, but it is still being built: keep using Ripple Workspace for your work.

Ripple runs at 48 kHz. The interface opens when the app starts.

## Buffer size and latency

Click **Audio** in the top bar to pick the buffer size (32 to 512 frames) and see the latency. A smaller buffer answers sooner but needs more of the computer. If you hear crackles, pick a bigger one. The app remembers your choice.

## Songs on disk

Each song has a folder in `Documents\Ripple Workspace`. Its exports, frozen tracks, versions, stems and patches are kept there, so copying the folder takes the whole song with it.

## Plug-ins

Ripple finds VST3 plug-ins in `C:\Program Files\Common Files\VST3`.

- Add one from the **Plug-ins** device on the selected track: up to four effects, and an instrument on an instrument track.
- Click a plug-in's name for its parameters. **Edit** opens the plug-in's own window, sandboxed or not. It opens over the app (each new one a step down and to the right), stays above it, and can be resized from its edge or by the plug-in. **Edit** again brings it to the front. A sandboxed plug-in's window belongs to its sandbox: if the plug-in crashes, only its window closes.
- If a sandboxed plug-in's window can't open, a card offers **Run in the app**: it moves the plug-in into the app (one undo step) and opens its window there.
- Plug-ins are saved in the song with their settings.
- **Sidechain.** An effect with a sidechain input (a compressor, a ducker, a vocoder) shows a **Sidechain** menu under its row: pick the tracks it listens to, as with the Compressor's sidechain. **Pre** listens before their faders, so a muted ghost kick still keys it.
- **More outputs.** An instrument with more than two outputs (a drum sampler's kit pieces, say) lists them under its row. To play one on its own track, set an audio track's **Audio From** in the mixer to the instrument's track, then pick the output (such as "Kit 3-4") where the taps are, and turn its Monitor to In. The row says which track plays each output.

**ARA plug-ins**, such as Melodyne, work on audio tracks: they play the track's clips and let you edit them in their window. Their edits are saved with the song.

### Sandboxes

Each plug-in runs in a sandbox: a process of its own. If it crashes, it goes silent and the song plays on. An effect is bypassed and an instrument goes quiet. A card under its slot says so: **Restart** loads it again with its last settings.

- **In app** on a plug-in's row runs that one plug-in inside the app instead. A crash can then close the app. Click it again to put the plug-in back in a sandbox. The choice is kept in the song and can be undone.
- **Run plug-ins in sandboxes** (palette) turns sandboxes off or on for every plug-in on this computer. Each plug-in is loaded again with its settings.
- ARA plug-ins always run in the app.
- **Run plug-ins marked stable in the app, or sandbox every plug-in** (palette) lets the plug-ins you trust skip the sandbox. While it is on, a plug-in's row shows **Stable** in place of **In app**: marking a plug-in stable runs it in the app on this computer, in every song.

When the computer is busy, a sandboxed plug-in sometimes answers too late for a block. Ripple then plays the plug-in's own last sound for that block, blended in and out so it doesn't click, instead of making the whole app wait. A plug-in that is late often shows a card under its slot with how often, and **Run in the app** (or **Mark stable**). The one whose count keeps climbing is the one that costs: pick a bigger buffer, or run it in the app.

A sandboxed plug-in adds a little work to each block, so a song with many of them takes more of the CPU. Sandboxed plug-ins next to each other in a chain play each block in one round trip, each handing its sound straight to the next, so a chain of them costs little more than one. Tracks with sandboxed plug-ins render a few blocks ahead while the song plays; when the computer falls behind, Ripple renders a block or two further ahead for a while.

### Isolate patches

**Isolate patches** (palette) runs each Pure Data patch in a process of its own, as plug-ins are. It is off unless you turn it on. Patches move while they play, at the same latency. A patch that crashes is bypassed, and its card offers **Restart**.

## Outboard gear

- The **External Audio Effect** sends a track through a hardware effect and back.
- The **External Instrument** plays a hardware synth over USB MIDI and hears it back.

**Ping** on either card measures the round trip, so delay compensation keeps the hardware in time.

The hardware's sound only exists while the interface plays, so a song or track that uses it can't be rendered faster than real time. Freeze, Flatten and Export then play it through the interface in real time, which takes as long as the song. A bar shows the progress and the time left, and **Cancel** stops it. CV In counts as hardware too. The browser can't do this, so it says to render in the desktop app.

## Control voltages

The CV devices (CV LFO, CV Instrument, CV Triggers and the others) send and receive control voltages through a DC-coupled audio interface, to play and be played by a modular synth. See the [device reference](device-reference.md#audio-effects).

## Outputs

A track's or return's **Out** can be a pair of the interface's outputs, and the master's **Cue** picks where previews and the metronome play. See [The mixer](mixer.md).

## Report a problem

If something goes wrong, press **Ctrl+K** and run **Report a problem**. It saves one zip file holding the app's log, your audio and MIDI settings, the plug-ins with their sandbox state and late counts, and the song. Send the zip with a few words on what you did and what happened.

For your first sessions on a studio PC, [Testing on your hardware](testing.md) is a checklist to work through.

## MIDI and sync

The app opens MIDI keyboards itself, so notes play on time whatever the page is doing. It can send MIDI clock to every MIDI output and join Ableton Link.
