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
  return songs;
}
