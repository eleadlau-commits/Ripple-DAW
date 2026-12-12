# Device reference

Every device Ripple Workspace has, by kind. This page is made from the devices themselves (`node scripts/manual.mjs` writes it), so it always matches the app. In the app, press F1 with a device picked to open its entry. See [Devices](devices.md) for how chains work.

## Instruments

### Analog

A subtractive synth: two oscillators and noise into two multimode filters, with two envelopes and two LFOs. The filters run in series, in parallel or split between the oscillators, and each can be driven. It plays polyphonic or mono with glide.

Parameters you can automate, map and modulate:

- Osc 1 detune: -100 to 100 ct
- Osc 1 width: 0.05 to 0.95
- Osc 1 level: 0 to 1
- Osc 2 detune: -100 to 100 ct
- Osc 2 width: 0.05 to 0.95
- Osc 2 level: 0 to 1
- Noise: 0 to 1
- Noise color: 0 to 1
- Filter 1 cutoff: 20 to 20000 Hz
- Filter 1 resonance: 0 to 1
- Filter 1 drive: 0 to 1
- Filter 1 envelope: -8 to 8 oct
- Filter 2 cutoff: 20 to 20000 Hz
- Filter 2 resonance: 0 to 1
- Filter 2 drive: 0 to 1
- Filter 2 envelope: -8 to 8 oct
- Filter env attack: 0.1 to 20000 ms
- Filter env decay: 1 to 20000 ms
- Filter env sustain: 0 to 1
- Filter env release: 1 to 20000 ms
- Amp attack: 0.1 to 20000 ms
- Amp decay: 1 to 20000 ms
- Amp sustain: 0 to 1
- Amp release: 1 to 20000 ms
- LFO 1 rate: 0.01 to 40 Hz
- LFO 1 amount: 0 to 1
- LFO 2 rate: 0.01 to 40 Hz
- LFO 2 amount: 0 to 1
- Glide: 0 to 5000 ms
- Volume: -60 to 12 dB

### Bass

A mono bass synth: a saw-to-square oscillator, a detuned second saw, a sub and noise into a resonant ladder filter with its own decay. Notes played harder than 100 accent, and overlapping notes slide with glide. Drive adds grit.

Parameters you can automate, map and modulate:

- Wave: 0 to 1
- Width: 0 to 1
- Sub: 0 to 1
- Osc 2: 0 to 1
- Detune: 0 to 50 ct
- Noise: 0 to 1
- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 1
- Filter envelope: 0 to 1
- Filter decay: 10 to 5000 ms
- Accent: 0 to 1
- Drive: 0 to 1
- Glide: 0 to 2000 ms
- Attack: 0.5 to 20000 ms
- Decay: 1 to 20000 ms
- Sustain: 0 to 1
- Release: 1 to 20000 ms
- Key tracking: 0 to 1
- Velocity: 0 to 1
- Volume: -60 to 12 dB

Presets: Rubber Bass, Acid Line, Square Acid, Sub Bass, Reese, Pluck Bass, Growl.

### Collision

A mallet and a noise source strike two modelled resonators: a string, beam, marimba bar, membrane, plate or pipe. The two can sound side by side, or the first can drive the second. Good for mallets, bells and metallic percussion.

Parameters you can automate, map and modulate:

- 1 inharmonicity: -1 to 1
- 1 material: 0 to 1
- 1 brightness: 0 to 1
- 1 decay: 0 to 1
- 1 position: 0 to 1
- 1 spread: 0 to 1
- 2 inharmonicity: -1 to 1
- 2 material: 0 to 1
- 2 brightness: 0 to 1
- 2 decay: 0 to 1
- 2 position: 0 to 1
- 2 spread: 0 to 1
- 1 tune: -48 to 48 st
- 2 tune: -48 to 48 st
- Mix: 0 to 1
- Mallet level: 0 to 1
- Stiffness: 0 to 1
- Mallet noise: 0 to 1
- Noise level: 0 to 1
- Noise color: 0 to 1
- Noise attack: 0 to 1
- Noise decay: 0 to 1
- Release: 0 to 1
- Tune: -48 to 48 st
- Volume: -60 to 12 dB

Presets: Tuned Drum, Bell Tree, Kalimba Box, Glass Pad, Wood Block Pair, Steel Pan.

### CV Instrument

Plays a modular voice from the track’s notes: a pitch CV, a gate and a modulation CV, each to an interface output. It plays one note at a time, with glide, bend range and tuning. Calibrate measures your oscillator and corrects its tuning. Desktop app only.

Parameters you can automate, map and modulate:

- Transpose: -48 to 48 st
- Fine: -100 to 100 ct
- Glide: 0 to 2000 ms
- Bend range: 0 to 24 st
- Gate level: 0 to 10 V
- Mod level: 0 to 10 V
- Attack: 0 to 5000 ms
- Decay: 1 to 5000 ms
- Sustain: 0 to 1
- Release: 1 to 10000 ms

Presets: Mono Voice, Voice with Envelope, Gliding Lead, Velocity to Mod.

### CV Triggers

Plays modular drum modules from the track’s notes. Each of eight triggers answers one note with a pulse on an interface output: a short trigger, or a gate held as long as the note, at a level that can follow velocity. Desktop app only.

Parameters you can automate, map and modulate:

- Note 1 to 8: 0 to 127
- Length: 1 to 200 ms
- Level: 0 to 10 V

Presets: Eight Triggers, Three Drum Modules, Gates.

### Drift

An analogue-style synth: a shaped oscillator, a second one and noise into a 12 or 24 dB filter that drifts a little per voice. Two envelopes, an LFO and a modulation slot. It plays poly, mono with glide or stereo.

Parameters you can automate, map and modulate:

- Shape: 0 to 1
- Osc 2 detune: -12 to 12 st
- Osc 1 level: 0 to 1
- Osc 2 level: 0 to 1
- Noise: 0 to 1
- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 1
- High pass: 10 to 2000 Hz
- Filter envelope: -1 to 1
- Drift: 0 to 1
- LFO rate: 0.01 to 40 Hz
- LFO amount: 0 to 1
- Mod amount: -1 to 1
- Amp attack: 0.1 to 10000 ms
- Amp decay: 1 to 20000 ms
- Amp sustain: 0 to 1
- Amp release: 1 to 20000 ms
- Glide: 0 to 5000 ms
- Spread: 0 to 1
- Volume: -60 to 12 dB

### Drum Sampler

Plays one sample on a Drum Rack pad: tune, volume, pan, start point and an envelope, one-shot or held. Swap to similar sounds with its arrows.

Parameters you can automate, map and modulate:

- Tune: -48 to 48 st
- Volume: -48 to 12 dB
- Pan: -1 to 1
- Start: 0 to 1
- Amp attack: 0.1 to 10000 ms
- Amp decay: 1 to 20000 ms
- Amp sustain: 0 to 1
- Amp release: 1 to 20000 ms

### Drum Synth

Synthesized drums with no samples: nine kinds of drum (kick, snare, rimshot, hi-hat, clap, tom, percussion, cymbal and FX) and 42 models, from classic drum machines to acoustic and physical ones. Tune, Tone and Decay work on every voice; three more knobs change with the model. Velocity, the pitch wheel and MPE play it: a note’s slide brightens it. Put one on each pad of a Drum Rack to build a kit.

Parameters you can automate, map and modulate:

- Tune: -36 to 36 st
- Tone: 0 to 1
- Decay: 0 to 1
- Knob A: 0 to 1
- Knob B: 0 to 1
- Knob C: 0 to 1
- Velocity: 0 to 1
- Key track: 0 to 1
- Volume: -60 to 12 dB

### Electric

A modelled electric piano. A hammer strikes a tine beside a tone bar, and a pickup hears them, as in the real instrument. Stiffness and Force shape the hammer, the pickup’s symmetry and distance shape its tone, and the damper sets how notes stop.

Parameters you can automate, map and modulate:

- Hammer stiffness: 0 to 1
- Hammer force: 0 to 1
- Hammer noise: 0 to 1
- Tine decay: 0 to 1
- Tine color: 0 to 1
- Tone bar: 0 to 1
- Tone bar decay: 0 to 1
- Damper: 0 to 1
- Damper noise: 0 to 1
- Pickup symmetry: -1 to 1
- Pickup distance: 0 to 1
- Volume: -60 to 12 dB

### External Instrument

Plays a hardware synth from the track: notes and controllers go out over USB MIDI, and its sound comes back through the audio interface’s inputs. Ping times a note’s round trip so delay compensation keeps it in time. It plays in the desktop app only.

Parameters you can automate, map and modulate:

- Gain: -70 to 24 dB

Presets: Hardware Synth (3/4, channel 1).

### FM

An FM synth: four operators in eleven algorithms, with feedback and a filter with its own envelope. Good for bells, electric pianos and sharp basses.

Parameters you can automate, map and modulate:

- Operator 1 level: 0 to 1
- Operator 2 level: 0 to 1
- Operator 3 level: 0 to 1
- Operator 4 level: 0 to 1
- Operator 2 ratio: 0.5 to 48
- Operator 3 ratio: 0.5 to 48
- Operator 4 ratio: 0.5 to 48
- Feedback: 0 to 1
- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 1
- Filter envelope: -1 to 1
- Vibrato rate: 0.01 to 40 Hz
- Vibrato: 0 to 2 st
- Glide: 0 to 5000 ms
- Volume: -60 to 12 dB

### Granulator

Plays a sample of the song as clouds of small grains. Position picks where in the sample they come from, Size and Density how long and how many they are, and Spray how far they wander. Freeze holds the moment; Scan moves through the sample on its own.

Parameters you can automate, map and modulate:

- Position: 0 to 1
- Spray: 0 to 2000 ms
- Grain size: 5 to 1000 ms
- Density: 1 to 200 /s
- Pitch: -48 to 48 st
- Pitch variation: 0 to 24 st
- Grain shape: 0 to 1
- Scan: -4 to 4
- Spread: 0 to 1
- Attack: 0 to 20000 ms
- Decay: 1 to 20000 ms
- Sustain: 0 to 1
- Release: 1 to 20000 ms
- Velocity: 0 to 1
- Reverse: 0 to 1
- Volume: -60 to 12 dB

### Looplet

Plays one sample with four playheads at once. Each loops its own part of the sample at its own speed and pitch, forwards, backwards or back and forth, as tape or as grains. The tape motor spins up, stops and turns round with the pitch dips real tape makes. Layering the heads turns a short sound into a moving texture.

Parameters you can automate, map and modulate:

- Volume: -60 to 12 dB
- Attack: 0 to 20000 ms
- Decay: 1 to 20000 ms
- Sustain: 0 to 1
- Release: 1 to 20000 ms
- Grain size: 10 to 500 ms
- Spin up: 0 to 5000 ms
- Tape stop: 0 to 10000 ms
- Turn: 0 to 2000 ms
- Head 1 start: 0 to 1
- Head 1 length: 0.001 to 1
- Head 1 speed: 0 to 4
- Head 1 pitch: -24 to 24 st
- Head 1 level: 0 to 1
- Head 1 pan: -1 to 1
- Head 2 start: 0 to 1
- Head 2 length: 0.001 to 1
- Head 2 speed: 0 to 4
- Head 2 pitch: -24 to 24 st
- Head 2 level: 0 to 1
- Head 2 pan: -1 to 1
- Head 3 start: 0 to 1
- Head 3 length: 0.001 to 1
- Head 3 speed: 0 to 4
- Head 3 pitch: -24 to 24 st
- Head 3 level: 0 to 1
- Head 3 pan: -1 to 1
- Head 4 start: 0 to 1
- Head 4 length: 0.001 to 1
- Head 4 speed: 0 to 4
- Head 4 pitch: -24 to 24 st
- Head 4 level: 0 to 1
- Head 4 pan: -1 to 1

Presets: Four Speeds, Reverse Shimmer, Stutter Grid, Tape Stop, Ping-Pong Tape, Wobbly Reels, Frozen Cloud.

### Mallet

A mallet and a burst of noise strike a bank of resonating modes: a string, a beam, a marimba bar, a membrane, a plate or a pipe. Material and Brightness shape the tone, Decay how long it rings. Good for bells, marimbas and tuned percussion.

Parameters you can automate, map and modulate:

- Inharmonicity: -1 to 1
- Material: 0 to 1
- Brightness: 0 to 1
- Decay: 0 to 1
- Position: 0 to 1
- Spread: 0 to 1
- Mallet level: 0 to 1
- Stiffness: 0 to 1
- Mallet noise: 0 to 1
- Noise level: 0 to 1
- Noise color: 0 to 1
- Noise attack: 0 to 1
- Noise decay: 0 to 1
- Release: 0 to 1
- Sympathetic: 0 to 1
- Tune: -48 to 48 st
- Volume: -60 to 12 dB

### Meld

Two macro oscillators, each one of seventeen sound engines with two macro knobs, into a resonant low pass with its own envelope. A scale keeps the oscillators in key. A four-slot matrix lets MPE pressure, slide and note bend, or LFOs and envelopes, move the sound.

Parameters you can automate, map and modulate:

- Osc 1 macro 1: 0 to 1
- Osc 1 macro 2: 0 to 1
- Osc 1 tune: -24 to 24 st
- Osc 1 fine: -100 to 100 ct
- Osc 1 level: 0 to 1
- Osc 2 macro 1: 0 to 1
- Osc 2 macro 2: 0 to 1
- Osc 2 tune: -24 to 24 st
- Osc 2 fine: -100 to 100 ct
- Osc 2 level: 0 to 1
- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 1
- Filter envelope: -8 to 8 oct
- Key tracking: 0 to 1
- Attack: 0.1 to 20000 ms
- Decay: 1 to 20000 ms
- Sustain: 0 to 1
- Release: 1 to 20000 ms
- Filter attack: 0.1 to 20000 ms
- Filter decay: 1 to 20000 ms
- Velocity: 0 to 1
- Volume: -60 to 12 dB
- LFO rate: 0.01 to 40 Hz
- Mod 1 amount: -1 to 1
- Mod 2 amount: -1 to 1
- Mod 3 amount: -1 to 1
- Mod 4 amount: -1 to 1

Presets: Warm Meld, FM Keys, Folded Bass, Organ Drawbars, Breath Pad, Swarm Strings, Sync Lead, Vowel Choir, In-Key Chords, Plucked String, Glass Bells, Bit Arp, Rain Particles.

### Patch Instrument

A Pure Data patch as the track’s instrument. Notes and controllers go into the patch, and its audio output is the track’s sound. Its param receivers become the device’s knobs. It plays in the browser and the desktop app.

Parameters you can automate, map and modulate:

- Parameter 1 to 16: 0 to 1

