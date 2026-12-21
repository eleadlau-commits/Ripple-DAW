# The Arrangement

The Arrangement is the song laid out in time: a row per track, clips along it, bar numbers at the top.

## Moving around

- **Space** plays and stops. **Home** goes back to the start, **End** to the end of the song.
- **=** and **-** zoom in and out; **0** fits the whole song.
- The mouse wheel scrolls, Shift+wheel scrolls sideways, and Ctrl+wheel zooms.
- **↑** and **↓** pick the track above or below.

## Clips

- Click a clip to select it; Shift-click or drag a box to select several. **Ctrl+A** selects every clip, **Esc** deselects.
- Drag a clip to move it along the grid or to another track. Alt+Shift-drag copies it.
- Drag a clip's edges to trim it, and the small squares at its top corners to fade it in or out.
- **←** and **→** nudge the selection by a beat (with Shift, a bar).
- **Ctrl+E** splits at the playhead, **Ctrl+D** duplicates, **Ctrl+C**, **Ctrl+X** and **Ctrl+V** copy, cut and paste at the playhead.
- **Delete** removes the selected clips. Recordings go to the Bin on the right, so nothing is lost; the Bin shows once it holds something.
- **Ctrl+J** consolidates clips into one, **Ctrl+Alt+F** crossfades clips where they meet, **Ctrl+Alt+R** reverses audio, and **Ctrl+Shift+J** crops clips to what they show.

The grid follows the zoom. **Ctrl+1** and **Ctrl+2** make it narrower or wider, and **Ctrl+4** turns snapping on or off. Hold Alt while dragging to move freely.

## Time edits

Drag in a track's empty space to select a range of time. Then **Ctrl+Shift+D** duplicates that time on every track, **Ctrl+Shift+Delete** deletes it, **Ctrl+I** inserts silence of that length, and **Ctrl+Shift+X** cuts it to paste back with **Ctrl+Shift+V**.

## The loop

Drag in the top strip of the ruler to set the loop, or press **Ctrl+Shift+L** to loop the selection. **Ctrl+L** turns the loop on and off. With the loop off, the brace disappears: a click in the strip moves the playhead like the rest of the ruler, and a drag still sets a new loop. Right-click the strip for **Start loop here**, **End loop here**, the same at the playhead, **Loop the selection**, **Loop on/off** and the punch toggles. Punch-In and Punch-Out are toggles in the loop settings (the **▾** beside the loop button): they hold recording to the loop's ends.

Right-click the sections strip to add a section where you clicked or at the playhead, rename or delete one, or loop it.

Drag the browser's right edge to make it wider or narrower, and the bottom panel's top edge to make it taller; double-click an edge to go back. Each is remembered, separately for the Session View.

The return tracks' **Hide returns** button (or **Ctrl+Alt+Shift+R**) hides them in the arrangement, the mixer and the Session View; they still play, and the song remembers it.

## Sections

Sections (Intro, Verse and so on) show in the strip under the bar numbers. Click one to jump there. Double-click the strip to add one, drag its mark to move it, and double-click its name to rename it.

## Tempo and time signatures

Type a tempo in the top bar. For changes over the song, press **Alt+T** to show the tempo lane:

- Double-click the lane to add a tempo change, and drag it up, down or along.
- Double-click a change (or press **Alt+R**) to ramp smoothly to the next one.
- Double-click the row at the foot of the lane to set a time signature from that bar, such as 7/8 or 6/8.

Clips, automation and sections keep their bars when the tempo changes.

## Warping audio

An audio clip with warp on follows the song's tempo. **Ctrl+Alt+W** turns warp on or off. Each clip has a warp mode:

- **Beats** cuts the sound at its hits. Best for drums.
- **Tones** suits single voices and instruments.
- **Complex** and **Complex Pro** suit whole mixes; Complex Pro keeps a voice's character when you transpose it.
- **Re-Pitch** changes speed and pitch together, like tape.

Double-click the waveform to add a warp marker, then drag its handle to stretch the audio between its neighbours. Dropped loops with a clear beat warp on by themselves.

## MIDI clips and the piano roll

Double-click a MIDI clip (or select it and press **Ctrl+Shift+E**) to open it in the piano roll. Double-click to add or remove a note, drag notes to move them, drag their right edge to change their length, and Alt-drag to change velocity. **B** turns on Draw mode. **Ctrl+U** quantises. The velocity lane underneath edits how hard notes are played, and the controller lane edits pitch bend, the mod wheel and any CC. **Esc** closes it. When the window is narrow, the toolbar's last buttons move into its **⋯** menu.

Notes are named as in Live: middle C (note 60) is C3, so a kick on note 36 is C1. The roll, the step sequencer, the Drum Rack and every device card use the same names.

### Drum clips

