// CV Instrument (engine src/kinds/cv_instrument.rs, instrument code 19; parameters' holder 127):
// plays a modular voice from the track's notes. One note at a time (the last held) as a pitch
// CV, a gate and a modulation CV (velocity, mod wheel, pressure, an envelope or the bend), each
// to an interface output, with glide, bend range, transpose and fine tuning. By hand a note is
// (note − zero note) / 12 × volts an octave; Calibrate steps the pitch output through −2..+8 V,
// listens to the oscillator on an input, fits its curve and keeps it in the song, so the voice
// plays in tune however it tracks. As Max for Live's CV Instrument (CV Tools, studied through
// Ableton's public pages only). It plays only in the desktop app.
//
//   cvInstrument { pitchOut, gateOut, modOut (outputs, 0 none), modSource, transpose (st),
//     fine (ct), glide (ms), bendRange (st), gateLevel, modLevel (V), voltsPerOctave, zeroNote,
//     legato, attack, decay (ms), sustain, release (ms), calIn (input), calRun, slot,
//     calibrated, calA (octaves a volt), calB (log2 Hz at 0 V), cal0..cal10 (cents) }
import { registerInstrument, kp, num, clamp, pick } from './registry.js';
import generated, { settingsOf, layout, floatsOf, params, LISTS, RANGES } from './generated/cvInstrument.js';
import { channelOf, channelPick, volts, ms, pct, desktopNote, poll, lay, calibrationOf, claimSlot, reserveSlot, boardSlot, CAL_POINTS } from './cv-card.js';
import { noteName } from '../notes.js';

export const CV_MOD_SOURCES = LISTS.modSource;
const MOD_NAMES = { velocity: 'Velocity', modWheel: 'Mod Wheel', pressure: 'Pressure', envelope: 'Envelope', bend: 'Pitch Bend' };

// Its settings, numbers and parameters are its manifest's (engine src/kinds/cv_instrument.rs).
const D = settingsOf({});
export const cvInstrumentOf = settingsOf;
// cv_instrument.rs CvInstrumentSettings::from_floats order, the holder's layout too.
export const CV_INSTRUMENT_LAYOUT = layout;
export const cvInstrumentFloats = floatsOf;
export const CV_INSTRUMENT_PARAMS = params;

// The volts a note plays at (cv_instrument.rs volts_for_note): by hand, or on the calibrated
// curve (log2 Hz = a·V + b + cents/1200 on a parabola through the nearest three points).
export function cvResidual(s, v) {
  const x = clamp(v + 2, 0, CAL_POINTS - 1);
  const k = clamp(Math.round(x), 1, CAL_POINTS - 2);
  const t = x - k;
  const [a, b, c] = [s[`cal${k - 1}`], s[`cal${k}`], s[`cal${k + 1}`]];
  return b + 0.5 * t * (c - a) + 0.5 * t * t * (a - 2 * b + c);
}
export function cvNoteVolts(s, note) {
  const n = note + s.transpose + s.fine / 100;
  if (!s.calibrated || Math.abs(s.calA) < 1e-3) return ((n - s.zeroNote) / 12) * s.voltsPerOctave;
  const want = Math.log2(440 * 2 ** ((n - 69) / 12));
  let v = (want - s.calB) / s.calA;
  for (let i = 0; i < 2; i++) v = (want - s.calB - cvResidual(s, v) / 1200) / s.calA;
  return v;
}
// The calibration's summary: volts an octave and the note 0 V sounds.
export function calibrationSummary(s) {
  if (!s.calibrated || Math.abs(s.calA) < 1e-3) return null;
  return { voltsPerOctave: 1 / s.calA, zeroNote: 69 + 12 * (s.calB - Math.log2(440)) };
}
// The settings a finished calibration (calibrationOf's) gives.
export const calibrated = (c) => ({ calibrated: true, calA: c.a, calB: c.b, ...Object.fromEntries(c.cents.map((v, k) => [`cal${k}`, v])) });

const applied = new Set(); // `${key}:${run}` calibrations already kept

