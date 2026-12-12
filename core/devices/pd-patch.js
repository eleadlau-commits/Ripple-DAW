// What the three patch devices share (Patch Effect, Patch MIDI Effect, Patch Instrument: engine
// src/kinds/pd_*.rs, ripple-pd): a Pure Data patch kept in the device's settings, its number,
// its parameters, and the factory patches.
//
// A device's settings:  { patch: { name: 'Gain.pd', text: '#N canvas ...' }, p1..p16 (0..1) }
//   patch.name  the file's name in the song's Patches folder (the desktop app writes it there
//               to open in Pd, and reads it back)
//   patch.text  the patch itself: the song carries it, so the song needs no outside file
//   patch.files the abstractions it uses, when it uses any: { 'name.pd': text } (an object
//               [name] in the patch is the patch name.pd). The song carries them too; the
//               desktop app writes them into the Patches folder beside the patch, and reads
//               back any that Pd saves there for it (app/web/lite/pd-card.js)
//   pN          parameter N's position along its range (what automation, macros, clip envelopes
//               and modulators move); the patch's own value is min + pN × (max − min)
//
// A patch's parameters are its `[r param-NAME]` receivers in the order they first appear (up to
// 16), each with the range a comment `param NAME MIN MAX [DEFAULT [UNIT]]` gives it (else 0..1).
// The engine reads the same things from the same text (ripple-pd's patch.rs).
import { num, clamp, kp } from './registry.js';

export { num };

export const MAX_PARAMS = 16;
export const PARAM_FIELDS = Array.from({ length: MAX_PARAMS }, (_, i) => `p${i + 1}`);
// The patch's number in the engine's numbers: four numbers of 16 bits.
export const HASH_FIELDS = ['patch0', 'patch1', 'patch2', 'patch3'];
// The kinds' automatable parameters: named by the patch on the card and in automation lanes
// (patchParamName).
export const PATCH_PARAMS = PARAM_FIELDS.map((f, i) => kp(f, `Parameter ${i + 1}`, 0, 1));

// A Pd file's messages (split at unescaped semicolons), each as its words (a comma is a word of
// its own; `\;`, `\,`, `\$` and `\ ` are read as themselves).
export function pdMessages(text) {
  const out = [];
  let words = [], word = '';
  const end = () => { if (word) { words.push(word); word = ''; } };
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '\\') { if (i + 1 < text.length) word += text[++i]; }
    else if (c === ';') { end(); if (words.length) out.push(words); words = []; }
    else if (c === ',') { end(); words.push(','); }
    else if (/\s/.test(c)) end();
    else word += c;
  }
  end();
  if (words.length) out.push(words);
  return out;
}

const finite = (s) => { const v = Number(s); return s != null && s !== '' && Number.isFinite(v) ? v : null; };

// A patch's parameters: [{ name, min, max, default, unit }], as ripple-pd's patch::params.
const PARAMS_MEMO = new Map();
export function pdParams(text) {
  if (typeof text !== 'string') return [];
  const memo = PARAMS_MEMO.get(text);
  if (memo) return memo;
  const msgs = pdMessages(text);
  const names = [];
  for (const m of msgs) {
    if (m.length >= 6 && m[0] === '#X' && m[1] === 'obj' && (m[4] === 'r' || m[4] === 'receive') && m[5].startsWith('param-')) {
      const name = m[5].slice(6);
      if (name && !names.includes(name) && names.length < MAX_PARAMS) names.push(name);
    }
  }
  const out = names.map((name) => {
    let d = msgs.find((m) => m.length >= 6 && m[0] === '#X' && m[1] === 'text' && m[4] === 'param' && m[5] === name);
    let min = 0, max = 1, def = null, unit = '';
    if (d) {
      const comma = d.indexOf(',');
      if (comma >= 0) d = d.slice(0, comma);
      const a = finite(d[6]), b = finite(d[7]);
      if (a != null && b != null && a !== b) { min = a; max = b; }
      def = finite(d[8]);
      unit = d[9] ?? '';
    }
    const lo = Math.min(min, max), hi = Math.max(min, max);
    return { name, min, max, default: def == null ? min : clamp(def, lo, hi), unit };
  });
  if (PARAMS_MEMO.size > 64) PARAMS_MEMO.clear();
  PARAMS_MEMO.set(text, out);
  return out;
}

