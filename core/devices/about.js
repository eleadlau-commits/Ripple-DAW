// What each device is for, in a paragraph, and the device reference the Help panel (app/web/lite/
// help.js) and docs/manual/device-reference.md are made from. A device in a module of its own
// carries its paragraph as `about` on its entry (registerDevice, registerInstrument); the kinds
// core/lite.js writes itself (the first effects, the MIDI effects, the racks and the first six
// instruments) have theirs here. core/tests/registry.test.js checks every device has one.
//
// Imports only the registry, so it loads in node; the built-in kinds are there once core/lite.js
// has been imported.

import { DEVICE_KINDS, DEVICE_MODULES, INSTRUMENTS } from './registry.js';

// The built-in kinds' paragraphs, by key.
export const BUILTIN_ABOUT = {
  eq: 'The track’s quick EQ: a low cut, a low shelf, a bell and a high shelf, drawn as a curve you can drag. Use it to clear mud, add air or tame a harsh band. Every track has one ready to switch on.',
  comp: 'A compressor: above the threshold it turns the sound down by the ratio, with attack, release, knee and makeup gain. Its meter shows the gain reduction. With a sidechain it listens to another track, for ducking.',
  saturator: 'Adds warmth and grit by bending the wave. Pick a curve (warm, soft, hard, tape or fold), set Drive, and Tone to tilt it brighter or darker. Oversampling keeps it clean at high drive; Dry/Wet blends in the original.',
  gate: 'Silences the sound when it falls below the threshold, to cut noise and bleed between hits. Return sets how far below it reopens, Range how far it closes, and Attack, Hold and Release how it moves. A sidechain lets another track open it.',
  utility: 'Gain, stereo width, mono and phase in one place. Bass Mono makes the low end mono below a frequency, and DC removes an offset. Handy at the end of a chain or for checking a mix in mono.',
  reverb: 'An algorithmic reverb. Size sets the room, Damping how quickly the highs die away, Width the stereo spread and Pre-delay the gap before it starts. On a return track it is fully wet.',
  delay: 'A stereo delay on the song’s beat or in milliseconds, with feedback, ping-pong and a tone filter in the loop. On a return track it is fully wet.',
  autoFilter: 'A resonant filter (low pass, high pass, band pass or notch) that can move by itself. An LFO sweeps it, free or on the beat, and an envelope follower opens it as the sound gets louder. Drive adds grit.',
  chorus: 'Thickens the sound with short, moving delays. Rate and Depth set the movement, Feedback adds a metallic edge, and Ensemble gives a richer three-voice chorus. Vibrato plays only the moving copy.',
  phaser: 'Sweeps notches through the sound. Mode picks a phaser, a flanger or a doubler; Poles set how many notches, Rate the speed (free or on the beat), and Feedback the intensity.',
  multiband: 'Multiband dynamics: three bands, each turned down above one threshold and brought up below another. Amount scales it all, from subtle to the heavy squashed sound often used on electronic music. Set where the bands split.',
  glue: 'A bus compressor for gluing tracks together. Ratio is 2, 4 or 10; release 0 is Auto. Range limits how far it turns down, Clip soft-clips the output, and Dry/Wet allows parallel compression.',
  limiter: 'Holds peaks under a ceiling with look-ahead, so nothing goes over. Gain pushes the level up into it, and Release sets how quickly it lets go.',
  eq8: 'An eight-band EQ. Each band is a cut, a shelf, a bell or a notch, at the frequency, gain and Q you drag on its curve. Use it for detailed tone shaping.',
  redux: 'Lo-fi by numbers: fewer bits and a lower sample rate. Bits goes from 16 down to 1, and Rate sets how often the sound is sampled. Dry/Wet blends in the clean sound.',
  echo: 'A tape-style delay: two times (on the beat or free), stereo, ping-pong or mid/side, with filters, wow, flutter and hiss in the loop. A reverb sits inside or after the echoes, ducking clears space while you play, and feedback past 100% saturates instead of running away.',
  drumBuss: 'Made for drum groups: trim, a compressor, drive (soft, medium or hard), crunch, damping and transients. Boom adds a low resonance tuned to the kick, with its own frequency and decay.',
  roar: 'Saturation in up to three stages, each with one of nine curves, a bias and a filter. The stages run single, in series, in parallel, mid/side or by frequency band, oversampled, with feedback for screaming tones.',
  shifter: 'Shifts pitch, frequency or ring modulates. Pitch mode transposes up to two octaves; Frequency mode moves every partial by the same hertz, for metallic sounds. Feedback and an LFO add motion.',
  vocoder: 'Makes one sound speak through another. The carrier is noise, a saw, other tracks, the sound itself or a voice that tracks its pitch. Bands sets the detail, Formant shifts the voice, and Unvoiced adds noise for consonants.',
  hybrid: 'A convolution reverb blended with the algorithmic one. Pick a space (hall, room, plate, chamber, cathedral or gated) and its decay, size and damping, or load your own impulse response. Blend sets the mix of the two.',
  beatRepeat: 'Grabs a slice of the sound and repeats it, for stutters and fills. Interval and Offset set when it catches, Grid the slice length, and Chance how often it happens. Pitch and filter can drop with each repeat.',
  grainDelay: 'A delay cut into small grains, each one transposed. Pitch sets the shift, Random and Spray add chaos, and Frequency how many grains there are. Feedback builds rising or falling clouds.',
  amp: 'A guitar amp: clean, boost, blues, rock, lead, heavy or bass, with gain, bass, middle, treble, presence and volume. Put a Cabinet after it for the speaker’s sound.',
  cabinet: 'A guitar speaker cabinet and the microphone in front of it. Pick the speaker (1×12 up to 4×12, or a bass 4×10), a dynamic or condenser mic, and where it sits.',
  corpus: 'Makes the sound ring like a physical body: a beam, a marimba bar, a string, a membrane, a plate, a pipe or a tube. Tune it to a note, then set its decay, material and where it is struck.',
  spectralResonator: 'Turns the sound into a chord of resonating harmonics at the pitch you set. Decay, Harmonics, Stretch and Shift shape the partials, and Unison detunes copies for width. Good for drones from drums or noise.',
  spectralTime: 'Freezes and delays the sound in the frequency domain. Freeze holds a moment, by hand or on the beat; the delay spreads, tilts and shifts the frequencies with each echo, for shimmering trails.',
  pedal: 'A guitar pedal: overdrive, distortion or fuzz. Gain sets how hard it breaks up, a three-band EQ with a choice of mid frequency shapes it, and Sub keeps the low end.',
  erosion: 'Roughens the sound with a very short delay that noise or a sine moves, spreading each tone into hissy or ringing sidebands. Frequency and Width set where, Amount how much.',
  vinyl: 'The faults of a record. Tracing adds warm distortion in one band, Pinch adds a stereo distortion that comes and goes, and Crackle adds dust and clicks at the density you set.',
  resonators: 'Five tuned resonators that ring at a chord of pitches. Set the root note, then each of the other four as an interval. Decay, Color and Width shape them; a filter picks what feeds them.',
  spectrum: 'Shows the track’s spectrum at this point in the chain. It changes nothing in the sound.',
  tuner: 'Shows the pitch of the sound at this point in the chain, the note and how many cents off it is. It changes nothing in the sound.',
  lfo: 'An LFO that moves other controls. Pick a wave, a rate (free or on the beat) and an amount, then map it to any parameter on the track or a plug-in’s. Jitter and Smooth roughen or soften it.',
  envFollower: 'Follows how loud the sound is and uses that to move other controls, such as opening a filter as a part gets louder. Rise and Fall set how quickly it follows. The sound passes through unchanged.',
  shaper: 'Draws a shape over time, with up to 16 points, and uses it to move other controls. It runs free or on the beat. Map it to any parameter on the track.',
  midiArp: 'Plays held notes one at a time as a pattern: up, down, up and down, random or in the order you played them. Rate is on the song’s beat, Gate sets the note length, Octaves spreads it, and Hold keeps it going after you let go.',
  midiChord: 'Adds up to six notes at set intervals to every note you play, so one key plays a whole chord.',
  midiScale: 'Keeps notes in a scale. By default it follows the clip’s scale; or give it a root and a scale of its own. Notes outside the scale move to the nearest note in it.',
  midiLength: 'Sets every note to the same length, in beats, whatever you played.',
  midiRandom: 'Moves notes to random pitches. Chance sets how often, Choices how many different pitches, Interval the step between them, and Direction whether they go up, down or both.',
  midiVelocity: 'Reshapes how hard notes are played. Drive pushes velocities up or down, Low and High set the range they end up in, and Random adds variation.',
  rack: 'Holds up to eight chains of effects side by side, mixed together, each with its volume, pan, mute and solo. Macros (up to 32) control many parameters inside with one knob, and variations store their settings. It can also split the sound by frequency band or mid/side.',
  instrumentRack: 'Holds up to 16 chains, each an instrument and its effects, to layer or split sounds. Key, velocity and chain-select zones decide which chains play a note. Macros, variations and Round Robin work as in other racks.',
  drumRack: 'A pad for each note (up to 128), each with its own instrument, effects and choke group, plus return chains inside the rack. Drop samples on its pads, or load the Drum Sampler or Drum Synth on them.',
  midiRack: 'Holds up to 16 chains of MIDI effects, each played by the key and velocity zones you set. What the chains play is merged for the instrument. Macros control parameters inside.',
  synth: 'The built-in synth: two band-limited oscillators and a sub, a resonant low pass with its own envelope, and sixteen voices. Its presets cover basses, pads, leads, plucks and keys.',
  sampler: 'Plays a sample across the keyboard. Classic mode plays it as an instrument, One-Shot plays it to the end, and Slice cuts it into up to 128 slices on the keys. It has a filter, two envelopes, a loop and warp.',
  wavetable: 'Two wavetable oscillators (built-in tables or a sample of your own), a sub and noise, with unison for width, into two filters. Moving the position through a table changes the tone over time.',
  drift: 'An analogue-style synth: a shaped oscillator, a second one and noise into a 12 or 24 dB filter that drifts a little per voice. Two envelopes, an LFO and a modulation slot. It plays poly, mono with glide or stereo.',
  fm: 'An FM synth: four operators in eleven algorithms, with feedback and a filter with its own envelope. Good for bells, electric pianos and sharp basses.',
  drumSampler: 'Plays one sample on a Drum Rack pad: tune, volume, pan, start point and an envelope, one-shot or held. Swap to similar sounds with its arrows.',
  plugin: 'A VST3 plug-in. Plug-ins play in the desktop app, which finds them in the usual VST3 folder; the browser keeps them in the song but cannot play them. Click a plug-in’s name for its parameters, or Edit for its own window.',
};
// A track’s instrumentKind for the Drum Rack is `drums`; its device kind is `drumRack`.
BUILTIN_ABOUT.drums = BUILTIN_ABOUT.drumRack;

