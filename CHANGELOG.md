# What's new in Ripple Workspace

The newest first. The app's What's new panel (Ctrl+K, "What's new") shows this file: each
`## ` heading is a release, each `- ` line a change. Keep them short and plain.

## M30 · December 2026

- A preview of the new native UI comes with every build: Start menu > Ripple Workspace (new native UI, preview), or ripple-workspace-native.exe beside the app. Your songs still open in Ripple Workspace.
- Ripple Workspace for Windows has an installer (RippleWorkspaceSetup.exe): no administrator needed, a Start menu shortcut, .ripple files open in the app, and its own icon.
- A track's own instrument in Rust: switching instruments, pads, Slice to Drum Rack, MIDI effects, presets, kits and modulator maps are each one quick step.
- Returns and the master in Rust: their faders, sends, envelopes, adding and removing returns, and Track Delay on a return.
- Freeze, Flatten and Bounce in Place run in Rust; Bounce in Place keeps the track's effects, switched off.
- Recording and capture in Rust: MIDI takes, Capture MIDI, Session recording, Record Session into Arrangement and Comp to Arrangement.
- Separate to Stems, bounces, Import MIDI, Convert to MIDI and Push's step and quantise edits now edit the song in Rust.

## M29 · December 2026

- Track Delay, as in Live: each track can be heard up to a second later or earlier, set in ms or samples under the mixer's In/Out.
- Configure Mixer's ticked sections can be read, a focused automation lane no longer types into the next song, and undo history is kept.
- Under the hood: the first effects, MIDI effects, racks, modulators and the built-in instruments' parameters are written once, in the engine, like every other device.
- Tracks, groups and routing now run in Rust: insert, move, delete, group and ungroup, the mixer's fields and Audio To/From are each one quick step, also in a 500-track song.
- Under the hood: adding, moving, copying and setting devices, racks, macros, Drum Rack pads and plug-in slots are now edits of the song in Rust (your songs are unchanged).
- Clip edits run in Rust: split, copy, trim, fades, crossfades, warp markers, clip envelopes, crop, reverse, consolidate, comping and Insert/Delete/Duplicate/Cut/Paste Time.
- Tempo, time signatures, sections, the loop, Session View and track automation now edit the song in Rust: an automation edit in a 500-track song is hundreds of times faster.
- The groove pool as in Live: Extract a groove from any MIDI or audio clip, and grooves on warped audio clips.
- Grooves get Base, Quantize and Velocity down to -100% (accents reversed), Import and Export as .agr files, and Commit on audio.
- Link Follow Only, as in Live 13: follow the session's tempo and transport without changing them. Untick Link Start Stop Sync to share only the tempo.

## M28 · December 2026

- The mixer as Live 13: Unsolo on the master clears every solo, sends can be sliders, and Configure Mixer hides sections.
- Nineteen effects (Echo to Tuner) follow the sample rate they run at, and sound exactly as before at 48 kHz.
- Under the hood: the round-one effects, MIDI effects, racks and modulators each live in a file of their own and follow their sample rate; they sound as before.
- Every device's settings, ranges, parameters and presets are now written once, in the engine, and the page's device data is made from them (nothing changes in your songs).
- Plug-ins with a sidechain input can be keyed by any track, as the Compressor can, in the app or in a sandbox.
- Instruments with more outputs play each pair on its own track: Audio From picks the track, then "Kit 3-4".
- Automation from the keyboard, as in Live 12.2: click a lane, then arrows walk the grid, Enter makes or picks a point, Tab steps, typing sets its value.
- Export Tempo and Time Signatures: Export adds `<name> tempo.mid` with the range's tempo map and meters, so the audio lines up in another DAW.
- Separate to Stems takes only what a clip plays; Separate Stems for Time Selection only what the selection covers.
- Pick which stems to make; Merge to Single Track sums two or three of them into one track.
- Bounce as in Live 12: Bounce Track in Place, Bounce to New Track (Ctrl+B), group bounces and Paste Bounced Audio. Bounces sound exactly as the song did.
- The song is now held in Rust: open, save, edits, undo. A newer Flowstate's fields are kept, undoing a deletion restores its comments, and 12,000 clips add in seconds.
- Drum Buss, Echo, Resonators and Cabinet run as fast as before they followed the sample rate (Drum Buss was 13% slower), and the app opens sooner.

## M26 · December 2026

- New instrument tracks play in the startup song, after New song and in every template alike.
- Live's keys: Ctrl+Shift+T inserts a MIDI track and Ctrl+N starts a new song. The old keys still work.
- Notes are named as in Live everywhere: middle C is C3.
- A Drum Rack's clip opens folded to its pads, named, the kick at the bottom. Euclid and the other generators start on the kick.
- An empty Drum Rack's card loads a kit in one click, and the browser puts kits first for it. Names take the width before paths.
- The device panel opens tall enough for its devices, a new device scrolls into view, and the splitter shows its grip.
- The Patch editor floats inside the window, the piano roll's toolbar has a ⋯ menu, and menus match the theme.
- A late sandbox no longer holds up the song: Ripple plays the plug-in's last sound, blended, and a card under its slot shows how often.
- Plug-ins you mark stable can run in the app, skipping the sandbox (a palette command turns this on).
- Report a problem saves a zip of the log, your audio and MIDI settings, the plug-ins and the song, ready to send.
- The first run names the ASIO driver and buffer size in use, and the manual has a checklist for testing on Windows.
- Drum Synth's default level was checked and kept: one hit peaks near -12 dBFS (the clipping reported came from stacked clips).
- A new lesson, Beat from Empty: a Drum Rack, a kit, a clip and your own hits, from nothing.
- The manual covers Live's keys, drum clips, loading a kit, late sandboxes and Report a problem.

