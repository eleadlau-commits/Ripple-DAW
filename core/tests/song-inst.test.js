// A track's own instrument in Rust (engine/crates/ripple-song/src/devices/inst.rs) against the
// JS it stands in for, kept only as this test's oracle: lite.js setInstrument, setTrack of the
// instrument fields (the instrument card), setPad, slicesToDrumRack, addMidiFx, insertTrack's
// MIDI track, presets.js applyPreset (instrument and kit presets, racks, device presets), and the
// modulator Map list's edits (devices4.js mapLister: setDevice of the new `maps`). Random
// sequences with undo and redo must leave both songs byte-identical after every step.
// docs/song.md "Instruments (M30)". Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import * as S4 from '../sound4.js';
import { unpack, pack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { deviceSchema, deviceHook } from '../song-devices.js';
import { rng, richSong } from './random-song.js';
import * as P from '../../app/web/lite/presets.js';

const WASM = new URL('../../app/web/ripple_song.wasm', import.meta.url);
const have = existsSync(WASM);
if (!have && process.env.CI) throw new Error('app/web/ripple_song.wasm is missing: run scripts/build-web.sh');
const lib = have ? await loadSong(readFileSync(WASM)) : null;
lib?.useDevices(deviceSchema(), deviceHook);
const check = have ? test : (name) => test(`${name} (skipped: no app/web/ripple_song.wasm; run scripts/build-web.sh)`, () => {});

const NOW = 1765000000000;
const RUNS = Number(process.env.SONG_RS_RUNS) || 1;
const real = { now: Date.now, random: Math.random };

function same(a, b, what) {
  if (a === b) return;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  assert.equal(`${what} …${b.slice(Math.max(0, i - 200), i + 200)}`, `${what} …${a.slice(Math.max(0, i - 200), i + 200)}`, `${what}: JS and Rust differ at ${i}`);
}
const snap = (w) => JSON.stringify({ room: w.rooms[0], items: w.items, links: w.links, comments: w.comments });
function jsOpen(text) {
  const b = tidyBundle(unpack(text));
  const w = M.mend({ format: 2, rooms: [b.room], items: b.items, links: b.links, comments: b.comments });
  return { w, roomId: w.rooms[0].id };
}

const R0 = L.RETURN_LANE, MASTER = L.MASTER_LANE;
const PLUG = { path: 'C:/VST3/Keys.vst3', cid: '0123456789abcdef0123456789abcdef', name: 'Keys' };

// Songs with something of everything an instrument edit meets: audio and instrument tracks
// playing each kind (a synth with MIDI effects, a Sampler with slices, a Drum Rack and the old
// pads, an Instrument Rack, a Wavetable, a VST3 instrument), a group, modulators mapped on tracks
// and a return. Variant 2 is a fuzzed rich song.
function startSong(variant) {
  Math.random = rng(17 + variant);
  Date.now = () => NOW;
  try {
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Instruments' }, NOW).id;
    if (variant === 2) {
      const x = richSong(variant + 60, 150);
      return pack({ room: M.roomOf(x.world, x.roomId), items: M.itemsIn(x.world, x.roomId), links: [], comments: [] }, x.files);
    }
    L.insertDevice(w, r, 0, 'eq');
    L.insertDevice(w, r, 0, 'lfo');
    L.setDevice(w, r, 0, 'lfo', { maps: [{ device: 'eq', field: 'mid', min: -6, max: 6 }] });
    L.setInstrument(w, r, 1, 'synth');
    L.insertDevice(w, r, 1, 'midiArp');
    L.insertDevice(w, r, 1, 'lfo');
    L.setInstrument(w, r, 2, 'sampler');
    const zones = L.sliceZones('m-loop', 'Loop', L.beatSlices(4, 120, 0.5));
    L.setTrack(w, r, 2, { sampler: { media: 'm-loop', name: 'Loop', zones } });
    L.setInstrument(w, r, 3, 'drums');
    L.setPad(w, r, 3, 0, { media: 'm-kick', name: 'Kick' });
    L.setPad(w, r, 3, 2, { media: 'm-snare', name: 'Snare', choke: 1 });
    L.setInstrument(w, r, 4, 'instrumentRack');
    L.setInstrument(w, r, 5, 'wavetable');
    L.setPlugin(w, r, 5, -1, PLUG);
    if (variant === 1) {
      L.groupTracks(w, r, [6, 7]);
      L.setInstrument(w, r, 8, 'drumRack');
      L.insertDevice(w, r, R0, 'reverb');
      L.insertDevice(w, r, R0, 'envFollower');
      L.setTrack(w, r, 9, { drums: { pads: [{ media: 'm-hat', name: 'Hat' }] }, instrumentKind: 'drums' });
    }
    return pack({ room: M.roomOf(w, r), items: [], links: [], comments: [] }, {});
  } finally {
    Math.random = real.random;
    Date.now = real.now;
  }
}

const TRACKS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
const KINDS = [null, 'synth', 'sampler', 'drums', 'instrumentRack', 'drumRack', 'wavetable', 'drift', 'fm', 'analog', 'granulator', 'looplet', 'collision', 'nope'];
const PRESETS = [
  ...P.FACTORY.slice(0, 2), P.FACTORY_KIT, P.FACTORY_DRUM_SYNTH_KIT, ...P.FACTORY_WAVETABLE.slice(0, 1), ...P.FACTORY_GRANULATOR.slice(0, 1),
  ...P.FACTORY_COLLISION?.slice(0, 1) ?? [], ...P.FACTORY_FX.slice(0, 2), ...P.FACTORY_DEVICES.filter((p, i) => i % 40 === 0), ...P.FACTORY_SPLIT_RACKS.slice(0, 1),
  { kind: 'granulator', name: 'Mine', settings: { media: 'm-grain', name: 'Grain', position: 0.3 } },
  { kind: 'instrumentRack', name: 'IR', settings: { name: 'Keys', chains: [{ name: 'A', devices: [{ id: 'synth', kind: 'synth', on: true, cutoff: 900 }] }] } },
  { kind: 'midiRack', name: 'MR', settings: { name: 'Arps', chains: [{ name: 'A', devices: [{ id: 'midiArp', kind: 'midiArp', on: true }] }] } },
].filter(Boolean);
const CARD = [
  () => ({ instrument: L.synthOf(null) }), () => ({ instrument: null }), (R) => ({ instrument: { cutoff: R.int(9000) } }),
  () => ({ sampler: { gain: -3, amp: { attack: 5 } } }), (R) => ({ sampler: { media: `m-${R.int(3)}`, name: 'S', start: 0, end: 1, loopStart: 0, loopEnd: 1 } }),
  () => ({ wavetable: { osc: [{ position: 0.4 }] } }), (R) => ({ drift: { cutoff: R.int(5000) } }), () => ({ fm: { algorithm: 3 } }),
  (R) => ({ drums: { pads: [{ media: `m-${R.int(4)}`, name: 'P' }, null, { media: 'm-x', gain: -6 }] } }), () => ({ instrumentKind: 'sampler' }),
  () => ({ instrument: L.synthOf(null), instrumentKind: 'fm' }), () => ({ instrumentKind: 'drums', instrument: { cutoff: 300 } }),
  () => ({ granulator: { position: 0.7, amp: { attack: 40 } } }), () => ({ collision: { a: { decay: 0.3 } } }),
];

// A random command on the song as the JS reads it.
function randomCommand(R, w, r) {
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  const tracks = L.tracksOf(w, r).map((t) => t.lane);
  const owners = [...tracks, R0, MASTER];
  const n = R.int(13);
  const lane = n <= 5 ? pick(TRACKS) : pick(owners);
  const t = L.ownerOf(w, r, lane);
  const devs = t ? L.flatDevices(t.devices) : [];
  const mods = devs.filter((d) => S4.isModulator(d.kind));
  const mod = R() < 0.85 ? pick(mods) : pick(devs);
  const C = [
    () => ({ cmd: 'setInstrument', lane, kind: pick(KINDS) }),
    () => ({ cmd: 'setInstrument', lane, kind: pick(KINDS) }),
    () => ({ cmd: 'setTrackInstrument', lane, changes: pick(CARD)(R) }),
    () => ({ cmd: 'setTrackInstrument', lane, changes: pick(CARD)(R) }),
    () => ({ cmd: 'setPad', lane, pad: R() < 0.9 ? R.int(16) : 17, changes: pick([{ media: `m-${R.int(4)}`, name: 'Hit' }, { gain: -6 }, { amp: { decay: 300 } }, { choke: 2 }, { media: null, name: '' }]) }),
    () => ({ cmd: 'slicesToDrumRack', lane }),
    () => ({ cmd: 'addMidiFx', lane, key: pick(['midiArp', 'midiChord', 'midiScale', 'eq']), ...(R() < 0.5 ? { index: R.int(4) } : {}) }),
    () => ({ cmd: 'applyPreset', lane, preset: (({ kind, settings }) => ({ kind, settings }))(pick(PRESETS)) }),
    () => ({ cmd: 'applyPreset', lane: pick(tracks), preset: (({ kind, settings }) => ({ kind, settings }))(pick(PRESETS)) }),
    () => ({ cmd: 'addModMap', lane, id: mod?.id ?? 'lfo' }),
    () => {
      const q = R() < 0.9 && mod ? pick(modTargets(t, mod)) : null;
      const index = R.int(Math.max(1, mod?.maps?.length ?? 1) + (R() < 0.1 ? 1 : 0));
      return { cmd: 'setModMap', lane, id: mod?.id ?? 'lfo', index, ...(R() < 0.5 ? { device: q?.device ?? 'eq', field: q?.field ?? 'nope' } : { [pick(['min', 'max'])]: R.range(-10, 10) }) };
    },
    () => ({ cmd: 'removeModMap', lane, id: mod?.id ?? 'lfo', index: R.int(3) }),
    () => ({ cmd: 'insertTrack', lane: R.int(tracks.length + 1), midi: R() < 0.8 }),
  ];
  return JSON.parse(JSON.stringify(C[n]()));
}

// The modulator Map list's edits as the card made them (devices4.js mapLister).
function modTargets(t, x) {
  const targets = [];
  for (const d of L.flatDevices(t?.devices || [])) {
    if (d.id === x.id || L.isRackKind(d.kind) || d.kind === 'plugin') continue;
    for (const p of L.kindParams(d.kind)) targets.push({ device: d.id, field: p.field, p });
  }
  return targets;
}
function jsModMap(w, r, c) {
  const t = L.ownerOf(w, r, c.lane);
  const x = t && L.findDevice(t.devices, c.id);
  if (!x || !S4.isModulator(x.kind)) return null;
  const targets = modTargets(t, x);
  const set = (maps) => L.setDevice(w, r, c.lane, c.id, { maps });
  const i = c.index;
  if (c.cmd === 'addModMap') {
    if (!targets.length || x.maps.length >= L.MOD_MAPS) return null;
    const free = targets.find((q) => !x.maps.some((m) => m.device === q.device && m.field === q.field)) || targets[0];
    return set([...x.maps, { device: free.device, field: free.field, min: free.p.min, max: free.p.max }]);
  }
  if (!Number.isInteger(i) || i < 0 || i >= x.maps.length) return null;
  if (c.cmd === 'removeModMap') return set(x.maps.filter((_, j) => j !== i));
  if ('device' in c || 'field' in c) {
    const q = targets.find((y) => y.device === c.device && y.field === c.field);
    return q ? set(x.maps.map((y, j) => (j === i ? { device: q.device, field: q.field, min: q.p.min, max: q.p.max } : y))) : null;
  }
  const k = 'min' in c ? 'min' : 'max';
  return set(x.maps.map((y, j) => (j === i ? { ...y, [k]: c[k] } : y)));
}

function jsExec(w, r, c) {
  const { lane } = c;
  switch (c.cmd) {
    case 'setInstrument': return L.setInstrument(w, r, lane, c.kind);
    case 'setTrackInstrument': return L.setTrack(w, r, lane, c.changes);
    case 'setPad': return L.setPad(w, r, lane, c.pad, c.changes);
    case 'slicesToDrumRack': return L.slicesToDrumRack(w, r, lane);
    case 'addMidiFx': return L.addMidiFx(w, r, lane, c.key, c.index);
    case 'applyPreset': return P.applyPreset(w, r, lane, c.preset);
    case 'insertTrack': return L.insertTrack(w, r, lane, { midi: c.midi });
    default: return jsModMap(w, r, c);
  }
}

// What a JS edit does that Rust doesn't, on purpose: an instrument edit on a return or the
// master (the JS writes a track's instrument fields into a return's setReturn; Rust refuses).
const skip = (c) => !L.isTrackLane(c.lane) && ['setInstrument', 'setTrackInstrument', 'setPad', 'slicesToDrumRack'].includes(c.cmd)
  || (c.cmd === 'applyPreset' && c.lane === MASTER && L.INSTRUMENT_KINDS.includes(c.preset.kind));

function runSequence(name, text, seed, steps) {
  const R = rng(seed);
  const { w, roomId: r } = jsOpen(text);
  const rs = lib.open(text, NOW, 1, 0);
  same(snap(w), rs.snapshot(), `${name} opened`);
  const undos = [], redos = [];
  const restore = (t) => { const s = JSON.parse(t); w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments; };
  const counts = {};
  try {
    for (let i = 0; i < steps; i++) {
      const now = NOW + i * 1000;
      Date.now = () => now;
      const roll = R();
      let what;
      if (roll < 0.1) {
        what = 'undo';
        const s = undos.pop();
        if (s) { redos.push(snap(w)); restore(s); }
        assert.equal(rs.undo() !== null, !!s, `${name} #${i}: undo agrees`);
      } else if (roll < 0.16) {
        what = 'redo';
        const s = redos.pop();
        if (s) { undos.push(snap(w)); restore(s); }
        assert.equal(rs.redo() !== null, !!s, `${name} #${i}: redo agrees`);
      } else {
        const c = randomCommand(R, w, r);
        if (skip(c)) continue;
        c.now = now;
        what = JSON.stringify(c);
        const before = snap(w);
        let threw = false;
        try { jsExec(w, r, c); } catch { threw = true; restore(before); }
        let out;
        try { out = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        if (threw) assert.equal(out?.value ?? out, null, `${name} #${i}: JS threw, Rust changes nothing (${what})`);
        if (snap(w) !== before) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; counts[c.cmd] = (counts[c.cmd] || 0) + 1; }
      }
      same(snap(w), rs.snapshot(), `${name} #${i} after ${what}`);
      assert.deepEqual(rs.history(), { undo: undos.length, redo: redos.length }, `${name} #${i}: history after ${what}`);
    }
    const start = undos.length ? undos[0] : snap(w);
    while (rs.undo() !== null) { /* back */ }
    while (undos.length) { redos.push(snap(w)); restore(undos.pop()); }
    same(start, rs.snapshot(), `${name}: all undone`);
    while (rs.redo() !== null) { /* forward */ }
    while (redos.length) { undos.push(snap(w)); restore(redos.pop()); }
    same(snap(w), rs.snapshot(), `${name}: all redone`);
  } finally {
    Date.now = real.now;
    rs.close();
  }
  return counts;
}

check('instrument commands: Rust against lite.js and presets.js, random sequences with undo and redo', () => {
  const total = {};
  for (let run = 0; run < RUNS; run++) {
    for (const variant of [0, 1, 2]) {
      const text = startSong(variant);
      for (let k = 0; k < 2; k++) {
        const seed = 100 * run + 10 * variant + k + 1;
        const counts = runSequence(`song ${variant} seed ${seed}`, text, seed, 120);
        for (const [c, n] of Object.entries(counts)) total[c] = (total[c] || 0) + n;
      }
    }
  }
  console.log(`  edits made (and compared): ${Object.entries(total).map(([c, n]) => `${c} ${n}`).join(', ')}`);
  for (const c of ['setInstrument', 'setTrackInstrument', 'setPad', 'slicesToDrumRack', 'addMidiFx', 'applyPreset', 'addModMap', 'setModMap', 'removeModMap', 'insertTrack']) assert.ok(total[c] > 0, `${c} was exercised`);
});

check('a modulator\'s targets: Rust answers what the Map list offers', () => {
  const { w, roomId: r } = jsOpen(startSong(0));
  for (const lane of [0, 1]) {
    const t = L.ownerOf(w, r, lane);
    for (const x of L.flatDevices(t.devices).filter((d) => S4.isModulator(d.kind))) {
      const want = modTargets(t, x).map((q) => ({ device: q.device, field: q.field, min: q.p.min, max: q.p.max }));
      assert.deepEqual(lib.deviceQuery({ what: 'modTargets', devices: t.devices, id: x.id }), want, `lane ${lane} ${x.id}`);
    }
  }
});

check('Insert MIDI track is one Rust step: the track and its synth', () => {
  const text = startSong(0);
  const { w, roomId: r } = jsOpen(text);
  const rs = lib.open(text, NOW, 1, 0);
  try {
    Date.now = () => NOW;
    L.insertTrack(w, r, 2, { midi: true });
    const out = rs.apply({ cmd: 'insertTrack', lane: 2, midi: true, now: NOW });
    assert.equal(out.value, 2);
    same(snap(w), rs.snapshot(), 'after Insert MIDI track');
    assert.deepEqual(rs.history(), { undo: 1, redo: 0 });
    assert.equal(rs.undo(), 'Insert track');
    same(snap(jsOpen(text).w), rs.snapshot(), 'undone');
  } finally {
    Date.now = real.now;
    rs.close();
  }
});
