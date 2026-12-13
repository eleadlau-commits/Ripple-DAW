// Drum programming (M26): what a Drum Rack's clip shows and where its first notes go, what the
// browser puts first for the selected track, and the one-step kits of an empty rack's card.
//
// - A clip on a track that plays a Drum Rack (a Drum Synth Kit is one) opens in the piano roll
//   folded to its pads, each row named after its pad, the lowest at the bottom (Live's Drum Rack
//   clips). An empty rack shows its first 16 pads (C1 up), so a hit drawn there lands on a pad
//   that a sample, or a kit loaded later, will play. A note off every pad keeps its row, so
//   nothing in the clip hides.
// - The generators' (Rhythm, Euclid) first notes go on the kick pad.
// - The browser's search ranks what fits the selection first: kits and instruments for an
//   empty Drum Rack; kits and samples for one with pads.

import * as L from '../../../core/lite.js';
import { FACTORY_KIT, FACTORY_DRUM_SYNTH_KIT, applyPreset, mediaOf } from './presets.js';
import { SOUND_NAMES, soundWav, mediaId } from './kit.js';

// The Drum Rack a track plays (its top instrument), or null (another instrument, a plug-in in
// the instrument's place, or an audio track).
export function drumRackOf(t) {
  if (!t?.instrument || t.plugins?.some((x) => x.slot === -1)) return null;
  const top = L.topInstrument(t.devices);
  return top?.kind === 'drumRack' ? top : null;
}

// The pads' notes, highest first (the roll's rows run top down): the rack's pads, or its first
// 16 when it has none, with every note the clip has off them.
export function padRows(rack, notes = []) {
  const set = new Set(rack?.chains?.length ? rack.chains.map((c) => c.note) : Array.from({ length: L.PADS }, (_, i) => L.FIRST_PAD + i));
  for (const n of notes) set.add(n.p);
  return [...set].filter((p) => Number.isInteger(p) && p >= 0 && p <= 127).sort((a, b) => b - a);
}

// A row's name: its pad's, or its note's (C1 = 36, as the rack names them).
export function padLabel(rack, p) {
  return rack?.chains?.find((c) => c.note === p)?.name || L.noteName(p);
}

// The kick pad: the first named like one, else the lowest pad, else C1.
export function kickPad(rack) {
  const pads = [...(rack?.chains || [])].sort((a, b) => a.note - b.note);
  const kick = pads.find((c) => /\b(kick|bd|bass ?drum)\b/i.test(c.name || ''));
  return (kick || pads[0])?.note ?? L.FIRST_PAD;
}

// ---- The browser's ranking ----

// What the selected track takes: 'empty-rack' (a Drum Rack with no pads), 'rack' (one with
// pads), or null (no preference).
export function selectionFit(t) {
  const rack = drumRackOf(t);
  if (!rack) return null;
  return rack.chains.length ? 'rack' : 'empty-rack';
}

const isKit = (n) => n?.kind === 'preset' && (n.preset?.kind === 'drums' || n.preset?.kind === 'drumRack');
const isInstrument = (n) => n?.kind === 'instrument' || (n?.kind === 'preset' && L.INSTRUMENT_KINDS.includes(n.preset?.kind));

// How far down a search hit goes for the selection (added to its match score, 0 best to 3, so
// 4 puts it after every hit that fits): for an empty rack, kits, then instruments, then
// samples, then the rest; for a rack with pads, kits and samples first.
export function fitPenalty(n, fit) {
  if (fit === 'empty-rack') return isKit(n) ? 0 : isInstrument(n) ? 0.5 : n?.kind === 'sample' ? 1 : 4;
  if (fit === 'rack') return isKit(n) || n?.kind === 'sample' ? 0 : 4;
  return 0;
}

// ---- One-step kits for an empty rack ----

export const KITS = [FACTORY_KIT, FACTORY_DRUM_SYNTH_KIT];

// The factory samples a kit plays, into the song's files (once).
export async function kitSamples(song, p) {
  const ids = mediaOf(p.kind, p.settings);
  for (const k of Object.keys(SOUND_NAMES)) {
    const id = mediaId(k);
    if (ids.includes(id) && !song.files[id]) await song.addFileAs(id, soundWav(k), 'audio/wav');
  }
}

// Loads kit `p` into track `lane`'s rack, one undo step.
export async function loadKit(song, change, lane, p) {
  await kitSamples(song, p);
  return change(`Load ${p.name}`, (w, r) => applyPreset(w, r, lane, p));
}
