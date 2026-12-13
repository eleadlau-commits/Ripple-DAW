// The device commands in Rust (engine/crates/ripple-song/src/devices) against the core/lite.js
// functions they stand in for, which stay only as this test's oracle: random sequences of device
// edits (on tracks, instrument tracks, groups, returns and the master: devices added, taken out,
// moved, copied, grouped, set; racks' chains, zones, splits, macros and their mappings,
// variations; Drum Rack pads and returns; plug-in slots and chain plug-ins; instruments in
// chains), with undo and redo, must leave both songs byte-identical after every step.
// docs/song.md "Devices". Needs scripts/build-web.sh first (CI builds it).
import { readFileSync, existsSync } from 'node:fs';
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';
import { unpack, pack } from '../bundle.js';
import { tidyBundle } from '../tidy.js';
import { loadSong } from '../song-wasm.js';
import { deviceSchema, deviceHook } from '../song-devices.js';
import { rng, richSong } from './random-song.js';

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
const PLUG = { path: 'C:/VST3/Ducker.vst3', cid: '0123456789abcdef0123456789abcdef', name: 'Ducker' };

// A song with something of everything a device edit meets: plain tracks (one never edited), an
// instrument track with MIDI effects, an Instrument Rack, a Drum Rack with pads and a return, an
// Audio Effect Rack with macros mapped, a group, plug-ins in slots, sidechains, automation on
// devices, the returns and the master as saved (and not). Variant 3 is a fuzzed rich song.
function startSong(variant) {
  Math.random = rng(7 + variant);
  Date.now = () => NOW;
  try {
    const w = M.emptyWorld();
    const r = M.makeRoom(w, { title: 'Devices' }, NOW).id;
    if (variant === 3) {
      const x = richSong(variant + 40, 150);
      return pack({ room: M.roomOf(x.world, x.roomId), items: M.itemsIn(x.world, x.roomId), links: [], comments: [] }, x.files);
    }
    if (variant === 0) return pack({ room: M.roomOf(w, r), items: [], links: [], comments: [] }, {});
    L.insertDevice(w, r, 0, 'reverb');
    L.insertDevice(w, r, 0, 'autoPan');
    const rack = L.insertDevice(w, r, 0, 'rack').id;
    L.insertDevice(w, r, 0, 'saturator', { into: { rack, chain: 0 } });
    L.mapMacro(w, r, 0, rack, 0, 'saturator', 'drive');
    L.setInstrument(w, r, 1, 'synth');
    L.insertDevice(w, r, 1, 'midiArp');
    L.insertDevice(w, r, 1, 'midiChord');
    L.setInstrument(w, r, 2, 'instrumentRack');
    const ir = L.topInstrument(L.ownerOf(w, r, 2).devices).id;
    L.addRackChain(w, r, 2, ir);
    L.insertDevice(w, r, 2, 'sampler', { into: { rack: ir, chain: 1 } });
    L.setRackChain(w, r, 2, ir, 0, { key: { lo: 0, hi: 59 } });
    L.setInstrument(w, r, 3, 'synth');
    L.insertDevice(w, r, 3, 'drumRack');
    const dr = L.topInstrument(L.ownerOf(w, r, 3).devices).id;
    L.setDrumPad(w, r, 3, dr, 36, { media: 'm-kick', name: 'Kick' });
    L.setDrumPad(w, r, 3, dr, 38, { media: 'm-snare', name: 'Snare' });
    L.addDrumReturn(w, r, 3, dr);
    L.setPlugin(w, r, 4, 0, PLUG);
    L.setDevice(w, r, 4, 'comp', { sidechain: { from: [0], pre: true } });
    L.setAutomation(w, r, 4, 'dev:comp:threshold', [[0, -20], [2, -10]]);
    L.groupTracks(w, r, [5, 6]);
    if (variant === 2) {
      L.insertDevice(w, r, R0, 'eq8');
      L.insertDevice(w, r, MASTER, 'saturator');
    }
    return pack({ room: M.roomOf(w, r), items: [], links: [], comments: [] }, {});
  } finally {
    Math.random = real.random;
    Date.now = real.now;
  }
}