Presets: Mono Synth, Karplus-Strong String, FM Bell, Drone Pad.

### Poli

A polyphonic analogue-style synth: one oscillator per voice mixing saw, pulse, sub and noise. The sound goes through a high pass and a resonant 24 dB low pass with one envelope. A delayed LFO and a stereo chorus finish it.

Parameters you can automate, map and modulate:

- Saw: 0 to 1
- Pulse: 0 to 1
- Pulse width: 0 to 1
- PWM: 0 to 1
- Sub: 0 to 1
- Noise: 0 to 1
- Detune: 0 to 50 ct
- High pass: 0 to 1
- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 1
- Filter envelope: -1 to 1
- LFO to filter: 0 to 1
- Key tracking: 0 to 1
- Attack: 0.5 to 20000 ms
- Decay: 1 to 20000 ms
- Sustain: 0 to 1
- Release: 1 to 20000 ms
- LFO rate: 0.1 to 30 Hz
- LFO delay: 0 to 5000 ms
- Vibrato: 0 to 1
- Velocity: 0 to 1
- Glide: 0 to 2000 ms
- Volume: -60 to 12 dB

Presets: Poli Brass, Juno Strings, PWM Pad, Hoover Stab, Poly Bass, Soft Keys, Mono Lead.

### Sampler

Plays a sample across the keyboard. Classic mode plays it as an instrument, One-Shot plays it to the end, and Slice cuts it into up to 128 slices on the keys. It has a filter, two envelopes, a loop and warp.

Parameters you can automate, map and modulate:

- Transpose: -48 to 48 st
- Fine: -100 to 100 ct
- Start: 0 to 1
- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 0.98
- Filter envelope: -8 to 8 oct
- Amp attack: 0.1 to 10000 ms
- Amp decay: 1 to 20000 ms
- Amp sustain: 0 to 1
- Amp release: 1 to 20000 ms
- Volume: -48 to 12 dB
- Pan: -1 to 1

### Synth

The built-in synth: two band-limited oscillators and a sub, a resonant low pass with its own envelope, and sixteen voices. Its presets cover basses, pads, leads, plucks and keys.

Parameters you can automate, map and modulate:

- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 0.98
- Filter envelope: -8 to 8 oct
- Osc 2: 0 to 1
- Sub: 0 to 1
- Detune: -100 to 100 ct
- Amp attack: 0.1 to 10000 ms
- Amp decay: 1 to 20000 ms
- Amp sustain: 0 to 1
- Amp release: 1 to 20000 ms
- Filter attack: 0.1 to 10000 ms
- Filter decay: 1 to 20000 ms
- Volume: -48 to 12 dB

### Tension

A modelled string that is bowed, struck by a hammer or plucked. The exciter, the string’s damping and stiffness, and a body (guitar, violin, cello or piano) shape the sound. Vibrato and sympathetic strings add life, and MPE pressure and slide can play into the string.

Parameters you can automate, map and modulate:

- Excite position: 0 to 1
- Excite force: 0 to 1
- Bow pressure: 0 to 1
- Bow speed: 0 to 1
- Bow attack: 0 to 1
- Hammer mass: 0 to 1
- Hammer stiffness: 0 to 1
- Pick protrusion: 0 to 1
- Pick stiffness: 0 to 1
- Decay: 0 to 1
- Damping: 0 to 1
- Inharmonicity: 0 to 1
- Termination: 0 to 1
- Fine tune: -100 to 100 ct
- Pickup: 0 to 1
- Damper: 0 to 1
- Damper tone: 0 to 1
- Body size: 0 to 1
- Body decay: 0 to 1
- Body mix: 0 to 1
- Vibrato rate: 0 to 12 Hz
- Vibrato depth: 0 to 100 ct
- Sympathetic: 0 to 1
- Volume: -60 to 12 dB

### Wavetable

Two wavetable oscillators (built-in tables or a sample of your own), a sub and noise, with unison for width, into two filters. Moving the position through a table changes the tone over time.

Parameters you can automate, map and modulate:

- Osc 1 position: 0 to 1
- Osc 2 position: 0 to 1
- Osc 1 level: 0 to 1
- Osc 2 level: 0 to 1
- Unison detune: 0 to 1
- Sub: 0 to 1
- Noise: 0 to 1
- Filter 1 cutoff: 20 to 20000 Hz
- Filter 1 resonance: 0 to 1
- Filter 1 envelope: -8 to 8 oct
- Filter 1 drive: 0 to 24 dB
- Filter 2 cutoff: 20 to 20000 Hz
- Filter 2 resonance: 0 to 1
- Amp attack: 0.1 to 10000 ms
- Amp decay: 1 to 20000 ms
- Amp sustain: 0 to 1
- Amp release: 1 to 20000 ms
- LFO 1 rate: 0.01 to 40 Hz
- LFO 2 rate: 0.01 to 40 Hz
- Mod 1 amount: -1 to 1
- Mod 2 amount: -1 to 1
- Volume: -48 to 12 dB

## Audio effects

### Align Delay

Delays the left and right channels apart to line up sources that arrive at different times. Set the delay in milliseconds, in samples, or as a distance in metres or feet. With a distance the speed of sound follows the temperature you set.

Parameters you can automate, map and modulate:

- Left: 0 to 1000 ms
- Right: 0 to 1000 ms
- Left distance: 0 to 300 m
- Right distance: 0 to 300 m

Presets: Haas Widen, Sub to Mains 3 m, Delay Tower 25 m, Mic Spill Fix.

### Amp

A guitar amp: clean, boost, blues, rock, lead, heavy or bass, with gain, bass, middle, treble, presence and volume. Put a Cabinet after it for the speaker’s sound.

Parameters you can automate, map and modulate:

- Gain: 0 to 1
- Bass: 0 to 1
- Middle: 0 to 1
- Treble: 0 to 1
- Presence: 0 to 1
- Volume: 0 to 1
- Dry/wet: 0 to 1

### Auto Filter

A resonant filter (low pass, high pass, band pass or notch) that can move by itself. An LFO sweeps it, free or on the beat, and an envelope follower opens it as the sound gets louder. Drive adds grit.

Parameters you can automate, map and modulate:

- Cutoff: 20 to 20000 Hz
- Resonance: 0 to 1
- Drive: 0 to 24 dB
- LFO amount: 0 to 1
- LFO rate: 0.01 to 40 Hz
- Envelope: -1 to 1
- Dry/wet: 0 to 1

### Auto Pan

Moves the sound between left and right with two LFOs, one for each side. Amount sets how deep it goes, and Sync puts the rate on the song’s beat. Phase sets how far apart the two sides move: at 0 both move together, which makes a tremolo. Push squares the wave off for a harder switch.

Parameters you can automate, map and modulate:

- Amount: 0 to 1
- Rate: 0.01 to 40 Hz
- Phase: 0 to 360°
- Offset: 0 to 360°
- Shape: 0 to 1

Presets: Eighth Note Pan, Slow Wide Pan, Tremolo Sixteenths, Random Pan.

### Auto Shift

Pitch correction for voices and lead lines. It follows the pitch, finds the nearest note of a scale and moves the sound there, at once for the hard stepped effect or over a retune time. It can follow the notes held on another track instead of a scale, and Formant keeps the voice’s character when it moves.

Parameters you can automate, map and modulate:

- Amount: 0 to 1
- Retune: 0 to 500 ms
- Transpose: -12 to 12 st
- Vibrato: 0 to 1 st
- Dry/wet: 0 to 1
- Formant: -12 to 12 st

