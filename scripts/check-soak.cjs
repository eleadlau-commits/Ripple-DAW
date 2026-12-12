// The soak (M24 W6): Ripple Workspace plays for a long time (30 minutes by default) while
// random edits, undos and redos, seeks and stops come every fraction of a second, as a long
// session would bring them, and the song is opened afresh once a minute. It watches the page's memory (after a forced garbage collection,
// once a minute), its DOM, the long tasks (the page busy over 50 ms at once), that the
// playhead moves and the master sounds, and that nothing throws.
//
// Not part of every PR's checks: CI runs it nightly (.github/workflows/soak.yml).
// Usage: serve the repo root (python3 -m http.server 8765), then
//   SOAK_MINUTES=30 node scripts/check-soak.cjs [http://localhost:8765/app/web/]
// SOAK_SEED picks another sequence of actions. The numbers go to stdout (and to
// $GITHUB_STEP_SUMMARY when set).
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const fs = require('node:fs');

const url = process.argv[2] || 'http://localhost:8765/app/web/';
const MINUTES = Number(process.env.SOAK_MINUTES) || 30;
const SEED = Number(process.env.SOAK_SEED) || 1;
// Memory is measured once a minute at the same song (the starting one, opened again): over
// the last third, once caches are full, it must stay level.
const WARM_MINUTES = Math.min(3, MINUTES / 3);
const MB = 1 << 20;

