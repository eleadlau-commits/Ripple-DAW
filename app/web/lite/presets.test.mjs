// Presets in and out of JSON, made valid, and loaded onto tracks. node --test app/web/lite/presets.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import * as M from '../../../core/model.js';
import { makePreset, encodePreset, decodePreset, capture, applyPreset, FACTORY, FACTORY_KIT, mediaOf, KIND_NAMES } from './presets.js';
import { soundWav, SOUNDS, KIT_PADS, mediaId } from './kit.js';

const world = () => {
  const w = M.emptyWorld();
  M.makeRoom(w, { title: 'Song', id: 'r1' });
  return w;
};

test('a synth preset goes to JSON and back, values made valid', () => {
  const p = makePreset('synth', '  Big Bass ', { osc1: 'saw', cutoff: 99999, amp: { attack: -5 } });
  assert.equal(p.name, 'Big Bass');
  assert.equal(p.settings.cutoff, 20000, 'clamped');
  assert.equal(p.settings.amp.attack, 0.1);
  const back = decodePreset(encodePreset(p));
  assert.deepEqual(back, p);
  assert.equal(makePreset('synth', '', {}).name, 'Synth');
});

test('broken or foreign presets are refused with a reason', () => {
  assert.throws(() => decodePreset('{'), /damaged/);
  assert.throws(() => decodePreset('{"format":"x"}'), /Not a Ripple preset/);
  assert.throws(() => decodePreset({ format: 'ripple-preset', v: 99, kind: 'synth' }), /newer/);
  assert.throws(() => decodePreset({ format: 'ripple-preset', v: 1, kind: 'flanger' }), /no flanger/);
});

test('device presets keep their settings, switched on', () => {
  const p = decodePreset(JSON.stringify({ format: 'ripple-preset', v: 1, kind: 'reverb', name: 'Hall', settings: { size: 0.9, on: false } }));
  assert.equal(p.kind, 'reverb');
  assert.equal(p.settings.on, true);
  assert.equal(KIND_NAMES.reverb, 'Reverb');
});

test('a kit preset carries only the samples its pads play', () => {
  const pads = Array.from({ length: 16 }, (_, i) => (i === 0 ? { media: 'm-a', name: 'A' } : null));
  const p = makePreset('drums', 'Kit', { pads }, { 'm-a': { mime: 'audio/wav', data: 'AAAA' }, 'm-b': { mime: 'audio/wav', data: 'BBBB' } });
  assert.deepEqual(Object.keys(p.samples), ['m-a']);
  assert.deepEqual(mediaOf('drums', p.settings), ['m-a']);
  assert.deepEqual(decodePreset(encodePreset(p)).samples, p.samples);
});

test('applying a preset: an instrument becomes what the track plays; a device joins the chain', () => {
  const w = world();
  const bass = FACTORY.find((p) => p.name === 'Bass');
  applyPreset(w, 'r1', 2, bass);
  let t = L.tracksOf(w, 'r1')[2];
  assert.equal(t.instrumentKind, 'synth');
  assert.equal(t.instrument.cutoff, bass.settings.cutoff);
  assert.deepEqual(capture(t, 'synth', 'Again').settings, bass.settings, 'captured back the same');

  applyPreset(w, 'r1', 2, FACTORY_KIT);
  t = L.tracksOf(w, 'r1')[2];
  assert.equal(t.instrumentKind, 'drums');
  assert.equal(t.drums.pads[0].media, mediaId('kick'));
  assert.equal(t.drums.pads[6].choke, 1);

  const verb = makePreset('reverb', 'Hall', { size: 0.9 });
  applyPreset(w, 'r1', 0, verb);
  t = L.tracksOf(w, 'r1')[0];
  assert.ok(t.chain.includes('reverb'));
  assert.equal(t.reverb.on, true);
  assert.equal(t.reverb.size, verb.settings.size);
  assert.throws(() => capture(L.tracksOf(w, 'r1')[3], 'synth', 'x'), /no Synth/);
});

