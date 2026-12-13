// The song's Rust module (app/web/ripple_song.wasm: engine/crates/ripple-song), loaded once for
// the page, its workers and Node (tests), before anything that imports this runs. song.js opens
// songs with it; core/lanes.js asks it the lane, group and routing questions (M29).
import { loadSong } from './song-wasm.js';

const SONG_WASM = new URL('../app/web/ripple_song.wasm', import.meta.url);

export const songLib = await loadSong(globalThis.process?.versions?.node
  ? (await import('node:fs')).readFileSync(SONG_WASM)
  : await fetch(SONG_WASM).then((r) => { if (!r.ok) throw new Error('Build the song module first: scripts/build-web.sh'); return r; }));