const LANES = [0, 1, 2, 3, 4, 5, 6, 7, 9, R0, R0 + 1, MASTER];
const SETTINGS = {
  eq: () => ({ mid: 3, midFreq: 900 }), comp: () => ({ threshold: -30, ratio: 5 }), reverb: () => ({ size: 0.9 }), saturator: () => ({ drive: 9 }),
  autoPan: () => ({ amount: 0.9, shape: 'square' }), delay: () => ({ beats: 0.75 }), utility: () => ({ width: 1.5 }), clipper: () => ({ drive: 50 }),
};

// A random device command on the song as the JS reads it.
function randomCommand(R, w, r) {
  const pick = (a) => (a.length ? a[R.int(a.length)] : undefined);
  // Most rack edits go to a track that has a rack of the kind they're for (a Drum Rack's to one).
  const n = R.int(35); // which of C below
  const want = n >= 15 && n <= 18 ? (d) => d.kind === 'drumRack' : n >= 11 && n <= 30 ? (d) => L.isRackKind(d.kind) : n === 31 ? (d) => L.isInstrumentKind(d.kind) : null;
  const has = (l) => L.flatDevices(L.ownerOf(w, r, l)?.devices || []).some(want);
  const good = want && R() < 0.85 ? LANES.filter(has) : [];
  const lane = pick(good.length ? good : LANES);
  const t = L.ownerOf(w, r, lane);
  const devs = t ? L.flatDevices(t.devices) : [];
  const all = t ? [...devs, ...L.allPlugins(t.devices)] : [];
  const racks = devs.filter((d) => L.isRackKind(d.kind));
  const rack = (want && R() < 0.85 ? pick(devs.filter(want)) : null) || pick(racks);
  const id = (want && R() < 0.85 ? pick(devs.filter(want)) : null)?.id ?? pick(all)?.id ?? 'nope';
  const kinds = ['eq', 'comp', 'reverb', 'saturator', 'autoPan', 'delay', 'utility', 'clipper', 'rack', 'midiArp', 'midiScale', 'synth', 'sampler', 'drumSampler', 'instrumentRack', 'drumRack', 'midiRack', 'wavetable'];
  const kind = pick(kinds);
  const into = rack ? { rack: rack.id, chain: R.int(L.subChains(rack).length + 1) } : undefined;
  const m = R.int(rack ? 10 : 2);
  const inside = rack ? L.flatDevices(L.subChains(rack).flatMap((c) => c.devices)) : [];
  const target = pick(inside);
  const field = target ? pick(L.kindParams(target.kind).map((p) => p.field)) : 'drive';
  const mapped = R() < 0.7 ? pick(rack?.macros?.[m]?.maps || []) : null; // one to change or take off
  const C = [
    () => ({ cmd: 'insertDevice', lane, kind, ...(R() < 0.5 ? { index: R.int(6) } : {}), ...(R() < 0.3 ? { settings: SETTINGS[kind]?.() } : {}) }),
    () => ({ cmd: 'insertDevice', lane, kind, into }),
    () => ({ cmd: 'insertDevice', lane, kind: 'rack', settings: { name: 'Preset', chains: [{ name: 'A', devices: [{ id: 'eq', kind: 'eq', on: true, mid: 4 }] }], macros: [{ name: 'Tone', value: 0.3, maps: [{ device: 'eq', field: 'mid', min: -5, max: 5 }] }] } }),
    () => ({ cmd: 'deleteDevice', lane, id }),
    () => ({ cmd: 'removeDevice', lane, id: pick(['eq', 'comp', id]) }),
    () => ({ cmd: 'setDevice', lane, id, changes: pick([{ on: R() < 0.5 }, { mid: R.range(-30, 30) }, { threshold: R.range(-70, 5) }, { size: R.range(0, 1) }, { drive: R.int(40) }, { amount: R.range(0, 1.2) }, { name: `R${R.int(9)}` }, { roundRobin: R() < 0.5 }, { selector: R.int(140) }, { sidechain: { from: [R.int(8)].filter((x) => x === lane || L.routeReach(L.tracksOf(w, r)).fits(lane, 'sidechain', x)), pre: R() < 0.5 } }]) }),
    () => ({ cmd: 'setDevice', lane, id, changes: { ...(SETTINGS[pick(all)?.kind]?.() || { on: false }) } }),
    () => ({ cmd: 'duplicateDevice', lane, id }),
    () => ({ cmd: 'placeDevice', lane, id, index: R.int(6), ...(R() < 0.4 && into ? { into } : {}) }),
    () => ({ cmd: 'moveDevice', lane, id: pick(['eq', 'comp', id]), index: R.int(5) }),
    () => ({ cmd: 'groupDevices', lane, ids: (t?.devices || []).filter(() => R() < 0.5).map((d) => d.id) }),
    () => ({ cmd: 'addRackChain', lane, rack: rack?.id, ...(R() < 0.3 ? { chain: { name: 'Mine', volume: 0.5 } } : {}) }),
    () => ({ cmd: 'setRackChain', lane, rack: rack?.id, index: R.int(3), changes: pick([{ volume: R.range(0, 5) }, { pan: -1 }, { mute: true }, { key: { lo: 40, hi: 30 } }, { vel: { lo: 10, hi: 100, fadeLo: 50 } }, { name: 'Hi' }, { choke: 3 }, { note: 40 }, { sends: [0.5, 2] }]) }),
    () => ({ cmd: 'removeRackChain', lane, rack: rack?.id, index: R.int(3) }),
    () => ({ cmd: 'setRackSplit', lane, rack: rack?.id, split: pick([{ kind: 'bands', bands: 3 }, { kind: 'midSide' }, null, { crossovers: [100, 90, 5000] }]) }),
    () => ({ cmd: 'setDrumPad', lane, rack: rack?.id, note: 36 + R.int(6), changes: pick([{ media: `m-${R.int(4)}`, name: 'Hit' }, { gain: -6 }, { amp: { decay: 300 } }, {}]) }),
    () => ({ cmd: 'addDrumReturn', lane, rack: rack?.id }),
    () => ({ cmd: 'setDrumReturn', lane, rack: rack?.id, index: R.int(2), changes: { volume: 0.5, name: 'Verb' } }),
    () => ({ cmd: 'removeDrumReturn', lane, rack: rack?.id, index: R.int(2) }),
    () => ({ cmd: 'setChainPlugin', lane, rack: rack?.id, index: R.int(2), plugin: R() < 0.7 ? PLUG : null }),
    () => ({ cmd: 'setChainPluginState', lane, rack: rack?.id, index: R.int(2), state: `S${R.int(3)}` }),
    () => ({ cmd: 'setMacro', lane, rack: rack?.id, macro: m, changes: pick([{ value: R.range(0, 1) }, { name: 'Big' }]) }),
    () => ({ cmd: 'mapMacro', lane, rack: rack?.id, macro: m, device: target?.id ?? rack?.id, field: target ? field : `macro${R.int(4)}`, ...(R() < 0.3 ? { range: { min: 0.1 } } : {}) }),
    () => ({ cmd: 'unmapMacro', lane, rack: rack?.id, macro: m, device: mapped?.device ?? target?.id, field: mapped?.field ?? field }),
    () => ({ cmd: 'setMacroMap', lane, rack: rack?.id, macro: m, device: mapped?.device ?? target?.id, field: mapped?.field ?? field, changes: pick([{ curve: 0.5 }, { shape: 's', min: 2 }, { curve: 0 }]) }),
    () => ({ cmd: 'setMacroCount', lane, rack: rack?.id, count: R.int(40) }),
    () => ({ cmd: 'moveMacro', lane, rack: rack?.id, from: R.int(4), to: R.int(4) }),
    () => ({ cmd: 'storeVariation', lane, rack: rack?.id, ...(R() < 0.5 ? { name: 'V' } : {}) }),
    () => ({ cmd: 'recallVariation', lane, rack: rack?.id, index: R.int(2) }),
    () => ({ cmd: 'deleteVariation', lane, rack: rack?.id, index: R.int(2) }),
    () => ({ cmd: 'randomizeMacros', lane, rack: rack?.id, random: Array.from({ length: 32 }, () => R()) }),
    () => ({ cmd: 'setInstrumentDevice', lane, id, changes: pick([{ instrument: { cutoff: R.int(9000) } }, { sampler: { gain: -3 } }, { pad: { tune: 2, amp: { attack: 5 } } }, { wavetable: { osc: [{ position: 0.4 }] } }]) }),
    () => ({ cmd: 'setPlugin', lane, slot: R.int(4), plugin: R() < 0.6 ? { ...PLUG, ...(R() < 0.3 ? { path: 'C:/Other.vst3', cid: null } : {}) } : null }),
    () => ({ cmd: 'setPluginState', lane, slot: R.int(2), state: `P${R.int(3)}` }),
    () => ({ cmd: 'nameParam', lane, slot: 0, param: R.int(5), name: `Gain ${R.int(3)}`, ...(R() < 0.5 ? { value: R() } : {}) }),
  ];
  return JSON.parse(JSON.stringify(C[n]()));
}

