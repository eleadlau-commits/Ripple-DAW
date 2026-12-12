// Round four's cards (core/sound4.js): Pedal, Erosion, Vinyl Distortion, Resonators, Spectrum,
// Tuner, the LFO, Envelope Follower and Shaper modulators (spread into devices.js
// EFFECT_CARDS), the Analog and Electric instruments, the Sampler's Simpler modes, and a Hybrid
// Reverb's own impulse response. Built from devices.js's pieces (kit) like devices3.js: every
// value is a number box you drag, heard while dragging, one undo step when let go.
//
// A modulator's Map list: each row a target (any automatable parameter of a device on the same
// track, by core/lite.js kindParams, so new kinds' parameters show up by themselves) and the
// range it sweeps.

import * as L from '../../../core/lite.js';
import { xOfFreq as xOf } from './eqcurve.js';

const hz = (f) => (Math.abs(f) >= 1000 ? `${(f / 1000).toFixed(Math.abs(f) >= 10000 ? 1 : 2)} kHz` : `${Math.round(f)} Hz`);
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const pct = (v) => `${Math.round(v * 100)}%`;
const signed = (v) => `${v > 0 ? '+' : ''}${Math.round(v * 100)}%`;
const semis = (v) => `${v > 0 ? '+' : ''}${Math.round(v)} st`;
const cents = (v) => `${v > 0 ? '+' : ''}${Math.round(v)} ct`;
const oct = (v) => `${v.toFixed(1)} oct`;
const NOTE = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const noteName = (n) => { const r = Math.round(n); return `${NOTE[((r % 12) + 12) % 12]}${Math.floor(r / 12) - 2}`; };
const noteHz = (n) => 440 * 2 ** ((n - 69) / 12);
const nearest = (list, beats) => list.reduce((best, [b], i) => (Math.abs(b - beats) < Math.abs(list[best][0] - beats) ? i : best), 0);

const PEDAL_NAMES = { overdrive: 'Overdrive', distortion: 'Distortion', fuzz: 'Fuzz' };
const MID_NAMES = { low: '500 Hz', mid: '1 kHz', high: '2 kHz' };
const EROSION_NAMES = { noise: 'Noise', sine: 'Sine', wide: 'Wide noise' };
const RES_FILTER_NAMES = { off: 'Off', lowpass: 'Low pass', bandpass: 'Band pass', highpass: 'High pass', notch: 'Notch' };
const WAVE_NAMES = { sine: 'Sine', triangle: 'Triangle', sawUp: 'Saw up', sawDown: 'Saw down', square: 'Square', random: 'S&H', smooth: 'Smooth random' };
const ANALOG_WAVE_NAMES = { sine: 'Sine', saw: 'Saw', pulse: 'Pulse', noise: 'Noise' };
const ANALOG_FILTER_NAMES = { lp12: 'LP 12', lp24: 'LP 24', bp: 'BP', hp12: 'HP 12', hp24: 'HP 24', notch: 'Notch' };
const ROUTING_NAMES = { serial: 'Serial', parallel: 'Parallel', split: 'Split' };
const LFO_DEST_NAMES = { pitch: 'Pitch', filter1: 'Filter 1', filter2: 'Filter 2', filters: 'Both filters', width: 'Pulse width', amp: 'Volume' };
const MODE_NAMES = { classic: 'Classic', oneShot: 'One-Shot', slice: 'Slice' };

// The pedal's curve (fx4.rs pedal_curve and pedal_drive) for the picture.
export function pedalCurve(kind, gain, x) {
  const top = { overdrive: 40, distortion: 120, fuzz: 300 }[kind] || 40;
  const drive = 1.5 * (top / 1.5) ** Math.max(0, Math.min(1, gain));
  const u = drive * x;
  if (kind === 'distortion') return Math.max(-1, Math.min(1, u));
  if (kind === 'fuzz') return Math.tanh(u + 0.35) - Math.tanh(0.35);
  return Math.tanh(u);
}

