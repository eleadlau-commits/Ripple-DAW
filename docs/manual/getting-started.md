# Getting started

Ripple Workspace is a place to make songs: record, arrange, play clips live, mix and export. It runs in the browser and as a Windows app. Both are the same app; the Windows app plays through your audio interface and can host VST3 plug-ins. See [The desktop app](desktop.md).

## The first run

The first time Ripple opens on a computer, a short setup shows:

1. **Audio.** In the desktop app, pick your audio interface's ASIO driver and the MIDI inputs to play from. In the browser, pick where the sound goes and press **Play a test sound**, then **Connect MIDI** if you have a keyboard.
2. **Start with.** Pick a template (see below), or Empty.

**Skip setup** (or Esc) starts an empty song. The setup doesn't come back by itself. To see it again, open the palette (**Ctrl+K**) and run **Audio output and MIDI** (in the desktop app, **Audio and MIDI setup**) or **New song from a template**.

## Templates

Each template is a small song made from Ripple's own sounds, so it plays straight away, even offline.

- **Beat**: drums, bass and chords in a four-bar loop at 92 bpm.
- **Song**: an intro, a verse and a chorus at 100 bpm, and a track for vocals.
- **Live set**: four scenes of loops at 124 bpm, ready to launch in the [Session View](session.md).
- **Empty**: eight tracks and two returns, with nothing on them.

Beat and Song play with **Space**. Live set opens in the Session View: launch a scene to hear it. Each template is also in the palette as **New song: Beat**, **New song: Song** and so on.

## The tour

After the first template, a six-step tour points at the parts of the screen: the transport, the Arrangement, the browser, the Session View, the device panel and the palette. **Next** (or →) moves on, **Back** (or ←) goes back, and **Skip tour** (or Esc) ends it. Run **Take the tour** from the palette to see it again.

## What's new

After an update, a note at the bottom says so, with a **What's new** button. It lists the changes in each release, the new ones marked. Run **What's new** from the palette to read it any time.

## The screen

- **The top bar** holds the transport (start, play, record, loop, metronome), the position, the tempo and the song's title. After them come the buttons for the browser, the Session View and the mixer; Open, Save, Export and Help; and the CPU meter and the master volume.
- **The track heads** on the left show each track's name, arm, mute and solo buttons, volume and pan.
- **The timeline** in the middle is the Arrangement: each track's clips laid out in time. See [The Arrangement](arrangement.md).
- **The device panel** at the bottom shows the selected track's devices. **Shift+Tab** shows or hides it. See [Devices](devices.md).
- **The return tracks** sit under the arrangement. See [The mixer](mixer.md).

**Tab** switches to the [Session View](session.md). **Ctrl+Alt+M** opens the [mixer](mixer.md), and **Ctrl+Alt+B** the browser.

When a view is empty it says what to do, with buttons for the usual first steps.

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

Press **?** (Shift+/) for the Info View. It tells you what the control under the mouse does.

## Help

Press **F1**, or click **Help** in the top bar, for this manual. It opens on the page for what you are working on: the picked device, the piano roll, the mixer or the Session View. Type in its search box to find a section. **Shortcuts** lists every key, as you have set them. Rest the mouse on a device's title to read what it does.

## Undo

Every edit can be undone with **Ctrl+Z** and redone with **Ctrl+Shift+Z**.

## Save and open

- **Ctrl+S** saves the song as one `.ripple` file, with its audio inside. Flowstate opens it too.
- **Ctrl+O** opens a `.ripple` file, or a `.briktion` file from Flowstate.
- **Ctrl+Alt+S** saves a named version of the song, and **Ctrl+Alt+V** lists them, so you can go back to any one.

## If the app closes

While a song has unsaved changes, Ripple keeps a copy about 30 seconds after each change. If the app or the browser tab closes before you save, the next start brings the song back by itself, with a note: "Recovered … It isn't saved yet." Press **OK** to keep working on it, or **Discard** to start empty. If you open another song first, Ripple offers the kept copy instead, with **Recover** and **Discard**.

## Export

**Ctrl+Shift+R** opens Export. Pick WAV, FLAC or MP3, the range (the song, the loop or the time selection) and what to render: the master, or each track as its own file (stems). A loudness target such as -14 LUFS sets the level for you. Exports are made by the same engine you hear, faster than real time. A song that plays outboard gear exports in real time instead: see [The desktop app](desktop.md#outboard-gear).