test('factory presets: the synth\'s four and more, and a kit of synthesized sounds', () => {
  for (const n of ['Bass', 'Pad', 'Lead', 'Pluck']) assert.ok(FACTORY.some((p) => p.name === n), n);
  for (const [, k] of KIT_PADS) assert.ok(SOUNDS[k], k);
  const wav = soundWav('kick');
  assert.equal(String.fromCharCode(...wav.slice(0, 4)), 'RIFF');
  assert.equal(new DataView(wav.buffer).getUint32(24, true), 48000);
  assert.deepEqual(soundWav('kick'), wav, 'the same bytes each time');
  const k = SOUNDS.kick();
  assert.ok(k.every((v) => Number.isFinite(v) && Math.abs(v) <= 0.91));
  assert.ok(Math.max(...k.map(Math.abs)) > 0.5);
});

test('round two factory presets: Drift, FM and the new effects load onto a track', async () => {
  const { FACTORY_DRIFT, FACTORY_FM, FACTORY_FX } = await import('./presets.js');
  const w = world();
  for (const p of [...FACTORY_DRIFT, ...FACTORY_FM]) {
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    const t = applyPreset(w, 'r1', 0, p);
    assert.equal(t.instrumentKind, p.kind, p.name);
    assert.deepEqual(t[p.kind], p.settings, p.name);
  }
  const kinds = new Set(FACTORY_FX.map((p) => p.kind));
  assert.deepEqual([...kinds], ['echo', 'drumBuss', 'roar', 'shifter', 'vocoder', 'hybrid'], 'every new effect has presets');
  for (const p of FACTORY_FX) {
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    // Each comes in as a new device of its kind (several of a kind side by side).
    const before = L.tracksOf(w, 'r1')[1].devices.length;
    const t = applyPreset(w, 'r1', 1, p);
    assert.equal(t.devices.length, before + 1, p.name);
    const d = t.devices.at(-1);
    assert.equal(d.kind, p.kind, p.name);
    // A Vocoder comes with a sidechain of its own, empty (presets carry no routes).
    const { id, kind, sidechain, ...settings } = d;
    assert.deepEqual(settings, p.settings, p.name);
    assert.deepEqual(sidechain, p.kind === 'vocoder' ? { from: [], pre: false } : undefined, p.name);
    assert.equal(d.on, true);
  }
  // And it can be captured again from that device.
  const t1 = L.tracksOf(w, 'r1')[1];
  const hyb = t1.devices.filter((d) => d.kind === 'hybrid');
  assert.equal(hyb.length, FACTORY_FX.filter((p) => p.kind === 'hybrid').length);
  const t = L.tracksOf(w, 'r1')[0];
  assert.deepEqual(capture(t, 'fm', 'Mine').settings, t.fm);
  assert.equal(KIND_NAMES.drift, 'Drift');
});

test('an Instrument Rack preset keeps its chains and samples, loads as what a track plays, and drops into a chain', () => {
  const w = world();
  M.updateRoom(w, 'r1', { tracks: [{ lane: 0, instrument: {} }, { lane: 1 }] });
  L.setInstrument(w, 'r1', 0, 'instrumentRack');
  const r = L.topInstrument(L.tracksOf(w, 'r1')[0].devices);
  L.addRackChain(w, 'r1', 0, r.id);
  L.insertDevice(w, 'r1', 0, 'sampler', { into: { rack: r.id, chain: 1 }, settings: { media: 'm-pno', name: 'Piano' } });
  L.setRackChain(w, 'r1', 0, r.id, 1, { key: { lo: 60, hi: 127 } });
  const t = L.tracksOf(w, 'r1')[0];
  const p = capture(t, 'instrumentRack', 'Split', { 'm-pno': { mime: 'audio/wav', data: 'AAAA' } }, r.id);
  assert.equal(p.settings.chains.length, 2);
  assert.deepEqual(mediaOf('instrumentRack', p.settings), ['m-pno']);
  assert.ok(decodePreset(encodePreset(p)).samples['m-pno'], 'the sample goes with it');
  // On an audio track: it becomes an instrument track playing the rack.
  applyPreset(w, 'r1', 1, decodePreset(encodePreset(p)));
  const u = L.tracksOf(w, 'r1')[1];
  const top = L.topInstrument(u.devices);
  assert.equal(top.kind, 'instrumentRack');
  assert.deepEqual(top.chains.map((c) => c.devices[0].kind), ['synth', 'sampler']);
  assert.equal(top.chains[1].key.lo, 60);
  assert.equal(KIND_NAMES.instrumentRack, 'Instrument Rack');
});