// A device's paragraph: its module's, else its instrument entry's, else the built-in one; '' for
// a key nobody knows.
export function aboutOf(key) {
  return DEVICE_MODULES[key]?.about || INSTRUMENTS[key]?.about || BUILTIN_ABOUT[key] || '';
}

// Every device the reference lists: each kind in DEVICE_KINDS, and each instrument that is not
// also a kind (the Drum Rack's `drums`, the six first instruments' are kinds already).
export function deviceKeys() {
  const keys = Object.keys(DEVICE_KINDS);
  for (const k of Object.keys(INSTRUMENTS)) if (!DEVICE_KINDS[k] && !(k === 'drums' && DEVICE_KINDS.drumRack)) keys.push(k);
  return keys;
}

// What sort of device it is, as the reference groups them.
export const GROUPS = [['instrument', 'Instruments'], ['audio', 'Audio effects'], ['midi', 'MIDI effects'], ['rack', 'Racks'], ['plugin', 'Plug-ins']];
export function groupOf(key) {
  const k = DEVICE_KINDS[key];
  if (INSTRUMENTS[key] || k?.role === 'instrument') return 'instrument';
  if (k?.role === 'midi') return 'midi';
  if (k?.role === 'rack' || k?.role === 'instrumentRack' || k?.role === 'midiRack') return 'rack';
  if (k?.role === 'plugin') return 'plugin';
  return 'audio';
}
export const nameOf = (key) => DEVICE_KINDS[key]?.name || INSTRUMENTS[key]?.name || key;
// True for a device that plays only in the desktop app.
// (Outboard gear, control voltages and VST3 plug-ins go through the desktop app's interface.)
export const desktopOnly = (key) => !!INSTRUMENTS[key]?.desktop || !!DEVICE_MODULES[key]?.desktop || /^(externalFx|externalInstrument|plugin|cv[A-Z]\w*)$/.test(key);