A clip on a Drum Rack (or a Drum Synth kit) opens folded to the rack's pads: one row per pad, named after its sound, the lowest pad at the bottom. Draw on a row and that pad plays. The generators, such as Euclid, start on the kick pad. **Alt+F** folds any clip to the rows that hold notes.

The step sequencer (**Steps** in the piano roll, or **Alt+S**) shows a clip as a grid of steps, a lane per drum or one melodic lane.

## Automation

**Shift+A** shows automation. Each track's lane shows one envelope, picked in its head: volume, pan, a send or any device parameter. Right-click a device knob to show its envelope.

- Click to add a point, drag to move it, and double-click to delete it.
- Alt-drag the line between two points to curve it.
- **B** (Draw mode) draws steps on the grid.

**From the keyboard**, as in Live 12.2: click a lane (or Alt+click a point to select it) and the lane takes the keys. A dashed line marks its insert marker.

- **Left/Right** move the insert marker along the grid (**Shift**: a bar). **Alt+Left/Right** jump it to the previous or next point.
- **Enter** selects the point at the insert marker, or makes one there on the line. **Tab** and **Shift+Tab** select the next and previous point.
- With a point selected: **Left/Right** move it along the grid, **Up/Down** change its value (**Shift**: finer), and typing a number sets it (dB for volume and sends, 25L or -25 for pan). **Delete** deletes it. **Enter** keeps the change as one undo step, **Escape** cancels it. **Ctrl+Z** right after puts it back and selects it again.
- Without a point selected, **Up/Down** go to the lane above or below. **Alt+Up/Down** show the track's next automated parameter, **Shift+Alt+Up/Down** any of its parameters. **Escape** leaves the lane.

To record automation, turn on the Automation Arm (**Alt+A**) and record. Every control you move is written. Moving an automated control by hand while playing overrides its envelope until **Re-enable Automation** (**Alt+Shift+A**). **Ctrl+Alt+A** (Capture Automation) turns the moves you just made, without recording, into automation.

## Freeze, flatten and switching tracks off

- **Ctrl+Alt+Shift+F** freezes a track: its instrument and devices are rendered to audio, and it costs almost nothing to play. Do it again to unfreeze.
- **Flatten** (in the palette) makes the frozen audio the track's clip for good.
- **Ctrl+Alt+0** switches tracks off: no sound and no cost, until you switch them on.

A track that plays outboard gear freezes in real time, through the audio interface. See [The desktop app](desktop.md#outboard-gear).

## Bounce

Bouncing commits a track, a group, some clips or a time selection to audio, as in Live 12. Each bounce sounds exactly as the song did, and each is one undo step.

- **Bounce Track in Place** (in the palette) turns the selected track into an audio track that plays its own sound. Its instrument, MIDI effects and devices are rendered into the clips, and its fader, pan and sends stay as they were. The clips keep the layout the old clips had and are named "… (Bounce)". A reverb or delay tail stays on its clip. The track's audio effects and plug-ins are kept but switched off, so you can switch them back on. Session clips are bounced too. A frozen track is simply flattened.
- On a group, the same command (**Bounce Group in Place**) turns the group into one audio track that plays its bus. Its tracks are removed, and with them their sends to the returns (as in Live: the bus is what is bounced; the toast names the tracks whose sends went). Undo brings them back.
- **Ctrl+B** (**Bounce to New Track**) bounces the selected clips, or the time selection, to a new audio track just below. One new track is made for each track. The new track copies the original's colour, fader, pan, sends and routing, and their automation. The original is kept, switched off. With a time selection on a group, the group's bus is bounced (**Bounce Group to New Track**), and the new track goes after the group's tracks.
- **Ctrl+Alt+Shift+V** (**Paste Bounced Audio**) renders what you copied, as it sounds now, and pastes it as audio at the playhead. It can go onto an audio track or an empty MIDI track, which becomes an audio track. If a take lane's range is selected, the bounce becomes a new take of that lane instead. If you copied with a time selection, everything in the selection is rendered.

Bounces render through the track's own chain: the instrument and devices before its fader. In the desktop app the files also go into the song's Bounce folder. A track that plays outboard gear bounces in real time, as a freeze does.

## Groups

**Ctrl+G** groups the selected tracks, **Ctrl+Shift+G** ungroups them, and **Alt+Enter** folds a group.

## Audio to stems and MIDI

Right-click an audio clip for **Separate to Stems**, which splits what it plays (between its start and end) into vocals, drums, bass and other on new tracks, and mutes the original track. With a time selection over audio clips, **Separate Stems for Time Selection** separates only that part: the stems' clips cover the selection, and the original's part is split off and silenced while the rest of it plays on. In the dialog, tick the stems to make; with two or three ticked, **Merge to Single Track** sums them into one clip on one track (Drums + Bass + Other makes an instrumental). **Convert Harmony**, **Melody** or **Drums to New MIDI Track** writes what the clip plays as notes on a new track.