test('round three factory presets: each new effect has some, and each loads as a device of its own', async () => {
  const { FACTORY_FX3 } = await import('./presets.js');
  const kinds = [...new Set(FACTORY_FX3.map((p) => p.kind))];
  assert.deepEqual(kinds, ['beatRepeat', 'grainDelay', 'amp', 'cabinet', 'corpus', 'spectralResonator', 'spectralTime']);
  let w = null;
  for (const [i, p] of FACTORY_FX3.entries()) {
    // A fresh song every 16 (a track holds 32 devices).
    if (i % 16 === 0) w = world();
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    const before = L.tracksOf(w, 'r1')[1].devices.length;
    const t = applyPreset(w, 'r1', 1, p);
    assert.equal(t.devices.length, before + 1, p.name);
    const { id, kind, ...settings } = t.devices.at(-1);
    assert.equal(kind, p.kind, p.name);
    assert.deepEqual(settings, p.settings, p.name);
  }
  assert.equal(KIND_NAMES.spectralTime, 'Spectral Time');
});

test('round four factory presets: every new device and instrument has some, and each loads', async () => {
  const { FACTORY_FX4, FACTORY_ANALOG, FACTORY_ELECTRIC } = await import('./presets.js');
  const kinds = [...new Set(FACTORY_FX4.map((p) => p.kind))];
  for (const k of ['pedal', 'erosion', 'vinyl', 'resonators', 'spectrum', 'tuner', 'lfo', 'envFollower', 'shaper']) assert.ok(kinds.includes(k), k);
  let w = null;
  for (const [i, p] of FACTORY_FX4.entries()) {
    if (i % 16 === 0) w = world();
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    const t = applyPreset(w, 'r1', 1, p);
    const { id, kind, ...settings } = t.devices.at(-1);
    assert.equal(kind, p.kind, p.name);
    assert.deepEqual(settings, p.settings, p.name);
  }
  assert.ok(FACTORY_ANALOG.length >= 4 && FACTORY_ELECTRIC.length >= 4);
  for (const p of [...FACTORY_ANALOG, ...FACTORY_ELECTRIC]) {
    w = world();
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    const t = applyPreset(w, 'r1', 1, p);
    assert.equal(t.instrumentKind, p.kind, p.name);
    assert.deepEqual(t[p.kind], p.settings, p.name);
    assert.equal(L.topInstrument(t.devices).kind, p.kind);
  }
  assert.equal(KIND_NAMES.analog, 'Analog');
  assert.equal(KIND_NAMES.envFollower, 'Envelope Follower');
});

test('device modules\' factory presets (core/devices): each loads as a device of its own', async () => {
  const { FACTORY_DEVICES } = await import('./presets.js');
  assert.ok(FACTORY_DEVICES.some((p) => p.kind === 'autoPan'));
  let w = null;
  for (const [i, p] of FACTORY_DEVICES.entries()) {
    if (i % 16 === 0) w = world();
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    // A MIDI effect (the MIDI Shaper) goes on an instrument track.
    if (L.isMidiKind(p.kind) && !L.ownerOf(w, 'r1', 1)?.instrument) L.setInstrument(w, 'r1', 1, 'synth');
    const t = applyPreset(w, 'r1', 1, p);
    const { id, kind, ...settings } = t.devices.filter((d) => d.kind === p.kind).at(-1);
    assert.equal(kind, p.kind, p.name);
    assert.deepEqual(settings, p.settings, p.name);
  }
});

test('Drum Synth and Mallet presets load as the track\'s instrument; the Drum Synth Kit as a Drum Rack of them', async () => {
  const { FACTORY_DRUM_SYNTH, FACTORY_MALLET, FACTORY_DRUM_SYNTH_KIT } = await import('./presets.js');
  assert.ok(FACTORY_DRUM_SYNTH.length >= 14 && FACTORY_MALLET.length >= 6);
  for (const p of [...FACTORY_DRUM_SYNTH, ...FACTORY_MALLET]) {
    const w = world();
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    const t = applyPreset(w, 'r1', 1, p);
    assert.equal(t.instrumentKind, p.kind, p.name);
    assert.deepEqual(t[p.kind], p.settings, p.name);
    const top = L.topInstrument(t.devices);
    assert.equal(top.kind, p.kind);
    // Its parameters reach the device: automation and macros move them.
    assert.ok(L.kindParams(p.kind).length >= 9);
  }
  assert.equal(KIND_NAMES.drumSynth, 'Drum Synth');
  const w = world();
  assert.deepEqual(decodePreset(encodePreset(FACTORY_DRUM_SYNTH_KIT)), FACTORY_DRUM_SYNTH_KIT);
  const t = applyPreset(w, 'r1', 1, FACTORY_DRUM_SYNTH_KIT);
  const rack = L.topInstrument(t.devices);
  assert.equal(rack.kind, 'drumRack');
  assert.ok(rack.chains.length >= 10);
  for (const c of rack.chains) assert.equal(L.chainInstrument(c).kind, 'drumSynth', c.name);
  // Each pad plays its Drum Synth on its chain's lane, with its settings.
  const targets = L.instrumentTargets(t);
  const kick = targets.find((x) => x.lane === L.chainLane(1, 0));
  assert.equal(kick.kind, 'drumSynth');
  assert.equal(kick.settings.voice, 'kick');
  // And each pad's parameters have a holder in its chain's slot.
  const m = L.devicesMessage(t.devices, new L.DeviceSlots());
  assert.ok(m.units.some((u) => u.code === 120 && u.slot === L.DEVICE_SLOTS + 1));
});

