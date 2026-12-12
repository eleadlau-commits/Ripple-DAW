// Looplet (engine src/kinds/looplet.rs, instrument code 9; its parameters' holder 106): one
// sample of the song played by four playheads at once, each looping its own region at its own
// speed and pitch, forwards or backwards, as tape or as grains (after Live 13's Looplet).
//
//   looplet  { media, name (the sample: the project's 48 kHz float WAV, as the Granulator's),
//            root (the key that plays it as it is), gain dB, attack, decay ms, sustain 0..1,
//            release ms, velocity 0..1, grain ms (10..500),
//            heads: four of { on, start, length (shares of the sample), speed (0..4 x),
//            pitch st (-24..24), reverse, pingpong (back and forth), mode: LOOPLET_MODES, level 0..1,
//            pan -1..1 },
//            M25, the tape's motor (Live 13's tape stop and reverse artifacts): spin ms (0..5000,
//            the tape speeding up from a stop at each new note), stop ms (0..10000, slowing to a
//            halt when let go), turn ms (0..2000, how long a change of direction takes) }
import { registerInstrument, kp, num, clamp, pick } from './registry.js';

export const LOOPLET_HEADS = 4;
export const LOOPLET_MODES = ['tape', 'grain'];
export const LOOPLET_MODE_NAMES = { tape: 'Tape', grain: 'Grain' };
const HEAD_DEFAULTS = [
  { on: true, start: 0, length: 1, speed: 1, pitch: 0, reverse: false, pingpong: false, mode: 'tape', level: 1, pan: 0 },
  { on: false, start: 0.25, length: 0.25, speed: 1, pitch: 12, reverse: false, pingpong: false, mode: 'grain', level: 0.7, pan: -0.5 },
  { on: false, start: 0.5, length: 0.125, speed: 0.5, pitch: 0, reverse: true, pingpong: false, mode: 'tape', level: 0.7, pan: 0.5 },
  { on: false, start: 0.75, length: 0.0625, speed: 2, pitch: -12, reverse: false, pingpong: false, mode: 'grain', level: 0.5, pan: 0 },
];
const str = (v) => (typeof v === 'string' ? v : null);

export function loopletOf(x) {
  const heads = Array.isArray(x?.heads) ? x.heads : [];
  return {
    media: str(x?.media),
    name: typeof x?.name === 'string' ? x.name.slice(0, 200) : '',
    root: clamp(Math.round(num(x?.root, 60)), 0, 127),
    gain: clamp(num(x?.gain, -6), -60, 12),
    attack: clamp(num(x?.attack, 5), 0, 20000),
    decay: clamp(num(x?.decay, 300), 1, 20000),
    sustain: clamp(num(x?.sustain, 1), 0, 1),
    release: clamp(num(x?.release, 300), 1, 20000),
    velocity: clamp(num(x?.velocity, 0.5), 0, 1),
    grain: clamp(num(x?.grain, 80), 10, 500),
    spin: clamp(num(x?.spin, 0), 0, 5000),
    stop: clamp(num(x?.stop, 0), 0, 10000),
    turn: clamp(num(x?.turn, 0), 0, 2000),
    heads: HEAD_DEFAULTS.map((d, i) => {
      const h = heads[i];
      return {
        on: h?.on == null ? d.on : !!h.on,
        start: clamp(num(h?.start, d.start), 0, 1),
        length: clamp(num(h?.length, d.length), 0.001, 1),
        speed: clamp(num(h?.speed, d.speed), 0, 4),
        pitch: clamp(num(h?.pitch, d.pitch), -24, 24),
        reverse: h?.reverse == null ? d.reverse : !!h.reverse,
        pingpong: h?.pingpong == null ? d.pingpong : !!h.pingpong,
        mode: pick(LOOPLET_MODES, h?.mode, d.mode),
        level: clamp(num(h?.level, d.level), 0, 1),
        pan: clamp(num(h?.pan, d.pan), -1, 1),
      };
    }),
  };
}

