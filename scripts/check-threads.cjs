// The browser engine's worker threads (M23), end to end in headless Chromium: the page opened
// with ?threads registers coi-sw.js, reloads once into cross-origin isolation, loads the threads
// build (ripple_wasm_threads.wasm) and starts its worker threads as Web Workers; the song plays.
// A page Flowstate opened (?from=...) is not isolated, and ?nothreads stays on one thread.
// Run from check-lite.cjs (checkThreads), or alone:
//   node scripts/check-threads.cjs [http://localhost:8765/app/web/]
const assert = require('node:assert/strict');

async function isolated(page) {
  // The first load registers the service worker and reloads: wait through the navigation.
  for (let i = 0; i < 100; i++) {
    try {
      if (await page.evaluate(() => window.crossOriginIsolated && !!window.ripple?.song)) return true;
    } catch { /* navigating */ }
    await page.waitForTimeout(200);
  }
  return false;
}

async function checkThreads(browser, url) {
  const ctx = await browser.newContext({ viewport: { width: 1400, height: 800 } });
  const errors = [];
  try {
    const page = await ctx.newPage();
    page.on('pageerror', (e) => errors.push(e.message));
    page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(m.text()); });
    await page.goto(`${url}?demo&threads`);
    assert.ok(await isolated(page), 'the page is cross-origin isolated after one reload');
    await page.waitForFunction(() => ripple.song.placed.size === 3, null, { timeout: 15000 });
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.threads?.workers > 0 && ripple.engine.spawn?.workers.length === ripple.engine.threads.workers, null, { timeout: 10000 });
    await page.waitForFunction(() => ripple.engine.status.position > 24000 && ripple.engine.status.master[0] > 0, null, { timeout: 10000 });
    const t = await page.evaluate(() => ({ workers: ripple.engine.threads.workers, depth: ripple.engine.threads.depth, started: ripple.engine.spawn.workers.length }));
    console.log(`  threads: ${t.workers} engine workers started as Web Workers, ${t.depth} blocks ahead; the song plays`);
    await page.keyboard.press('Space');
    // A Patch Effect (Pure Data, which lives on the AudioWorklet's thread alone) on track 1:
    // the threads build keeps the song there, and the patch plays as in the plain build (the
    // Gain patch at unity, then turned down).
    const level = () => page.evaluate(async () => {
      ripple.engine.seek?.(0);
      await ripple.engine.play?.();
      await new Promise((r) => setTimeout(r, 200));
      let top = 0;
      const t0 = performance.now();
      while (performance.now() - t0 < 700) { top = Math.max(top, ripple.engine.status.peaks[0] || 0); await new Promise((r) => setTimeout(r, 15)); }
      ripple.engine.stop?.();
      return top;
    });
    const plain = await level();
    assert.ok(plain > 0.02, `track 1 plays (${plain})`);
    await page.evaluate(() => ripple.song.change('Patch', (w, r) => ripple.L.addDevice(w, r, 0, 'pdEffect')));
    await page.waitForFunction(() => ['ready', 'missing'].includes(ripple.engine.pdStatus()), null, { timeout: 20000 });
    assert.equal(await page.evaluate(() => ripple.engine.pdStatus()), 'ready', 'Pd loads beside the threads build');
    const unity = await level();
    assert.ok(Math.abs(20 * Math.log10(Math.max(unity, 1e-6) / plain)) < 1, `the patch plays at unity on the threads build (${plain} → ${unity})`);
    await page.evaluate(async () => {
      const id = ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').id;
      await ripple.song.change('Patch gain', (w, r) => ripple.L.setDevice(w, r, 0, id, { p1: 0.5 }));
    });
    const down = await level();
    assert.ok(20 * Math.log10(Math.max(down, 1e-6) / plain) < -12, `the patch is heard on the threads build (${plain} → ${down})`);
    console.log(`  threads: a Patch Effect plays (Pd on the AudioWorklet's thread): ${plain.toFixed(3)} → ${unity.toFixed(3)} → ${down.toFixed(3)}`);
    // ?nothreads: the same tab, isolated, on one thread.
    await page.goto(`${url}?demo&threads&nothreads`);
    await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.status.position > 24000, null, { timeout: 10000 });
    assert.equal(await page.evaluate(() => ripple.engine.threads), null, '?nothreads: one thread');
    // Flowstate's hand-off: not isolated, so its opener stays.
    const flow = await ctx.newPage();
    await flow.goto(`${url}?from=flowstate`);
    await flow.waitForFunction(() => !!window.ripple, null, { timeout: 15000 });
    assert.equal(await flow.evaluate(() => window.crossOriginIsolated), false, 'a page Flowstate opened is left alone');
    assert.deepEqual(errors, []);
  } finally {
    await ctx.close();
  }
}

module.exports = { checkThreads };

if (require.main === module) {
  const { chromium } = require('playwright');
  (async () => {
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    try {
      await checkThreads(browser, process.argv[2] || 'http://localhost:8765/app/web/');
      console.log('threads: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