test('Tension and the split racks: factory presets load as they were made', async () => {
  const { FACTORY_TENSION, FACTORY_SPLIT_RACKS } = await import('./presets.js');
  assert.ok(FACTORY_TENSION.length >= 8);
  for (const p of FACTORY_TENSION) {
    const w = world();
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    const t = applyPreset(w, 'r1', 1, p);
    assert.equal(t.instrumentKind, 'tension', p.name);
    assert.deepEqual(t.tension, p.settings, p.name);
    assert.equal(L.topInstrument(t.devices).kind, 'tension');
  }
  assert.equal(KIND_NAMES.tension, 'Tension');
  assert.ok(FACTORY_SPLIT_RACKS.length >= 4);
  for (const p of FACTORY_SPLIT_RACKS) {
    const w = world();
    assert.deepEqual(decodePreset(encodePreset(p)), p, p.name);
    assert.ok(p.settings.split, p.name);
    const t = applyPreset(w, 'r1', 1, p);
    const r = t.devices.at(-1);
    assert.equal(r.kind, 'rack');
    assert.deepEqual(r.split, p.settings.split, p.name);
    assert.equal(r.chains.length, L.splitBranches(r.split), p.name);
    assert.deepEqual(r.chains.map((c) => c.devices.map((d) => d.kind)), p.settings.chains.map((c) => c.devices.map((d) => d.kind)));
  }
});

test('built-in presets carry character tags for the browser\'s filters', async () => {
  const P = await import('./presets.js');
  const { TAG_GROUPS } = await import('./tags.js');
  const known = new Set(TAG_GROUPS.flatMap((g) => g.tags));
  const byName = (list, name) => P.presetCharacter(list.find((p) => p.name === name));
  assert.ok(byName(P.FACTORY, 'Bass').includes('bass'));
  assert.ok(byName(P.FACTORY, 'Sub Bass').includes('bass'));
  const pad = byName(P.FACTORY, 'Pad');
  assert.ok(pad.includes('pad') && pad.includes('evolving') && pad.includes('long'), pad.join());
  assert.ok(byName(P.FACTORY, 'Pluck').includes('pluck') && byName(P.FACTORY, 'Pluck').includes('short'));
  assert.ok(byName(P.FACTORY_FM, 'Bell').includes('metallic'));
  assert.ok(byName(P.FACTORY_DRIFT, 'Warm Pad').includes('warm'));
  assert.ok(byName(P.FACTORY_WAVETABLE, 'Supersaw').includes('wide'));
  assert.ok(byName(P.FACTORY_FX4, 'Fuzz Wall').includes('dirty'));
  assert.ok(byName(P.FACTORY_FX, 'Cathedral').includes('long'));
  assert.ok(!byName(P.FACTORY_FX, 'Dub Delay').includes('bass'), 'an effect has no sound type');
  assert.ok(P.presetCharacter(P.FACTORY_KIT).includes('drums'));
  // Every tag is one of the filters', and most instrument presets get at least one.
  let tagged = 0, all = 0;
  for (const list of Object.values(P.FACTORY_INSTRUMENTS)) for (const p of list) {
    const t = P.presetCharacter(p);
    for (const x of t) assert.ok(known.has(x), `${p.name}: ${x}`);
    all++;
    if (t.length) tagged++;
  }
  assert.ok(tagged / all > 0.6, `${tagged} of ${all} instrument presets tagged`);
});
