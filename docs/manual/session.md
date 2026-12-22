# The Session View

The Session View is a grid of clips for playing live and trying ideas. Press **Tab** to switch to it (and back to the arrangement), or click **Session** in the top bar. It takes the arrangement's place, as in Live; **Ctrl+Shift+F** splits it above the arrangement instead (to drag clips between them), and back. The choice is remembered.

## The grid

Each column is a track. Each row is a scene. Scene launch buttons sit on the right, and a mixer sits under the clips.

- Drag a clip from the Arrangement onto a slot to copy it there.
- Double-click an empty slot on an instrument track for a new one-bar MIDI clip.
- Click a slot's ▶, or select it and press **Enter**, to launch it.
- Launch a scene to play its whole row. Its empty slots stop their tracks.
- **0** stops the selected track. **Delete** clears a slot.
- Drag a slot to move it, or Ctrl-drag to copy it.

Use the arrow keys to move around the grid.

## Scenes

**Ctrl+I** inserts a scene, **Ctrl+D** duplicates one, and **F2** renames it. A scene can set the song's tempo and time signature when it launches, and can have its own follow action.

## When clips start

Clips start on the launch quantisation set in the top bar (1 bar unless you change it). A clip can have its own. Waiting clips blink; playing ones show their progress.

## Clip settings

The panel under the grid shows the selected slot's settings:

- **Launch mode**: Trigger, Gate (plays while held), Toggle, or Repeat.
- **Legato**: a new clip carries on from where the one it replaces had got to.
- **Follow actions**: after a number of loops or a set time, do A or B by chance: stop, play again, the next, previous, first, last, any or another clip, or jump to a scene.
- The loop length, the gain and the velocity.

**Alt+E** opens a clip's envelopes: volume and pan for audio, device parameters for MIDI.

## Back to the Arrangement

A track that you launched in the Session stops playing the Arrangement. **Back to Arrangement** (in the palette) makes every track play the Arrangement again.

## Recording in the Session

On an armed track, an empty slot shows ●. Click it to record into the slot from the next launch point; click again to end it, and the clip loops. **Session Record** (in the palette) records every armed track into the selected scene.

**Length** in the Session bar ends a recording after a set number of bars. With **Takes** on it records pass after pass, each a take you can comp in the slot's settings.

**Shift+F9** records what the Session plays into the Arrangement as clips.

See [Recording](recording.md) for more.
