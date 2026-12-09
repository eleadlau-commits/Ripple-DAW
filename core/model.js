// The rules of Ripple's core, with no screen code, so they can be tested on their own.
//
// A world is { rooms, items, links, comments } (format 2; format 1 worlds are converted by mend()).
//
//   room    { id, kind: 'song'|'unsorted', title, method, color, tags: [{ id, name, color }],
//             ruler: { x, y, angle, seconds, pps }, markers: [{ id, t, name }],
//             layers: [{ id, name, created, hidden? }], finished: { media, mime, seconds, name }|null,
//             created, updated }
//   item    { id, room, kind, x, y, angle, w?, color?, size?, tags: [ids], binned?, created, updated }
//     words, lyrics: text (the chosen version's words), versions: [{ id, text, created }], active,
//                    anchor: { to: 'ruler'|recordingId, t, dx, dy } | null
//     memo (a recording strip): takes: [{ id, media, mime, seconds, name, created }], active,
//                    media/mime/seconds (the chosen take's), text (its label),
//                    at: seconds on the ruler | null (free on the canvas), lane: row under the ruler
//     picture:       media, mime, text (caption)
//   link    { id, room, from, to, kind: 'grew' }   `to` grew out of `from` (lineage)
//   comment { id, room, target: itemId|'room'|'ruler'|'marker:<id>', at: null | { t, take? } | { version, start, end },
//             layer, text, by, created, x?, y? }  (x, y: where the comment sits on the canvas, when placed;
//             target 'room' = free on the canvas, 'ruler' = a moment { t } of the time scale)
//   room.activeLayer?: the layer new comments go in (else the newest)
//
// Principles: material outlives method; history is first-class; anchors never silently drift or
// vanish (when what a lyric hangs on goes, the lyric is re-hung where it stood); every item has a
// fate (song, feeding, loose, bin).

export const KINDS = {
  words: { label: 'Note', many: 'notes' },
  lyrics: { label: 'Lyrics', many: 'lyrics' },
  memo: { label: 'Recording', many: 'recordings' },
  picture: { label: 'Picture', many: 'pictures' },
};

export const UNSORTED = 'unsorted';
export const PPS = 24; // ruler pixels per second at zoom 1
export const LANE = 64; // height of a recording lane under the ruler
export const LANE_TOP = 40; // space between the ruler line and the first lane
// Room tints: quiet, washed-out colours for a song's pane and its room (room.color; null = clear glass).
export const ROOM_TINTS = ['#8fa89a', '#7fa3ad', '#8d9bb8', '#a395b5', '#b48d9b', '#b8968a', '#b5a582', '#8a949e'];
export const TAG_COLORS = ['#ff6b6b', '#ffb547', '#f5e663', '#5ee3a1', '#46d1e0', '#6f8cff', '#b77dff', '#ff7ac6'];

export const emptyWorld = () => ({ format: 2, rooms: [], items: [], links: [], comments: [] });

let counter = 0;
export function newId(prefix, now = Date.now()) {
  counter = (counter + 1) % 1296;
  const rand = Math.floor(Math.random() * 46656).toString(36).padStart(3, '0');
  return `${prefix}-${now.toString(36)}${counter.toString(36).padStart(2, '0')}${rand}`;
}

export function tidy(text, most = 120) {
  return String(text ?? '').replace(/\s+/g, ' ').trim().slice(0, most);
}

const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
const finite = (v, d = 0) => (Number.isFinite(Number(v)) ? Number(v) : d);

// ---- Rooms ----

export function defaultRuler() {
  return { x: 120, y: 420, angle: 0, seconds: 120, pps: 14 };
}

export function makeRoom(world, { title, method, kind = 'song', id, markers } = {}, now = Date.now()) {
  const room = {
    id: id || newId('r', now),
    kind,
    title: tidy(title) || (kind === UNSORTED ? 'Unsorted' : 'Untitled'),
    method: method || 'seed-to-song',
    color: null,
    tags: [],
    ruler: defaultRuler(),
    markers: (markers || ['Intro', 'Verse', 'Chorus']).map((name, i) => ({ id: newId('k', now), t: i * 30, name })),
    layers: [],
    finished: null,
    created: now,
    updated: now,
  };
  if (kind === UNSORTED) room.markers = [];
  world.rooms.push(room);
  return room;
}

