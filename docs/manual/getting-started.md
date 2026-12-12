# Getting started

Ripple Workspace is a place to make songs: record, arrange, play clips live, mix and export. It runs in the browser and as a Windows app. Both are the same app; the Windows app plays through your audio interface and can host VST3 plug-ins. See [The desktop app](desktop.md).

## The screen

- **The top bar** holds the transport (start, play, record, loop, metronome), the position, the tempo and the song's title. On the right are Open, Save, Export, the CPU meter and the master volume.
- **The track heads** on the left show each track's name, arm, mute and solo buttons, volume and pan.
- **The timeline** in the middle is the Arrangement: each track's clips laid out in time. See [The Arrangement](arrangement.md).
- **The device panel** at the bottom shows the selected track's devices. Shift+Tab shows or hides it. See [Devices](devices.md).
- **The return tracks** sit under the arrangement. See [The mixer](mixer.md).

Tab switches to the [Session View](session.md). Ctrl+Alt+M opens the [mixer](mixer.md), and Ctrl+Alt+B the browser.

## Try the sample song

Open the app with `?demo` at the end of its address to load a small sample song. Press **Space** to play and stop. Press **Home** to go back to the start.

## Make a track

- **Ctrl+T** inserts an audio track after the selected one.
- **Ctrl+Alt+Shift+T** inserts a MIDI track. It plays the built-in synth until you choose another instrument.
- Drop audio files on a track, or press **Ctrl+I** to add them at the playhead. Ripple copies them into the song.
- **Ctrl+Shift+M** makes a new one-bar MIDI clip at the playhead. Double-click it to open the piano roll.

## Play notes

Arm an instrument track with **A**, then play a MIDI keyboard. With no keyboard, **Ctrl+Shift+K** turns the computer keyboard into one: the keys A W S E D F T G Y H U J K O L P play notes, Z and X change the octave, and C and V the velocity.

## Find any command

Press **Ctrl+K** for the command palette. Type part of a name, or a key such as `ctrl+d`, and press Enter. Every action in the app is a command, and each can be put on keys you choose with **Ctrl+,**.

Press **Shift+?** for the Info View. It tells you what the control under the mouse does.

## Undo

Every edit can be undone with **Ctrl+Z** and redone with **Ctrl+Shift+Z**.

## Save and open

- **Ctrl+S** saves the song as one `.ripple` file, with its audio inside. Flowstate opens it too.
- **Ctrl+O** opens a `.ripple` file, or a `.briktion` file from Flowstate.
- While a song has unsaved changes, Ripple keeps a copy about 30 seconds after each change. If the app closes before you save, the next start offers to recover it.
- **Ctrl+Alt+S** saves a named version of the song, and **Ctrl+Alt+V** lists them, so you can go back to any one.

## Export

**Ctrl+Shift+R** opens Export. Pick WAV, FLAC or MP3, the range (the song, the loop or the time selection) and what to render: the master, or each track as its own file (stems). A loudness target such as -14 LUFS sets the level for you. Exports are made by the same engine you hear, faster than real time.
