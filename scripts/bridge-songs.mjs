// The songs ripple-bridge's oracle test plays besides the demo and the templates
// (scripts/bridge-oracle.mjs): the templates with every instrument on their instrument tracks,
// and with effects, racks, macros, modulators, MIDI effects and grooves on their tracks,
// returns and master, made through the page's own commands (made each time: the templates'
// recordings make them too big to keep).
import { Song } from '../app/web/lite/song.js';
import { buildTemplate } from '../app/web/lite/templates/index.js';
const INSTRUMENTS = ['wavetable', 'drift', 'fm', 'analog', 'electric', 'mallet', 'tension', 'collision', 'bass', 'poli', 'meld'];
const EFFECTS = ['saturator', 'chorus', 'phaser', 'autoFilter', 'overdrive', 'eqThree', 'glue', 'redux', 'utility', 'amp', 'cabinet', 'eq8', 'multiband', 'echo', 'clipper', 'drumBuss'];

async function made(Engine, template, edit) {
  const song = new Song(new Engine());
  await song.open(buildTemplate(template, 1700000000000));
  await song.sync();
  const n = song.tracks().length;
  await edit(song, n);
  return song.save().text;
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
  return songs;
}