// The patch's number: FNV-1a (64 bits) of its text's UTF-8 bytes, as ripple-pd's patch::hash.
const HASH_MEMO = new Map();
export function pdHash(text) {
  const memo = HASH_MEMO.get(text);
  if (memo != null) return memo;
  let h = 0xcbf29ce484222325n;
  for (const b of new TextEncoder().encode(text)) h = ((h ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
  if (HASH_MEMO.size > 64) HASH_MEMO.clear();
  HASH_MEMO.set(text, h);
  return h;
}
// What the engine is given for a patch (ripple_pd::patch::split): its text, then for each
// abstraction it carries a NUL, the file's name, a NUL and its text (in name order). A patch
// with none is its text alone, so its number is its text's.
export function patchSource(patch) {
  const text = typeof patch === 'string' ? patch : patch?.text;
  if (typeof text !== 'string' || !text) return '';
  const files = typeof patch === 'object' ? patch.files : null;
  const names = files ? Object.keys(files).sort() : [];
  return names.length ? text + names.map((n) => `\0${n}\0${files[n]}`).join('') : text;
}

// The number as the engine reads it: four numbers of 16 bits, low first (all 0: no patch). Of
// a patch ({ text, files }) or a patch's text.
export const hashFloats = (x) => {
  const text = patchSource(x);
  if (!text) return [0, 0, 0, 0];
  const h = pdHash(text);
  return [0, 1, 2, 3].map((i) => Number((h >> BigInt(16 * i)) & 0xffffn));
};

// A parameter's own value at position `share` (0..1).
export const paramValue = (p, share) => p.min + clamp(num(share, 0), 0, 1) * (p.max - p.min);
// Where a value sits along a parameter's range.
export const paramShare = (p, v) => (p.max === p.min ? 0 : clamp((v - p.min) / (p.max - p.min), 0, 1));

// A file name for the Patches folder (no folders, ends in .pd).
export function patchName(name) {
  const base = String(name || 'Patch').split(/[\\/]/).pop().replace(/[<>:"|?*\u0000-\u001f]+/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 60);
  const stem = base.replace(/\.pd$/i, '').replace(/[. ]+$/, '') || 'Patch';
  return `${stem}.pd`;
}

// The abstractions a patch carries, made valid: { 'name.pd': text } (names as patchName
// makes them, texts without a NUL, at most 64 files and 4 MB), or undefined for none.
export function filesOf(x) {
  if (!x || typeof x !== 'object' || Array.isArray(x)) return undefined;
  const out = {};
  let n = 0, size = 0;
  for (const [k, v] of Object.entries(x)) {
    if (typeof v !== 'string' || v.includes('\0') || n >= 64 || (size += v.length) > 4_000_000) continue;
    const name = patchName(k);
    if (name !== k) continue;
    out[name] = v;
    n++;
  }
  return n ? out : undefined;
}

// A saved patch, made valid.
export function patchOf(x, d) {
  const usesOwn = typeof x?.text === 'string' && x.text.length <= 1_000_000;
  const text = usesOwn ? x.text : d.text;
  const out = { name: patchName(typeof x?.name === 'string' ? x.name : d.name), text };
  const files = filesOf(usesOwn ? x.files : d.files);
  if (files) out.files = files;
  return out;
}

// A device's settings: its patch and each parameter's position (a new device starts at the
// patch's defaults).
export function patchSettingsOf(x, d) {
  const patch = patchOf(x?.patch, d);
  const params = pdParams(patch.text);
  const out = { patch };
  PARAM_FIELDS.forEach((f, i) => {
    const p = params[i];
    out[f] = clamp(num(x?.[f], p ? paramShare(p, p.default) : 0), 0, 1);
  });
  return out;
}

// The settings for a newly loaded patch (with the abstractions it carries, if any): its
// parameters at its defaults.
export function withPatch(name, text, files) {
  const params = pdParams(text);
  const out = { patch: { name: patchName(name), text } };
  const f = filesOf(files);
  if (f) out.patch.files = f;
  PARAM_FIELDS.forEach((f, i) => { out[f] = params[i] ? paramShare(params[i], params[i].default) : 0; });
  return out;
}

// What a parameter field is called on this device: its patch's name for it.
export function patchParamName(d, field) {
  const i = PARAM_FIELDS.indexOf(field);
  const p = i >= 0 ? pdParams(d?.patch?.text)[i] : null;
  return p ? p.name : null;
}

// ---- Factory patches (each loads without errors in Pd: ripple-pd's tests read this file) ----

export const PATCHES = {
  gain: ['Gain.pd', `#N canvas 0 50 520 320 12;
#X obj 30 30 adc~ 1 2;
#X obj 30 120 *~;
#X obj 120 120 *~;
#X obj 220 30 r param-gain;
#X obj 220 60 dbtorms;
#X obj 30 180 dac~ 1 2;
#X text 30 230 param gain 40 112 100 dB;
#X text 30 260 Input times a gain (100 dB in Pd is unity).;
#X connect 0 0 1 0;
#X connect 0 1 2 0;
#X connect 3 0 4 0;
#X connect 4 0 1 1;
#X connect 4 0 2 1;
#X connect 1 0 5 0;
#X connect 2 0 5 1;
`],
  tremolo: ['Tremolo.pd', `#N canvas 0 50 560 360 12;
#X obj 30 30 adc~ 1 2;
#X obj 250 30 osc~ 4;
#X obj 330 0 r param-rate;
#X obj 250 60 *~ 0.5;
#X obj 250 90 +~ 0.5;
#X obj 250 120 *~;
#X obj 330 90 r param-depth;
#X obj 250 150 *~ -1;
#X obj 250 180 +~ 1;
#X obj 30 210 *~;
#X obj 120 210 *~;
#X obj 30 260 dac~ 1 2;
#X text 30 300 param rate 0.1 20 4 Hz;
#X text 30 320 param depth 0 1 0.5;
#X connect 2 0 1 0;
#X connect 1 0 3 0;
#X connect 3 0 4 0;
#X connect 4 0 5 0;
#X connect 6 0 5 1;
#X connect 5 0 7 0;
#X connect 7 0 8 0;
#X connect 0 0 9 0;
#X connect 0 1 10 0;
#X connect 8 0 9 1;
#X connect 8 0 10 1;
#X connect 9 0 11 0;
#X connect 10 0 11 1;
`],
  lowpass: ['Low Pass.pd', `#N canvas 0 50 520 320 12;
#X obj 30 30 adc~ 1 2;
#X obj 30 90 lop~ 2000;
#X obj 120 90 lop~ 2000;
#X obj 220 30 r param-cutoff;
#X obj 30 150 dac~ 1 2;
#X text 30 200 param cutoff 50 15000 2000 Hz;
#X connect 0 0 1 0;
#X connect 0 1 2 0;
#X connect 3 0 1 1;
#X connect 3 0 2 1;
#X connect 1 0 4 0;
#X connect 2 0 4 1;
`],
  transpose: ['Transpose.pd', `#N canvas 0 50 520 320 12;
#X obj 30 30 notein;
#X obj 30 90 +;
#X obj 120 30 r param-shift;
#X obj 30 150 noteout;
#X text 30 200 param shift -24 24 0 st;
#X connect 0 0 1 0;
#X connect 2 0 1 1;
#X connect 1 0 3 0;
#X connect 0 1 3 1;
#X connect 0 2 3 2;
`],
  octaves: ['Octave Doubler.pd', `#N canvas 0 50 520 320 12;
#X obj 30 30 notein;
#X obj 30 150 noteout;
#X obj 150 90 +;
#X obj 220 30 r param-interval;
#X obj 150 150 noteout;
#X text 30 200 param interval 0 24 12 st;
#X connect 0 0 1 0;
#X connect 0 1 1 1;
#X connect 0 2 1 2;
#X connect 0 0 2 0;
#X connect 3 0 2 1;
#X connect 2 0 4 0;
#X connect 0 1 4 1;
#X connect 0 2 4 2;
`],
  monoSynth: ['Mono Synth.pd', `#N canvas 0 50 600 420 12;
#X obj 30 30 notein;
#X obj 30 60 mtof;
#X obj 30 90 phasor~;
#X obj 30 120 -~ 0.5;
#X obj 160 60 / 127;
#X obj 160 90 pack 0 20;
#X obj 160 120 line~;
#X obj 30 160 *~;
#X obj 30 190 lop~ 2000;
#X obj 30 220 *~;
#X obj 30 260 dac~ 1 2;
#X obj 260 60 r param-time;
#X obj 120 160 r param-cutoff;
#X obj 120 190 r param-level;
#X text 30 300 param cutoff 100 8000 2000 Hz;
#X text 30 320 param level 0 1 0.5;
#X text 30 340 param time 1 500 20 ms;
#X connect 0 0 1 0;
#X connect 1 0 2 0;
#X connect 2 0 3 0;
#X connect 0 1 4 0;
#X connect 4 0 5 0;
#X connect 5 0 6 0;
#X connect 11 0 5 1;
#X connect 3 0 7 0;
#X connect 6 0 7 1;
#X connect 7 0 8 0;
#X connect 12 0 8 1;
#X connect 8 0 9 0;
#X connect 13 0 9 1;
#X connect 9 0 10 0;
#X connect 9 0 10 1;
`],
};

// A patch's settings from the factory patches.
export const factory = (key) => withPatch(...PATCHES[key]);