export const roomOf = (world, id) => world.rooms.find((r) => r.id === id) || null;
export const itemsIn = (world, roomId) => world.items.filter((i) => i.room === roomId);
export const linksIn = (world, roomId) => world.links.filter((l) => l.room === roomId);
export const commentsIn = (world, roomId) => world.comments.filter((c) => c.room === roomId);

export function touch(world, roomId, now = Date.now()) {
  const room = roomOf(world, roomId);
  if (room) room.updated = now;
}

export function updateRoom(world, roomId, changes, now = Date.now()) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  for (const [k, v] of Object.entries(changes)) {
    if (k === 'id' || k === 'kind') continue;
    if (k === 'title') room.title = tidy(v) || room.title;
    else if (k === 'ruler') room.ruler = normRuler({ ...room.ruler, ...v });
    else if (v === undefined) delete room[k];
    else room[k] = v;
  }
  room.updated = now;
  return room;
}

export function normRuler(r = {}) {
  const d = defaultRuler();
  return {
    x: finite(r.x, d.x), y: finite(r.y, d.y),
    angle: ((finite(r.angle, 0) % 360) + 540) % 360 - 180, // kept in [-180, 180)
    seconds: clamp(finite(r.seconds, d.seconds), 10, 3600),
    pps: clamp(finite(r.pps, PPS), 4, 200),
  };
}

// Every media id a room uses (takes, pictures, the finished track).
export function mediaOf(world, roomId) {
  const out = new Set();
  for (const i of itemsIn(world, roomId)) {
    if (i.media) out.add(i.media);
    for (const t of i.takes || []) if (t.media) out.add(t.media);
  }
  const f = roomOf(world, roomId)?.finished;
  if (f?.media) out.add(f.media);
  return out;
}

export function removeRoom(world, roomId) {
  const media = [...mediaOf(world, roomId)];
  world.rooms = world.rooms.filter((r) => r.id !== roomId);
  world.items = world.items.filter((i) => i.room !== roomId);
  world.links = world.links.filter((l) => l.room !== roomId);
  world.comments = world.comments.filter((c) => c.room !== roomId);
  return media;
}

// ---- Tags ----

export function addTag(world, roomId, name, color) {
  const room = roomOf(world, roomId);
  const n = tidy(name, 40);
  if (!room || !n) return null;
  const found = room.tags.find((t) => t.name.toLowerCase() === n.toLowerCase());
  if (found) return found;
  const tag = { id: newId('g'), name: n, color: color || TAG_COLORS[room.tags.length % TAG_COLORS.length] };
  room.tags.push(tag);
  touch(world, roomId);
  return tag;
}

export function removeTag(world, roomId, tagId) {
  const room = roomOf(world, roomId);
  if (!room) return;
  room.tags = room.tags.filter((t) => t.id !== tagId);
  for (const i of itemsIn(world, roomId)) i.tags = (i.tags || []).filter((t) => t !== tagId);
  touch(world, roomId);
}

// ---- Items ----

export function makeItem(world, roomId, fields = {}, now = Date.now()) {
  const kind = KINDS[fields.kind] ? fields.kind : 'words';
  const item = {
    id: fields.id || newId('i', now),
    room: roomId,
    kind,
    x: finite(fields.x, 200), y: finite(fields.y, 160), angle: finite(fields.angle, 0),
    tags: [],
    created: now,
    updated: now,
  };
  for (const k of ['color', 'size', 'w']) if (fields[k] != null) item[k] = fields[k];
  if (kind === 'words' || kind === 'lyrics') {
    const v = { id: newId('v', now), text: String(fields.text || ''), created: now };
    item.versions = [v];
    item.active = v.id;
    item.text = v.text;
    item.anchor = fields.anchor ? { ...fields.anchor } : null;
  } else if (kind === 'memo') {
    item.text = String(fields.text || '');
    item.takes = [];
    item.active = null;
    item.at = fields.at ?? null;
    item.lane = Math.max(0, Math.round(finite(fields.lane, 0)));
    if (fields.media) addTake(world, item, { media: fields.media, mime: fields.mime, seconds: fields.seconds, name: fields.takeName }, now);
  } else {
    item.text = String(fields.text || '');
    if (fields.media) { item.media = fields.media; item.mime = fields.mime || ''; }
  }
  world.items.push(item);
  touch(world, roomId, now);
  return item;
}