Presets: Hard Tune, Natural Correction, Minor Robot, Octave Down Voice, Wide Vibrato, Natural Octave Down, Played Harmony.

### Beat Repeat

Grabs a slice of the sound and repeats it, for stutters and fills. Interval and Offset set when it catches, Grid the slice length, and Chance how often it happens. Pitch and filter can drop with each repeat.

Parameters you can automate, map and modulate:

- Chance: 0 to 1
- Variation: 0 to 10
- Pitch: -48 to 0 st
- Decay: 0 to 1
- Filter: 50 to 18000 Hz
- Volume: -36 to 6 dB
- Repeat: 0 to 1

### Bus Compressor

A clean compressor for gluing a mix or a group together. Ratio is 2, 4 or 10, attack 0.1 to 30 ms, and release 0.1 to 1.2 s or Auto. A high pass keeps the low end from pumping it, and Dry/Wet blends in the uncompressed sound.

Parameters you can automate, map and modulate:

- Bus threshold: -40 to 0 dB
- Bus makeup: 0 to 24 dB
- Bus SC high pass: 20 to 500 Hz
- Bus dry/wet: 0 to 1

Presets: Mix Glue, Drum Bus Snap, Gentle Master, Pumping, Parallel Squash.

### Cabinet

A guitar speaker cabinet and the microphone in front of it. Pick the speaker (1×12 up to 4×12, or a bass 4×10), a dynamic or condenser mic, and where it sits.

Parameters you can automate, map and modulate:

- Dry/wet: 0 to 1
- Output: -36 to 12 dB

### Channel EQ

A quick console-style EQ: an 80 Hz high pass, a low shelf at 100 Hz, a sweepable mid bell and a high shelf at 8 kHz, then an output gain. The mid narrows as you boost it. Use it for fast tone fixes on a track.

Parameters you can automate, map and modulate:

- Low: -15 to 15 dB
- Mid: -12 to 12 dB
- Mid freq: 120 to 7500 Hz
- High: -15 to 15 dB
- Output: -12 to 12 dB

Presets: Vocal Clean, Kick Weight, Bright Guitar, Dark Pad, Telephone.

### Chorus

Thickens the sound with short, moving delays. Rate and Depth set the movement, Feedback adds a metallic edge, and Ensemble gives a richer three-voice chorus. Vibrato plays only the moving copy.

Parameters you can automate, map and modulate:

- Rate: 0.01 to 20 Hz
- Depth: 0 to 1
- Feedback: -0.9 to 0.9
- Dry/wet: 0 to 1

### Clipper

Holds peaks under a ceiling. Hard cuts them flat, Soft rounds them off, and Analog adds a slightly uneven curve. Oversampling keeps the clipping from adding harsh, unrelated tones. Input and Output set the levels, and Dry/Wet blends in the untouched sound.

Parameters you can automate, map and modulate:

- Input: -24 to 36 dB
- Ceiling: -36 to 0 dB
- Output: -36 to 12 dB
- Softness: 0 to 1
- Dry/wet: 0 to 1

Presets: Hard Ceiling, Gentle Round, Drum Smash, Warm Analog, Parallel Bite, Delta Listen.

### Color Limiter

A look-ahead limiter with character. Gain pushes the sound into the Ceiling, Saturation rounds the peaks before the limiter catches them, and Color picks which end of the spectrum breaks up first.

Parameters you can automate, map and modulate:

- Gain: 0 to 24 dB
- Ceiling: -24 to 0 dB
- Release: 1 to 1000 ms
- Saturation: 0 to 1
- Color: -1 to 1
- Dry/wet: 0 to 1

Presets: Loud and Warm, Bright Squash, Clean Ceiling, Drum Smash.

### Compressor

A compressor: above the threshold it turns the sound down by the ratio, with attack, release, knee and makeup gain. Its meter shows the gain reduction. With a sidechain it listens to another track, for ducking.

Parameters you can automate, map and modulate:

- Threshold: -60 to 0 dB
- Ratio: 1 to 100 :1
- Attack: 0.1 to 300 ms
- Release: 5 to 3000 ms
- Makeup: -12 to 36 dB

### Console EQ

A large British console’s channel EQ: high and low pass, low and high bands that are shelves or bells, and two sweepable mids that narrow as you boost. Its class A drive warms the sound with mostly even harmonics, and an output gain sets the level.

Parameters you can automate, map and modulate:

- Low: -16 to 16 dB
- Low freq: 30 to 450 Hz
- Low mid: -16 to 16 dB
- Low mid freq: 200 to 2500 Hz
- High mid: -16 to 16 dB
- High mid freq: 600 to 7000 Hz
- High: -16 to 16 dB
- High freq: 1500 to 16000 Hz
- High pass: 20 to 400 Hz
- Low pass: 3000 to 20000 Hz
- Drive: 0 to 1
- Output: -18 to 18 dB

Presets: Vocal Presence, Kick Punch, Snare Crack, Acoustic Air, Driven Bus, Class A Drive, Warm Console, Lo-Fi Band.

### Corpus

Makes the sound ring like a physical body: a beam, a marimba bar, a string, a membrane, a plate, a pipe or a tube. Tune it to a note, then set its decay, material and where it is struck.

Parameters you can automate, map and modulate:

- Tune: 20 to 4000 Hz
- Decay: 0 to 1
- Material: 0 to 1
- Hit: 0 to 1
- Brightness: -1 to 1
- Inharmonics: -1 to 1
- Dry/wet: 0 to 1

### CV Clock In

Listens to a clock pulse from a modular on an interface input. When it follows, the song’s tempo follows the clock. A rising edge past the threshold counts as a pulse. Desktop app only.

Parameters you can automate, map and modulate:

- Threshold: 0.1 to 10 V

Presets: 24 PPQN, Quarter Notes, Sixteenths.

### CV Clock Out

Sends the song’s beat to a modular as clock pulses on an interface output, with a reset pulse when playback starts and a run gate while it plays. Set the pulses per quarter note and their width. Desktop app only.

Parameters you can automate, map and modulate:

- Width: 0.01 to 0.99
- Level: 0 to 10 V

Presets: 24 PPQN Clock, Sixteenths, Reset and Run, Quarter Note Triggers.

### CV Envelope Follower

Follows how loud the track is and sends it to an interface output as a control voltage. Rise and Fall set how quickly it follows. The sound passes on untouched, and the value can also move mapped controls. Desktop app only.

Parameters you can automate, map and modulate:

- Gain: -24 to 24 dB
- Rise: 0.1 to 1000 ms
- Fall: 1 to 5000 ms
- Level: 0 to 10 V
- Offset: -10 to 10 V

Presets: Drum Follower, Slow Swell, Ducking CV.

### CV In

Reads a control voltage from an interface input and uses it to move Ripple’s controls. Scale, offset and smoothing shape it, and its mappings carry it to any parameter on the track. The sound passes on untouched. Desktop app only.

Parameters you can automate, map and modulate:

- Gain: -2 to 2
- Offset: -10 to 10 V
- Smooth: 0 to 2000 ms
- Range: 0.1 to 10 V

Presets: Unipolar 0 to 5 V, Bipolar ±5 V, Smoothed 0 to 10 V.

### CV LFO

An LFO sent to an interface output as a control voltage, to move a modular synth. It runs free in hertz or on the song’s beat, with seven waves, a level and an offset. Its value can also move mapped controls. Desktop app only.

