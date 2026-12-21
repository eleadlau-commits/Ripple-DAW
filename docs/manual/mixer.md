# The mixer

**Q** (beside Tab; or **Ctrl+Alt+M**, **Alt+M**) shows the mixer: every track, group, return and the master as a channel strip. The Session View has the same mixer under its clips.

## A strip

From top to bottom:

- **In**: where the track listens. For audio, the interface's input, another track, a return or the master. For MIDI, every MIDI input or another track's notes.
- **Out**: the master, a group, or in the desktop app a pair of the interface's outputs.
- **Sends**: one knob per return track, with a switch to send before or after the fader.
- **Pan**, then the **fader** and its meter.
- **On** (mute), **Solo** and **Arm**, and the crossfader side (A or B).
- A small meter shows how much of the CPU the track takes.

Drag a fader or knob; Shift is finer and a double-click resets it. Click a strip's name to show its devices.

**Unsolo** on the master strip (and under the Session's scene column) takes every track's and return's solo off at once, as one undo step. It lights while something is soloed.

## Configure the mixer

Right-click a strip for **Configure Mixer**: show or hide Device Slots, Performance Impact, In/Out, Sends, Returns and the Crossfader, or **Show All**. Right-click a section for **Hide Section**. Right-click a send to show the sends as **sliders** or as dials. The faders grow into the room a hidden section leaves.

These are this computer's settings, not the song's, and both mixers follow them. On a small window the faders shorten so the track buttons always show; on a very small one the mixer scrolls.

## Return tracks

Return tracks take the sends of every track and add a shared effect. A new song has two: A, a reverb, and B, a delay on the beat. **Ctrl+Alt+T** adds one, up to eight. A return can send to the returns after it.

## The master

Click the master meter (top right) or press **Ctrl+M** to see the master chain: an EQ, a glue compressor and a limiter. Below them the loudness meter shows momentary, short-term and integrated LUFS and the peak. Exports go through the same chain.

## Routing

- A track's **Audio From** can be another track (before its effects, after them or after its fader), a return, or the master (resampling). Armed, it records that.
- A compressor, gate or vocoder can listen to other tracks through its sidechain, for ducking.
- An instrument track's **MIDI From** can be another track, and **MIDI To** can play another track's instrument.

Ripple refuses routings that would loop back on themselves.

## Delay compensation

Devices and plug-ins that need time to work are lined up for you, on tracks, sends, returns and inside racks, so everything stays in time.

## The CPU meter

The CPU meter in the top bar shows how much of each block's time the engine takes. It turns amber past 50% and red past 85%. Each strip and each device shows its own share. Freezing a track or switching it off frees its share.
