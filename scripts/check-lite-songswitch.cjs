// check-lite's big-song check for the song in Rust (M28, docs/song.md phase 2), in a page of
// its own: 12,000 audio clips added one at a time to the demo song, each its own undo step,
// the engine kept in step after each (the real page: Rust's command, the page's copy, the
// sync, the redraw). Called from check-lite.cjs: require('./check-lite-songswitch.cjs')(browser,
// url, errors); or alone: node scripts/check-lite-songswitch.cjs http://localhost:PORT/app/web/
const assert = require('node:assert/strict');

const N = 12000;

async function checkSongSwitch(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const p = await ctx.newPage();
  p.on('pageerror', (e) => errors.push(`songswitch: ${e.message}`));
  try {
    await p.goto(`${url}?demo`);
    await p.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    const r = await p.evaluate(async (n) => {
      const song = ripple.song;
      const clip = song.clips().find((c) => !c.midi);
      const placed = song.placed.size;
      const t0 = performance.now();
      const marks = [];
      for (let i = 0; i < n; i++) {
        await song.addClip({ lane: 8 + (i % 8), at: 64 + i * 0.25, media: clip.media, mime: song.files[clip.media].mime, seconds: 0.25, takeName: 'Take 1', text: `c${i}` });
        if ((i + 1) % (n / 4) === 0) marks.push(performance.now() - t0);
      }
      await song.syncing; // the engine has every clip
      const ms = performance.now() - t0;
      const inEngine = song.placed.size - placed;
      // The page redraws once the burst is over.
      const frame = await new Promise((res) => requestAnimationFrame(() => { const s = performance.now(); requestAnimationFrame(() => res(performance.now() - s)); }));
      const t1 = performance.now();
      for (let i = 0; i < 200; i++) await song.undo();
      await song.syncing;
      const undoMs = performance.now() - t1;
      return { ms, marks, inEngine, frame, undoMs, after: song.placed.size - placed, items: song.world.items.length, steps: song.undos.length };
    }, N);
    const per = r.marks.map((m, i) => (m - (r.marks[i - 1] || 0)) / (N / 4));
    console.log(`  ${N.toLocaleString('en')} clips added one at a time in the page (engine sync included): ${(r.ms / 1000).toFixed(2)} s; ms per clip by quarter: ${per.map((x) => x.toFixed(2)).join(', ')}; next frame ${r.frame.toFixed(0)} ms; 200 undos ${r.undoMs.toFixed(0)} ms`);
    assert.equal(r.inEngine, N, 'every clip is in the engine');
    assert.equal(r.after, N - 200, 'the undone clips left the engine');
    assert.equal(r.steps, 0, 'the 200 steps kept, all undone');
    // Seconds, not minutes (before M28: about 11 minutes, growing with the square), on a
    // shared runner; and the last clips cost about what the first did.
    assert.ok(r.ms < 60000, `${N} clips took ${(r.ms / 1000).toFixed(1)} s`);
    assert.ok(per[3] < per[0] * 3 + 0.5, `the last clips cost no more than the first: ${per.join(', ')}`);
  } finally {
    await ctx.close();
  }
}

module.exports = checkSongSwitch;

if (require.main === module) {
  (async () => {
    const { chromium } = require('playwright');
    const url = process.argv[2] || 'http://localhost:8765/app/web/';
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      await checkSongSwitch(browser, url, errors);
      assert.deepEqual(errors, []);
      console.log('check-lite-songswitch: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