Parameters you can automate, map and modulate:

- Rate: 0.01 to 40 Hz
- Amount: 0 to 1
- Phase: 0 to 1
- Jitter: 0 to 1
- Smooth: 0 to 1
- Level: 0 to 10 V
- Offset: -10 to 10 V

Presets: Slow Sine, Synced Triangle, Sample and Hold, Drifting Random.

### CV Shaper

A shape you draw, sent to an interface output as a control voltage. It runs free, starts again with each note, or plays once per note and holds its end, which makes a multi-stage envelope for a modular voice. Desktop app only.

Parameters you can automate, map and modulate:

- Rate: 0.01 to 40 Hz
- Amount: 0 to 1
- Phase: 0 to 1
- Smooth: 0 to 1

Presets: AD Envelope, Bar Ramp, Stepped Sequence, Swell Per Note.

### CV Utility

Takes two control voltages from interface inputs (or just their offsets), scales and offsets them, and combines them: mix, add, multiply, min, max or A minus B. It can slew and quantise the result to semitones. The result goes to interface outputs and can move mapped controls. Desktop app only.

Parameters you can automate, map and modulate:

- Gain A: -2 to 2
- Offset A: -10 to 10 V
- Gain B: -2 to 2
- Offset B: -10 to 10 V
- Mix: 0 to 1
- Rise: 0 to 5000 ms
- Fall: 0 to 5000 ms

Presets: Automation to CV, VCA (A × B), Slew Limiter, Pitch Quantizer, Crossfade A to B.

### Delay

A stereo delay on the song’s beat or in milliseconds, with feedback, ping-pong and a tone filter in the loop. On a return track it is fully wet.

Parameters you can automate, map and modulate:

- Time: 1 to 4000 ms
- Feedback: 0 to 0.95
- Tone: 200 to 20000 Hz
- Dry/wet: 0 to 1

### Drum Buss

Made for drum groups: trim, a compressor, drive (soft, medium or hard), crunch, damping and transients. Boom adds a low resonance tuned to the kick, with its own frequency and decay.

Parameters you can automate, map and modulate:

- Drive: 0 to 1
- Crunch: 0 to 1
- Damp: 500 to 20000 Hz
- Transients: -1 to 1
- Boom: 0 to 1
- Dry/wet: 0 to 1

### Dynamic Tube

Tube-style saturation whose bias moves with the input level. Tube A stays clean until it is pushed hard, B bends sooner, C is rough. Bias pushes the curve off centre, Envelope makes the level move the bias, and Tone tilts the result brighter or darker.

Parameters you can automate, map and modulate:

- Drive: -12 to 36 dB
- Bias: 0 to 1
- Envelope: -3 to 3
- Tone: -1 to 1
- Output: -36 to 12 dB
- Dry/wet: 0 to 1

Presets: Warm Glow, Breathing Drums, Rattle, Clean Until Loud, Parallel Grit.

### Echo

A tape-style delay: two times (on the beat or free), stereo, ping-pong or mid/side, with filters, wow, flutter and hiss in the loop. A reverb sits inside or after the echoes, ducking clears space while you play, and feedback past 100% saturates instead of running away.

Parameters you can automate, map and modulate:

- Feedback: 0 to 1.1
- Low pass: 200 to 20000 Hz
- High pass: 20 to 4000 Hz
- Wow: 0 to 1
- Reverb: 0 to 1
- Dry/wet: 0 to 1

### Envelope Follower

Follows how loud the sound is and uses that to move other controls, such as opening a filter as a part gets louder. Rise and Fall set how quickly it follows. The sound passes through unchanged.

Parameters you can automate, map and modulate:

- Gain: -24 to 24 dB
- Rise: 0.1 to 1000 ms
- Fall: 1 to 5000 ms
- Amount: 0 to 1

### EQ

The track’s quick EQ: a low cut, a low shelf, a bell and a high shelf, drawn as a curve you can drag. Use it to clear mud, add air or tame a harsh band. Every track has one ready to switch on.

Parameters you can automate, map and modulate:

- Low cut: 0 to 1000 Hz
- Low frequency: 20 to 1000 Hz
- Low: -24 to 24 dB
- Mid frequency: 50 to 18000 Hz
- Mid: -24 to 24 dB
- Mid Q: 0.1 to 18
- High frequency: 1000 to 20000 Hz
- High: -24 to 24 dB

### EQ Eight

An eight-band EQ. Each band is a cut, a shelf, a bell or a notch, at the frequency, gain and Q you drag on its curve. Use it for detailed tone shaping.

### EQ Three

A DJ-style EQ with three bands: low, mid and high. Each band goes from fully off (a kill) to +6 dB and has its own switch. The crossovers set where the bands meet, at 24 or 48 dB per octave.

Parameters you can automate, map and modulate:

- Low: -70 to 6 dB
- Mid: -70 to 6 dB
- High: -70 to 6 dB
- Low freq: 50 to 5000 Hz
- High freq: 200 to 18000 Hz

Presets: Kill Lows, Kill Mids, Kill Highs, Bass Only, Warm Lift.

### Erosion

Roughens the sound with a very short delay that noise or a sine moves, spreading each tone into hissy or ringing sidebands. Frequency and Width set where, Amount how much.

Parameters you can automate, map and modulate:

- Frequency: 800 to 18000 Hz
- Width: 0.01 to 1
- Amount: 0 to 1

### External Audio Effect

Sends the track’s sound out of your audio interface to a hardware effect and brings it back through the interface’s inputs. Set the gain each way, Dry/Wet and phase. Ping measures the round trip so delay compensation keeps the hardware in time. It works in the desktop app; in the browser the sound passes through.

Parameters you can automate, map and modulate:

- Gain out: -70 to 24 dB
- Gain in: -70 to 24 dB
- Dry/wet: 0 to 1

Presets: Outboard Compressor (3/4), Guitar Pedal (mono 3), Spring Reverb Send (50%).

### FET Compressor

A fast, aggressive peak compressor. Input drives into a fixed threshold, and Output sets the level. Attack goes from 20 µs to 0.8 ms and release follows the music. Ratios run from 4 to 20, and Crush gives a steep curve that overshoots.

Parameters you can automate, map and modulate:

- FET input: -24 to 36 dB
- FET output: -24 to 24 dB
- FET attack: 0 to 1
- FET release: 0 to 1
- FET dry/wet: 0 to 1

Presets: Vocal Grab, Bass Even, Drum Room Crush, Parallel Drums, Peak Catcher.

### Filter Delay

Three delays, each behind its own band-pass filter. Line 1 hears the left input, line 2 both, and line 3 the right. Each line has its own time (on the beat or in ms), feedback through its filter, pan and level; the dry sound has its own level too.

Parameters you can automate, map and modulate:

- Dry: 0 to 1
- L freq: 50 to 18000 Hz
- L feedback: 0 to 0.95
- L volume: 0 to 1
- L+R freq: 50 to 18000 Hz
- L+R feedback: 0 to 0.95
- L+R volume: 0 to 1
- R freq: 50 to 18000 Hz
- R feedback: 0 to 0.95
- R volume: 0 to 1

Presets: Ping Pong Bands, Telephone Echo, Dub Spread, Slapback Lows, Shimmer Tails.

### Gate

Silences the sound when it falls below the threshold, to cut noise and bleed between hits. Return sets how far below it reopens, Range how far it closes, and Attack, Hold and Release how it moves. A sidechain lets another track open it.

