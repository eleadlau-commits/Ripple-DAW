// The songs ripple-bridge's oracle test plays besides the demo and the templates
// (scripts/bridge-oracle.mjs): the templates with every instrument on their instrument tracks,
// and with effects, racks, macros, modulators, MIDI effects and grooves on their tracks,
// returns and master; and their recordings warped (every warp mode, Seg. BPM, transposition,
// warp markers, a tempo change, clip envelopes and a groove on warped clips), made through the
// page's own commands (made each time: the templates'
// recordings make them too big to keep).
import { Song } from '../app/web/lite/song.js';
import { buildTemplate } from '../app/web/lite/templates/index.js';
import * as L from '../core/lite.js';
import { readFileSync } from 'node:fs';

const DEMO = () => readFileSync(new URL('../core/samples/demo.briktion', import.meta.url), 'utf8');
const INSTRUMENTS = ['wavetable', 'drift', 'fm', 'analog', 'electric', 'mallet', 'tension', 'collision', 'bass', 'poli', 'meld'];
const EFFECTS = ['saturator', 'chorus', 'phaser', 'autoFilter', 'overdrive', 'eqThree', 'glue', 'redux', 'utility', 'amp', 'cabinet', 'eq8', 'multiband', 'echo', 'clipper', 'drumBuss'];

async function made(Engine, template, edit) {
  const song = new Song(new Engine());
  await song.open(template === 'demo' ? DEMO() : buildTemplate(template, 1700000000000));
  await song.sync();
  const n = song.tracks().length;
  await edit(song, n);
  return song.save().text;
}

const WARP_MODES = ['beats', 'tones', 'complex', 'repitch', 'complexpro', 'texture'];

// Every recording warped, one mode each (Seg. BPM, transposition, sound settings), with warp
// markers, clip envelopes and (`groove`) a groove on some, and (`tempo`) a tempo change.
async function warped(song, { offset = 0, tempo = false, groove = false } = {}) {
  const clips = song.audioClips();
  for (let i = 0; i < clips.length; i++) {
    const c = clips[i];
    const mode = WARP_MODES[(i + offset) % WARP_MODES.length];
    const changes = { on: true, mode, bpm: 96 + 9 * i };
    if (i % 3 === 1) Object.assign(changes, { transpose: -5 + i, envelope: 60, formants: 40 });
    if (mode === 'texture') Object.assign(changes, { grain: 25, flux: 30 });
    await run(song, { cmd: 'setWarp', id: c.id, changes });
    if (i % 2 === 0) {
      await run(song, { cmd: 'addWarpMarker', id: c.id, s: 0.5 });
      await run(song, { cmd: 'moveWarpMarker', id: c.id, i: 0, b: 1.25 });
    }
    if (i % 4 === 1) await run(song, { cmd: 'setClipEnvelope', id: c.id, key: 'gain', points: [[0, 1], [0.8, 0.2], [1.6, 0.9]] });
    if (i % 4 === 3) await run(song, { cmd: 'setClipEnvelope', id: c.id, key: 'pan', points: [[0.2, -0.8], [1.2, 0.6]] });
    if (groove && i % 3 === 0) await run(song, { cmd: 'setClipGroove', id: c.id, groove: 'swing16-62' });
  }
  if (tempo) await run(song, { cmd: 'addTempoPoint', b: 4, bpm: 140 });
}

// The demo with frozen tracks (made through setFrozen, as freeze.js leaves a song), and
// `tempo`: the song at another tempo than the renders were made at.
async function frozen(song, tempo) {
  await run(song, { cmd: 'setFrozen', lane: 1, frozen: { media: 'm-pad', at: 0, len: 4, warp: { bpm: 120 }, hits: [0, 1, 2.5] } });
  await run(song, { cmd: 'addReturn' });
  await run(song, { cmd: 'groupTracks', lanes: [2, 3] });
  const g = song.tracks().find((t) => t.group).lane;
  const member = L.groupMembers(song.tracks(), g)[0];
  await run(song, { cmd: 'setTrack', lane: member, changes: { sends: [0.7] } });
  await run(song, { cmd: 'setFrozen', lane: g, frozen: { media: 'm-bass', at: 0.5, len: 4, warp: { bpm: 120 }, hits: [0.5, 2] }, members: { [member]: { media: 'm-kick', at: 0, len: 4, warp: { bpm: 120 } } } });
  if (tempo) {
    await run(song, { cmd: 'setTempo', changes: { bpm: 100 } });
    await run(song, { cmd: 'setTrack', lane: 0, changes: { active: false } });
  }
}