// A modulator's Map list (see the top): `kit` needs h and param. Also in devices.js's cardKit, for
// a device module that is a modulator (core/devices/midi-shaper.js).
export function mapLister({ h, param }) {
  return function mapList(x, commit, t, title) {
    const wrap = h('div', 'params mod-maps');
    wrap.append(h('small', 'dev-group', 'Map'));
    const targets = [];
    for (const d of L.flatDevices(t?.devices || [])) {
      if (d.id === x.id || L.isRackKind(d.kind) || d.kind === 'plugin') continue;
      for (const p of L.kindParams(d.kind)) targets.push({ device: d.id, field: p.field, p, label: `${L.deviceName(d)}: ${p.name}` });
    }
    const set = (maps) => commit(`${title} map`, 'maps', maps);
    x.maps.forEach((m, i) => {
      const row = h('div', 'mod-map');
      row.dataset.map = i;
      const sel = h('select', 'mod-target');
      sel.title = 'The parameter this modulator moves';
      const here = targets.find((q) => q.device === m.device && q.field === m.field);
      if (!here) { const o = h('option', '', `${m.device}: ${m.field} (gone)`); o.value = ''; sel.append(o); }
      targets.forEach((q, k) => {
        const o = h('option', '', q.label);
        o.value = String(k);
        if (q === here) o.selected = true;
        sel.append(o);
      });
      sel.onpointerdown = (e) => e.stopPropagation();
      sel.onchange = () => {
        const q = targets[Number(sel.value)];
        if (q) set(x.maps.map((y, j) => (j === i ? { device: q.device, field: q.field, min: q.p.min, max: q.p.max } : y)));
      };
      row.append(sel);
      if (here) {
        const p = here.p;
        const show = (v) => (p.unit === 'Hz' ? hz(v) : p.unit === 'dB' ? db(v) : p.unit === 'ms' ? ms(v) : p.unit ? `${v.toFixed(1)} ${p.unit}` : v.toFixed(2));
        const end = (label, k) => param(label, {
          get: () => m[k], set: () => {}, commit: (v) => set(x.maps.map((y, j) => (j === i ? { ...y, [k]: v } : y))),
          min: p.min, max: p.max, step: (p.max - p.min) / 400, reset: k === 'min' ? p.min : p.max, show, log: p.log,
        });
        row.append(end('Min', 'min'), end('Max', 'max'));
      }
      const rm = h('button', 'dev-btn', '×');
      rm.title = 'Take this mapping away';
      rm.dataset.mapRemove = i;
      rm.onclick = (e) => { e.stopPropagation(); set(x.maps.filter((_, j) => j !== i)); };
      row.append(rm);
      wrap.append(row);
    });
    const add = h('button', 'dev-btn', '+ Map');
    add.dataset.mapAdd = '';
    add.title = targets.length ? 'Move another parameter on this track' : 'Add a device to this track to map it';
    add.disabled = !targets.length || x.maps.length >= L.MOD_MAPS;
    add.onclick = (e) => {
      e.stopPropagation();
      const free = targets.find((q) => !x.maps.some((m) => m.device === q.device && m.field === q.field)) || targets[0];
      if (free) set([...x.maps, { device: free.device, field: free.field, min: free.p.min, max: free.p.max }]);
    };
    wrap.append(add);
    return wrap;
  };
}

