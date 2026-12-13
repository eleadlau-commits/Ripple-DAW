// What each device is for, in a paragraph, and the device reference the Help panel (app/web/lite/
// help.js) and docs/manual/device-reference.md are made from. A device in a module of its own
// carries its paragraph as `about` on its entry (registerDevice, registerInstrument); the kinds
// core/lite.js writes itself (the first effects, the MIDI effects, the racks and the first six
// instruments) have theirs in their manifests (core/devices/legacy.js), the plug-in's here.
// core/tests/registry.test.js checks every device has one.
//
// Imports only the registry and the legacy kinds' generated modules, so it loads in node; the
// built-in kinds are there once core/lite.js has been imported.

import { DEVICE_KINDS, DEVICE_MODULES, INSTRUMENTS } from './registry.js';
import { LEGACY } from './legacy.js';

// The built-in kinds' paragraphs, by key.
export const BUILTIN_ABOUT = {
  // The legacy kinds' are their manifests' (core/devices/legacy.js).
  ...Object.fromEntries(Object.entries(LEGACY).map(([k, m]) => [k, m.default.about])),
  plugin: 'A VST3 plug-in. Plug-ins play in the desktop app, which finds them in the usual VST3 folder; the browser keeps them in the song but cannot play them. Click a plug-in’s name for its parameters, or Edit for its own window.',
};
// A track’s instrumentKind for the Drum Rack is `drums`; its device kind is `drumRack`.
BUILTIN_ABOUT.drums = BUILTIN_ABOUT.drumRack;

// A device's paragraph: its module's, else its instrument entry's, else the built-in one; '' for
// a key nobody knows.
export function aboutOf(key) {
  return DEVICE_MODULES[key]?.about || INSTRUMENTS[key]?.about || BUILTIN_ABOUT[key] || '';
}

// Every device the reference lists: each kind in DEVICE_KINDS, and each instrument that is not
// also a kind (the Drum Rack's `drums`, the six first instruments' are kinds already).
export function deviceKeys() {
  const keys = Object.keys(DEVICE_KINDS);
  for (const k of Object.keys(INSTRUMENTS)) if (!DEVICE_KINDS[k] && !(k === 'drums' && DEVICE_KINDS.drumRack)) keys.push(k);
  return keys;
}

// What sort of device it is, as the reference groups them.
export const GROUPS = [['instrument', 'Instruments'], ['audio', 'Audio effects'], ['midi', 'MIDI effects'], ['rack', 'Racks'], ['plugin', 'Plug-ins']];
export function groupOf(key) {
  const k = DEVICE_KINDS[key];
  if (INSTRUMENTS[key] || k?.role === 'instrument') return 'instrument';
  if (k?.role === 'midi') return 'midi';
  if (k?.role === 'rack' || k?.role === 'instrumentRack' || k?.role === 'midiRack') return 'rack';
  if (k?.role === 'plugin') return 'plugin';
  return 'audio';
}
export const nameOf = (key) => DEVICE_KINDS[key]?.name || INSTRUMENTS[key]?.name || key;
// True for a device that plays only in the desktop app.
// (Outboard gear, control voltages and VST3 plug-ins go through the desktop app's interface.)
export const desktopOnly = (key) => !!INSTRUMENTS[key]?.desktop || !!DEVICE_MODULES[key]?.desktop || /^(externalFx|externalInstrument|plugin|cv[A-Z]\w*)$/.test(key);

// The anchor a heading gets on GitHub (and in the Help panel): lower case, spaces to dashes, all
// but letters, digits, dashes and underscores dropped.
export const slug = (text) => String(text).trim().toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, '').replace(/\s/g, '-');

// A parameter's range as text: "20 to 20000 Hz".
const fmt = (v) => (Math.abs(v) >= 100 || Number.isInteger(v) ? String(Math.round(v * 100) / 100) : String(Number(v.toPrecision(3))));
function rangeText(p) {
  return `${fmt(p.min)} to ${fmt(p.max)}${p.unit === '°' ? '°' : p.unit ? ` ${p.unit}` : ''}`;
}
// The automatable parameters' lines, their names without the device's own name, numbered runs
// ("Macro 1" ... "Macro 32") as one line.
export function paramLines(key, params) {
  const name = nameOf(key);
  const strip = (n) => {
    const s = n.startsWith(`${name} `) ? n.slice(name.length + 1) : n;
    return s.charAt(0).toUpperCase() + s.slice(1);
  };
  const out = [];
  for (let i = 0; i < params.length; i++) {
    const p = params[i];
    const m = /^(.*?)(\d+)$/.exec(strip(p.name));
    let j = i;
    if (m) while (j + 1 < params.length && strip(params[j + 1].name) === `${m[1]}${Number(m[2]) + (j + 1 - i)}` && params[j + 1].min === p.min && params[j + 1].max === p.max) j++;
    if (j > i + 1) {
      out.push(`${m[1]}${m[2]} to ${Number(m[2]) + (j - i)}: ${rangeText(p)}`);
      i = j;
    } else out.push(`${strip(p.name)}: ${rangeText(p)}`);
  }
  return out;
}

// One device's section of the reference, in Markdown. `params(key)` lists its automatable
// parameters (core/lite.js kindParams).
export function deviceMarkdown(key, params = () => []) {
  const lines = [`### ${nameOf(key)}`, '', aboutOf(key)];
  const ps = paramLines(key, safe(() => params(key)) || []);
  if (ps.length) lines.push('', 'Parameters you can automate, map and modulate:', '', ...ps.map((p) => `- ${p}`));
  const presets = DEVICE_MODULES[key]?.presets || INSTRUMENTS[key]?.presets || [];
  if (presets.length) lines.push('', `Presets: ${presets.map((p) => p[0]).join(', ')}.`);
  return lines.join('\n');
}
function safe(fn) { try { return fn(); } catch { return null; } }

// The whole reference, in Markdown: docs/manual/device-reference.md is this text.
export function referenceMarkdown(params = () => []) {
  const keys = deviceKeys();
  const out = [
    '# Device reference',
    '',
    'Every device Ripple Workspace has, by kind. This page is made from the devices themselves (`node scripts/manual.mjs` writes it), so it always matches the app. In the app, press F1 with a device picked to open its entry. See [Devices](devices.md) for how chains work.',
  ];
  for (const [group, title] of GROUPS) {
    const list = keys.filter((k) => groupOf(k) === group).sort((a, b) => nameOf(a).localeCompare(nameOf(b)));
    if (!list.length) continue;
    out.push('', `## ${title}`);
    for (const k of list) out.push('', deviceMarkdown(k, params));
  }
  return `${out.join('\n')}\n`;
}