export const itemOf = (world, id) => world.items.find((i) => i.id === id) || null;

const PROTECTED = new Set(['id', 'room', 'kind', 'versions', 'takes', 'active']);
export function updateItem(world, id, changes, now = Date.now()) {
  const item = itemOf(world, id);
  if (!item) return null;
  for (const [key, value] of Object.entries(changes)) {
    if (PROTECTED.has(key)) continue;
    if (key === 'text' && item.versions) { setVersionText(item, item.active, value); continue; }
    if (value === undefined) delete item[key];
    else item[key] = value;
  }
  item.updated = now;
  touch(world, item.room, now);
  return item;
}

// Removes an item. Lineage passes through it; lyrics anchored to it are re-hung where they were
// (on the ruler at the same song time if the recording sat on it, otherwise free in place: the
// caller passes their current canvas positions in `places`); its comments go with it.
// Returns the media ids it held, so their files can go once nothing can undo it.
export function removeItem(world, id, places = {}, now = Date.now()) {
  const item = itemOf(world, id);
  if (!item) return [];
  const parents = world.links.filter((l) => l.kind === 'grew' && l.to === id).map((l) => l.from);
  const children = world.links.filter((l) => l.kind === 'grew' && l.from === id).map((l) => l.to);
  world.links = world.links.filter((l) => l.from !== id && l.to !== id);
  for (const p of parents) for (const c of children) link(world, item.room, p, c, 'grew');
  for (const other of itemsIn(world, item.room)) {
    if (other.anchor?.to !== id) continue;
    if (item.kind === 'memo' && item.at != null) other.anchor = { ...other.anchor, to: 'ruler', t: item.at + other.anchor.t };
    else {
      const p = places[other.id];
      other.anchor = null;
      if (p) { other.x = p.x; other.y = p.y; }
    }
    other.updated = now;
  }
  world.comments = world.comments.filter((c) => c.target !== id);
  world.items = world.items.filter((i) => i.id !== id);
  touch(world, item.room, now);
  return [item.media, ...(item.takes || []).map((t) => t.media)].filter(Boolean);
}

// ---- Takes (stacked recordings of the same part) ----

export function addTake(world, item, { media, mime, seconds, name } = {}, now = Date.now()) {
  if (!item || item.kind !== 'memo' || !media) return null;
  const take = { id: newId('t', now), media, mime: mime || '', seconds: Math.max(0, finite(seconds, 0)), name: tidy(name, 60) || `Take ${item.takes.length + 1}`, created: now };
  item.takes.push(take);
  chooseTake(item, take.id);
  item.updated = now;
  return take;
}

export function chooseTake(item, takeId) {
  const take = item?.takes?.find((t) => t.id === takeId);
  if (!take) return null;
  item.active = take.id;
  item.media = take.media;
  item.mime = take.mime;
  item.seconds = take.seconds;
  return take;
}

export const activeTake = (item) => item?.takes?.find((t) => t.id === item.active) || item?.takes?.[item.takes.length - 1] || null;

// Removes a take; the strip keeps its place and chooses the newest remaining take. Removing the
// last take leaves an empty strip (to record into), never a broken one. Returns the media id.
export function removeTake(world, item, takeId, now = Date.now()) {
  const take = item?.takes?.find((t) => t.id === takeId);
  if (!take) return null;
  item.takes = item.takes.filter((t) => t.id !== takeId);
  world.comments = world.comments.filter((c) => !(c.target === item.id && c.at?.take === takeId));
  if (item.active === takeId) {
    const next = item.takes[item.takes.length - 1];
    if (next) chooseTake(item, next.id);
    else { item.active = null; delete item.media; delete item.mime; item.seconds = 0; }
  }
  item.updated = now;
  touch(world, item.room, now);
  return take.media;
}