// The anchor a heading gets on GitHub (and in the Help panel): lower case, spaces to dashes, all
// but letters, digits, dashes and underscores dropped.
export const slug = (text) => String(text).trim().toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').replace(/\s/g, '-');

// A parameter's range as text: "20 to 20000 Hz".
const fmt = (v) => (Math.abs(v) >= 100 || Number.isInteger(v) ? String(Math.round(v * 100) / 100) : String(Number(v.toPrecision(3))));
function rangeText(p) {
  return `${fmt(p.min)} to ${fmt(p.max)}${p.unit === '°' ? '°' : p.unit ? ` ${p.unit}` : ''}`;
}
// The automatable parameters' lines, their names without the device's own name, numbered runs
// ("Macro 1" ... "Macro 32") as one line.
export function paramLines(key, params) {
  const name = nameOf(key);
  const strip = (n) => {
    const s = n.startsWith(`${name} `) ? n.slice(name.length + 1) : n;
    return s.charAt(0).toUpperCase() + s.slice(1);
  };
  const out = [];
  for (let i = 0; i < params.length; i++) {
    const p = params[i];
    const m = /^(.*?)(\d+)$/.exec(strip(p.name));
    let j = i;
    if (m) while (j + 1 < params.length && strip(params[j + 1].name) === `${m[1]}${Number(m[2]) + (j + 1 - i)}` && params[j + 1].min === p.min && params[j + 1].max === p.max) j++;
    if (j > i + 1) {
      out.push(`${m[1]}${m[2]} to ${Number(m[2]) + (j - i)}: ${rangeText(p)}`);
      i = j;
    } else out.push(`${strip(p.name)}: ${rangeText(p)}`);
  }
  return out;
}