// The engine's numbers (looplet.rs LoopletSettings::from_floats), and the same numbers as the
// device kind's layout. M25's numbers go after the heads, so the older ones keep their places.
export const LOOPLET_LAYOUT = [
  'root', 'gain', 'attack', 'decay', 'sustain', 'release', 'velocity', 'grain',
  ...Array.from({ length: LOOPLET_HEADS }, (_, i) => [
    `heads.${i}.on`, `heads.${i}.start`, `heads.${i}.length`, `heads.${i}.speed`, `heads.${i}.pitch`,
    `heads.${i}.reverse`, [`heads.${i}.mode`, LOOPLET_MODES], `heads.${i}.level`, `heads.${i}.pan`,
  ]).flat(),
  'spin', 'stop', 'turn', ...Array.from({ length: LOOPLET_HEADS }, (_, i) => `heads.${i}.pingpong`),
];
export const loopletFloats = (s) => [
  s.root, s.gain, s.attack, s.decay, s.sustain, s.release, s.velocity, s.grain,
  ...s.heads.flatMap((h) => [h.on ? 1 : 0, h.start, h.length, h.speed, h.pitch, h.reverse ? 1 : 0, LOOPLET_MODES.indexOf(h.mode), h.level, h.pan]),
  s.spin, s.stop, s.turn, ...s.heads.map((h) => (h.pingpong ? 1 : 0)),
];
export const LOOPLET_PARAMS = [
  kp('gain', 'Looplet volume', -60, 12, 'dB'), kp('attack', 'Looplet attack', 0, 20000, 'ms'), kp('decay', 'Looplet decay', 1, 20000, 'ms', true),
  kp('sustain', 'Looplet sustain', 0, 1), kp('release', 'Looplet release', 1, 20000, 'ms', true), kp('grain', 'Looplet grain size', 10, 500, 'ms', true),
  kp('spin', 'Looplet spin up', 0, 5000, 'ms'), kp('stop', 'Looplet tape stop', 0, 10000, 'ms'), kp('turn', 'Looplet turn', 0, 2000, 'ms'),
  ...Array.from({ length: LOOPLET_HEADS }, (_, i) => [
    kp(`heads.${i}.start`, `Looplet head ${i + 1} start`, 0, 1), kp(`heads.${i}.length`, `Looplet head ${i + 1} length`, 0.001, 1, '', true),
    kp(`heads.${i}.speed`, `Looplet head ${i + 1} speed`, 0, 4), kp(`heads.${i}.pitch`, `Looplet head ${i + 1} pitch`, -24, 24, 'st'),
    kp(`heads.${i}.level`, `Looplet head ${i + 1} level`, 0, 1), kp(`heads.${i}.pan`, `Looplet head ${i + 1} pan`, -1, 1),
  ]).flat(),
];

// Where each head's loop lies on the sample (shares 0..1), for the picture: [{ from, to, on,
// reverse, mode }], a loop past the end going on from the start as a second piece ({ from: 0 }).
export function loopletRegions(s) {
  return s.heads.flatMap((h, i) => {
    const from = h.start, to = h.start + h.length;
    const part = { head: i, on: h.on, reverse: h.reverse, pingpong: h.pingpong, mode: h.mode };
    return to <= 1 ? [{ ...part, from, to }] : [{ ...part, from, to: 1 }, { ...part, from: 0, to: to - 1 }];
  });
}

