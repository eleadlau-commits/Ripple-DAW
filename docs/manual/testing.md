# Testing on your hardware

A short checklist for the first sessions with Ripple Workspace for Windows on a real studio PC. Work down it in order. Note what you hear and see, and save a report when something goes wrong.

## When something goes wrong

Run **Report a problem** (palette). Press **Ctrl+K** and type "report".

- The app saves a zip in Documents\Ripple Workspace\Problem reports and shows it in Explorer. The browser app downloads it.
- Nothing is sent anywhere. Attach the zip to your message yourself.
- It holds the app's log, the audio and MIDI settings as they run, each plug-in with its sandbox and late blocks, your settings and the song.
- The song is in the zip with its audio. Take it out before sending if it is private.

Save the report straight after the problem, before you restart: the log starts again with the app. Say in your message what you did just before.

## Before you start

- Windows 11, 64-bit, at 1920 × 1080 with 125% scaling (the window is 1536 px wide).
- The interface's own ASIO driver installed, and ASIO4ALL for a second run.
- A USB MIDI keyboard. Push 2 or Push 3 and a Launchpad if you have them.
- A loopback cable (an output into an input) for the timing checks.
- Ableton Live 12 on the same PC for the comparison at the end.

## 1. First run

1. Start the app on a clean PC. The first-run flow shows the audio step.
2. The **In use** line names the ASIO driver and the buffer actually playing. Check both against the driver's own control panel.
3. Switch the driver and back. Switch MIDI inputs off and on. Restart: the choices stay.
4. Open each template. Each one plays on **Space**.
5. Take the tour, then a lesson from Help.
6. From Empty, make an instrument track, draw a clip and hear it.

If the line says the driver runs another buffer than the one you picked, set the buffer in the driver's control panel.

## 2. Plug-in windows in sandboxes

With sandboxes on, open Serum, Kontakt and Pro-Q.

- Edit in each window, resize it both ways, type in it.
- Switch apps: the window stays over Ripple.
- Crash a plug-in while its window is open. Its card says so and the song plays on.
- If a window won't open, **Run in the app** opens it.

## 3. What sandboxes cost

Load 32 sandboxed plug-ins. Play at 64 and then 128 frames, first with the PC quiet, then busy. Do the same with the plug-ins in the app.

- Note where each setup drops out.
- Save a report after each run: its plug-in list shows each plug-in's late blocks.
- In the repo, `cargo run --release -p ripple-native --example isolate_bench -- song rt` gives the same numbers on this PC.

## 4. Controllers

- Push 2: the display, the touch strip, note repeat, Duplicate, Quantize, Fixed Length, every button and pad pressure.
- Unplug Push and plug it in again while a song plays.
- Push 3: its palette. A Launchpad: its colours.

## 5. Outboard gear

With a loopback cable and a real synth:

- Ping the External Audio Effect and the External Instrument.
- Export and Freeze a track with each: both play through the interface in real time.
- The render lines up with the dry track to within one sample.

## 6. Isolated Pd patches

Load 8 patches and turn on Isolate patches. Toggle it while playing. In Task Manager's Details tab, end one `ripple-workspace.exe` whose command line ends in `--pdhost` (add the Command line column). Its card offers Restart: use it.

## 7. Crash recovery

Record a take, and end the main `ripple-workspace.exe` in Task Manager while recording. Start the app again: it offers the song back. Check what of the take came back.

## 8. Timing and sync

- Record a click through the loopback cable, with the interface's driver and with ASIO4ALL. The take lines up with the click.
- Link with Live on one network: start each app in turn and listen for the downbeats.
- A drum machine as MIDI clock for 5 minutes, with an audio loop playing. Listen for drift.
- At 64 frames, play a heavy song and listen for dropouts.

## 9. Against Live 12

Play the same song in both on this PC, with sandboxes on and then off. Note the lowest buffer each plays cleanly at and the CPU each shows.

## 10. Also worth a listen

- Melodyne (ARA 2) on an audio track: edit, save, reopen. The edit is still there, and an export has it.
- Chrome and Edge with a 64-track song in the browser app.
- Corpus and Amp into a limiter at their defaults, by ear.
- An export against a reference loudness meter.

See also [The desktop app](desktop.md#buffer-size-and-latency) and [Sandboxes](desktop.md#sandboxes).
