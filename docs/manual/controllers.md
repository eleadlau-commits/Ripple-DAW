# Controllers

## MIDI keyboards

Plug in a USB MIDI keyboard and arm an instrument track (**A**). Notes, pitch bend, the mod wheel, the sustain pedal and pressure all play and record. In the browser Ripple uses Web MIDI; the desktop app opens MIDI inputs itself.

**MPE input** (in the palette) lets an MPE controller bend, slide and press each note on its own.

With no keyboard, **Ctrl+Shift+K** plays notes from the computer keyboard.

## MIDI mapping

1. Press **Ctrl+Alt+K** (or **MIDI** in the top bar). The controls you can map turn blue.
2. Click a control, then move a knob or press a key on your controller.
3. Press **Esc** to leave.

Volumes, pans, sends, mute, solo, arm, device knobs, plug-in parameters, the transport, slots and scenes can all be mapped. While map mode is on, the list of mappings shows each one's range and takeover mode. **Delete** removes the selected control's mappings. Mappings are saved with the song.

## Control surfaces

Open **Control surface** from the palette (**Ctrl+K**) to see the controller in use and its mode.

### Launchpad

A Launchpad X, Mini MK3 or Pro MK3 is set up when you plug it in.

- **Session** mode plays an 8 by 8 box of the Session View, outlined on screen. Pads launch clips, the side buttons launch scenes, and the arrows move the box.
- **Note** mode plays the selected (or armed) track in the clip's scale, in key or chromatic.
- **Drum** mode plays a Drum Rack's pads; press it again for the 16-step sequencer.
- **Custom** plays one of the song's Custom Layouts.

### Push 2 and Push 3

Ripple uses Push in User mode. Push 2 is switched to it for you; on Push 3, press its own User button.

- **Pads** work in the same modes as a Launchpad: **Session**, **Note** (back to the last pad mode), and **Layout** for the next pad mode. **Scale** switches between in key and chromatic. Pad pressure presses the note the pad holds.
- **Encoders.** The eight encoders move the selected device's parameters (**Device**) or the mix (**Mix**: volume, pan or a send of the box's eight tracks). The buttons above the display pick the bank or the page. The buttons below it select the tracks.
- **Transport.** Play, Record, Undo and Metronome work as in the app.
- **Track buttons.** **Mute** and **Solo** act on the selected track. **Stop Clip** stops its clip (with Shift, every clip). **Delete** deletes the selected device. **Master** selects the master. Hold one of them and press a lower button or a Session pad to act on that track or clip instead. Hold **Select** and press a pad to pick a slot without launching it.

#### The display

In the desktop app, Push 2's display shows the device's bank or the mixer, with each encoder's name and value. Under them it shows the target track's clip with its playhead, the pad mode, and what Repeat, the touch strip and Fixed Length are doing. The Control surface panel shows the same picture, so you can see it without a Push. In the browser the display stays dark.

#### Touch strip

The touch strip bends pitch (it springs back to the centre) or moves the mod wheel (it stays where you leave it). Shift and a touch switches between them, as does the **Strip** button in the Control surface panel. It plays the armed tracks, or the selected track when none is armed.

#### Repeat

Press **Repeat** and hold pads: they play again and again on the song's grid. The scene buttons pick the rate, from 1/4 at the bottom to 1/32 triplets at the top. Hold **Repeat** for more than half a second and it is on only while you hold it.

#### Duplicate, Quantize and Fixed Length

- **Duplicate** copies the target track's clip into the next empty slot below. In the Session, hold it and press a clip, then the slot to copy it to, or a scene button to copy the scene.
- **Quantize** quantises the target track's clip with the piano roll's settings. In the Session, hold it and press a pad to quantise that clip.
- **Fixed Length** turns a fixed length for Session recording on or off. Hold it and press a lower button to pick 1, 2, 4, 8 or 16 bars.

Each of these is one undo step.

#### Push 3 colours

Push 3's manual documents only a few pad colours, so Ripple uses those. **Push 3: full colours** in the Control surface panel lights its pads in every colour, as on Push 2. Turn it off if the colours look wrong.

### Knob controllers

The MIDI Fighter Twister, X-Touch Mini, Launch Control XL and BeatStep control the selected device, eight parameters at a time, with their lights following.

## Custom Layouts

In the Control surface panel, a Custom Layout is an 8 by 8 grid of pads, each a note. Click a pad and type a note (C3, F#2 or 60). **New** starts from what the pads play now. Layouts are saved with the song.

## Sync

- **Follow MIDI clock** (palette) takes tempo, start and stop from a MIDI input.
- In the desktop app Ripple can send MIDI clock and join **Ableton Link** to share tempo and start and stop with other apps on the network.
- Link's boxes are in the Audio box. Untick **Link Start Stop Sync** to share only the tempo and the beat (Live 13's Tempo Only).
- **Link Follow Only** follows the session's tempo and transport but never changes them. The tempo field, Play and Record wait while it is on.
- A song opened while others are in the session takes the session's tempo.