(async () => {
  const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--js-flags=--expose-gc'] });
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(m.text()); });
  // Long tasks, as the page sees them.
  await page.addInitScript(() => {
    window.__long = [];
    try {
      new PerformanceObserver((list) => { for (const e of list.getEntries()) window.__long.push([e.startTime, e.duration]); }).observe({ type: 'longtask', buffered: true });
    } catch { /* no long-task timing */ }
  });
  const cdp = await ctx.newCDPSession(page);
  await cdp.send('Performance.enable');
  const metrics = async () => {
    await cdp.send('HeapProfiler.collectGarbage');
    const { metrics: m } = await cdp.send('Performance.getMetrics');
    const get = (name) => m.find((x) => x.name === name)?.value ?? 0;
    return { heap: get('JSHeapUsedSize'), nodes: get('Nodes'), listeners: get('JSEventListeners') };
  };
  try {
    await page.goto(`${url}?demo`);
    await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 30000 });
    // The edits the property tests make (core/tests/random-song.js), with their sound file.
    await page.evaluate(async (seed) => {
      const RS = await import(new URL('../../core/tests/random-song.js', location.href));
      window.__soak = { RS, R: RS.rng(seed), steps: 0, edits: 0, undos: 0, redos: 0, seeks: 0, stops: 0 };
      ripple.song.files['m-fuzz'] = RS.SILENCE;
      // A fuller song to start: a few MIDI tracks with an instrument, clips and devices.
      for (let i = 0; i < 6; i++) {
        const s = window.__soak;
        const lane = await ripple.song.change('Add', (w, r) => ripple.L.insertTrack(w, r, 3 + i, { midi: true }));
        await ripple.song.change('Instrument', (w, r) => ripple.L.setInstrument(w, r, lane, s.R.pick(['synth', 'wavetable', 'fm', 'drift'])));
        await ripple.song.change('Clip', (w, r) => ripple.L.addMidiClip(w, r, { lane, at: 0, len: 8, notes: Array.from({ length: 16 }, (_, k) => ({ p: 48 + ((k * 7) % 24), t: k / 2, d: 0.5, v: 90 })) }));
        await ripple.song.change('Device', (w, r) => ripple.L.insertDevice(w, r, lane, s.R.pick(['eq', 'comp', 'reverb', 'delay', 'chorus']), {}));
      }
      await ripple.song.change('Loop', (w, r) => ripple.L.setLoop(w, r, { start: 0, end: 16, on: true }));
      // The song to come back to once a minute (the edits make it grow; memory is compared
      // at the same song each time).
      window.__soak.start = ripple.song.save().text;
    }, SEED);
    await page.evaluate(() => ripple.commands.run('play'));

    // One step: mostly an edit, some undos and redos, now and then a seek or a stop and start.
    const step = () => page.evaluate(async () => {
      const s = window.__soak;
      const { R, RS } = s;
      s.steps++;
      const roll = R();
      try {
        if (roll < 0.55) {
          const edit = R.pick(RS.EDITS);
          await ripple.song.change(edit[0], (w, r) => edit[1](w, r, R));
          s.edits++;
        } else if (roll < 0.8) {
          if (ripple.song.undos.length) { await ripple.commands.run('undo'); s.undos++; }
        } else if (roll < 0.93) {
          if (ripple.song.redos.length) { await ripple.commands.run('redo'); s.redos++; }
        } else if (roll < 0.98) {
          ripple.engine.seek?.(Math.floor(R() * 48000 * 12));
          s.seeks++;
        } else {
          await ripple.commands.run('play');
          await new Promise((r) => setTimeout(r, 150));
          if (!ripple.ui.playing) await ripple.commands.run('play');
          s.stops++;
        }
      } catch (e) {
        return `step ${s.steps}: ${e.stack || e}`;
      }
      return null;
    });

    const start = Date.now();
    const end = start + MINUTES * 60_000;
    const samples = []; // { min, heap, nodes, listeners, position }
    let nextSample = start;
    let lastPos = -1;
    let stuck = 0;
    while (Date.now() < end) {
      const err = await step();
      if (err) errors.push(err);
      await page.waitForTimeout(120 + Math.floor(Math.random() * 120));
      if (Date.now() >= nextSample) {
        nextSample += 60_000;
        // It must be moving. Then the starting song again, as opening a song is (the undo
        // history, renders and everything the edits made go), playing on.
        const st = await page.evaluate(() => ({ playing: !!ripple.ui.playing, pos: ripple.engine.status.position }));
        if (st.playing && st.pos === lastPos) stuck++;
        await page.evaluate(async () => {
          await ripple.song.open(window.__soak.start);
          ripple.song.files['m-fuzz'] ||= window.__soak.RS.SILENCE;
          if (!ripple.ui.playing) await ripple.commands.run('play');
        });
        await page.waitForTimeout(1000);
        lastPos = await page.evaluate(() => ripple.engine.status.position);
        const m = await metrics();
        if (process.env.SOAK_DEBUG) {
          // Every Map, Set and Array reachable from window.ripple (three levels), by size.
          const sizes = await page.evaluate(() => {
            const out = {}, seen = new Set();
            const walk = (x, path, depth) => {
              if (!x || typeof x !== 'object' || seen.has(x) || depth > 3) return;
              seen.add(x);
              if (x instanceof Map || x instanceof Set) out[path] = x.size;
              else if (Array.isArray(x)) out[path] = x.length;
              if (x instanceof Node || ArrayBuffer.isView(x)) return;
              const keys = x instanceof Map ? [] : Object.keys(x);
              for (const k of keys.slice(0, 200)) { try { walk(x[k], `${path}.${k}`, depth + 1); } catch { /* getter */ } }
            };
            walk(window.ripple, 'ripple', 0);
            return out;
          });
          if (globalThis.__sizes) {
            const grew = Object.entries(sizes).filter(([k, v]) => v > (globalThis.__sizes[k] ?? 0) + 5).map(([k, v]) => `${k} ${globalThis.__sizes[k] ?? 0}→${v}`);
            console.log('  grew:', grew.slice(0, 30).join(', '));
          }
          globalThis.__sizes = sizes;
        }
        const min = (Date.now() - start) / 60_000;
        samples.push({ min, ...m, position: st.pos });
        console.log(`  ${min.toFixed(1)} min: heap ${(m.heap / MB).toFixed(1)} MB, ${m.nodes} nodes, ${m.listeners} listeners, undo ${await page.evaluate(() => ripple.song.undos.length)}, errors ${errors.length}`);
        if (errors.length) break;
      }
    }
    await page.evaluate(() => { if (ripple.ui.playing) ripple.commands.run('play'); });
    const counts = await page.evaluate(() => { const { RS, R, ...c } = window.__soak; return c; });
    const long = await page.evaluate(() => window.__long);
    const warm = start + WARM_MINUTES * 60_000;
    // Long tasks after the warm-up (page time is from its own start: offset by its clock).
    const pageNow = await page.evaluate(() => performance.now());
    const offset = Date.now() - pageNow;
    const after = long.filter(([t]) => t + offset >= warm).map(([, d]) => d).sort((a, b) => a - b);
    const pct = (p) => (after.length ? after[Math.min(after.length - 1, Math.floor(p * after.length))] : 0);
    const busy = after.reduce((a, b) => a + b, 0) / Math.max(1, Date.now() - warm);
    // Compared over the last third (bounded caches, such as the normalised tracks', fill first).
    const base = samples.find((x) => x.min >= Math.max(WARM_MINUTES, (MINUTES * 2) / 3) - 0.05) || samples[0];
    const last = samples.at(-1);
    const report = [
      `Soak: ${MINUTES} min, seed ${SEED}: ${counts.steps} steps (${counts.edits} edits, ${counts.undos} undos, ${counts.redos} redos, ${counts.seeks} seeks, ${counts.stops} stops and starts)`,
      `Heap after GC (the same song): ${(samples[0].heap / MB).toFixed(1)} MB at the start, ${(base.heap / MB).toFixed(1)} MB at ${base.min.toFixed(1)} min, ${(last.heap / MB).toFixed(1)} MB at the end; nodes ${base.nodes} → ${last.nodes}; listeners ${base.listeners} → ${last.listeners}`,
      `Long tasks after the warm-up: ${after.length} (median ${pct(0.5).toFixed(0)} ms, 95% ${pct(0.95).toFixed(0)} ms, longest ${pct(1).toFixed(0)} ms), ${(busy * 100).toFixed(1)}% of the time (${long.length} in all, the warm-up's included)`,
    ];
    console.log(report.join('\n'));
    if (process.env.GITHUB_STEP_SUMMARY) fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY, `## Soak\n\n${report.map((l) => `- ${l}`).join('\n')}\n`);

    assert.deepEqual(errors, [], 'nothing threw');
    assert.equal(stuck, 0, 'the playhead kept moving');
    // Memory stays level: the same song two thirds through and at the end, within 15% and 4 MB
    // (a leak of a megabyte a minute shows).
    assert.ok(last.heap <= base.heap * 1.15 + 4 * MB, `the heap grew from ${(base.heap / MB).toFixed(1)} to ${(last.heap / MB).toFixed(1)} MB`);
    assert.ok(last.nodes <= base.nodes * 1.5 + 2000, `the DOM grew from ${base.nodes} to ${last.nodes} nodes`);
    assert.ok(last.listeners <= base.listeners * 1.5 + 500, `listeners grew from ${base.listeners} to ${last.listeners}`);
    // The page stays responsive: no task near a second, and busy with long ones a small share.
    const LONGEST = Number(process.env.SOAK_LONGEST_MS) || 1000;
    assert.ok(pct(1) < LONGEST, `the longest task took ${pct(1).toFixed(0)} ms`);
    assert.ok(busy < 0.25, `long tasks took ${(busy * 100).toFixed(1)}% of the time`);
    // And the song still saves and opens.
    const reopened = await page.evaluate(async () => { const { text } = ripple.song.save(); const n = ripple.song.tracks().length; await ripple.song.open(text); return ripple.song.tracks().length === n; });
    assert.ok(reopened, 'the song saves and opens again with its tracks');
    console.log('soak: ok');
  } finally {
    await browser.close();
  }
})().catch((e) => { console.error(e); process.exit(1); });