// ---- Versions (alternative lyrics in one box) ----

export function setVersionText(item, versionId, text) {
  const v = item?.versions?.find((x) => x.id === versionId);
  if (!v) return null;
  v.text = String(text ?? '');
  if (item.active === v.id) item.text = v.text;
  return v;
}

export function addVersion(world, item, text = null, now = Date.now()) {
  if (!item?.versions) return null;
  const v = { id: newId('v', now), text: text == null ? item.text : String(text), created: now };
  item.versions.push(v);
  chooseVersion(item, v.id);
  item.updated = now;
  touch(world, item.room, now);
  return v;
}

export function chooseVersion(item, versionId) {
  const v = item?.versions?.find((x) => x.id === versionId);
  if (!v) return null;
  item.active = v.id;
  item.text = v.text;
  return v;
}

export function removeVersion(world, item, versionId, now = Date.now()) {
  if (!item?.versions || item.versions.length < 2) return false; // a box always keeps one version
  const i = item.versions.findIndex((v) => v.id === versionId);
  if (i < 0) return false;
  item.versions.splice(i, 1);
  world.comments = world.comments.filter((c) => !(c.target === item.id && c.at?.version === versionId));
  if (item.active === versionId) chooseVersion(item, item.versions[Math.max(0, i - 1)].id);
  item.updated = now;
  touch(world, item.room, now);
  return true;
}

// ---- Anchors ----

// The song time an item's anchor stands for, or null (free, or hung on a recording that is off the ruler).
export function anchorTime(world, item) {
  const a = item?.anchor;
  if (!a) return null;
  if (a.to === 'ruler') return a.t;
  const rec = itemOf(world, a.to);
  return rec && rec.at != null ? rec.at + a.t : null;
}

// Hangs an item on the ruler or a recording at time t; dx, dy is where the box sits from that
// point, in the anchor's own (rotated) frame, so it follows when the ruler or strip moves or turns.
export function setAnchor(world, itemId, anchor, now = Date.now()) {
  const item = itemOf(world, itemId);
  if (!item || !('anchor' in item)) return null;
  if (anchor) {
    if (anchor.to !== 'ruler') {
      const rec = itemOf(world, anchor.to);
      if (!rec || rec.kind !== 'memo' || rec.room !== item.room) return null;
    }
    const level = anchor.level !== undefined ? !!anchor.level : !!item.anchor?.level;
    item.anchor = { to: anchor.to, t: Math.max(0, finite(anchor.t, 0)), dx: finite(anchor.dx, 0), dy: finite(anchor.dy, -90) };
    if (level) item.anchor.level = true;
  } else item.anchor = null;
  item.updated = now;
  touch(world, item.room, now);
  return item;
}

// Moves everything at or after song time `from` by `by` seconds (never before 0): words hung on the
// time scale, and optionally sections and recordings on the time scale. Returns how many moved.
export function shiftAfter(world, roomId, from, by, { anchors = true, markers = true, recordings = true } = {}) {
  const room = roomOf(world, roomId);
  if (!room || !Number.isFinite(from) || !Number.isFinite(by) || !by) return 0;
  const move = (t) => Math.max(0, Math.round((t + by) * 100) / 100);
  let n = 0;
  for (const i of itemsIn(world, roomId)) {
    if (anchors && i.anchor?.to === 'ruler' && i.anchor.t >= from - 1e-6) { i.anchor.t = move(i.anchor.t); n++; }
    if (recordings && i.kind === 'memo' && i.at != null && i.at >= from - 1e-6) { i.at = move(i.at); n++; }
  }
  if (markers) { for (const m of room.markers) if (m.t >= from - 1e-6 && m.t > 0) { m.t = move(m.t); n++; } room.markers.sort((a, b) => a.t - b.t); }
  if (n) touch(world, roomId);
  return n;
}