function jsExec(w, r, c) {
  const { lane } = c;
  const rnd = () => { let i = 0; return () => c.random[i++]; };
  switch (c.cmd) {
    case 'insertDevice': return L.insertDevice(w, r, lane, c.kind, { index: c.index, into: c.into, settings: c.settings });
    case 'deleteDevice': return L.deleteDevice(w, r, lane, c.id);
    case 'removeDevice': return L.removeDevice(w, r, lane, c.id);
    case 'setDevice': return L.setDevice(w, r, lane, c.id, c.changes);
    case 'duplicateDevice': return L.duplicateDevice(w, r, lane, c.id);
    case 'placeDevice': return L.placeDevice(w, r, lane, c.id, c.index, c.into ?? null);
    case 'moveDevice': return L.moveDevice(w, r, lane, c.id, c.index);
    case 'groupDevices': return L.groupDevices(w, r, lane, c.ids);
    case 'addRackChain': return L.addRackChain(w, r, lane, c.rack, c.chain);
    case 'setRackChain': return L.setRackChain(w, r, lane, c.rack, c.index, c.changes);
    case 'removeRackChain': return L.removeRackChain(w, r, lane, c.rack, c.index);
    case 'setRackSplit': return L.setRackSplit(w, r, lane, c.rack, c.split);
    case 'setDrumPad': return L.setDrumPad(w, r, lane, c.rack, c.note, c.changes);
    case 'addDrumReturn': return L.addDrumReturn(w, r, lane, c.rack);
    case 'setDrumReturn': return L.setDrumReturn(w, r, lane, c.rack, c.index, c.changes);
    case 'removeDrumReturn': return L.removeDrumReturn(w, r, lane, c.rack, c.index);
    case 'setChainPlugin': return L.setChainPlugin(w, r, lane, c.rack, c.index, c.plugin);
    case 'setChainPluginState': return L.setChainPluginState(w, r, lane, c.rack, c.index, c.state);
    case 'setMacro': return L.setMacro(w, r, lane, c.rack, c.macro, c.changes);
    case 'mapMacro': return L.mapMacro(w, r, lane, c.rack, c.macro, c.device, c.field, c.range ?? null);
    case 'unmapMacro': return L.unmapMacro(w, r, lane, c.rack, c.macro, c.device, c.field);
    case 'setMacroMap': return L.setMacroMap(w, r, lane, c.rack, c.macro, c.device, c.field, c.changes);
    case 'setMacroCount': return L.setMacroCount(w, r, lane, c.rack, c.count);
    case 'moveMacro': return L.moveMacro(w, r, lane, c.rack, c.from, c.to);
    case 'storeVariation': return L.storeVariation(w, r, lane, c.rack, c.name);
    case 'recallVariation': return L.recallVariation(w, r, lane, c.rack, c.index);
    case 'deleteVariation': return L.deleteVariation(w, r, lane, c.rack, c.index);
    case 'randomizeMacros': return L.randomizeMacros(w, r, lane, c.rack, rnd());
    case 'setInstrumentDevice': return L.setInstrumentDevice(w, r, lane, c.id, c.changes);
    case 'setPlugin': return L.setPlugin(w, r, lane, c.slot, c.plugin);
    case 'setPluginState': return L.setPluginState(w, r, lane, c.slot, c.state);
    case 'nameParam': return L.nameParam(w, r, lane, c.slot, c.param, c.name, c.value);
    default: throw new Error(`no JS for ${c.cmd}`);
  }
}

