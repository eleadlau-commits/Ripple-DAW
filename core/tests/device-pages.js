// What the page knows of every device with a manifest (M28), as data: its kind (code, name, role,
// layout, params), its about, presets and check-lite hints, and what its settings maker makes of a
// fixed set of probe inputs (missing, out of range, the wrong type, random). device-pages.json
// was written from the hand-written modules before the manifests replaced them;
// device-manifests.test.js checks that the generated ones give the same.
//
//   node core/tests/device-pages.js > core/tests/device-pages.json   (only to start a new snapshot)

import { createHash } from 'node:crypto';

const lists = (layout) => (layout || []).map((e) => (Array.isArray(e) ? [e[0], [...e[1]]] : e));

// Every leaf of a settings object, as a dotted path ('amp.attack', 'heads.2.pan').
function leaves(o, p = '', out = []) {
  if (o && typeof o === 'object' && !Array.isArray(o) && Object.keys(o).length && p.split('.').length < 4) {
    for (const k of Object.keys(o)) leaves(o[k], p ? `${p}.${k}` : k, out);
  } else if (Array.isArray(o) && o.length && o.every((e) => e && typeof e === 'object' && !Array.isArray(e))) {
    o.forEach((e, i) => leaves(e, `${p}.${i}`, out));
  } else out.push(p);
  return out;
}
function setPath(x, path, v, arrays = true) {
  const seg = path.split('.');
  let o = x;
  for (let i = 0; i < seg.length - 1; i++) {
    if (o[seg[i]] == null) o[seg[i]] = arrays && /^\d+$/.test(seg[i + 1]) ? [] : {};
    o = o[seg[i]];
  }
  o[seg[seg.length - 1]] = v;
}

// The probe inputs for a kind: nothing, every field at one odd value, each choice's entries as
// text and as numbers, each entry alone, and twelve random mixes
// (choices from their lists, flags, numbers far in and out of range). Deterministic.
export function probes(layout, def) {
  let seed = 12345;
  const rnd = () => (seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648;
  const paths = [...new Set([...leaves(def), ...lists(layout).map((e) => (Array.isArray(e) ? e[0] : e))])];
  const choice = Object.fromEntries(lists(layout).filter(Array.isArray));
  const fixed = [1e9, -1e9, 'garbage', true, false, null, 0.37, 2.5, 7.77, -3.3, '1', 0, 1, -1, 100, 0.5, 12.6, 1000.4];
  const out = [{}];
  for (const v of fixed) {
    const x = {};
    for (const p of paths) setPath(x, p, v);
    out.push(x);
  }
  // Lists saved as objects ({ 0: .., 1: .. }), which are not lists.
  {
    const x = {};
    for (const p of paths) setPath(x, p, 0.37, false);
    out.push(x);
  }
  // Each choice's entry alone, the rest missing (a default that follows a choice: a drum voice's).
  for (const [p, list] of Object.entries(choice)) {
    for (const e of list.slice(0, 24)) {
      const x = {};
      setPath(x, p, e);
      out.push(x);
    }
  }
  // Each choice's entries written as text and as numbers ('48' and 48).
  for (let n = 0; n < 6; n++) {
    for (const asNumber of [false, true]) {
      const x = {};
      for (const [p, list] of Object.entries(choice)) {
        const e = list[n % list.length];
        setPath(x, p, asNumber && Number.isFinite(Number(e)) ? Number(e) : String(e));
      }
      out.push(x);
    }
  }
  for (let n = 0; n < 12; n++) {
    const x = {};
    for (const p of paths) {
      const r = rnd();
      let v;
      if (choice[p] && r < 0.5) v = choice[p][Math.floor(rnd() * choice[p].length)];
      else if (r < 0.6) v = rnd() < 0.5;
      else if (r < 0.9) v = Math.round((rnd() * 400 - 200) * 1000) / 1000;
      else v = Math.round(rnd() * 20000);
      setPath(x, p, v);
    }
    out.push(x);
  }
  return out;
}

const hash = (v) => createHash('sha256').update(JSON.stringify(v)).digest('hex').slice(0, 16);

// The page's data for every device and instrument in `keys` (all with a parameters' holder
// when none are given): defaults written out, every probe's result as a hash of its JSON (so
// the order of the settings' keys counts too).
export function pages(R, keys = null) {
  const out = { devices: {}, instruments: {} };
  const want = (k) => !keys || keys.includes(k);
  for (const [key, m] of Object.entries(R.DEVICE_MODULES)) {
    if (!want(key)) continue;
    const k = m.kind;
    const def = k.settings({});
    out.devices[key] = {
      code: k.code, name: k.name, role: k.role, modulator: !!k.modulator, layout: lists(k.layout), params: k.params || [],
      about: m.about ?? null, presets: m.presets ?? null, heard: m.check?.heard ?? null, card: m.check?.card ?? null,
      defaults: def,
      probes: probes(k.layout, def).map((x) => hash(k.settings(x))),
    };
  }
  for (const [key, m] of Object.entries(R.INSTRUMENTS)) {
    if (!m.device || !want(key)) continue;
    const def = m.of({});
    const k = R.DEVICE_KINDS[key];
    const xs = probes(m.device.layout, def);
    out.instruments[key] = {
      code: m.code, name: m.name, about: m.about ?? null, tags: m.tags ?? null, presets: m.presets ?? null, heard: m.check?.heard ?? null,
      kind: { code: k.code, name: k.name, role: k.role, layout: lists(k.layout), params: k.params || [] },
      defaults: def,
      deviceDefaults: k.settings({}),
      probes: xs.map((x) => hash(m.of(x))),
      floats: xs.map((x) => hash(m.floats ? m.floats(m.of(x)) : null)),
    };
  }
  return out;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const R = await import('../devices/index.js');
  await import('../lite.js');
  process.stdout.write(`${JSON.stringify(pages(R), null, 1)}\n`);
}