// Snaps words hung on the time scale to the nearest section start within `reach` seconds.
// ids: only these items (else every one). Returns how many moved.
export function snapToSections(world, roomId, ids = null, reach = 4) {
  const room = roomOf(world, roomId);
  if (!room || !room.markers.length) return 0;
  let n = 0;
  for (const i of itemsIn(world, roomId)) {
    if (i.anchor?.to !== 'ruler' || (ids && !ids.includes(i.id))) continue;
    const near = room.markers.reduce((b, m) => (Math.abs(m.t - i.anchor.t) < Math.abs(b.t - i.anchor.t) ? m : b));
    if (Math.abs(near.t - i.anchor.t) <= reach && near.t !== i.anchor.t) { i.anchor.t = near.t; n++; }
  }
  if (n) touch(world, roomId);
  return n;
}

// ---- Lineage ----

export function link(world, roomId, from, to, kind = 'grew') {
  if (from === to) return null;
  if (world.links.some((l) => l.from === from && l.to === to && l.kind === kind)) return null;
  if (kind === 'grew' && ancestors(world, from).has(to)) return null;
  const row = { id: newId('l'), room: roomId, from, to, kind };
  world.links.push(row);
  return row;
}

export const parentsOf = (world, id) => world.links.filter((l) => l.kind === 'grew' && l.to === id).map((l) => l.from);
export const childrenOf = (world, id) => world.links.filter((l) => l.kind === 'grew' && l.from === id).map((l) => l.to);

export function ancestors(world, id) {
  const seen = new Set();
  const stack = [id];
  while (stack.length) for (const p of parentsOf(world, stack.pop())) if (!seen.has(p)) { seen.add(p); stack.push(p); }
  return seen;
}

export function grow(world, fromId, fields, now = Date.now()) {
  const from = itemOf(world, fromId);
  if (!from) return null;
  const item = makeItem(world, from.room, { x: (from.x ?? 200) + 40, y: (from.y ?? 160) + 140, ...fields }, now);
  link(world, from.room, from.id, item.id, 'grew');
  return item;
}

// Moves an item to another room (from Unsorted into a song). Its links and comments stay behind
// only if they point across rooms; anchors to things in the old room are let go.
export function moveToRoom(world, itemId, roomId, now = Date.now()) {
  const item = itemOf(world, itemId);
  if (!item || !roomOf(world, roomId) || item.room === roomId) return null;
  const from = item.room;
  world.links = world.links.filter((l) => l.from !== itemId && l.to !== itemId);
  for (const c of world.comments) if (c.target === itemId) c.room = roomId;
  for (const o of itemsIn(world, from)) if (o.anchor?.to === itemId) o.anchor = null;
  item.room = roomId;
  if (item.anchor) item.anchor = null;
  if (item.kind === 'memo') item.at = null;
  item.tags = [];
  item.updated = now;
  touch(world, from, now);
  touch(world, roomId, now);
  return item;
}

// ---- Markers (sections on the ruler) ----

export function addMarker(world, roomId, t, name) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const m = { id: newId('k'), t: clamp(finite(t, 0), 0, room.ruler.seconds), name: tidy(name, 40) || 'Section' };
  room.markers.push(m);
  room.markers.sort((a, b) => a.t - b.t);
  touch(world, roomId);
  return m;
}

export function updateMarker(world, roomId, markerId, changes) {
  const room = roomOf(world, roomId);
  const m = room?.markers.find((x) => x.id === markerId);
  if (!m) return null;
  if (changes.t != null) m.t = clamp(finite(changes.t, m.t), 0, room.ruler.seconds);
  if (changes.name != null) m.name = tidy(changes.name, 40) || m.name;
  room.markers.sort((a, b) => a.t - b.t);
  touch(world, roomId);
  return m;
}

export function removeMarker(world, roomId, markerId) {
  const room = roomOf(world, roomId);
  if (!room) return;
  room.markers = room.markers.filter((m) => m.id !== markerId);
  world.comments = world.comments.filter((c) => c.target !== `marker:${markerId}`);
  touch(world, roomId);
}

