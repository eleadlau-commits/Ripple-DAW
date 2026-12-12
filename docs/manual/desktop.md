# The desktop app

Ripple Workspace for Windows is the same app as the browser's, playing through your audio interface with its ASIO driver. It also hosts VST3 plug-ins, outboard gear and control voltages.

## Install

Download `ripple-workspace-windows.zip` from the latest release, unzip it anywhere, and run `ripple-workspace.exe`. Keep the `web` folder next to it.

Ripple runs at 48 kHz. The interface opens when the app starts.

## Buffer size and latency

Click **Audio** in the top bar to pick the buffer size (32 to 512 frames) and see the latency. A smaller buffer answers sooner but needs more of the computer. If you hear crackles, pick a bigger one. The app remembers your choice.

## Songs on disk

Each song has a folder in `Documents\Ripple Workspace`. Its exports, frozen tracks, versions, stems and patches are kept there, so copying the folder takes the whole song with it.

## Plug-ins

Ripple finds VST3 plug-ins in `C:\Program Files\Common Files\VST3`.

- Add one from the **Plug-ins** device on the selected track: up to four effects, and an instrument on an instrument track.
- Click a plug-in's name for its parameters, or **Edit** to open its own window.
- Plug-ins are saved in the song with their settings.

**Run plug-ins in sandboxes** (palette) runs each plug-in in a process of its own. A plug-in that crashes then goes silent with a reload button, and the song plays on. Each block then takes a little longer.

**ARA plug-ins**, such as Melodyne, work on audio tracks: they play the track's clips and let you edit them in their window. Their edits are saved with the song.

## Outboard gear

- The **External Audio Effect** sends a track through a hardware effect and back.
- The **External Instrument** plays a hardware synth over USB MIDI and hears it back.

**Ping** on either card measures the round trip, so delay compensation keeps the hardware in time.

## Control voltages

The CV devices (CV LFO, CV Instrument, CV Triggers and the others) send and receive control voltages through a DC-coupled audio interface, to play and be played by a modular synth. See the [device reference](device-reference.md#audio-effects).

## Outputs

A track's or return's **Out** can be a pair of the interface's outputs, and the master's **Cue** picks where previews and the metronome play. See [The mixer](mixer.md).

## MIDI and sync

The app opens MIDI keyboards itself, so notes play on time whatever the page is doing. It can send MIDI clock to every MIDI output and join Ableton Link.
