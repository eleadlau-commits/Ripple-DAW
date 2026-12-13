// Track Delay (M29 W1, as Live's mixer has it). On a fresh profile with the Song template:
// the mixer's In/Out section shows each track's delay; typing 10 ms sets the song's
// `trackDelay` through Rust (one "Track Delay" undo step) and the engine is told 480 frames;
// the unit toggle shows it as 480 samples; typing -48 samples makes it -1 ms (-48 frames);
// Ctrl+Z puts it back. Then the M28 referee's bug 2: a lane focused for keyboard automation
// in one song takes no keys in the next.
// Called from check-lite.cjs; on its own:
//   node scripts/check-trackdelay.cjs [http://localhost:8765/app/web/]
const assert = require('node:assert/strict');

module.exports = async function checkTrackDelay(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 1000 } });
  await ctx.addInitScript(() => {
    localStorage.setItem('ripple-lite:firstrun', 'done');
    localStorage.setItem('ripple-lite:tour', 'done');
  });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errors.push(`trackdelay: ${e.message}`));
  await page.goto(url);
  await page.waitForFunction(() => window.ripple?.layout && document.getElementById('help-btn'), null, { timeout: 15000 });
  await page.evaluate(() => ripple.commands.run('template-song'));
  await page.waitForFunction(() => ripple.song.room?.title === 'New song' && ripple.song.tracks().length >= 8, null, { timeout: 15000 });
  // What the engine is told.
  await page.evaluate(() => {
    window.delaysSent = [];
    const send = ripple.engine.send.bind(ripple.engine);
    ripple.engine.send = (m, ...rest) => { if (m?.type === 'trackDelay') window.delaysSent.push([m.track, m.frames]); return send(m, ...rest); };
  });
  await page.keyboard.press('Control+Alt+m');
  const field = page.locator('#mixer .strip.track').nth(1).locator('input[data-act="track-delay"]');
  await field.waitFor({ timeout: 5000 });
  assert.equal(await field.inputValue(), '0.00', 'no delay: 0.00 ms');
  const undos = await page.evaluate(() => ripple.song.undos.length);
  await field.fill('10');
  await field.press('Enter');
  await page.waitForFunction(() => ripple.song.tracks()[1].trackDelay === 10, null, { timeout: 5000 });
  assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Track Delay');
  assert.equal(await page.evaluate(() => ripple.song.undos.length), undos + 1, 'one undo step');
  await page.waitForFunction(() => window.delaysSent.some(([t, f]) => t === 1 && f === 480), null, { timeout: 5000 });
  // In samples.
  await page.locator('#mixer .strip.track').nth(1).locator('[data-act="track-delay-unit"]').click();
  const again = page.locator('#mixer .strip.track').nth(1).locator('input[data-act="track-delay"]');
  await page.waitForFunction(() => document.querySelectorAll('#mixer .strip.track')[1]?.querySelector('input[data-act="track-delay"]')?.value === '480', null, { timeout: 5000 });
  await again.fill('-48');
  await again.press('Enter');
  await page.waitForFunction(() => ripple.song.tracks()[1].trackDelay === -1, null, { timeout: 5000 });
  await page.waitForFunction(() => window.delaysSent.some(([t, f]) => t === 1 && f === -48), null, { timeout: 5000 });
  // Undone twice: no delay, and the engine told so.
  await page.evaluate(() => document.activeElement?.blur?.());
  await page.keyboard.press('Control+z');
  await page.keyboard.press('Control+z');
  await page.waitForFunction(() => ripple.song.tracks()[1].trackDelay === 0, null, { timeout: 5000 });
  await page.waitForFunction(() => window.delaysSent.at(-1)?.[0] === 1 && window.delaysSent.at(-1)?.[1] === 0, null, { timeout: 5000 });
  assert.equal(await page.evaluate(() => JSON.stringify(ripple.song.room.tracks).includes('trackDelay')), false, 'nothing stored at 0');
  await page.evaluate(() => localStorage.removeItem('ripple-lite:trackDelaySamples'));
  await page.keyboard.press('Control+Alt+m');

  // Bug 2: focus a lane's automation, open another song, press Enter: nothing is written.
  await page.evaluate(() => { ripple.ui.auto = true; ripple.autokeys.focus(1, 2.5); });
  assert.ok(await page.evaluate(() => ripple.autokeys.shown() != null), 'the lane is focused');
  const replaced = await page.evaluate(() => ripple.song.replaced);
  page.on('dialog', (d) => d.accept());
  await page.evaluate(() => ripple.commands.run('template-song'));
  await page.waitForFunction((n) => ripple.song.replaced > n && ripple.song.tracks().length >= 8, replaced, { timeout: 15000 });
  const undosNew = await page.evaluate(() => ripple.song.undos.length);
  const gain = await page.evaluate(() => JSON.stringify(ripple.song.tracks()[1].automation));
  await page.keyboard.press('Enter');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  assert.equal(await page.evaluate(() => ripple.autokeys.shown()), null, 'the focus went with the song');
  assert.equal(await page.evaluate(() => ripple.ui.autoFocus), null);
  assert.equal(await page.evaluate(() => ripple.song.undos.length), undosNew, 'nothing written onto the new song');
  assert.equal(await page.evaluate(() => JSON.stringify(ripple.song.tracks()[1].automation)), gain);
  await ctx.close();
};

if (require.main === module) {
  const { chromium } = require('playwright');
  (async () => {
    const browser = await chromium.launch();
    const errors = [];
    try {
      await module.exports(browser, process.argv[2] || 'http://localhost:8765/app/web/', errors);
      assert.deepEqual(errors, []);
      console.log('trackdelay: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
