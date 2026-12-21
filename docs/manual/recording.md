# Recording

## Audio

1. Select an audio track and press **A** to arm it. In the browser, Ripple asks to use the microphone or input the first time.
2. Press **R** (or **F9**) to record from the playhead. The song plays while you record.
3. Press **R** again to punch out and keep playing, or **Space** to stop.

The take becomes a clip on the track. **C** turns the metronome on, and **Shift+C** sets a count-in of one or two bars.

Each audio track's header shows what it records: an input of your audio interface by name (**Focusrite In 1**, **Focusrite In 2**, or **Focusrite In 1+2** for the pair in stereo). Pick another there, or in the mixer's In/Out. An input the interface hasn't got (or an interface opened without its inputs) shows in red, and a recording that comes back empty says why.

A track can also record another track, a return or the master: set its **Audio From** in the [mixer](mixer.md). Monitor (In, Auto, Off) on each track says when you hear its input: always, only while armed, or never.

## MIDI

Arm an instrument track and record. What you play, with pitch bend, the mod wheel, sustain and pressure, is written into a MIDI clip.

- **+** in the top bar (MIDI Arrangement Overdub) adds notes into the clip underneath instead of making a new one.
- The record quantisation menu beside it puts recorded notes on a grid.
- **Ctrl+Shift+C** (Capture MIDI) turns what you just played into a clip, even if you weren't recording. Played while stopped, it becomes a loop at the playhead, and its tempo is found from your playing.

## Loop recording, takes and comping

Set the loop and record over it. Each pass becomes a take, shown as a lane under the track (**Ctrl+Alt+U** shows or hides them). The last take plays.

To build a comp from the best parts:

- Drag across a take lane to select part of it, then press **Enter** to put it in the comp.
- **↑** and **↓** give the selected range to the take above or below.

Where parts of the comp meet they crossfade. The comp is ordinary clips, so you can edit it like any other.

## Recording automation

Turn on the Automation Arm (**Alt+A**) and record. Every control you move is written as automation. **Touch** writes while you hold a control; **Latch** keeps writing its last value until playback stops. See [The Arrangement](arrangement.md#automation).

## Latency

Click **Audio** in the top bar to see the latency. The browser and the system set it there. For the lowest latency, use the desktop app with your interface's ASIO driver and a small buffer. See [The desktop app](desktop.md).