// One device's section of the reference, in Markdown. `params(key)` lists its automatable
// parameters (core/lite.js kindParams).
export function deviceMarkdown(key, params = () => []) {
  const lines = [`### ${nameOf(key)}`, '', aboutOf(key)];
  const ps = paramLines(key, safe(() => params(key)) || []);
  if (ps.length) lines.push('', 'Parameters you can automate, map and modulate:', '', ...ps.map((p) => `- ${p}`));
  const presets = DEVICE_MODULES[key]?.presets || INSTRUMENTS[key]?.presets || [];
  if (presets.length) lines.push('', `Presets: ${presets.map((p) => p[0]).join(', ')}.`);
  return lines.join('\n');
}
function safe(fn) { try { return fn(); } catch { return null; } }

// The whole reference, in Markdown: docs/manual/device-reference.md is this text.
export function referenceMarkdown(params = () => []) {
  const keys = deviceKeys();
  const out = [
    '# Device reference',
    '',
    'Every device Ripple Workspace has, by kind. This page is made from the devices themselves (`node scripts/manual.mjs` writes it), so it always matches the app. In the app, press F1 with a device picked to open its entry. See [Devices](devices.md) for how chains work.',
  ];
  for (const [group, title] of GROUPS) {
    const list = keys.filter((k) => groupOf(k) === group).sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
    if (!list.length) continue;
    out.push('', `## ${title}`);
    for (const k of list) out.push('', deviceMarkdown(k, params));
  }
  return `${out.join('\n')}\n`;
}
