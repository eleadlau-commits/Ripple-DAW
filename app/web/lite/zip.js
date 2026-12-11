// A minimal ZIP writer (stored, no compression: audio barely compresses), for a browser export
// of several files at once. Written from the format's published description (PKWARE's
// APPNOTE.TXT); file names in UTF-8.

const CRC_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();

export function crc32(bytes) {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = CRC_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

// files: [{ name, bytes: Uint8Array }] → the .zip's bytes. Names that repeat get " 2", " 3".
export function zip(files, date = new Date()) {
  const enc = new TextEncoder();
  const time = ((date.getHours() << 11) | (date.getMinutes() << 5) | (date.getSeconds() >> 1)) & 0xffff;
  const day = (((date.getFullYear() - 1980) << 9) | ((date.getMonth() + 1) << 5) | date.getDate()) & 0xffff;
  const seen = new Set();
  const entries = files.map((f) => {
    let name = f.name;
    for (let n = 2; seen.has(name.toLowerCase()); n++) name = f.name.replace(/(\.[^.]*)?$/, (ext) => ` ${n}${ext || ''}`);
    seen.add(name.toLowerCase());
    return { name: enc.encode(name), bytes: f.bytes, crc: crc32(f.bytes) };
  });
  const size = entries.reduce((n, e) => n + 30 + e.name.length + e.bytes.length + 46 + e.name.length, 22);
  const out = new Uint8Array(size);
  const dv = new DataView(out.buffer);
  let at = 0;
  const head = (e, central, offset) => {
    dv.setUint32(at, central ? 0x02014b50 : 0x04034b50, true); at += 4;
    if (central) { dv.setUint16(at, 20, true); at += 2; } // made by
    dv.setUint16(at, 20, true); at += 2; // version needed
    dv.setUint16(at, 0x0800, true); at += 2; // UTF-8 names
    dv.setUint16(at, 0, true); at += 2; // stored
    dv.setUint16(at, time, true); at += 2;
    dv.setUint16(at, day, true); at += 2;
    dv.setUint32(at, e.crc, true); at += 4;
    dv.setUint32(at, e.bytes.length, true); at += 4;
    dv.setUint32(at, e.bytes.length, true); at += 4;
    dv.setUint16(at, e.name.length, true); at += 2;
    dv.setUint16(at, 0, true); at += 2; // extra
    if (central) {
      dv.setUint16(at, 0, true); at += 2; // comment
      dv.setUint16(at, 0, true); at += 2; // disk
      dv.setUint16(at, 0, true); at += 2; // internal attributes
      dv.setUint32(at, 0, true); at += 4; // external attributes
      dv.setUint32(at, offset, true); at += 4;
    }
    out.set(e.name, at); at += e.name.length;
  };
  const offsets = entries.map((e) => {
    const o = at;
    head(e, false);
    out.set(e.bytes, at); at += e.bytes.length;
    return o;
  });
  const cdStart = at;
  entries.forEach((e, i) => head(e, true, offsets[i]));
  const cdSize = at - cdStart;
  dv.setUint32(at, 0x06054b50, true); at += 4;
  dv.setUint16(at, 0, true); at += 2; // this disk
  dv.setUint16(at, 0, true); at += 2; // the directory's disk
  dv.setUint16(at, entries.length, true); at += 2;
  dv.setUint16(at, entries.length, true); at += 2;
  dv.setUint32(at, cdSize, true); at += 4;
  dv.setUint32(at, cdStart, true); at += 4;
  dv.setUint16(at, 0, true); at += 2; // comment
  return out;
}

// Reads a stored ZIP's file names and bytes back (for tests and checks).
export function unzip(bytes) {
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const dec = new TextDecoder();
  const files = [];
  let at = 0;
  while (at + 4 <= bytes.length && dv.getUint32(at, true) === 0x04034b50) {
    const len = dv.getUint32(at + 18, true), nameLen = dv.getUint16(at + 26, true), extra = dv.getUint16(at + 28, true);
    const name = dec.decode(bytes.subarray(at + 30, at + 30 + nameLen));
    const start = at + 30 + nameLen + extra;
    files.push({ name, bytes: bytes.slice(start, start + len), crc: dv.getUint32(at + 14, true) });
    at = start + len;
  }
  return files;
}