## M25 · December 2026

- The top bar fits any window from 1280 px: controls that have no room move into a ⋯ menu, and come back as it grows.
- Open, Save, Add audio and Export are icons with names on hover. The Bin shows only when it holds something.
- The + menu is a searchable popover with categories and Recent. The device panel's height is yours to drag, and kept.
- The instrument picker is a readable list, cut-short labels show their full text, and the patch editor opens larger.
- Edit opens a sandboxed plug-in's own window, kept in its sandbox. If it can't, Run in the app moves the plug-in.
- Live set's first Space launches a scene. Every template track has a name, and the levels no longer clip.
- The tour points at what is on screen, and empty views say where the clips are.
- Lessons in Help: five short hands-on lessons on the templates, with Show me.
- Sandboxed plug-ins next to each other play as a run, in one round trip, and render ahead as far as needed.
- Drum Synth gets Rimshot and FX, 42 models, MPE and 130 presets. Looplet gets ping-pong and a tape motor.
- Console EQ's drive is a class A stage, and Opto Compressor's makeup a gentle tube stage.
- The manual is up to date: the first run, templates, Push, the patch view, sandboxes, real-time renders and recovery.
- The manual's shortcuts and palette names are checked against the app's commands, so they stay right.

## M24 · December 2026

- A first-run flow: pick your audio and MIDI, then start from Beat, Song, Live set or Empty.
- Three small template songs that play straight away.
- A six-step tour of the app. Skip it, or take it again from the palette.
- Empty Arrangement, Session, browser and chain views now say what to do.
- In the browser, devices that need the desktop app are greyed in the + menu, with the reason.
- This What's new panel.
- Help in the app (F1): the manual, a reference for every device, hover help and a shortcut sheet.
- Push 2's display in the desktop app, the touch strip, Repeat, Duplicate, Quantize and Fixed Length.
- Push's Mute, Solo, Stop Clip, Delete, Select and Master buttons, and pad pressure.
- The patch view: see and edit a Pd patch's boxes and wires in the app, with its abstractions.
- Plug-ins run in sandboxes by default: one that crashes is bypassed, with Restart. "In app" opts one out.
- Isolate patches: each Pd patch in a process of its own, on the desktop.
- Freeze and export a song with outboard gear in real time, through the audio interface.
- A closed or crashed app brings your unsaved song back when it opens again.
- Damaged songs open or are refused with a message, and undo and redo are tested at random.
- Two tracks' devices no longer share a meter or a ping. The bundled Pd effects keep their level.
- Sandboxed plug-ins render ahead on the desktop, so they cost less.

## M23 · December 2026

- External Audio Effect and External Instrument for outboard gear, with Ping to measure latency.
- The CV set: CV Utility, LFO, Shaper, Envelope Follower, In, Clock In and Out, CV Instrument and CV Triggers.
- MIDI Monitor.
- Push 2 and 3 in User mode, and the Launchpads as Push-class surfaces.
- Pure Data patches play in the browser too, with a bundled library of 15 patches.
- Ripple Stems: Separate to Stems in the desktop app, and as an ARA 2 plug-in for other hosts.
- The browser: swap to similar, background analysis, browse from a chain's end or a track's header.
- Tracks render several blocks ahead on the desktop, and the browser uses every core when it can.

## M22 · December 2026

- Meld's 17 engines, Drum Synth's 24 models, Poli and Bass.
- Live 12 Suite's remaining effects, five classic dynamics and EQ effects.
- Link Audio, the Tempo Follower and Arrangement Sync.
- Patch devices: Pure Data inside the engine.
- Comping across Session takes.
- Ripple Spectral as a VST3 and CLAP plug-in.

## M21 · December 2026

- MPE input and recording, poly aftertouch and multi-clip editing.
- Looplet, Collision and Meld.
- Group freeze and flatten, and tracks that cost nothing when switched off.
- CPU meters for the song, each track and each device.
- 32 macros with curves and modulation; Round Robin.
- Filter Delay, Looper, Channel EQ, EQ Three, Dynamic Tube, Auto Shift and more.

## M20 · December 2026

- Shortcut editor and command palette.
- Up to 512 tracks, panels in their own windows.
- ARA 2 plug-ins such as Melodyne.
- Render matrix, MIDI files and exact tempo ramps.
- Tension, Drum Synth, Mallet, Granulator, Clipper, Transient Shaper and Tape.
- Separate to Stems and Convert to MIDI.

## M10 to M19 · December 2026

- Warping in Complex, Complex Pro and Beats, in real time, with auto-warp.
- Racks: Instrument, MIDI Effect, Drum, Multiband and Mid-Side.
- Session View at parity: launch modes, follow actions, recording into slots.
- The browser, with preview; MIDI learn and controller mapping.
- Freeze, versions, autosave and crash recovery.
- Multicore audio on the desktop.
- The master chain, loudness export, groups, sidechains and return tracks.

## M1 to M9 · December 2026

- Opens Flowstate songs; records, edits, mixes and exports.
- MIDI tracks, the piano roll and the built-in synth.
- Ripple Workspace for Windows: ASIO and VST3 plug-ins.
- Automation of volume, pan and sends.