// The section a song time falls in.
export function sectionAt(room, t) {
  let found = null;
  for (const m of room?.markers || []) if (m.t <= t + 1e-6) found = m;
  return found;
}

// ---- Comments in layers ----

export function addLayer(world, roomId, name, now = Date.now()) {
  const room = roomOf(world, roomId);
  if (!room) return null;
  const n = room.layers.length + 1;
  const layer = { id: newId('y', now), name: tidy(name, 40) || `Pass ${n}`, created: now };
  room.layers.push(layer);
  touch(world, roomId, now);
  return layer;
}

export const currentLayer = (room) => room?.layers?.find((l) => l.id === room.activeLayer) || room?.layers?.[room.layers.length - 1] || null;

// Each layer's colour, by its place in the room's list, so passes tell apart on the canvas.
export const LAYER_COLOURS = ['#c98a3c', '#5d8d95', '#a0627a', '#6f7fb3', '#7c9a5e', '#9b7bb0'];
export function layerColour(room, layerId) {
  const i = (room?.layers || []).findIndex((l) => l.id === layerId);
  return LAYER_COLOURS[(i < 0 ? 0 : i) % LAYER_COLOURS.length];
}

export function setActiveLayer(world, roomId, layerId) {
  const room = roomOf(world, roomId);
  if (!room || !room.layers.some((l) => l.id === layerId)) return null;
  room.activeLayer = layerId;
  return room;
}

export function renameLayer(world, roomId, layerId, name) {
  const l = roomOf(world, roomId)?.layers.find((x) => x.id === layerId);
  const n = tidy(name, 40);
  if (!l || !n) return null;
  l.name = n;
  touch(world, roomId);
  return l;
}

const validTarget = (world, roomId, target) => target === 'room' || target === 'ruler'
  || (String(target).startsWith('marker:') && !!roomOf(world, roomId)?.markers.some((m) => `marker:${m.id}` === target))
  || world.items.some((i) => i.id === target && i.room === roomId);

export function addComment(world, roomId, { target, at = null, text, by = '', x, y }, now = Date.now()) {
  const room = roomOf(world, roomId);
  const body = String(text || '').trim();
  if (!room || !body || !target) return null;
  const layer = currentLayer(room) || addLayer(world, roomId, null, now);
  const c = { id: newId('c', now), room: roomId, target, at: at ? { ...at } : null, layer: layer.id, text: body.slice(0, 4000), by, created: now };
  if (Number.isFinite(x) && Number.isFinite(y)) { c.x = Math.round(x); c.y = Math.round(y); }
  world.comments.push(c);
  touch(world, roomId, now);
  return c;
}

// Moves, rewords, re-anchors or re-layers a comment. changes: { x, y, text, target, at, layer }.
export function updateComment(world, id, changes = {}) {
  const c = world.comments.find((x) => x.id === id);
  if (!c) return null;
  if (Number.isFinite(changes.x) && Number.isFinite(changes.y)) { c.x = Math.round(changes.x); c.y = Math.round(changes.y); }
  if (changes.text != null) { const t = String(changes.text).trim(); if (t) c.text = t.slice(0, 4000); }
  if (changes.target != null && validTarget(world, c.room, changes.target)) { c.target = changes.target; c.at = changes.at ? { ...changes.at } : null; }
  if (changes.layer && roomOf(world, c.room)?.layers.some((l) => l.id === changes.layer)) c.layer = changes.layer;
  touch(world, c.room);
  return c;
}

export function removeComment(world, id) {
  const c = world.comments.find((x) => x.id === id);
  world.comments = world.comments.filter((x) => x.id !== id);
  if (c) touch(world, c.room);
  return c || null;
}

export function removeLayer(world, roomId, layerId) {
  const room = roomOf(world, roomId);
  if (!room) return;
  room.layers = room.layers.filter((l) => l.id !== layerId);
  if (room.activeLayer === layerId) delete room.activeLayer;
  world.comments = world.comments.filter((c) => !(c.room === roomId && c.layer === layerId));
  touch(world, roomId);
}

