// node --test app/web/lite/songcopy.test.mjs
// M29 integration: what Rust's commands change under the tracks, returns and master reaches the
// page's copy as new objects (songstore.js), because lite.js keeps its readings of them by the
// objects (tracksOf). After each track, device and automation command, and each undo and redo,
// the tracks the page reads are the tracks a fresh copy of the song reads.
import test from 'node:test';
import assert from 'node:assert/strict';
import * as L from '../../../core/lite.js';
import { Song } from './song.js';

const quiet = () => new Proxy({ native: false, timing: undefined, pluginAutomation: undefined }, { get: (t, k) => (k in t ? t[k] : () => undefined) });

function same(song, what) {
  const fresh = JSON.parse(JSON.stringify(song.world));
  assert.equal(JSON.stringify(song.tracks()), JSON.stringify(L.tracksOf(fresh, song.roomId)), `${what}: tracks`);
  assert.equal(JSON.stringify(song.returns()), JSON.stringify(L.returnsOf(fresh.rooms[0])), `${what}: returns`);
  // (The MIDI clips' views are kept by the clips too: a clip renumbered is a new object.)
  assert.equal(JSON.stringify(song.midiClips()), JSON.stringify(L.midiViewsOf(fresh, song.roomId, song.tempo())), `${what}: MIDI clips`);
}

test('Rust\'s track, device and automation commands leave no stale readings of the tracks', async () => {
  const song = new Song(quiet());
  song.newSong('Copies');
  same(song, 'new');
  const steps = [
    ['MIDI clip', () => song.command('MIDI clip', { cmd: 'addMidiClip', lane: 3, at: 0, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }] })],
    ['name', () => song.setTrack('Name', 1, { name: 'Bass' })],
    ['volume', () => song.setTrack('Volume', 2, { gain: 0.5 })],
    ['insert', () => song.command('Insert track', { cmd: 'insertTrack', lane: 1 })],
    ['group', () => song.command('Group', { cmd: 'groupTracks', lanes: [2, 3] })],
    ['route', () => song.setTrack('Output', 5, { output: 1 })],
    ['move', () => song.command('Move tracks', { cmd: 'moveTracks', lanes: [4], to: 0 })],
    ['device', () => song.command('Add device', { cmd: 'insertDevice', lane: 0, kind: 'saturator' })],
    ['rack', () => song.command('Add rack', { cmd: 'insertDevice', lane: 0, kind: 'rack' })],
    ['into the rack', () => song.command('Add device', { cmd: 'insertDevice', lane: 0, kind: 'reverb', into: { rack: 'rack', chain: 0 } })],
    ['set in the rack', () => song.command('Size', { cmd: 'setDevice', lane: 0, id: 'reverb', changes: { size: 0.3 } })],
    ['macro', () => song.command('Map', { cmd: 'mapMacro', lane: 0, rack: 'rack', macro: 0, device: 'reverb', field: 'size' })],
    ['device set', () => song.command('Drive', { cmd: 'setDevice', lane: 0, id: 'saturator', changes: { drive: 3 } })],
    ['device moved', () => song.command('Move device', { cmd: 'placeDevice', lane: 0, id: 'saturator', index: 0 })],
    ['automation', () => song.writeAutomation('Draw', [[0, 'gain', [[0, 1], [2, 0.5]]]])],
    ['automation again', () => song.writeAutomation('Draw', [[0, 'pan', [[0, 0], [2, 0.5]]]])],
    ['delay', () => song.setTrackDelay(0, 12)],
    ['delete', () => song.command('Delete tracks', { cmd: 'deleteTracks', lanes: [3] })],
  ];
  for (const [what, run] of steps) {
    song.tracks(); // read (and cached) before the command
    song.midiClips();
    await run();
    same(song, what);
  }
  for (let i = steps.length; i--;) { song.tracks(); song.midiClips(); assert.ok(await song.undo(), `undo ${steps[i][0]}`); same(song, `undo ${steps[i][0]}`); }
  for (const [what] of steps) { song.tracks(); song.midiClips(); assert.ok(await song.redo(), `redo ${what}`); same(song, `redo ${what}`); }
});