export const LOOPLET_COLORS = ['#ffb547', '#46d1e0', '#c08bff', '#5ee3a1'];
const pct = (v) => `${Math.round(v * 100)}%`;
const db = (v) => `${v > 0 ? '+' : ''}${v.toFixed(1)} dB`;
const ms = (v) => (v >= 1000 ? `${(v / 1000).toFixed(2)} s` : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`);
const semis = (v) => `${v > 0 ? '+' : ''}${v.toFixed(Math.abs(v) < 10 ? 1 : 0)} st`;
const NOTE = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const noteName = (n) => { const r = Math.round(n); return `${NOTE[((r % 12) + 12) % 12]}${Math.floor(r / 12) - 2}`; };
const offMs = (v) => (v < 0.5 ? 'Off' : ms(v));
const panShow = (v) => (Math.abs(v) < 0.005 ? 'C' : `${Math.round(Math.abs(v) * 50)}${v < 0 ? 'L' : 'R'}`);

// The card: the sample's name and Load, the four loops over the sample, a group per head and the
// amp. Built from devices4.js's kitFor (number boxes heard while dragging, one undo step when
// let go, right-click automates).
function card({ h, device, scope, group, buttons, kitFor, head, song, change, setInst }) {
  return function loopletDevice(t) {
    const d = device('Looplet', 'looplet');
    head(d, t, 'looplet');
    const pic = scope('looplet-loops', 200, 56);
    pic.title = 'The sample, and each head’s loop along it (arrows: its direction)';
    const draw = (s) => {
      const g = pic.getContext('2d');
      const W = pic.width, H = pic.height;
      g.clearRect(0, 0, W, H);
      g.fillStyle = '#14161c';
      g.fillRect(0, 0, W, H);
      const row = H / LOOPLET_HEADS;
      for (const r of loopletRegions(s)) {
        g.globalAlpha = r.on ? 0.85 : 0.2;
        g.fillStyle = LOOPLET_COLORS[r.head];
        const x0 = r.from * W, x1 = Math.max(x0 + 2, r.to * W);
        g.fillRect(x0, r.head * row + 2, x1 - x0, row - 4);
        g.fillStyle = '#14161c';
        const cy = r.head * row + row / 2;
        const arrow = (ax, dir) => { g.beginPath(); g.moveTo(ax, cy); g.lineTo(ax + 4 * dir, cy - 3); g.lineTo(ax + 4 * dir, cy + 3); g.fill(); };
        if (r.pingpong) { arrow(x0 + 3, 1); arrow(x1 - 3, -1); } else arrow(r.reverse ? x0 + 3 : x1 - 3, r.reverse ? 1 : -1);
      }
      g.globalAlpha = 1;
    };
    const { x, num: knob, choice, flag } = kitFor(t, 'looplet', loopletOf, 'Looplet', draw);
    // The sample: its name and a Load button (kept as the standard setup's WAV).
    const name = h('span', 'smp-name', x.media ? x.name || 'Sample' : 'No sample');
    name.dataset.loopletSample = '';
    const load = h('button', 'dev-btn', 'Load…');
    load.title = 'Load an audio file for the heads to play (kept in the project as 48 kHz float WAV)';
    load.dataset.loopletLoad = '';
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
          change('Load sample', (w, r) => setInst(w, r, t, { looplet: { ...x, media: m.media, name: m.name } }));
        } catch (err) { window.dispatchEvent(new CustomEvent('ripple:toast', { detail: err.message })); }
      };
      input.click();
    };
    d.querySelector('.dev-head')?.append(name, load);
    const heads = x.heads.map((_, i) => {
      const p = `heads.${i}`;
      const g = group(`Head ${i + 1}`,
        buttons(flag('On', `${p}.on`, `Head ${i + 1} plays`), flag('Rev', `${p}.reverse`, 'Backwards through its loop'), flag('Ping', `${p}.pingpong`, 'Back and forth through its loop (ping-pong)')),
        choice('Mode', `${p}.mode`, LOOPLET_MODES, LOOPLET_MODE_NAMES, 'Tape: speed moves the pitch too. Grain: the playhead moves at its speed, the grains keep their pitch'),
        knob('Start', `${p}.start`, { min: 0, max: 1, step: 0.001, reset: HEAD_DEFAULTS[i].start, show: pct }),
        knob('Length', `${p}.length`, { min: 0.001, max: 1, step: 0.02, reset: HEAD_DEFAULTS[i].length, show: pct, log: true }),
        knob('Speed', `${p}.speed`, { min: 0, max: 4, step: 0.005, reset: 1, show: (v) => `${v.toFixed(2)}x` }),
        knob('Pitch', `${p}.pitch`, { min: -24, max: 24, step: 0.05, reset: 0, show: semis }),
        knob('Level', `${p}.level`, { min: 0, max: 1, step: 0.005, reset: HEAD_DEFAULTS[i].level, show: pct }),
        knob('Pan', `${p}.pan`, { min: -1, max: 1, step: 0.005, reset: 0, show: panShow }),
      );
      g.style.borderLeft = `2px solid ${LOOPLET_COLORS[i]}`;
      return g;
    });
    const amp = group('Amp',
      knob('Attack', 'attack', { min: 0, max: 20000, step: 0.03, reset: 5, show: ms, log: true }),
      knob('Decay', 'decay', { min: 1, max: 20000, step: 0.03, reset: 300, show: ms, log: true }),
      knob('Sustain', 'sustain', { min: 0, max: 1, step: 0.005, reset: 1, show: pct }),
      knob('Release', 'release', { min: 1, max: 20000, step: 0.03, reset: 300, show: ms, log: true }),
      knob('Grain', 'grain', { min: 10, max: 500, step: 0.02, reset: 80, show: ms, log: true }),
      knob('Root', 'root', { min: 0, max: 127, step: 0.1, whole: true, reset: 60, show: noteName }),
      knob('Velocity', 'velocity', { min: 0, max: 1, step: 0.005, reset: 0.5, show: pct }),
      knob('Volume', 'gain', { min: -60, max: 12, step: 0.2, reset: -6, show: db }),
    );
    const tape = group('Tape',
      knob('Spin up', 'spin', { min: 0, max: 5000, step: 0.03, reset: 0, show: offMs, log: true }),
      knob('Stop', 'stop', { min: 0, max: 10000, step: 0.03, reset: 0, show: offMs, log: true }),
      knob('Turn', 'turn', { min: 0, max: 2000, step: 0.03, reset: 0, show: offMs, log: true }),
    );
    tape.title = 'The tape motor: speeding up at each note, slowing to a halt when let go, and slowing through each change of direction. Tape heads drop in pitch and level as they slow';
    const pics = h('div', 'fx-pics');
    pics.append(pic, amp);
    const body = h('div', 'plug-body');
    body.append(pics, ...heads, tape);
    d.append(body);
    draw(x);
    return d;
  };
}

export const LOOPLET_PRESETS = [
  ['Four Speeds', { heads: [{ on: true }, { on: true, start: 0, length: 1, speed: 0.5, pitch: 0, mode: 'tape' }, { on: true, start: 0, length: 1, speed: 2, reverse: false, mode: 'grain', pitch: 0 }, { on: true, start: 0, length: 1, speed: 0.25, mode: 'grain', pitch: 0 }] }],
  ['Reverse Shimmer', { attack: 400, release: 1500, heads: [{ on: true, reverse: true, level: 0.8 }, { on: true, mode: 'grain', pitch: 12, start: 0, length: 1, speed: 0.5 }, { on: true, mode: 'grain', pitch: 19, start: 0.3, length: 0.4, speed: 0.25, reverse: true, level: 0.4, pan: 0.6 }, { on: false }] }],
  ['Stutter Grid', { heads: [{ on: true, start: 0, length: 0.0625 }, { on: true, start: 0.25, length: 0.03125, mode: 'tape', speed: 1, pitch: 0, pan: -0.6 }, { on: true, start: 0.5, length: 0.125, reverse: false, speed: 1, pan: 0.6 }, { on: true, start: 0.75, length: 0.015625, speed: 1, pitch: 0, mode: 'tape' }] }],
  ['Tape Stop', { stop: 1500, release: 2000, heads: [{ on: true }, { on: false }, { on: false }, { on: false }] }],
  ['Ping-Pong Tape', { turn: 120, heads: [{ on: true, length: 0.25, pingpong: true }, { on: true, start: 0.5, length: 0.125, speed: 0.5, pitch: 0, mode: 'tape', pingpong: true, reverse: false, pan: -0.6 }, { on: true, start: 0.25, length: 0.5, speed: 1, mode: 'grain', pitch: 12, pingpong: true, level: 0.4, pan: 0.6 }, { on: false }] }],
  ['Wobbly Reels', { spin: 600, stop: 2500, turn: 400, release: 3000, heads: [{ on: true, length: 0.5, pingpong: true }, { on: true, start: 0.3, length: 0.2, speed: 0.5, mode: 'tape', reverse: true, pitch: 0, level: 0.6, pan: 0.5 }, { on: false }, { on: false }] }],
  ['Frozen Cloud', { attack: 800, release: 2500, grain: 200, heads: [{ on: true, mode: 'grain', speed: 0, start: 0.4, length: 0.2 }, { on: true, mode: 'grain', speed: 0.05, pitch: 7, start: 0.42, length: 0.1 }, { on: true, mode: 'grain', speed: 0, pitch: -12, start: 0.38, length: 0.05, reverse: false }, { on: true, mode: 'grain', speed: 0.1, pitch: 12, start: 0.45, length: 0.2, level: 0.3 }] }],
];

export default registerInstrument({
  key: 'looplet', name: 'Looplet', code: 9, order: 10,
  about: 'Plays one sample with four playheads at once. Each loops its own part of the sample at its own speed and pitch, forwards, backwards or back and forth, as tape or as grains. The tape motor spins up, stops and turns round with the pitch dips real tape makes. Layering the heads turns a short sound into a moving texture.',
  of: (x) => loopletOf(x),
  floats: (s) => loopletFloats(s),
  media: true,
  device: { code: 106, layout: LOOPLET_LAYOUT, params: LOOPLET_PARAMS },
  card,
  presets: LOOPLET_PRESETS,
  tags: 'instrument looplet loop loops sample playheads tape grain granular stutter ping-pong pingpong tape stop reverse', presetId: 'fpl', presetTags: 'looplet loop sample preset',
});