export function soundCards4(kit) {
  const { h, device, fxKit, param, scope, grid, line, engine, change } = kit;
  const xOfFreq = kit.xOfFreq || xOf;
  const group = (title, ...els) => {
    const g = h('div', 'params');
    if (title) g.append(h('small', 'dev-group', title));
    g.append(...els.filter(Boolean));
    return g;
  };
  const buttons = (...els) => { const b = h('div', 'dev-buttons'); b.append(...els); return b; };
  const card = (d, pic, first, ...rest) => {
    const pics = h('div', 'fx-pics');
    pics.append(pic, first);
    const body = h('div', 'plug-body');
    body.append(pics, ...rest);
    d.append(body);
    return d;
  };
  const on = (s, a, b = '#5b6070') => (s.on ? a : b);
  // A band on a frequency picture: its centre and width in octaves.
  const band = (g, W, H, f, octs, color) => {
    const lo = xOfFreq(Math.max(20, f / 2 ** (octs / 2))) * W, hi = xOfFreq(Math.min(20000, f * 2 ** (octs / 2))) * W;
    g.fillStyle = color;
    g.fillRect(lo, 0, Math.max(devicePixelRatio, hi - lo), H);
  };
  const ownerLane = (t) => (t?.master ? L.MASTER_LANE : t?.lane);
  // Redraws `fn` about 15 times a second while `el` is on the page.
  const poll = (el, fn) => {
    let seen = false, last = 0;
    const tick = (now) => {
      if (el.isConnected) seen = true;
      else if (seen) return;
      if (now - last > 66) { last = now; fn(); }
      requestAnimationFrame(tick);
    };
    if (typeof requestAnimationFrame === 'function') requestAnimationFrame(tick);
  };
  // What a meter's probe hears ({ bands, pitch } or null).
  const probeOf = (t, x) => {
    const slots = engine.slotsOf?.(ownerLane(t));
    const p = slots ? L.probeOf(slots, x.id) : 0;
    return engine.probe ? engine.probe(p) : Promise.resolve(null);
  };

  const mapList = mapLister(kit);
  // A synced or free rate (a modulator's).
  const modRate = (x, live, commit, title, num) => (x.sync
    ? param('Rate', {
      get: () => nearest(L.MOD_BEATS, x.beats), set: (v) => live('beats', L.MOD_BEATS[Math.round(v)][0]),
      commit: (v) => commit(title, 'beats', L.MOD_BEATS[Math.round(v)][0]), min: 0, max: L.MOD_BEATS.length - 1, step: 0.05,
      reset: nearest(L.MOD_BEATS, 1), show: (v) => L.MOD_BEATS[Math.round(v)][1],
    })
    : num('Rate', 'rate', { min: 0.01, max: 40, step: 0.02, reset: 1, show: (v) => `${v < 10 ? v.toFixed(2) : v.toFixed(1)} Hz`, log: true }));

  const cards = {
    // Pedal: its curve at the gain.
    pedal(x, live, commit) {
      const d = device('Pedal', 'pedal', x.on, () => commit('Pedal on/off', 'on', !x.on));
      const pic = scope('pedal-curve', 120, 72);
      pic.title = 'What comes out (up) for what goes in (across), at this gain';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        line(g, W, (fx) => pedalCurve(s.type, s.gain, 2 * fx - 1), (v) => H / 2 - v * (H / 2 - 3), on(s, '#ff9f5e'));
      };
      const { num, choice, flag } = fxKit(x, live, commit, 'Pedal', draw);
      const main = group('Pedal',
        choice('Type', 'type', L.PEDAL_KINDS, PEDAL_NAMES, 'Overdrive (soft), Distortion (hard) or Fuzz (biased, buzzy)'),
        num('Gain', 'gain', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      );
      const eq = group('Tone',
        num('Bass', 'bass', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
        num('Mid', 'mid', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
        choice('Mid freq', 'midFreq', L.PEDAL_MIDS, MID_NAMES, 'Where the mid knob works'),
        num('Treble', 'treble', { min: -1, max: 1, step: 0.005, reset: 0, show: signed }),
        buttons(flag('Sub', 'sub', 'Keep the lows under the drive')),
      );
      card(d, pic, main, eq);
      draw(x);
      return d;
    },

    // Erosion: the band it smears.
    erosion(x, live, commit) {
      const d = device('Erosion', 'erosion', x.on, () => commit('Erosion on/off', 'on', !x.on));
      const pic = scope('erosion-band', 200, 48);
      pic.title = 'The band the modulation works in';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H);
        if (s.mode === 'sine') { g.fillStyle = on(s, '#ff9f5e'); g.fillRect(xOfFreq(s.freq) * W - devicePixelRatio, 0, 2 * devicePixelRatio, H); }
        else band(g, W, H, s.freq, 0.2 + 3 * s.width, s.on ? `rgba(255, 159, 94, ${0.2 + 0.6 * s.amount})` : 'rgba(91, 96, 112, 0.4)');
      };
      const { num, choice } = fxKit(x, live, commit, 'Erosion', draw);
      const row = group('Erosion',
        choice('Mode', 'mode', L.EROSION_MODES, EROSION_NAMES, 'Noise, a sine, or noise of its own in each channel'),
        num('Freq', 'freq', { min: 800, max: 18000, step: 0.02, reset: 6000, show: hz, log: true }),
        num('Width', 'width', { min: 0.01, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      );
      card(d, pic, row);
      draw(x);
      return d;
    },

    // Vinyl Distortion: the tracing (warm) and pinch (bright) bands.
    vinyl(x, live, commit) {
      const d = device('Vinyl Distortion', 'vinyl', x.on, () => commit('Vinyl Distortion on/off', 'on', !x.on));
      const pic = scope('vinyl-bands', 200, 48);
      pic.title = 'Tracing (warm) and pinch (bright) bands, by their drive';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H);
        if (s.traceDrive > 0) band(g, W, H, s.traceFreq, s.traceWidth, s.on ? `rgba(255, 181, 71, ${0.15 + 0.5 * s.traceDrive})` : 'rgba(91, 96, 112, 0.3)');
        if (s.pinchDrive > 0) band(g, W, H, s.pinchFreq, s.pinchWidth, s.on ? `rgba(125, 140, 255, ${0.15 + 0.5 * s.pinchDrive})` : 'rgba(91, 96, 112, 0.3)');
      };
      const { num, flag } = fxKit(x, live, commit, 'Vinyl Distortion', draw);
      const trace = group('Tracing',
        num('Drive', 'traceDrive', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
        num('Freq', 'traceFreq', { min: 50, max: 18000, step: 0.02, reset: 4000, show: hz, log: true }),
        num('Width', 'traceWidth', { min: 0.1, max: 4, step: 0.01, reset: 2, show: oct }),
      );
      const pinch = group('Pinch',
        num('Drive', 'pinchDrive', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Freq', 'pinchFreq', { min: 50, max: 18000, step: 0.02, reset: 2000, show: hz, log: true }),
        num('Width', 'pinchWidth', { min: 0.1, max: 4, step: 0.01, reset: 1, show: oct }),
        buttons(flag('Soft', 'pinchSoft', 'A softer pinch curve'), flag('Stereo', 'pinchStereo', 'Opposite in each channel, as a stylus pinched across the groove')),
      );
      const crackle = group('Crackle',
        num('Volume', 'crackle', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
        num('Density', 'density', { min: 0, max: 1, step: 0.005, reset: 0.3, show: pct }),
      );
      card(d, pic, trace, pinch, crackle);
      draw(x);
      return d;
    },

    // Resonators: the five pitches on a frequency line.
    resonators(x, live, commit) {
      const d = device('Resonators', 'resonators', x.on, () => commit('Resonators on/off', 'on', !x.on));
      const pic = scope('resonator-notes', 200, 56);
      pic.title = 'The five resonators’ pitches and levels (I brightest)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height, r = devicePixelRatio;
        grid(g, W, H);
        L.resonatorNotes(s).forEach((n, i) => {
          if (!n.on) return;
          const px = xOfFreq(Math.min(20000, noteHz(n.note))) * W;
          const hgt = Math.max(r, n.gain * (H - 6 * r));
          g.fillStyle = s.on ? (i === 0 ? '#5ee3a1' : '#3b8f6c') : '#5b6070';
          g.fillRect(px - r, H - 2 * r - hgt, 2 * r, hgt);
        });
      };
      const { num, choice, flag } = fxKit(x, live, commit, 'Resonators', draw);
      const setRes = (i, k, v) => x.res.map((r, j) => (j === i ? { ...r, [k]: v } : r));
      const rp = (label, i, k, o) => param(label, {
        get: () => x.res[i][k], set: (v) => { live('res', setRes(i, k, v)); draw({ ...x, res: setRes(i, k, v) }); },
        commit: (v) => commit('Resonators', 'res', setRes(i, k, v)), ...o,
      });
      const main = group('Resonator I',
        num('Note', 'note', { min: 24, max: 108, step: 0.15, reset: 48, show: noteName }),
        num('Fine', 'fine', { min: -50, max: 50, step: 0.2, reset: 0, show: cents }),
        num('Gain', 'gain1', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Color', 'color', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        buttons(flag('Mode B', 'modeB', 'Odd harmonics only, an octave lower')),
      );
      const rest = ['II', 'III', 'IV', 'V'].map((n, i) => {
        const b = h('button', `dev-on text${x.res[i].on ? ' on' : ''}`, n);
        b.title = `Resonator ${n} on or off`;
        b.dataset.res = i;
        b.onclick = (e) => { e.stopPropagation(); commit('Resonators', 'res', setRes(i, 'on', !x.res[i].on)); };
        return group(null, b,
          rp('Pitch', i, 'semis', { min: -24, max: 24, step: 0.1, reset: [12, 7, 3, 19][i], show: semis }),
          rp('Fine', i, 'cents', { min: -50, max: 50, step: 0.2, reset: 0, show: cents }),
          rp('Gain', i, 'gain', { min: 0, max: 1, step: 0.005, reset: [0.8, 0.7, 0.6, 0.5][i], show: pct }));
      });
      const out = group('Input and output',
        choice('Filter', 'filter', L.RESONATOR_FILTERS, RES_FILTER_NAMES, 'A filter on what goes in'),
        num('Filter freq', 'filterFreq', { min: 20, max: 18000, step: 0.02, reset: 1000, show: hz, log: true }),
        num('Width', 'width', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Dry/Wet', 'mix', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
        num('Output', 'output', { min: -36, max: 12, step: 0.1, reset: 0, show: db }),
      );
      card(d, pic, main, ...rest, out);
      draw(x);
      return d;
    },

    // Spectrum: what it hears, live.
    spectrum(x, live, commit, t) {
      const d = device('Spectrum', 'spectrum', x.on, () => commit('Spectrum on/off', 'on', !x.on));
      const pic = scope('probe-spectrum', 320, 96);
      pic.title = 'What reaches this point of the chain, 20 Hz to 20 kHz (-90 to 0 dB)';
      const draw = (bands) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H);
        if (!bands || !x.on) return;
        const n = bands.length;
        line(g, W, (fx) => bands[Math.min(n - 1, Math.floor(fx * n))], (v) => H - 2 - Math.max(0, Math.min(1, (v + 90) / 90)) * (H - 6), '#46d1e0', 1.5);
      };
      draw(null);
      poll(pic, () => probeOf(t, x).then((r) => draw(r?.bands)));
      d.append(pic);
      return d;
    },

    // Tuner: the note it hears and how far off.
    tuner(x, live, commit, t) {
      const d = device('Tuner', 'tuner', x.on, () => commit('Tuner on/off', 'on', !x.on));
      const pic = scope('probe-tuner', 200, 64);
      pic.title = 'The note it hears; the needle shows how many cents off (green: in tune)';
      const name = h('span', 'tuner-note', '–');
      name.dataset.tuner = '';
      const draw = (pitch) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        const n = x.on && pitch && pitch[1] > 0.5 ? L.pitchNote(pitch[0]) : null;
        name.textContent = n ? `${n.name} ${n.cents > 0 ? '+' : ''}${n.cents}c · ${pitch[0].toFixed(1)} Hz` : '–';
        if (!n) return;
        const px = W / 2 + (n.cents / 50) * (W / 2 - 4);
        g.fillStyle = Math.abs(n.cents) <= 3 ? '#5ee3a1' : '#ffb547';
        g.fillRect(px - 1.5 * devicePixelRatio, 4, 3 * devicePixelRatio, H - 8);
      };
      draw(null);
      poll(pic, () => probeOf(t, x).then((r) => draw(r?.pitch)));
      const box = h('div', 'fx-pics');
      box.append(pic, name);
      d.append(box);
      return d;
    },

    // LFO: its wave over two cycles.
    lfo(x, live, commit, t) {
      const d = device('LFO', 'lfo-mod', x.on, () => commit('LFO on/off', 'on', !x.on));
      const pic = scope('mod-wave', 200, 48);
      pic.title = 'Its value over two cycles (top: the maps’ Max, bottom: their Min)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        line(g, W, (fx) => L.modLfoAt(s, 2 * fx), (v) => H - 3 - v * (H - 6), on(s, '#c58cff'));
      };
      const { num, choice, flag } = fxKit(x, live, commit, 'LFO', draw);
      const wave = group('LFO',
        choice('Wave', 'wave', L.LFO_WAVES, WAVE_NAMES, 'The LFO’s wave'),
        modRate(x, live, commit, 'LFO', num),
        num('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Phase', 'offset', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${Math.round(v * 360)}°` }),
        num('Jitter', 'jitter', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        num('Smooth', 'smooth', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value'), flag('Invert', 'invert', 'Turn the wave upside down')),
      );
      card(d, pic, wave, mapList(x, commit, t, 'LFO'));
      draw(x);
      return d;
    },

    // Envelope Follower: how it answers a burst (rise, then fall).
    envFollower(x, live, commit, t) {
      const d = device('Envelope Follower', 'follower-mod', x.on, () => commit('Envelope Follower on/off', 'on', !x.on));
      const pic = scope('mod-wave', 200, 48);
      pic.title = 'Its answer to a burst of sound 300 ms long (over 1 s)';
      const draw = (s) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height;
        grid(g, W, H, false);
        const at = (fx) => {
          const sec = fx, burst = 0.3;
          const up = 1 - Math.exp(-Math.min(sec, burst) / Math.max(1e-4, s.rise / 1000));
          const v = sec <= burst ? up : up * Math.exp(-(sec - burst) / Math.max(1e-3, s.fall / 1000));
          const w = v * s.amount;
          return s.invert ? 1 - w : w;
        };
        line(g, W, at, (v) => H - 3 - v * (H - 6), on(s, '#c58cff'));
      };
      const { num, flag } = fxKit(x, live, commit, 'Envelope Follower', draw);
      const row = group('Follower',
        num('Gain', 'gain', { min: -24, max: 24, step: 0.1, reset: 0, show: db }),
        num('Rise', 'rise', { min: 0.1, max: 1000, step: 0.03, reset: 10, show: ms, log: true }),
        num('Fall', 'fall', { min: 1, max: 5000, step: 0.03, reset: 200, show: ms, log: true }),
        num('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        buttons(flag('Invert', 'invert', 'Louder moves it down')),
      );
      card(d, pic, row, mapList(x, commit, t, 'Envelope Follower'));
      draw(x);
      return d;
    },

    // Shaper: a shape you draw. Click to add a point, drag one to move it, double-click one to
    // take it away.
    shaper(x, live, commit, t) {
      const d = device('Shaper', 'shaper-mod', x.on, () => commit('Shaper on/off', 'on', !x.on));
      const pic = scope('shaper-edit', 220, 72);
      pic.title = 'Its shape over one cycle: click to add a point, drag to move one, double-click to take one away';
      let pts = x.points;
      const draw = (s = x, list = pts) => {
        const g = pic.getContext('2d');
        const W = pic.width, H = pic.height, r = devicePixelRatio;
        grid(g, W, H, false);
        const y = (v) => H - 4 * r - v * (H - 8 * r);
        line(g, W, (fx) => L.shaperAt(list, fx), y, on(s, '#c58cff'));
        g.fillStyle = on(s, '#e8eaf0');
        for (const p of list) g.fillRect(p.x * W - 2.5 * r, y(p.y) - 2.5 * r, 5 * r, 5 * r);
      };
      const at = (e) => {
        const b = pic.getBoundingClientRect();
        return { x: Math.max(0, Math.min(1, (e.clientX - b.left) / b.width)), y: Math.max(0, Math.min(1, 1 - (e.clientY - b.top) / b.height)) };
      };
      const hit = (q) => pts.findIndex((p) => Math.abs(p.x - q.x) < 0.04 && Math.abs(p.y - q.y) < 0.12);
      let drag = -1;
      pic.onpointerdown = (e) => {
        e.stopPropagation();
        const q = at(e);
        drag = hit(q);
        if (drag < 0) {
          if (pts.length >= L.SHAPER_POINTS) return;
          pts = [...pts, q].sort((a, b) => a.x - b.x);
          drag = pts.indexOf(q);
        }
        pic.setPointerCapture?.(e.pointerId);
        draw();
      };
      pic.onpointermove = (e) => {
        if (drag < 0) return;
        const q = at(e);
        const lo = drag > 0 ? pts[drag - 1].x : 0, hi = drag < pts.length - 1 ? pts[drag + 1].x : 1;
        pts = pts.map((p, i) => (i === drag ? { x: Math.max(lo, Math.min(hi, q.x)), y: q.y } : p));
        live('points', pts);
        draw();
      };
      pic.onpointerup = () => { if (drag < 0) return; drag = -1; commit('Shaper shape', 'points', pts); };
      pic.ondblclick = (e) => {
        e.stopPropagation();
        const i = hit(at(e));
        if (i >= 0 && pts.length > 2) commit('Shaper shape', 'points', pts.filter((_, j) => j !== i));
      };
      const { num, flag } = fxKit(x, live, commit, 'Shaper', (s) => draw(s));
      const row = group('Shaper',
        modRate(x, live, commit, 'Shaper', num),
        num('Amount', 'amount', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
        num('Phase', 'offset', { min: 0, max: 1, step: 0.005, reset: 0, show: (v) => `${Math.round(v * 360)}°` }),
        num('Smooth', 'smooth', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
        buttons(flag('Sync', 'sync', 'Follow the song’s tempo: the rate is a note value')),
      );
      card(d, pic, row, mapList(x, commit, t, 'Shaper'));
      draw();
      return d;
    },
  };
  return cards;
}

// A Hybrid Reverb's card with its own impulse response: in space 'User', a file to load (kept
// in the song as a 48 kHz float WAV) and its name.
export function withUserIr(base, kit) {
  const { h, change, song } = kit;
  return (x, live, commit, t) => {
    const d = base(x, live, commit, t);
    const space = d.querySelector('[data-choice="space"]');
    if (space && x.space === 'user') space.textContent = 'User';
    const row = h('div', 'dev-buttons hybrid-ir');
    const name = h('span', 'smp-name', x.ir ? x.irName || 'Impulse response' : 'No impulse response');
    name.dataset.irName = '';
    const load = h('button', 'dev-btn', x.ir ? 'Replace IR…' : 'Load IR…');
    load.dataset.irLoad = '';
    load.title = 'An impulse response of your own (a WAV or any audio file): kept in the song, played as the Hybrid Reverb’s convolution';
    load.onclick = (e) => {
      e.stopPropagation();
      const input = document.createElement('input');
      input.type = 'file';
      input.accept = 'audio/*,.wav,.aif,.aiff,.flac,.mp3';
      input.onchange = async () => {
        const f = input.files?.[0];
        if (!f) return;
        try {
          const m = await song.addIrFile(f);
          change('Load impulse response', (w, r) => L.setDevice(w, r, t.lane, x.id, { space: 'user', ir: m.media, irName: m.name }));
        } catch (err) { window.dispatchEvent(new CustomEvent('ripple:toast', { detail: err.message })); }
      };
      input.click();
    };
    row.append(load, name);
    d.querySelector('.plug-body')?.append(row);
    return d;
  };
}

// The Analog and Electric instruments' cards, and the Sampler's Simpler controls.
export function instrumentCards4(kit) {
  const { h, device, param, scope, grid, line, engine, change, saveButton, setInst, laneOf, song } = kit;
  const get = (x, path) => path.split('.').reduce((o, k) => o[k], x);
  const setPath = (x, path, v) => {
    const [k, ...rest] = path.split('.');
    if (!rest.length) return { ...x, [k]: v };
    if (Array.isArray(x[k])) { const a = x[k].slice(); a[Number(rest[0])] = rest.length > 1 ? setPath(a[Number(rest[0])], rest.slice(1).join('.'), v) : v; return { ...x, [k]: a }; }
    return { ...x, [k]: setPath(x[k], rest.join('.'), v) };
  };
  const group = (title, ...els) => {
    const g = h('div', 'params');
    if (title) g.append(h('small', 'dev-group', title));
    g.append(...els.filter(Boolean));
    return g;
  };
  const buttons = (...els) => { const b = h('div', 'dev-buttons'); b.append(...els); return b; };
  function kitFor(t, kind, of, title, redraw = () => {}) {
    const x = of(t[kind]);
    const live = (next) => { engine.synth3?.(laneOf(t), kind, of(next)); redraw(next); };
    const commit = (next) => change(title, (w, r) => setInst(w, r, t, { [kind]: next }));
    const num = (label, path, o) => param(label, { get: () => get(x, path), set: (v) => live(setPath(x, path, o.whole ? Math.round(v) : v)), commit: (v) => commit(setPath(x, path, o.whole ? Math.round(v) : v)), field: path, ...o });
    const choice = (label, path, list, names, hint) => {
      const box = h('label', 'param');
      box.append(h('small', null, label));
      const v = get(x, path);
      const b = h('button', 'wave', names?.[v] ?? String(v));
      b.dataset.choice = path;
      b.title = `${hint}. Click for the next`;
      b.onclick = (e) => { e.stopPropagation(); commit(setPath(x, path, list[(list.indexOf(v) + 1) % list.length])); };
      box.append(b);
      return box;
    };
    const flag = (text, path, hint) => {
      const b = h('button', `dev-on text${get(x, path) ? ' on' : ''}`, text);
      b.title = hint;
      b.dataset.flag = path;
      b.onclick = (e) => { e.stopPropagation(); commit(setPath(x, path, !get(x, path))); };
      return b;
    };
    const adsr = (prefix, label, d) => [
      num(`${label} A`, `${prefix}.attack`, { min: 0.1, max: 10000, step: 0.03, reset: d.attack, show: ms, log: true }),
      num(`${label} D`, `${prefix}.decay`, { min: 1, max: 20000, step: 0.03, reset: d.decay, show: ms, log: true }),
      num(`${label} S`, `${prefix}.sustain`, { min: 0, max: 1, step: 0.005, reset: d.sustain, show: pct }),
      num(`${label} R`, `${prefix}.release`, { min: 1, max: 20000, step: 0.03, reset: d.release, show: ms, log: true }),
    ];
    return { x, num, choice, flag, adsr };
  }
  const head = (d, t, kind) => d.querySelector('.dev-head').append(saveButton(kind, t.lane, t.__dev ?? null));

  function analogDevice(t) {
    const d = device('Analog', 'analog');
    head(d, t, 'analog');
    const pic = scope('analog-filter', 160, 56);
    pic.title = 'Filter 1 (bright) and filter 2 (faint) as they are set';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H);
      const resp = (f, freq) => {
        const r = freq / f.cutoff, q = 0.5 + 9.5 * f.res;
        const lp = 1 / Math.sqrt((1 - r * r) ** 2 + (r / q) ** 2), hp = r * r * lp, bp = (r / q) * lp;
        const v = { lp12: lp, lp24: lp * lp, bp, hp12: hp, hp24: hp * hp, notch: Math.abs(1 - r * r) * lp }[f.type];
        return Math.max(-36, Math.min(18, 20 * Math.log10(Math.max(1e-4, v))));
      };
      const freqAt = (fx) => 20 * 1000 ** fx;
      const y = (v) => H * 0.35 - (v / 36) * (H * 0.6);
      if (s.filter2) line(g, W, (fx) => resp(s.filter[1], freqAt(fx)), y, '#3b6c8f', 1.5);
      line(g, W, (fx) => resp(s.filter[0], freqAt(fx)), y, '#46d1e0');
    };
    const { x, num, choice, flag, adsr } = kitFor(t, 'analog', L.analogOf, 'Analog', draw);
    const osc = (i) => group(`Osc ${i + 1}`,
      choice('Wave', `osc.${i}.wave`, L.ANALOG_WAVES, ANALOG_WAVE_NAMES, 'The oscillator’s wave'),
      num('Octave', `osc.${i}.oct`, { min: -3, max: 3, step: 0.05, whole: true, reset: 0, show: (v) => `${Math.round(v) > 0 ? '+' : ''}${Math.round(v)}` }),
      num('Semi', `osc.${i}.semi`, { min: -12, max: 12, step: 0.1, whole: true, reset: 0, show: semis }),
      num('Detune', `osc.${i}.detune`, { min: -100, max: 100, step: 0.5, reset: i ? 7 : 0, show: cents }),
      x.osc[i].wave === 'pulse' ? num('Width', `osc.${i}.width`, { min: 0.05, max: 0.95, step: 0.005, reset: 0.5, show: pct }) : null,
      num('Level', `osc.${i}.level`, { min: 0, max: 1, step: 0.005, reset: i ? 0.5 : 0.7, show: pct }),
    );
    const filt = (i) => group(`Filter ${i + 1}`,
      i ? buttons(flag('On', 'filter2', 'Filter 2 on or off')) : null,
      choice('Type', `filter.${i}.type`, L.ANALOG_FILTERS, ANALOG_FILTER_NAMES, 'Low pass, band pass, high pass (12 or 24 dB) or notch'),
      num('Cutoff', `filter.${i}.cutoff`, { min: 20, max: 20000, step: 0.02, reset: i ? 120 : 1800, show: hz, log: true }),
      num('Res', `filter.${i}.res`, { min: 0, max: 1, step: 0.005, reset: 0.25, show: pct }),
      num('Drive', `filter.${i}.drive`, { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Key', `filter.${i}.key`, { min: 0, max: 1, step: 0.005, reset: i ? 0 : 0.5, show: pct }),
      num('Env', `filter.${i}.env`, { min: -8, max: 8, step: 0.02, reset: i ? 0 : 2, show: (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} oct` }),
    );
    const lfo = (i) => group(`LFO ${i + 1}`,
      choice('Wave', `lfo.${i}.wave`, L.ANALOG_LFO_WAVES, null, 'The LFO’s wave'),
      num('Rate', `lfo.${i}.rate`, { min: 0.01, max: 40, step: 0.02, reset: i ? 0.5 : 5, show: (v) => `${v.toFixed(2)} Hz`, log: true }),
      choice('To', `lfo.${i}.dest`, L.ANALOG_LFO_DESTS, LFO_DEST_NAMES, 'What the LFO moves'),
      num('Amount', `lfo.${i}.amount`, { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
    );
    const mix = group('Mix',
      num('Noise', 'noise', { min: 0, max: 1, step: 0.005, reset: 0, show: pct }),
      num('Color', 'noiseColor', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      choice('Routing', 'routing', L.ANALOG_ROUTINGS, ROUTING_NAMES, 'Serial (1 into 2), parallel, or split (osc 1 to filter 1, osc 2 and noise to filter 2)'),
    );
    const envs = group('Envelopes', ...adsr('filterEnv', 'Filter', { attack: 2, decay: 600, sustain: 0.3, release: 400 }), ...adsr('amp', 'Amp', { attack: 2, decay: 800, sustain: 0.8, release: 300 }));
    const voice = group('Voice',
      buttons(flag('Mono', 'mono', 'One note at a time, with glide')),
      num('Glide', 'glide', { min: 0, max: 5000, step: 0.03, reset: 0, show: ms }),
      num('Vel > Amp', 'velAmp', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      num('Vel > Filter', 'velFilter', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -12, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, mix);
    const body = h('div', 'plug-body');
    body.append(pics, osc(0), osc(1), filt(0), filt(1), envs, lfo(0), lfo(1), voice);
    d.append(body);
    draw(x);
    return d;
  }

  function electricDevice(t) {
    const d = device('Electric', 'electric');
    head(d, t, 'electric');
    const pic = scope('electric-pickup', 120, 56);
    pic.title = 'The pickup’s curve: how the tine’s motion is heard (symmetry and distance)';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      grid(g, W, H, false);
      // electric.rs pickup(): an asymmetric saturation around the rest point.
      const a = 0.5 + 6 * (1 - s.distance), off = 0.6 * s.symmetry;
      const hh = (u) => u / (1 + a * Math.abs(u));
      const slope = 1 / ((1 + a * Math.abs(off)) ** 2);
      line(g, W, (fx) => (hh(2 * fx - 1 + off) - hh(off)) / slope / 2, (v) => H / 2 - Math.max(-1, Math.min(1, v)) * (H / 2 - 3), '#ffb547');
    };
    const { x, num } = kitFor(t, 'electric', L.electricOf, 'Electric', draw);
    const mallet = group('Hammer',
      num('Stiffness', 'stiffness', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
      num('Force', 'force', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
      num('Noise', 'noise', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
    );
    const fork = group('Tine and bar',
      num('Decay', 'decay', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Color', 'color', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
      num('Bar', 'bar', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Bar decay', 'barDecay', { min: 0, max: 1, step: 0.005, reset: 0.6, show: pct }),
    );
    const damper = group('Damper and pickup',
      num('Damper', 'damper', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      num('Damper noise', 'damperNoise', { min: 0, max: 1, step: 0.005, reset: 0.2, show: pct }),
      num('Symmetry', 'symmetry', { min: -1, max: 1, step: 0.005, reset: 0.35, show: signed }),
      num('Distance', 'distance', { min: 0, max: 1, step: 0.005, reset: 0.4, show: pct }),
      num('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -6, show: db }),
    );
    const pics = h('div', 'fx-pics');
    pics.append(pic, mallet);
    const body = h('div', 'plug-body');
    body.append(pics, fork, damper);
    d.append(body);
    draw(x);
    return d;
  }

  // The Sampler's Simpler modes: Classic (as before), One-Shot (one voice, plays through with
  // fades) and Slice (the sample cut at its transients or on the beat, a slice per key from C1,
  // optionally warped to the song's tempo). commit(label, changes) as the Sampler's card's.
  function simplerControls(t, x, commit) {
    const wrap = h('div', 'params smp-modes');
    wrap.append(h('small', 'dev-group', 'Mode'));
    const modes = h('div', 'dev-buttons');
    for (const m of L.SIMPLER_MODES) {
      const b = h('button', `dev-on text${x.mode === m ? ' on' : ''}`, MODE_NAMES[m]);
      b.dataset.simplerMode = m;
      b.title = { classic: 'Classic: plays the sample (or its zones) at the note’s pitch, polyphonic', oneShot: 'One-Shot: one voice that plays the sample through, with fades', slice: 'Slice: a slice of the sample per key from C1' }[m];
      b.onclick = (e) => { e.stopPropagation(); if (m !== x.mode) commit('Sampler mode', { mode: m }); };
      modes.append(b);
    }
    wrap.append(modes);
    if (x.mode === 'classic') return wrap;
    const live = (next) => engine.synth3?.(laneOf(t), 'simpler', L.samplerOf(next), song.tempo().bpm);
    const sp = (label, k, o) => param(label, { get: () => x[k], set: (v) => live({ ...x, [k]: v }), commit: (v) => commit('Sampler', { [k]: v }), ...o });
    const flag = (text, k, hint) => {
      const b = h('button', `dev-on text${x[k] ? ' on' : ''}`, text);
      b.dataset.flag = k;
      b.title = hint;
      b.onclick = (e) => { e.stopPropagation(); commit('Sampler', { [k]: !x[k] }); };
      return b;
    };
    wrap.append(
      buttons(flag(x.trigger ? 'Trigger' : 'Gate', 'trigger', 'Trigger: a note plays to the end. Gate: it stops when the note ends')),
      sp('Fade in', 'fadeIn', { min: 0, max: 2000, step: 0.3, reset: 0, show: ms }),
      sp('Fade out', 'fadeOut', { min: 0, max: 2000, step: 0.3, reset: 0, show: ms }),
    );
    if (x.mode === 'slice') {
      const how = h('select', 'smp-slice-by');
      how.dataset.sliceBy = '';
      how.title = 'Cut the sample into slices, one key each from C1';
      for (const [v, text] of [['', `${x.slices.length} slice${x.slices.length === 1 ? '' : 's'}…`], ['transients', 'Transients'], ['4', '1 bar'], ['2', '1/2'], ['1', '1/4'], ['0.5', '1/8'], ['0.25', '1/16']]) {
        const o = h('option', '', text);
        o.value = v;
        how.append(o);
      }
      how.disabled = !x.media;
      how.onpointerdown = (e) => e.stopPropagation();
      how.onchange = async () => {
        if (!how.value || !x.media) return;
        const a = await song.media(x.media);
        if (!a) return;
        const pairs = how.value === 'transients'
          ? L.transientSlices(Array.from(await song.transients(x.media), (f) => f / 48000), a.seconds, x.start, x.end)
          : L.beatSlices(a.seconds, x.warp ? x.sampleBpm : song.tempo().bpm, Number(how.value), x.start, x.end);
        commit('Slice', { slices: L.slicesFrom(pairs) });
      };
      wrap.append(how,
        buttons(flag('Poly', 'slicePoly', 'Slices may overlap (off: a new slice cuts the last)'), flag('Warp', 'warp', 'Slices follow the song’s tempo: each is cut to its length at the song’s tempo')),
        ...(x.warp ? [sp('Sample BPM', 'sampleBpm', { min: 20, max: 999, step: 0.1, reset: 120, show: (v) => `${v.toFixed(1)} BPM` })] : []));
    }
    return wrap;
  }

  // The pieces other instruments' cards are built from (devices-tension.js).
  return { analogDevice, electricDevice, simplerControls, kitFor, group, buttons, head };
}