const run = async (song, cmd) => { try { await song.command('edit', cmd); } catch { /* refused: as the page leaves it */ } };

// [[name, text]]; `Engine`: a recording engine (bridge-oracle.mjs Oracle).
export async function extraSongs(Engine) {
  const songs = [];
  for (let i = 0; i < INSTRUMENTS.length; i += 3) {
    const kinds = INSTRUMENTS.slice(i, i + 3);
    songs.push([`inst-${kinds.join('-')}`, await made(Engine, 'song', async (song, n) => {
      for (let l = 0; l < n; l++) await run(song, { cmd: 'setInstrument', lane: l, kind: kinds[l % kinds.length] });
    })]);
  }
  songs.push(['fx', await made(Engine, 'song', async (song, n) => {
    for (let l = 0; l < n; l++) {
      await run(song, { cmd: 'insertDevice', lane: l, kind: EFFECTS[l % EFFECTS.length] });
      await run(song, { cmd: 'insertDevice', lane: l, kind: EFFECTS[(l + 5) % EFFECTS.length] });
      await run(song, { cmd: 'setDevice', lane: l, id: EFFECTS[l % EFFECTS.length], changes: { on: true } });
      await run(song, { cmd: 'addMidiFx', lane: l, key: ['midiChord', 'midiArp', 'midiScale', 'midiVelocity'][l % 4] });
    }
    for (const lane of [4096, 4097, 65535]) await run(song, { cmd: 'insertDevice', lane, kind: 'saturator' });
    for (const c of song.midiClips()) await run(song, { cmd: 'setClipGroove', id: c.id, groove: 'swing16-62' });
  })]);
  songs.push(['racks', await made(Engine, 'beat', async (song, n) => {
    for (let l = 0; l < n; l++) {
      await run(song, { cmd: 'insertDevice', lane: l, kind: 'rack' });
      await run(song, { cmd: 'insertDevice', lane: l, kind: 'saturator', into: { rack: 'rack', chain: 0 } });
      await run(song, { cmd: 'insertDevice', lane: l, kind: 'chorus', into: { rack: 'rack', chain: 0 } });
      await run(song, { cmd: 'addRackChain', lane: l, rack: 'rack', chain: { name: 'B' } });
      await run(song, { cmd: 'insertDevice', lane: l, kind: 'reverb', into: { rack: 'rack', chain: 1 } });
      await run(song, { cmd: 'mapMacro', lane: l, rack: 'rack', macro: 0, device: 'saturator', field: 'drive' });
      await run(song, { cmd: 'setMacro', lane: l, rack: 'rack', macro: 0, changes: { value: 0.7 } });
      await run(song, { cmd: 'insertDevice', lane: l, kind: 'lfo' });
    }
  })]);
  // The demo's recordings warped (the templates have none).
  songs.push(['warp-modes', await made(Engine, 'demo', (song) => warped(song, { groove: true }))]);
  songs.push(['warp-tempo', await made(Engine, 'demo', (song) => warped(song, { offset: 1, tempo: true }))]);
  songs.push(['warp-more', await made(Engine, 'demo', (song) => warped(song, { offset: 3, groove: true, tempo: true }))]);
  // Frozen tracks (N7b): a track playing its recording (the demo's pad as its render, with its
  // hits), a frozen group whose track sends to a return (frozen with it for its sends), a
  // switched-off track; at the tempo they were rendered at, and under another (warped, Complex).
  songs.push(['frozen', await made(Engine, 'demo', (song) => frozen(song, false))]);
  songs.push(['frozen-tempo', await made(Engine, 'demo', (song) => frozen(song, true))]);
  // A comped take group: three takes, ranges of two of them in the main lane.
  songs.push(['comped', await made(Engine, 'demo', async (song) => {
    const takes = ['m-kick', 'm-bass', 'm-pad'].map((media, i) => ({ media, mime: 'audio/wav', seconds: 4, name: `Take ${i + 1}` }));
    await run(song, { cmd: 'addTakeGroup', lane: 4, at: 0.5, takes });
    const g = song.audioClips().find((c) => c.lane === 4);
    const item = song.world.items.find((i) => i.id === g.id);
    const [t1, t2] = item.takes.map((t) => t.id);
    await run(song, { cmd: 'compRange', group: item.takeGroup, take: t1, from: 1, to: 2 });
    await run(song, { cmd: 'compRange', group: item.takeGroup, take: t2, from: 2.5, to: 3.25 });
  })]);
  // Unlinked clip envelopes (N7c): the demo's recordings with volume and pan envelopes looping
  // on their own (one warped), and under a tempo change.
  for (const tempo of [false, true]) {
    songs.push([`clipenv-unlinked${tempo ? '-tempo' : ''}`, await made(Engine, 'demo', async (song) => {
      const clips = song.audioClips();
      for (let i = 0; i < clips.length; i++) {
        const c = clips[i];
        if (i === 1) await run(song, { cmd: 'setWarp', id: c.id, changes: { on: true, mode: 'complex', bpm: 110 } });
        await run(song, { cmd: 'setClipEnvelope', id: c.id, key: 'gain', points: [[0, 1], [0.4, 0.1], [0.9, 0.8]] });
        if (i % 2) await run(song, { cmd: 'setClipEnvelope', id: c.id, key: 'pan', points: [[0.1, -1], [0.7, 1, 0.5]] });
        await run(song, { cmd: 'setClipEnvLoop', id: c.id, beats: [1.5, 0.75, 2, 3][i % 4] });
      }
      if (tempo) await run(song, { cmd: 'addTempoPoint', b: 3, bpm: 150 });
    })]);
  }
  // MIDI clips' envelopes (N7c): device parameters (by instance, and under a device's old key),
  // the track's volume and pan, over the track's own automation; linked and unlinked; with a
  // tempo change.
  for (const tempo of [false, true]) {
    songs.push([`midi-envelopes${tempo ? '-tempo' : ''}`, await made(Engine, 'song', async (song, n) => {
      for (let l = 0; l < n; l++) await run(song, { cmd: 'insertDevice', lane: l, kind: 'saturator' });
      for (let l = 0; l < n; l++) await run(song, { cmd: 'setAutomation', lane: l, key: 'gain', points: [[0, 0.9], [3, 0.4]] });
      const clips = song.midiClips();
      for (let i = 0; i < clips.length; i++) {
        const c = clips[i];
        const sat = song.tracks()[c.lane]?.devices.find((d) => d.kind === 'saturator');
        if (sat) await run(song, { cmd: 'setClipEnvelope', id: c.id, key: `dev:${sat.id}:drive`, points: [[0, 0], [1, 30], [2.5, 6, -0.6]] });
        await run(song, { cmd: 'setClipEnvelope', id: c.id, key: i % 2 ? 'gain' : 'pan', points: [[0, i % 2 ? 0.2 : -0.7], [1.5, i % 2 ? 1.1 : 0.6]] });
        if (i % 3 === 2) await run(song, { cmd: 'setClipEnvelope', id: c.id, key: 'saturatorMix', points: [[0, 0.2], [2, 1]] });
        if (i % 2 === 0) await run(song, { cmd: 'setClipEnvLoop', id: c.id, beats: 1 + (i % 3) });
      }
      if (tempo) await run(song, { cmd: 'addTempoPoint', b: 2, bpm: 90 });
    })]);
  }
  // Per-note expression (MPE, N7c): bends, slides and pressure on notes, steady and under a
  // tempo change.
  for (const tempo of [false, true]) {
    songs.push([`mpe${tempo ? '-tempo' : ''}`, await made(Engine, 'song', async (song) => {
      for (const c of song.midiClips()) {
        const notes = c.notes.slice(0, 12).map((x, k) => ({
          ...x,
          ...(k % 3 === 0 ? { bend: [[0, 0], [Math.min(x.d, 0.5), 2], [x.d, -1]] } : {}),
          ...(k % 3 === 1 ? { slide: [[0, 0.2], [x.d * 0.8, 0.9]] } : {}),
          ...(k % 2 === 0 ? { pressure: [[0, 0.1], [x.d / 2, 1]] } : {}),
        }));
        const raw = song.world.rooms.find((r) => r.id === song.roomId).midi.find((m) => m.id === c.id);
        await run(song, { cmd: 'updateMidi', id: c.id, changes: { notes: [...notes, ...raw.notes.slice(12)] } });
      }
      if (tempo) await run(song, { cmd: 'addTempoPoint', b: 2, bpm: 140 });
    })]);
  }
  // Pd patches (N7c): Patch Effects, a Patch MIDI Effect and Patch Instruments (on a track
  // and as a rack chain's instrument), one carrying an abstraction, on tracks and a return.
  songs.push(['pd', await made(Engine, 'song', async (song, n) => {
    for (let l = 0; l < n; l++) {
      const t = song.tracks()[l];
      if (t.instrument && l % 2 === 0) await run(song, { cmd: 'setInstrument', lane: l, kind: 'pdInstrument' });
      if (t.instrument) await run(song, { cmd: 'insertDevice', lane: l, kind: 'pdMidi' });
      await run(song, { cmd: 'insertDevice', lane: l, kind: 'pdEffect' });
    }
    const eff = song.tracks().find((t) => t.devices.some((d) => d.kind === 'pdEffect'));
    const d = eff?.devices.find((x) => x.kind === 'pdEffect');
    if (d) await run(song, { cmd: 'setDevice', lane: eff.lane, id: d.id, changes: { patch: { ...d.patch, files: { 'unused.pd': '#N canvas 0 50 200 200 12;\n' } }, p1: 0.3 } });
    await run(song, { cmd: 'insertDevice', lane: 4096, kind: 'pdEffect' });
    const inst = song.tracks().find((t) => t.instrument && !t.devices.some((x) => x.kind === 'pdInstrument'));
    if (inst) {
      await run(song, { cmd: 'setInstrument', lane: inst.lane, kind: 'instrumentRack' });
      const rack = song.tracks()[inst.lane].devices.find((x) => x.kind === 'instrumentRack');
      if (rack) await run(song, { cmd: 'insertDevice', lane: inst.lane, kind: 'pdInstrument', into: { rack: rack.id, chain: 0 } });
    }
  })]);
  // A VST3 instrument as a rack chain's (N7c), with plug-in parameter envelopes on the track
  // and in a MIDI clip (a plug-in that isn't on this machine: both sides send the same).
  songs.push(['chain-plugin', await made(Engine, 'song', async (song) => {
    const t = song.tracks().find((x) => x.instrument);
    if (!t) return;
    await run(song, { cmd: 'setInstrument', lane: t.lane, kind: 'instrumentRack' });
    const rack = song.tracks()[t.lane].devices.find((x) => x.kind === 'instrumentRack');
    if (rack) {
      await run(song, { cmd: 'addRackChain', lane: t.lane, rack: rack.id });
      await run(song, { cmd: 'setChainPlugin', lane: t.lane, rack: rack.id, index: 1, plugin: { path: 'C:/Nowhere/None.vst3', cid: '0123456789abcdef0123456789abcdef', name: 'None' } });
    }
    await run(song, { cmd: 'setPlugin', lane: t.lane, slot: 0, plugin: { path: 'C:/Nowhere/Fx.vst3', name: 'Fx' } });
    await run(song, { cmd: 'setAutomation', lane: t.lane, key: 'plug:0:3', points: [[0, 0.2], [2, 0.9]] });
    const c = song.midiClips().find((x) => x.lane === t.lane);
    if (c) await run(song, { cmd: 'setClipEnvelope', id: c.id, key: 'plug:0:4', points: [[0, 1], [1, 0]] });
  })]);
  return songs;
}
