// The lane, group and routing rules for the page's views, asked of Rust (ripple-song's lite.rs
// `Lanes`, through ripple_song.wasm's lanes_* exports): the one place those rules live (M29).
// core/lite.js hands its tracks over as a table of i32 (lite.js routeTable: per track its flags,
// Audio To, Audio From, MIDI From/To and sidechain sources) and asks; a table stays loaded while
// the same tracks are asked about, so a view asking of each of 500 tracks sends them once.
import { songLib } from './song-lib.js';

const x = songLib.exports;
let loaded = null; // the table Rust holds now

const out32 = () => Int32Array.from(new Int32Array(x.memory.buffer, x.lanes_out_ptr(), x.lanes_out_len()));
function put32(list) {
  const p = x.lanes_alloc(list.length);
  new Int32Array(x.memory.buffer, p, list.length).set(list);
  return [p, list.length];
}

// Makes `table` (an Int32Array or array) the one Rust asks of.
export function use(table) {
  if (loaded === table) return;
  if (!x.lanes_load(...put32(table))) throw new Error('lanes: a table that does not read');
  loaded = table;
}

// fixRoutes: the table with the routes that can't be let go (Rust's Lanes::fix).
export function fix(table) {
  use(table);
  x.lanes_fix();
  loaded = null; // Rust holds the fixed one now
  return out32();
}
export const loops = (table) => { use(table); return !!x.lanes_loops(); };
// routeReach's fits: `into` for Audio To and MIDI To.
export const fits = (table, lane, into, to) => { use(table); return !!x.lanes_fits(lane, into ? 1 : 0, to ?? -1); };
export const groupsOf = (table, lane) => { use(table); x.lanes_groups(lane); return [...out32()]; };
export const hidden = (table) => { use(table); x.lanes_hidden(); return out32(); };
export const withMembers = (table, lanes) => { use(table); x.lanes_members(...put32(lanes)); return [...out32()]; };
export const groupMembers = (table, lane) => { use(table); x.lanes_group_members(lane); return [...out32()]; };
const orNull = (v) => (v < 0 ? null : v);
export const frozenGroupAbove = (table, lane) => { use(table); return orNull(x.lanes_frozen_above(lane)); };
export const groupAbove = (table, lane) => { use(table); return orNull(x.lanes_group_above(lane)); };
export const clipLane = (table, lane) => { use(table); return orNull(x.lanes_clip_lane(lane)); };