function card(kit) {
  const { h, group, buttons, kitFor, head, change, setInst } = kit;
  return function cvInstrumentDevice(t) {
    const d = kit.device('CV Instrument', 'cv-instrument');
    head(d, t, 'cvInstrument');
    const { x, num: knob, choice, flag } = kitFor(t, 'cvInstrument', cvInstrumentOf, 'CV Instrument');
    const commit = (label, next) => change(label, (w, r) => setInst(w, r, t, { cvInstrument: { ...x, ...next } }));
    // Its device's song-unique key (uid), which holds its board slot.
    const id = t.__dev ?? kit.L?.topInstrument?.(t.devices || [])?.id ?? '';
    const key = kit.L?.findDevice?.(t.devices || [], id)?.uid || `cvInstrument:${t.lane}:${id}`;
    // A copy that saved the same slot as another (a preset, a duplicate) doesn't read it; its
    // Calibrate takes a slot of its own.
    const own = claimSlot(key, x.slot);
    const chan = (label, f, word, hint) => channelPick(kit, label, f, x[f], word, (v) => commit(`CV Instrument ${label.toLowerCase()}`, { [f]: v }), hint);
    const k = (label, f, o = {}) => knob(label, f, { min: RANGES[f][0], max: RANGES[f][1], step: 0.005, reset: D[f], ...o });
    const outs = group('Outputs',
      chan('Pitch', 'pitchOut', 'Out', 'The pitch CV'), chan('Gate', 'gateOut', 'Out', 'Open while a note is held'),
      chan('Mod', 'modOut', 'Out', 'The modulation CV'),
      choice('Mod', 'modSource', CV_MOD_SOURCES, MOD_NAMES, 'What the Mod output carries'),
      k('Gate', 'gateLevel', { step: 0.01, show: volts }), k('Mod level', 'modLevel', { step: 0.01, show: volts }));
    const pitch = group('Pitch',
      k('Transpose', 'transpose', { step: 0.1, whole: true, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v)} st` }),
      k('Fine', 'fine', { step: 0.2, show: (v) => `${v > 0 ? '+' : ''}${Math.round(v)} ct` }),
      k('Glide', 'glide', { step: 0.03, log: true, show: ms }),
      k('Bend', 'bendRange', { step: 0.1, whole: true, show: (v) => `±${Math.round(v)} st` }),
      buttons(flag('Legato', 'legato', 'A note played over a held one keeps the gate open')));
    const env = group('Envelope (Mod)',
      k('Attack', 'attack', { step: 0.03, log: true, show: ms }), k('Decay', 'decay', { step: 0.03, log: true, show: ms }),
      k('Sustain', 'sustain', { show: pct }), k('Release', 'release', { step: 0.03, log: true, show: ms }));
    // Calibration: by hand, or measured through an input.
    const sum = calibrationSummary(x);
    const status = h('span', 'cv-reading', sum ? `Calibrated: ${sum.voltsPerOctave.toFixed(3)} V/oct, 0 V ≈ ${noteName(sum.zeroNote)}` : 'By hand');
    status.dataset.cvCalibration = '';
    const native = !!kit.engine?.native;
    const go = h('button', 'dev-on text', 'Calibrate');
    go.dataset.cvCalibrate = '';
    go.disabled = !native || !x.calIn || !x.pitchOut;
    go.title = native ? 'Patch the oscillator’s output to the Calibrate input and the pitch output to its 1 V/oct input, then press: it steps −2 to +8 V and measures each' : 'Calibration needs the desktop app and a DC-coupled interface';
    go.onclick = (e) => {
      e.stopPropagation();
      const slot = own ? x.slot : boardSlot(key, true);
      commit('CV Instrument calibrate', { calRun: x.calRun + 1, slot });
    };
    const clear = h('button', 'dev-on text', 'By hand');
    clear.title = 'Forget the calibration: a note is (note − zero note) / 12 × volts an octave';
    clear.disabled = !x.calibrated;
    clear.onclick = (e) => { e.stopPropagation(); commit('CV Instrument calibration', { calibrated: false }); };
    if (own && kit.engine?.cvBoard) {
      poll(status, () => kit.engine.cvBoard(x.slot).then((w) => {
        const c = calibrationOf(w);
        if (!c || c.run !== x.calRun || x.calRun === 0) return;
        if (c.state === 1) status.textContent = `Calibrating… ${Math.round(c.progress * 100)}%`;
        else if (c.state === 3) status.textContent = 'No pitch heard: check the input and the patch';
        else if (c.state === 2 && !applied.has(`${key}:${c.run}`)) {
          applied.add(`${key}:${c.run}`);
          commit('CV Instrument calibration', calibrated(c));
        }
      }));
    }
    const cal = group('Calibration',
      chan('Input', 'calIn', 'In', 'Where the oscillator comes back, to be measured'),
      x.calibrated ? null : k('V/oct', 'voltsPerOctave', { step: 0.0005, show: (v) => `${v.toFixed(3)} V` }),
      x.calibrated ? null : k('0 V note', 'zeroNote', { step: 0.1, whole: true, show: noteName }),
      buttons(go, clear), status);
    lay(kit, d, outs, pitch, env, cal, desktopNote(kit, 'CV Instrument plays a modular through a DC-coupled interface in the desktop app; here it is silent.'));
    return d;
  };
}

export default registerInstrument({
  ...generated,
  short: 'CV',
  order: 40,
  desktop: true,
  card,
  presetId: 'fpcv',
  presetTags: 'cv instrument preset',
  device: {
    ...generated.device,
    floats: (d, _ctx, v) => { reserveSlot(d.slot); return v; },
  },
});
