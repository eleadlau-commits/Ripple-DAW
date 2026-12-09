// The .ripple room file: one JSON object holding a room, its items, links and comments, and every
// file it uses (takes, pictures, the finished track) as base64. Written as 'ripple/2' (the same shape
// as 'briktion/2'). Older .briktion files ('briktion/1' and 'briktion/2', from before the app was
// renamed) still open; version 1 is brought up to date by Material.

export const FORMAT = 'ripple/2';
const READS = new Set(['briktion/1', 'briktion/2', 'ripple/2']);

export function toBase64(bytes) {
  let s = '';
  const step = 0x8000;
  for (let i = 0; i < bytes.length; i += step) s += String.fromCharCode.apply(null, bytes.subarray(i, i + step));
  return btoa(s);
}

export function fromBase64(text) {
  const s = atob(text);
  const out = new Uint8Array(s.length);
  for (let i = 0; i < s.length; i++) out[i] = s.charCodeAt(i);
  return out;
}

// snapshot: { room, items, links, comments }; files: { [mediaId]: { mime, data } }
export function pack(snapshot, files) {
  return JSON.stringify({ format: FORMAT, saved: Date.now(), ...snapshot, files });
}

// Returns { format, room, items, links, comments, files } or throws an Error with a message for people.
export function unpack(text) {
  let data;
  try { data = JSON.parse(text); } catch { throw new Error('This isn\'t a Ripple room file.'); }
  if (!data || !READS.has(data.format) || !data.room?.id) throw new Error('This isn\'t a Ripple room file.');
  const list = (x) => (Array.isArray(x) ? x : []);
  return { format: data.format, room: data.room, items: list(data.items), links: list(data.links), comments: list(data.comments), files: data.files && typeof data.files === 'object' ? data.files : {} };
}

// A copy with fresh ids, so a file can be opened beside the room it came from. Every id that
// points somewhere (anchors, takes, versions, tags, sections, comment layers and targets, files)
// is changed the same way, so the copy still hangs together. Expects the current (format 2) shape.
export function renew(bundle, newId) {
  const map = new Map();
  const id = (old, prefix) => { if (old == null) return old; if (!map.has(old)) map.set(old, newId(prefix)); return map.get(old); };
  const r = bundle.room;
  const room = {
    ...r,
    id: id(r.id, 'r'),
    title: `${r.title} (copy)`,
    tags: (r.tags || []).map((t) => ({ ...t, id: id(t.id, 'g') })),
    markers: (r.markers || []).map((k) => ({ ...k, id: id(k.id, 'k') })),
    layers: (r.layers || []).map((l) => ({ ...l, id: id(l.id, 'y') })),
    finished: r.finished ? { ...r.finished, media: id(r.finished.media, 'm') } : null,
  };
  delete room.shared; delete room.owner; delete room.members;
  const items = bundle.items.map((i) => {
    const out = { ...i, id: id(i.id, 'i'), room: room.id, tags: (i.tags || []).map((t) => id(t, 'g')) };
    if (i.media) out.media = id(i.media, 'm');
    if (i.takes) { out.takes = i.takes.map((t) => ({ ...t, id: id(t.id, 't'), media: id(t.media, 'm') })); out.active = id(i.active, 't'); }
    if (i.versions) { out.versions = i.versions.map((v) => ({ ...v, id: id(v.id, 'v') })); out.active = id(i.active, 'v'); }
    return out;
  });
  // Anchors after every item has its new id.
  for (const it of items) if (it.anchor) it.anchor = { ...it.anchor, to: it.anchor.to === 'ruler' ? 'ruler' : id(it.anchor.to, 'i') };
  const links = bundle.links.map((l) => ({ ...l, id: id(l.id, 'l'), room: room.id, from: id(l.from, 'i'), to: id(l.to, 'i') }));
  const target = (t) => (t === 'room' ? 'room' : t?.startsWith('marker:') ? `marker:${id(t.slice(7), 'k')}` : id(t, 'i'));
  const comments = (bundle.comments || []).map((c) => {
    const at = c.at ? { ...c.at } : null;
    if (at?.take) at.take = id(at.take, 't');
    if (at?.version) at.version = id(at.version, 'v');
    return { ...c, id: id(c.id, 'c'), room: room.id, target: target(c.target), layer: id(c.layer, 'y'), at };
  });
  const files = Object.fromEntries(Object.entries(bundle.files).map(([k, v]) => [id(k, 'm'), v]));
  return { format: FORMAT, room, items, links, comments, files };
}

export const fileName = (title) => `${String(title || 'song').replace(/[^\w\- ]+/g, '').trim().replace(/\s+/g, '-').slice(0, 60) || 'song'}.ripple`;