// Comments on one target, oldest layer first and oldest first inside a layer.
export function commentsOn(world, roomId, target) {
  const room = roomOf(world, roomId);
  const order = new Map((room?.layers || []).map((l, i) => [l.id, i]));
  return commentsIn(world, roomId).filter((c) => c.target === target)
    .sort((a, b) => (order.get(a.layer) ?? 0) - (order.get(b.layer) ?? 0) || a.created - b.created);
}

// ---- Fates ----
//   song: on the ruler (a recording placed on it, or words hung on the song's time)
//   feeding: not in the song, but something that grew from it is
//   loose: undecided    bin: kept aside

export const FATES = ['song', 'feeding', 'loose', 'bin'];

export function inSong(world, item) {
  if (!item || item.binned) return false;
  if (item.kind === 'memo') return item.at != null;
  return anchorTime(world, item) != null;
}

export function fates(world, roomId) {
  const items = itemsIn(world, roomId);
  const byId = new Map(items.map((i) => [i.id, i]));
  const out = new Map();
  for (const item of items) {
    if (item.binned) { out.set(item.id, { fate: 'bin', host: null }); continue; }
    if (inSong(world, item)) { out.set(item.id, { fate: 'song', host: null }); continue; }
    let host = null;
    const seen = new Set([item.id]);
    let level = childrenOf(world, item.id);
    while (level.length && !host) {
      const next = [];
      for (const id of level) {
        if (seen.has(id)) continue;
        seen.add(id);
        const c = byId.get(id);
        if (c && inSong(world, c)) { host = id; break; }
        next.push(...childrenOf(world, id));
      }
      level = next;
    }
    out.set(item.id, { fate: host ? 'feeding' : 'loose', host });
  }
  return out;
}

export function progress(world, roomId) {
  const items = itemsIn(world, roomId);
  const by = { song: 0, feeding: 0, loose: 0, bin: 0 };
  for (const { fate } of fates(world, roomId).values()) by[fate]++;
  const counts = Object.fromEntries(Object.keys(KINDS).map((k) => [k, 0]));
  for (const i of items) counts[i.kind] = (counts[i.kind] || 0) + 1;
  const decided = by.song + by.feeding + by.bin;
  return { total: items.length, placed: by.song, fates: by, decided, share: items.length ? decided / items.length : 0, counts };
}

// How long the song is: the finished track's length, else the end of the last recording on the
// ruler, else 0 (only a plan).
export function songLength(world, roomId) {
  const room = roomOf(world, roomId);
  if (room?.finished?.seconds) return room.finished.seconds;
  let end = 0;
  for (const i of itemsIn(world, roomId)) if (i.kind === 'memo' && i.at != null && !i.binned) end = Math.max(end, i.at + (i.seconds || 0));
  return end;
}

// ---- Words ----

export function headline(item, most = 60) {
  const first = String(item?.text || '').split('\n').find((l) => l.trim()) || '';
  if (first) return first.length > most ? `${first.slice(0, most - 1).trimEnd()}…` : first.trim();
  return { memo: 'Recording', picture: 'Picture', lyrics: 'Lyrics', words: 'Note' }[item?.kind] || 'Item';
}

