# Devices

Devices shape a track's sound. They sit in a chain in the device panel at the bottom, which shows the selected track's devices. **Shift+Tab** shows or hides it.

## The chain

- MIDI effects come first, then the instrument (on an instrument track), then audio effects.
- The **+** button at the end of the chain adds a device. You can also drag one from the browser.
- Click a device's title to see what else fits in its place. Drag the title to move the device along the chain or into a rack.
- Click a device to pick it. Then **Ctrl+D** duplicates it, **Delete** removes it, and **←** and **→** pick the next one.
- The switch on a device's title bar turns it off. A device that is off costs nothing.
- **Save** keeps a device's settings as a preset in the browser. **⇄** swaps it for another preset in place.

Hover over a device's title to read what it does. Press **F1** with a device picked to open its page in the [device reference](device-reference.md).

## Knobs

- Drag a knob up or down; hold Shift for finer steps. Double-click resets it.
- Right-click a knob to show its automation.
- Every knob can be mapped to a MIDI controller (see [Controllers](controllers.md)) or a rack macro.

## Racks

Racks hold devices in parallel chains:

- An **Audio Effect Rack** runs up to eight chains of effects side by side and mixes them. It can also split the sound by frequency band or into mid and side.
- An **Instrument Rack** layers or splits instruments, each chain played by its key and velocity zones.
- A **Drum Rack** has a pad for each note, each with its own sample or instrument and effects.
- A **MIDI Effect Rack** runs chains of MIDI effects.

Every rack has macros: knobs that move many parameters inside it at once. Map a macro by clicking Map, then the control. Variations store the macros' settings to recall later, and Randomize tries new ones.

## Modulators

LFO, Envelope Follower, Shaper and the MIDI modulators (MIDI Shaper, Expression Control, Envelope MIDI) move other controls. Map them like a macro: their value moves each mapped parameter between its minimum and maximum.

## The browser

**Ctrl+Alt+B** opens the browser on the left, and **Ctrl+F** searches it as you type. It lists instruments, audio and MIDI effects, plug-ins, clips, samples and your own folders.

- Click a sample to preview it. **↑** and **↓** move, **Enter** loads onto the selected track.
- Drag a row onto a track, a Drum Rack pad, a slot or the device chain.
- **1** to **7** put a row in a coloured collection; **T** tags it.
- Right-click a sound for **Show Similar**: the sounds most like it.

## Patch devices

Patch Effect, Patch MIDI Effect and Patch Instrument run Pure Data patches. Each `param` receiver in the patch becomes a knob. Pick a patch from Ripple's library, or press **Load…** for your own `.pd` file. Choose the abstractions it uses at the same time: the song keeps them with the patch.

The card has four tabs: **Knobs**, **Patch**, **Parameters** and **Console** (what the patch prints).

### The patch view

**Patch** shows the patch as boxes and wires. Click it, or **Edit patch**, to open it large over the page:

- Double-click a box to type in it. Enter keeps the change and Esc leaves it as it was. A number box opens its settings.
- **Object** (**Ctrl+1**), **Message** (**Ctrl+2**), **Number** (**Ctrl+3**) and **Comment** (**Ctrl+5**) add a box.
- Drag a box to move it. Drag from an outlet to an inlet to wire them.
- **Delete** removes the selected boxes or wire.
- **Open** goes into a subpatch, or into an abstraction the patch carries. **Add…** brings more abstractions in from the computer.
- **Close** (or Esc) closes the editor.

Each change is one undo step, and the patch is saved as Pure Data itself would write it. In the desktop app, **Edit in Pd** opens the patch in Pure Data from the song's Patches folder; save it there and **Reload** reads it back.

## Plug-ins

VST3 plug-ins play in the desktop app, each in a sandbox of its own. See [The desktop app](desktop.md#plug-ins).

For every device, see the [device reference](device-reference.md).
