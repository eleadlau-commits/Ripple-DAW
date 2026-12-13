// M30 songreturns: the return tracks, the master, Freeze and Flatten through ripple-song's
// commands. On a fresh profile with the Song template: Insert a return track and Delete it are
// addReturn and removeReturn (one undo step each); a return strip's mute is setReturn; its
// Track Delay field (new) sets the return's `trackDelay` through setTrackDelay and the engine is
// told (lane 0x1000 + r, 240 frames for 5 ms), undone back to none; the master's volume is
// setMaster; an envelope drawn on a return is setAutomation; Freeze and Flatten are setFrozen
// and flattenTrack, the frozen recording landing as the track's clip. None of them compares the
// page's copy with Rust (no generic edits). Called from check-lite.cjs; on its own:
//   node scripts/check-lite-returns.cjs [http://localhost:8765/app/web/]
const assert = require('node:assert/strict');

module.exports = async function checkReturns(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 1000 } });
  await ctx.addInitScript(() => {
    localStorage.setItem('ripple-lite:firstrun', 'done');
    localStorage.setItem('ripple-lite:tour', 'done');
  });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errors.push(`returns: ${e.message}`));
  await page.goto(url);
  await page.waitForFunction(() => window.ripple?.layout && document.getElementById('help-btn'), null, { timeout: 15000 });
  await page.evaluate(() => ripple.commands.run('template-song'));
  await page.waitForFunction(() => ripple.song.room?.title === 'New song' && ripple.song.tracks().length >= 8, null, { timeout: 15000 });
  // What goes to Rust: the commands, and the generic edits a compare of the copy makes.
  await page.evaluate(() => {
    window.sent = [];
    window.generic = 0;
    window.delaysSent = [];
    const st = ripple.song.store;
    const apply = st.apply.bind(st);
    st.apply = (c) => { for (const x of [c].flat()) window.sent.push(x.cmd); return apply(c); };
    const push = st.push.bind(st);
    st.push = (...a) => { const r = push(...a); if (r) window.generic++; return r; };
    const send = ripple.engine.send.bind(ripple.engine);
    ripple.engine.send = (m, ...rest) => { if (m?.type === 'trackDelay') window.delaysSent.push([m.track, m.frames]); return send(m, ...rest); };
  });
  const n0 = await page.evaluate(() => ripple.song.returns().length);
  const undos = () => page.evaluate(() => ripple.song.undos.length);

  // Insert a return track (Ctrl+Alt+T's command): addReturn.
  let u = await undos();
  await page.evaluate(() => ripple.commands.run('add-return'));
  await page.waitForFunction((n) => ripple.song.returns().length === n + 1, n0, { timeout: 5000 });
  assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Add return track');
  assert.equal(await undos(), u + 1, 'one undo step');
  assert.ok(await page.evaluate(() => window.sent.includes('addReturn')));

  // The mixer: a return's mute (setReturn), its Track Delay (setTrackDelay), the master's fader.
  await page.keyboard.press('Control+Alt+m');
  await page.waitForSelector('#mixer .strip.ret', { timeout: 5000 });
  u = await undos();
  await page.locator('#mixer .strip.ret').first().locator('.mute').click();
  await page.waitForFunction(() => ripple.song.returns()[0].mute === true, null, { timeout: 5000 });
  assert.equal(await undos(), u + 1);
  assert.ok(await page.evaluate(() => window.sent.includes('setReturn')));
  const field = page.locator('#mixer .strip.ret').first().locator('input[data-act="track-delay"]');
  await field.waitFor({ timeout: 5000 });
  assert.equal(await field.inputValue(), '0.00', 'a return shows its Track Delay');
  await field.fill('5');
  await field.press('Enter');
  await page.waitForFunction(() => ripple.song.room.returns[0].trackDelay === 5 && ripple.song.returns()[0].trackDelay === 5, null, { timeout: 5000 });
  assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Track Delay');
  await page.waitForFunction(() => window.delaysSent.some(([t, f]) => t === 0x1000 && f === 240), null, { timeout: 5000 });
  await page.evaluate(() => document.activeElement?.blur?.());
  await page.keyboard.press('Control+z');
  await page.waitForFunction(() => !('trackDelay' in ripple.song.room.returns[0]), null, { timeout: 5000 });
  await page.waitForFunction(() => window.delaysSent.at(-1)?.[0] === 0x1000 && window.delaysSent.at(-1)?.[1] === 0, null, { timeout: 5000 });
  await page.evaluate(() => ripple.song.setMaster('Master volume', { gain: 0.5 }));
  assert.equal(await page.evaluate(() => ripple.song.room.master.gain), 0.5);
  assert.ok(await page.evaluate(() => window.sent.includes('setMaster')));
  await page.keyboard.press('Control+Alt+m');

  // An envelope on a return (and on the master): setAutomation.
  await page.evaluate(() => ripple.song.writeAutomation('Draw automation', [[0x1000, 'gain', [[0, 0.5], [2, 1]]], [0xffff, 'gain', [[0, 1], [4, 0.5]]]]));
  assert.deepEqual(await page.evaluate(() => ripple.song.returns()[0].automation.gain), [[0, 0.5], [2, 1]]);
  assert.deepEqual(await page.evaluate(() => ripple.song.room.master.automation.gain), [[0, 1], [4, 0.5]]);

  // Delete the new return (the selected one): removeReturn.
  u = await undos();
  await page.evaluate((i) => { ripple.ui.ret = i; ripple.commands.run('remove-return'); }, n0);
  await page.waitForFunction((n) => ripple.song.returns().length === n, n0, { timeout: 5000 });
  assert.equal(await undos(), u + 1);
  assert.ok(await page.evaluate(() => window.sent.includes('removeReturn')));

  // Freeze, then Flatten: setFrozen and flattenTrack.
  const lane = await page.evaluate(() => ripple.song.audioClips()[0]?.lane ?? null);
  if (lane != null) {
    await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('freeze'); }, lane);
    await page.waitForFunction((l) => !!ripple.song.tracks()[l].frozen, lane, { timeout: 30000 });
    assert.ok(await page.evaluate(() => window.sent.includes('setFrozen')));
    const media = await page.evaluate((l) => ripple.song.tracks()[l].frozen.media, lane);
    await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('flatten'); }, lane);
    await page.waitForFunction((l) => !ripple.song.tracks()[l].frozen, lane, { timeout: 30000 });
    assert.ok(await page.evaluate(() => window.sent.includes('flattenTrack')));
    const clips = await page.evaluate((l) => ripple.song.audioClips().filter((c) => c.lane === l).map((c) => c.media), lane);
    assert.deepEqual(clips, [media], 'the frozen recording is its one clip');
    await page.keyboard.press('Control+z');
    await page.waitForFunction((l) => !!ripple.song.tracks()[l].frozen, lane, { timeout: 5000 });
  }
  assert.equal(await page.evaluate(() => window.generic), 0, 'no generic edits: every one a command');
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
      console.log('returns: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