// What a JS edit can't do the same: it throws where Rust refuses (a mapping of a rack that
// isn't one), or it edits the master's plug-ins (which it has none of).
const skip = (c) => c.lane === MASTER && ['setPlugin', 'setPluginState', 'nameParam'].includes(c.cmd);

function runSequence(name, text, seed, steps) {
  const R = rng(seed);
  const { w, roomId: r } = jsOpen(text);
  const rs = lib.open(text, NOW, 1, 0);
  same(snap(w), rs.snapshot(), `${name} opened`);
  const undos = [], redos = [];
  const restore = (t) => { const s = JSON.parse(t); w.rooms[0] = s.room; w.items = s.items; w.links = s.links; w.comments = s.comments; };
  const did = { cmd: 0, noop: 0, undo: 0, redo: 0 };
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
        if (s) { redos.push(snap(w)); restore(s); did.undo++; }
        assert.equal(rs.undo() !== null, !!s, `${name} #${i}: undo agrees`);
      } else if (roll < 0.16) {
        what = 'redo';
        const s = redos.pop();
        if (s) { undos.push(snap(w)); restore(s); did.redo++; }
        assert.equal(rs.redo() !== null, !!s, `${name} #${i}: redo agrees`);
      } else {
        const c = randomCommand(R, w, r);
        if (skip(c)) continue;
        c.now = now;
        what = JSON.stringify(c);
        const before = snap(w);
        if (process.env.DEV_DEBUG === `${seed}:${i}`) console.log("JS", JSON.stringify(w.rooms[0].tracks.find((t) => t.lane === c.lane)), '\nRUST', JSON.stringify(JSON.parse(rs.snapshot()).room.tracks.find((t) => t.lane === c.lane)?.devices));
        let threw = false;
        try { jsExec(w, r, c); } catch { threw = true; restore(before); }
        let out;
        try { out = rs.apply(c); } catch (e) { assert.ok(false, `${name} #${i}: Rust refused ${what}: ${e.message}`); }
        if (process.env.DEV_DEBUG === `${seed}:${i}`) console.log('JSAFTER', JSON.stringify(w.rooms[0].tracks.find((t) => t.lane === c.lane)), '\nRUSTAFTER', JSON.stringify(JSON.parse(rs.snapshot()).room.tracks.find((t) => t.lane === c.lane)));
        if (threw) assert.equal(out, null, `${name} #${i}: JS threw, Rust changes nothing (${what})`);
        if (snap(w) !== before) { undos.push(before); if (undos.length > 200) undos.shift(); redos.length = 0; did.cmd++; counts[c.cmd] = (counts[c.cmd] || 0) + 1; } else did.noop++;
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
  return { did, counts };
}