Parameters you can automate, map and modulate:

- Threshold: -80 to 0 dB
- Range: -80 to 0 dB
- Release: 1 to 3000 ms

### Gated Delay

A delay fed through a step gate. Each lit step lets the sound into the delay for that step, and the echoes then ring on through feedback. Use it for rhythmic echoes that follow a pattern you set.

Parameters you can automate, map and modulate:

- Feedback: 0 to 0.95
- Dry/wet: 0 to 1
- Fade: 0.5 to 50 ms

Presets: Off-Beat Throws, Snare Catcher, Stutter Trail, Sparse Dub.

### Glue Compressor

A bus compressor for gluing tracks together. Ratio is 2, 4 or 10; release 0 is Auto. Range limits how far it turns down, Clip soft-clips the output, and Dry/Wet allows parallel compression.

### Grain Delay

A delay cut into small grains, each one transposed. Pitch sets the shift, Random and Spray add chaos, and Frequency how many grains there are. Feedback builds rising or falling clouds.

Parameters you can automate, map and modulate:

- Time: 1 to 2000 ms
- Frequency: 1 to 150 Hz
- Pitch: -36 to 12 st
- Random pitch: 0 to 1
- Spray: 0 to 500 ms
- Feedback: 0 to 0.95
- Dry/wet: 0 to 1

### Hybrid Reverb

A convolution reverb blended with the algorithmic one. Pick a space (hall, room, plate, chamber, cathedral or gated) and its decay, size and damping, or load your own impulse response. Blend sets the mix of the two.

Parameters you can automate, map and modulate:

- Hybrid pre-delay: 0 to 300 ms
- Hybrid blend: 0 to 1
- Hybrid dry/wet: 0 to 1

### LFO

An LFO that moves other controls. Pick a wave, a rate (free or on the beat) and an amount, then map it to any parameter on the track or a plug-in’s. Jitter and Smooth roughen or soften it.

Parameters you can automate, map and modulate:

- Rate: 0.01 to 40 Hz
- Amount: 0 to 1
- Offset: 0 to 1
- Jitter: 0 to 1
- Smooth: 0 to 1

### Limiter

Holds peaks under a ceiling with look-ahead, so nothing goes over. Gain pushes the level up into it, and Release sets how quickly it lets go.

### Looper

Records what passes through it into a loop and plays it back, adding layers on top, like a looper pedal. While the song plays, Record, Overdub, Play and Stop wait for the next beat or bar. Speed, Reverse, Double, Half and Clear change the loop. The loop is not saved with the song.

Parameters you can automate, map and modulate:

- Feedback: 0 to 1
- Speed: -12 to 12 st
- Output: -36 to 12 dB

Presets: Free Looper, Four Bar Phrase, One Bar Overdub, Loop Only, Half Speed Reverse.

### Modal Resonator

Lets any sound strike a bank of up to 64 resonating modes, shaped like a string, a beam, a marimba bar, a membrane, a plate or a pipe. Tune it to a note and drums or noise ring like a pitched instrument. Odd and even modes are spread to the left and right.

Parameters you can automate, map and modulate:

- Note: 12 to 108 st
- Inharmonicity: -1 to 1
- Material: 0 to 1
- Brightness: 0 to 1
- Decay: 0 to 1
- Position: 0 to 1
- Spread: 0 to 1
- Dry/wet: 0 to 1
- Gain: -60 to 24 dB

Presets: String Body, Metal Plate, Drum Shell, Tuned Pipes.

### Multiband

Multiband dynamics: three bands, each turned down above one threshold and brought up below another. Amount scales it all, from subtle to the heavy squashed sound often used on electronic music. Set where the bands split.

Parameters you can automate, map and modulate:

- Low crossover: 30 to 2000 Hz
- High crossover: 400 to 16000 Hz
- Amount: 0 to 1
- Low gain: -24 to 24 dB
- Mid gain: -24 to 24 dB
- High gain: -24 to 24 dB
- Output: -24 to 24 dB

### Opto Compressor

A smooth, warm leveller of the optical tube kind, for vocals, bass and guitar. Peak Reduction sets how much it works and Gain makes up the level through a tube stage; Compress or Limit picks the curve. Its release is fast, then slow, and grows longer the longer it works. Emphasis makes it react more to the upper mids.

Parameters you can automate, map and modulate:

- Opto peak reduction: 0 to 100
- Opto gain: 0 to 40 dB
- Opto emphasis: 0 to 1
- Opto dry/wet: 0 to 1

Presets: Smooth Vocal, Bass Leveller, Guitar Sustain, Clean Guitar Even, Gentle Mix, De-Essy Limit, Squeezed Room.

### Overdrive

A pedal-style distortion. A band pass picks the part of the sound that breaks up (Freq and Width), and Drive pushes it into a soft clipper. Tone opens or darkens it, and Dynamics brings back the rise and fall of what you played.

Parameters you can automate, map and modulate:

- Freq: 50 to 20000 Hz
- Width: 0.5 to 9
- Drive: 0 to 1
- Tone: 0 to 1
- Dynamics: 0 to 1
- Dry/wet: 0 to 1

Presets: Screamer, Bass Grit, Fuzzy Lead, Edge of Breakup, Telephone Crunch.

### Patch Effect

A Pure Data patch as an audio effect. The patch hears the track and plays back what it makes, and its param receivers become the device’s knobs. Pick one from the bundled library or load your own .pd file. Its Patch tab shows the patch, and Edit patch changes its boxes and wires in the app; in the desktop app, Edit in Pd opens it in Pure Data.

Parameters you can automate, map and modulate:

- Parameter 1 to 16: 0 to 1

Presets: Tremolo, Low Pass, Gain, Granular Delay, Ping-Pong Delay, Ring Modulator, Bit Crusher, Auto-Wah, Chorus, Comb Resonator, Chaos Filter.

### Pedal

A guitar pedal: overdrive, distortion or fuzz. Gain sets how hard it breaks up, a three-band EQ with a choice of mid frequency shapes it, and Sub keeps the low end.

Parameters you can automate, map and modulate:

- Gain: 0 to 1
- Output: -36 to 12 dB
- Bass: -1 to 1
- Mid: -1 to 1
- Treble: -1 to 1
- Dry/wet: 0 to 1

### Phaser

Sweeps notches through the sound. Mode picks a phaser, a flanger or a doubler; Poles set how many notches, Rate the speed (free or on the beat), and Feedback the intensity.

Parameters you can automate, map and modulate:

- Frequency: 20 to 18000 Hz
- Rate: 0.01 to 40 Hz
- Depth: 0 to 1
- Feedback: -0.95 to 0.95
- Dry/wet: 0 to 1

### Pitch Hack

A delay whose echoes are cut into grains and transposed. Random sometimes jumps an echo by an interval, and Reverse sometimes plays one backwards. Feedback turns a single note into a rising or falling trail.

Parameters you can automate, map and modulate:

- Transpose: -36 to 36 st
- Interval: -24 to 24 st
- Random: 0 to 1
- Reverse: 0 to 1
- Feedback: 0 to 0.95
- Dry/wet: 0 to 1

Presets: Octave Scatter, Backwards Echo, Fifth Climb, Glitch Grains.

### PitchLoop89

Two pitch-shifting delays, one left and one right, after the early digital delays that could transpose their loop. Each voice has its own time, pitch and feedback. Cross feeds each into the other, Flutter wobbles the time, Lo-Fi darkens and crushes, and Freeze holds the loop.