export function seconds(n) {
  if (!Number.isFinite(n)) return '';
  const s = Math.max(0, Math.round(n));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

// ---- Reading what was saved (format 1 or 2), mending what's broken ----

export function mend(raw) {
  const w = emptyWorld();
  if (!raw || typeof raw !== 'object') return w;
  const v1 = !raw.format || raw.format < 2;
  w.rooms = (Array.isArray(raw.rooms) ? raw.rooms : []).filter((r) => r && r.id).map((r) => mendRoom(r, v1));
  const rooms = new Set(w.rooms.map((r) => r.id));
  const roomById = new Map(w.rooms.map((r) => [r.id, r]));
  w.items = (Array.isArray(raw.items) ? raw.items : []).filter((i) => i && i.id && rooms.has(i.room)).map((i, n) => mendItem(i, v1, n, roomById.get(i.room)));
  const items = new Set(w.items.map((i) => i.id));
  for (const i of w.items) if (i.anchor && i.anchor.to !== 'ruler' && !items.has(i.anchor.to)) i.anchor = null;
  w.links = (Array.isArray(raw.links) ? raw.links : []).filter((l) => l && items.has(l.from) && items.has(l.to));
  w.comments = (Array.isArray(raw.comments) ? raw.comments : []).filter((c) => c && c.id && rooms.has(c.room)
    && (items.has(c.target) || c.target === 'room' || c.target === 'ruler' || String(c.target).startsWith('marker:')));
  for (const c of w.comments) {
    const room = roomById.get(c.room);
    if (!room.layers.some((l) => l.id === c.layer)) {
      const l = room.layers[0] || (room.layers.push({ id: newId('y'), name: 'Pass 1', created: c.created || Date.now() }), room.layers[0]);
      c.layer = l.id;
    }
  }
  return w;
}

function mendRoom(r, v1) {
  const room = {
    ...r,
    kind: r.kind === UNSORTED ? UNSORTED : 'song',
    title: tidy(r.title) || 'Untitled',
    color: r.color || null,
    tags: Array.isArray(r.tags) ? r.tags.filter((t) => t && t.id) : [],
    ruler: normRuler(r.ruler),
    layers: Array.isArray(r.layers) ? r.layers.filter((l) => l && l.id) : [],
    finished: r.finished?.media ? r.finished : null,
  };
  if (Array.isArray(r.markers)) room.markers = r.markers.filter((m) => m && m.id).map((m) => ({ ...m, t: Math.max(0, finite(m.t, 0)) }));
  else if (v1 && Array.isArray(r.sections)) room.markers = r.sections.filter((s) => s && s.id).map((s, i) => ({ id: s.id, t: i * 30, name: s.name }));
  else room.markers = [];
  room.markers.sort((a, b) => a.t - b.t);
  return room;
}

function mendItem(i, v1, n, room) {
  const item = { ...i, x: finite(i.x, 120 + (n % 5) * 230), y: finite(i.y, 80 + Math.floor(n / 5) * 170), angle: finite(i.angle, 0), tags: Array.isArray(i.tags) ? i.tags : [] };
  if (item.kind === 'words' || item.kind === 'lyrics') {
    if (!Array.isArray(item.versions) || !item.versions.length) item.versions = [{ id: newId('v'), text: String(i.text || ''), created: i.created || Date.now() }];
    if (!item.versions.some((v) => v.id === item.active)) item.active = item.versions[item.versions.length - 1].id;
    item.text = item.versions.find((v) => v.id === item.active).text;
    item.anchor = item.anchor && (item.anchor.to === 'ruler' || item.anchor.to) ? { to: item.anchor.to, t: Math.max(0, finite(item.anchor.t, 0)), dx: finite(item.anchor.dx, 0), dy: finite(item.anchor.dy, -90) } : null;
    // A format 1 item placed in a section is hung on the ruler at that section's marker.
    if (v1 && i.section && room?.markers.some((m) => m.id === i.section)) item.anchor = { to: 'ruler', t: room.markers.find((m) => m.id === i.section).t, dx: (i.order || 0) * 30, dy: -110 };
  } else if (item.kind === 'memo') {
    if (!Array.isArray(item.takes)) item.takes = i.media ? [{ id: newId('t'), media: i.media, mime: i.mime || '', seconds: finite(i.seconds, 0), name: 'Take 1', created: i.created || Date.now() }] : [];
    if (!item.takes.some((t) => t.id === item.active)) item.active = item.takes[item.takes.length - 1]?.id || null;
    const t = item.takes.find((x) => x.id === item.active);
    if (t) { item.media = t.media; item.mime = t.mime; item.seconds = t.seconds; }
    item.lane = Math.max(0, Math.round(finite(item.lane, 0)));
    item.at = item.at == null ? null : Math.max(0, finite(item.at, 0));
    if (v1 && i.section && room?.markers.some((m) => m.id === i.section)) { item.at = room.markers.find((m) => m.id === i.section).t; item.lane = i.order || 0; }
  }
  if (v1) { delete item.section; delete item.order; }
  return item;
}