check('device commands: Rust against lite.js, random sequences with undo and redo', () => {
  const total = {};
  for (let run = 0; run < RUNS; run++) {
    for (const variant of [0, 1, 2, 3]) {
      const text = startSong(variant);
      for (let k = 0; k < 2; k++) {
        const seed = 100 * run + 10 * variant + k + 1;
        const { counts } = runSequence(`song ${variant} seed ${seed}`, text, seed, 120);
        for (const [c, n] of Object.entries(counts)) total[c] = (total[c] || 0) + n;
      }
    }
  }
  console.log(`  edits made (and compared): ${Object.entries(total).map(([c, n]) => `${c} ${n}`).join(', ')}`);
  for (const c of ['insertDevice', 'deleteDevice', 'setDevice', 'duplicateDevice', 'placeDevice', 'setRackChain', 'mapMacro', 'setDrumPad', 'setPlugin']) assert.ok(total[c] > 0, `${c} was exercised`);
});

check('device commands: refused where lite.js refuses', () => {
  const text = startSong(1);
  const rs = lib.open(text, NOW, 1, 0);
  try {
    assert.equal(rs.apply({ cmd: 'insertDevice', lane: 0, kind: 'midiArp' }), null, 'no MIDI effect on an audio track');
    assert.equal(rs.apply({ cmd: 'insertDevice', lane: 0, kind: 'nope' }), null, 'no such kind');
    assert.equal(rs.apply({ cmd: 'deleteDevice', lane: 1, id: 'synth' }), null, "an instrument track's instrument is swapped, not taken out");
    assert.equal(rs.apply({ cmd: 'setDevice', lane: 999, id: 'eq', changes: {} }), null, 'no such track');
    assert.deepEqual(rs.history(), { undo: 0, redo: 0 }, 'no step');
    const made = rs.apply({ cmd: 'insertDevice', lane: 0, kind: 'eq' });
    assert.equal(made.id, 'eq-2');
    assert.equal(rs.undo(), 'insertDevice');
  } finally {
    rs.close();
  }
});