Parameters you can automate, map and modulate:

- Left pitch: -24 to 24 st
- Right pitch: -24 to 24 st
- Left feedback: 0 to 0.98
- Right feedback: 0 to 0.98
- Cross: 0 to 0.9
- Flutter: 0 to 1
- Lo-fi: 0 to 1
- Dry/wet: 0 to 1

Presets: Octave Cascade, Falling Fifths, Warped Tape, Shimmer Loop.

### Program EQ

A broad, gentle EQ of the passive kind. Boost and cut the lows at the same frequency to lift the deep end and scoop just above it. A high bell with a width, a high cut and a warm output stage finish it.

Parameters you can automate, map and modulate:

- Low boost: 0 to 10
- Low cut: 0 to 10
- High boost: 0 to 10
- High width: 0 to 1
- High cut: 0 to 10
- Warmth: 0 to 1
- Output: -18 to 18 dB

Presets: Low End Trick, Kick Thump, Vocal Air, Silky Top, Warm Master, Vintage Dull.

### Re-Enveloper

Reshapes the envelopes of three frequency bands on their own. Turn a band’s E/C above 0 to sharpen its attacks and shorten its tails; below 0 softens them and lets them ring longer. Attack, Release and Sensitivity set how it follows the sound.

Parameters you can automate, map and modulate:

- Low E/C: -1 to 1
- Mid E/C: -1 to 1
- High E/C: -1 to 1
- Low gain: -24 to 24 dB
- Mid gain: -24 to 24 dB
- High gain: -24 to 24 dB
- Output: -24 to 24 dB
- Dry/wet: 0 to 1

Presets: Punchy Drums, Tame Room, Long Sustain, Click Kill.

### Redux

Lo-fi by numbers: fewer bits and a lower sample rate. Bits goes from 16 down to 1, and Rate sets how often the sound is sampled. Dry/Wet blends in the clean sound.

### Resonators

Five tuned resonators that ring at a chord of pitches. Set the root note, then each of the other four as an interval. Decay, Color and Width shape them; a filter picks what feeds them.

Parameters you can automate, map and modulate:

- Filter: 20 to 18000 Hz
- Decay: 0 to 1
- Color: 0 to 1
- Width: 0 to 1
- Note: 24 to 108 st
- Dry/wet: 0 to 1

### Reverb

An algorithmic reverb. Size sets the room, Damping how quickly the highs die away, Width the stereo spread and Pre-delay the gap before it starts. On a return track it is fully wet.

Parameters you can automate, map and modulate:

- Size: 0 to 1
- Damping: 0 to 1
- Dry/wet: 0 to 1

### Roar

Saturation in up to three stages, each with one of nine curves, a bias and a filter. The stages run single, in series, in parallel, mid/side or by frequency band, oversampled, with feedback for screaming tones.

Parameters you can automate, map and modulate:

- Input: -24 to 24 dB
- Drive: -12 to 48 dB
- Filter: 20 to 20000 Hz
- Feedback: 0 to 1
- Dry/wet: 0 to 1

### Saturator

Adds warmth and grit by bending the wave. Pick a curve (warm, soft, hard, tape or fold), set Drive, and Tone to tilt it brighter or darker. Oversampling keeps it clean at high drive; Dry/Wet blends in the original.

Parameters you can automate, map and modulate:

- Drive: 0 to 36 dB
- Tone: -12 to 12 dB
- Dry/wet: 0 to 1
- Output: -24 to 12 dB

### Shaper

Draws a shape over time, with up to 16 points, and uses it to move other controls. It runs free or on the beat. Map it to any parameter on the track.

Parameters you can automate, map and modulate:

- Rate: 0.01 to 40 Hz
- Amount: 0 to 1
- Offset: 0 to 1

### Shifter

Shifts pitch, frequency or ring modulates. Pitch mode transposes up to two octaves; Frequency mode moves every partial by the same hertz, for metallic sounds. Feedback and an LFO add motion.

Parameters you can automate, map and modulate:

- Pitch: -24 to 24 st
- Frequency: -5000 to 5000 Hz
- Dry/wet: 0 to 1

### Spectral Blur

Smears a band of the spectrum, from Freq 1 to Freq 2, over time into a reverb-like cloud at the sound’s own pitches. Halo sets how long it holds, from 50 ms to 20 s. Residual keeps some of the band’s own sound, and Freeze holds the cloud.

Parameters you can automate, map and modulate:

- Freq 1: 20 to 20000 Hz
- Freq 2: 20 to 20000 Hz
- Halo: 0 to 1
- Residual: 0 to 1
- Dry/wet: 0 to 1

Presets: Shimmer Wash, Endless Pad, Low Smear, Vocal Halo.

### Spectral Resonator

Turns the sound into a chord of resonating harmonics at the pitch you set. Decay, Harmonics, Stretch and Shift shape the partials, and Unison detunes copies for width. Good for drones from drums or noise.

Parameters you can automate, map and modulate:

- Pitch: 24 to 108 st
- Decay: 10 to 20000 ms
- Stretch: -1 to 1
- Shift: -24 to 24 st
- Dry/wet: 0 to 1

### Spectral Time

Freezes and delays the sound in the frequency domain. Freeze holds a moment, by hand or on the beat; the delay spreads, tilts and shifts the frequencies with each echo, for shimmering trails.

Parameters you can automate, map and modulate:

- Freeze: 0 to 1
- Delay: 20 to 2000 ms
- Feedback: 0 to 0.95
- Tilt: -1 to 1
- Spray: 0 to 1
- Shift: -1000 to 1000 Hz
- Dry/wet: 0 to 1

### Spectrum

Shows the track’s spectrum at this point in the chain. It changes nothing in the sound.

### Tape

Tape saturation, ported from Airwindows Tape. Slam drives the sound into a gentle tape curve with a low-end head bump and a soft clip at the top. Output sets the level and Dry/Wet blends in the clean sound.

Parameters you can automate, map and modulate:

- Slam: -12 to 12 dB
- Head bump: 0 to 1
- Output: -24 to 12 dB
- Dry/wet: 0 to 1

Presets: Gentle Glue, Slammed, Low Bump, Parallel Tape.

### Transient Shaper

Makes attacks sharper or softer, and the sustain after them longer or shorter, whatever the level. A 2 ms lookahead lets it catch the very start of a hit. With a sidechain it listens to other tracks and shapes this one by their hits.

Parameters you can automate, map and modulate:

- Transient attack: -1 to 1
- Transient sustain: -1 to 1
- Transient speed: 1 to 100 ms
- Transient length: 20 to 2000 ms
- Transient output: -24 to 24 dB
- Transient dry/wet: 0 to 1

Presets: Punchy Drums, Tight Room, Soft Attack, Long Sustain, Snap (lookahead).

### Tuner

Shows the pitch of the sound at this point in the chain, the note and how many cents off it is. It changes nothing in the sound.

### Utility

Gain, stereo width, mono and phase in one place. Bass Mono makes the low end mono below a frequency, and DC removes an offset. Handy at the end of a chain or for checking a mix in mono.

Parameters you can automate, map and modulate:

- Gain: -36 to 36 dB
- Width: 0 to 4

### Vinyl Distortion

The faults of a record. Tracing adds warm distortion in one band, Pinch adds a stereo distortion that comes and goes, and Crackle adds dust and clicks at the density you set.

Parameters you can automate, map and modulate:

- Vinyl tracing drive: 0 to 1
- Vinyl tracing frequency: 50 to 18000 Hz
- Vinyl pinch drive: 0 to 1
- Vinyl pinch frequency: 50 to 18000 Hz
- Vinyl crackle: 0 to 1
- Vinyl crackle density: 0 to 1

### Vocoder

Makes one sound speak through another. The carrier is noise, a saw, other tracks, the sound itself or a voice that tracks its pitch. Bands sets the detail, Formant shifts the voice, and Unvoiced adds noise for consonants.

Parameters you can automate, map and modulate:

- Formant: -12 to 12 st
- Depth: 0 to 1
- Dry/wet: 0 to 1
- Unvoiced: 0 to 1
- Sensitivity: 0 to 1

## MIDI effects

### Arpeggiator

Plays held notes one at a time as a pattern: up, down, up and down, random or in the order you played them. Rate is on the song’s beat, Gate sets the note length, Octaves spreads it, and Hold keeps it going after you let go.

Parameters you can automate, map and modulate:

- Rate: 0.0313 to 4 beats
- Gate: 0.05 to 1

### CC Control

Sends MIDI controller values to the instrument from knobs you can automate: Mod Wheel, Pitch Bend, Pressure, Expression, Sustain and eight controllers of your choosing. It sends a value only when it changes.

Parameters you can automate, map and modulate:

- Mod wheel: 0 to 1
- Pitch bend: -1 to 1
- Pressure: 0 to 1
- Expression: 0 to 1
- Custom 1 to 8: 0 to 1

Presets: Mod Wheel Half, Brightness and Resonance, Sustain Down.

### Chord

Adds up to six notes at set intervals to every note you play, so one key plays a whole chord.

### Envelope MIDI

An ADSR envelope that the notes start and release, used to move other controls. Map it to any parameter on the track, or send it as a CC. Velocity scales it by how hard a note is played, and Retrigger starts it again on every note. The notes pass through.

Parameters you can automate, map and modulate:

- Attack: 0 to 20000 ms
- Decay: 1 to 20000 ms
- Sustain: 0 to 1
- Release: 1 to 20000 ms

Presets: Pluck, Swell, Velocity Pluck, Slow Fade.

### Expression Control

Turns what you play into a value that moves other controls: velocity, mod wheel, pitch bend, pressure, the key, a random value per note, slide, expression or sustain. A curve shapes it and Min and Max hold it in range. It can also send a CC; the notes pass through.

Parameters you can automate, map and modulate:

- Curve: -1 to 1
- Min: 0 to 1
- Max: 0 to 1

Presets: Velocity to Brightness, Mod Wheel Soft, Random Per Note, Key Tracking.

### MIDI Monitor

Shows the MIDI that reaches it, newest first, with the time and bar.beat: notes, controllers, pitch bend and pressure, and MPE’s per-note messages by channel. Everything passes through unchanged. Freeze holds the list and Clear empties it.

### MIDI Shaper

A MIDI effect that draws a shape over time and uses it to move other controls. It runs free, starts again with each note, or plays once per note. Map it to any parameter on the track, or send it to the instrument as a MIDI CC. The notes pass through.

Parameters you can automate, map and modulate:

- Rate: 0.01 to 40 Hz
- Amount: 0 to 1
- Phase: 0 to 1

Presets: Swell Per Note, Filter Pluck, Bar Ramp, Mod Wheel Wobble, Gate Steps.

### MPE Control

Reshapes each note’s own expression on its way to the instrument: a curve and a range for MPE pressure and slide, and a scale for each note’s bend. It is also a modulator: the latest note’s expression can move mapped controls or send a CC.

Parameters you can automate, map and modulate:

- Pressure curve: -1 to 1
- Pressure min: 0 to 1
- Pressure max: 0 to 1
- Slide curve: -1 to 1
- Slide min: 0 to 1
- Slide max: 0 to 1
- Bend: -2 to 2

Presets: Gentle Pressure, Slide Half Range, No Bend, Inverted Slide.

### Note Echo

Repeats each note as MIDI, a set time apart (a note value when synced). Each repeat is quieter by Feedback and can move in pitch, until it falls below the floor or the repeats run out. Thru lets the note you played sound as well.

Parameters you can automate, map and modulate:

- Feedback: 0 to 1
- Floor: 0 to 1

Presets: Eighth Echoes, Dotted Bounce, Rising Octaves, Fifths Down.

### Note Length

Sets every note to the same length, in beats, whatever you played.

Parameters you can automate, map and modulate:

- Note Length: 0.0156 to 16 beats

### Patch MIDI Effect

A Pure Data patch among the MIDI effects. Notes and controllers go into the patch, and what it sends out plays on to the instrument. Its param receivers become the device’s knobs. It plays in the browser and the desktop app.

Parameters you can automate, map and modulate:

- Parameter 1 to 16: 0 to 1

Presets: Octave Doubler, Transpose, Arpeggiator, Chord, Humanize, LFO to CC.

### Pitch

Transposes notes by up to four octaves either way and keeps them inside a range. A note outside Lowest and Range is blocked, folded by octaves into the range, or held at its edge. Each note’s own expression goes with it.

Parameters you can automate, map and modulate:

- Transpose: -48 to 48 st

Presets: Octave Up, Octave Down, Bass Range, Fifth Up.

### Random

Moves notes to random pitches. Chance sets how often, Choices how many different pitches, Interval the step between them, and Direction whether they go up, down or both.

Parameters you can automate, map and modulate:

- Chance: 0 to 1

### Scale

Keeps notes in a scale. By default it follows the clip’s scale; or give it a root and a scale of its own. Notes outside the scale move to the nearest note in it.

### Velocity

Reshapes how hard notes are played. Drive pushes velocities up or down, Low and High set the range they end up in, and Random adds variation.

Parameters you can automate, map and modulate:

- Drive: -1 to 1
- Out low: 0 to 1
- Out high: 0 to 1
- Random: 0 to 1

## Racks

### Audio Effect Rack

Holds up to eight chains of effects side by side, mixed together, each with its volume, pan, mute and solo. Macros (up to 32) control many parameters inside with one knob, and variations store their settings. It can also split the sound by frequency band or mid/side.

Parameters you can automate, map and modulate:

- Macro 1 to 32: 0 to 1

### Drum Rack

A pad for each note (up to 128), each with its own instrument, effects and choke group, plus return chains inside the rack. Drop samples on its pads, or load the Drum Sampler or Drum Synth on them.

Parameters you can automate, map and modulate:

- Macro 1 to 32: 0 to 1
- Chain Selector: 0 to 127

### Instrument Rack

Holds up to 16 chains, each an instrument and its effects, to layer or split sounds. Key, velocity and chain-select zones decide which chains play a note. Macros, variations and Round Robin work as in other racks.

Parameters you can automate, map and modulate:

- Macro 1 to 32: 0 to 1
- Chain Selector: 0 to 127

### MIDI Effect Rack

Holds up to 16 chains of MIDI effects, each played by the key and velocity zones you set. What the chains play is merged for the instrument. Macros control parameters inside.

Parameters you can automate, map and modulate:

- Macro 1 to 32: 0 to 1
- Chain Selector: 0 to 127

## Plug-ins

### Plug-in

A VST3 plug-in. Plug-ins play in the desktop app, which finds them in the usual VST3 folder; the browser keeps them in the song but cannot play them. Click a plug-in’s name for its parameters, or Edit for its own window.
