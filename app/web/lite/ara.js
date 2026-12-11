// ARA in the desktop app (engine/crates/ripple-native/src/ara.rs): an ARA plug-in such as
// Melodyne on a track plays that track's arrangement clips itself. The first effect slot of a
// track whose plug-in joined an ARA document (the engine says so when it loads it) takes the
// track's clips: the page leaves them out of the engine and lists them in the `ara` message
// instead, and the plug-in reads their recordings through ARA (the song's WAV files) and edits
// them. Its edits are saved with the song as a file of the song's ARA folder (core/lite.js
// room.ara). Session clips and live input on the track pass through the plug-in unchanged.

// The tracks whose clips an ARA plug-in plays: lane → { slot, factory }. `ara`: the engine's
// answer for each loaded plug-in, `${lane}:${slot}` → its ARA factory's ID.
export function araLanes(tracks, ara) {
  const out = new Map();
  if (!ara?.size) return out;
  for (const t of tracks) {
    if (t.frozen) continue; // its plug-ins aren't loaded: its recording plays
    const slots = (t.plugins || []).filter((p) => p.slot >= 0).map((p) => p.slot).sort((a, b) => a - b);
    const slot = slots.find((s) => ara.has(`${t.lane}:${s}`));
    if (slot != null) out.set(t.lane, { slot, factory: ara.get(`${t.lane}:${slot}`) });
  }
  return out;
}

// '#rrggbb' as 0..1 each, or null.
export function rgb(color) {
  const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(color || '');
  return m ? [1, 2, 3].map((i) => Math.round((parseInt(m[i], 16) / 255) * 1000) / 1000) : null;
}

// The `ara` message's tracks: for each ARA lane, its clips in seconds (where they play on the
// song, and what of their recording: `src`, core/lite.js clipOf), each with the id of its
// recording's audio in the engine (`samples`: media id → id; a clip whose audio isn't there
// yet is left out) and the recording's name (`names`: media id → name).
export function araTracks(tracks, clips, lanes, samples, names = new Map()) {
  const out = [];
  for (const t of tracks) {
    const a = lanes.get(t.lane);
    if (!a) continue;
    const list = [];
    for (const c of clips) {
      if (c.lane !== t.lane || c.midi) continue;
      const sample = samples.get(c.media);
      if (sample == null) continue;
      const [from, to] = c.src || [c.offset, c.offset + c.len];
      list.push({
        id: c.id, name: c.name || '', media: c.media, mediaName: names.get(c.media) || c.name || '', sample,
        start: c.at, len: c.len, offset: from, sourceLen: Math.max(0, to - from),
      });
    }
    out.push({ track: t.lane, slot: a.slot, name: t.name || `Track ${t.lane + 1}`, color: rgb(t.color), clips: list });
  }
  return out;
}
