// E's list of 21 Dec (testing/gaps-found.md rows 10-19), checked in the page: the logo opens
// Settings; Tab switches to the Session View (the grid in the arrangement's place) and Q opens
// the mixer; Punch-In/Out are toggles in the loop settings; the loop brace is gone (and its strip
// is the ruler's) while the loop is off; Play lights white; no web-view menu on a right-click,
// Ripple's own on the loop bar (Start loop at the playhead...) and the sections strip; the
// selection lets go (a clip clicked drops the time selection, a header click, Delete); the
// browser's edge resizes it (double-click resets, kept per layout); return tracks hide, saved
// with the song (ripple-song setReturnsHidden) and undone. Called from check-lite.cjs; alone:
//   node scripts/check-lite-uifixes.cjs [http://localhost:8765/app/web/]
const assert = require('node:assert/strict');

module.exports = async function checkUiFixes(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 1000 } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errors.push(`uifixes: ${e.message}`));
  await page.goto(`${url}?demo`);
  await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
  // Whether the last right-click's default (the web view's menu) was stopped.
  await page.evaluate(() => { window.addEventListener('contextmenu', (e) => { window.__menuStopped = e.defaultPrevented; }); });
  const ink = await page.locator('#ink').boundingBox();
  const ruler = await page.evaluate(async () => { const v = await import('./lite/view.js'); return { LOOP_H: v.LOOP_H, SECTION_Y: v.SECTION_Y, RULER_H: v.RULER_H }; });
  const xOf = (t) => page.evaluate((t) => ripple.view.x(t), t);

  // 12: the logo opens Settings, with links to Audio and MIDI setup and the shortcuts.
  await page.click('#logo');
  assert.ok(await page.evaluate(() => !document.getElementById('audio-box').hidden && document.querySelector('#audio-box h2').textContent === 'Settings'), 'the logo opens Settings');
  assert.ok(await page.isVisible('#settings-keys'));
  await page.click('#audio-close');

  // 17: no web-view menu anywhere (the logo, the headers, the ruler); a text field keeps it.
  for (const sel of ['#logo', '#heads', '#stage']) {
    await page.click(sel, { button: 'right', position: { x: 5, y: 5 } });
    assert.equal(await page.evaluate(() => window.__menuStopped), true, `no web-view menu on ${sel}`);
    await page.keyboard.press('Escape');
  }
  await page.click('#title', { button: 'right' });
  assert.equal(await page.evaluate(() => window.__menuStopped), false, 'the title field keeps Cut, Copy and Paste');
  await page.keyboard.press('Escape');
  await page.evaluate(() => document.activeElement?.blur());

  // 18: the loop bar's menu: Start loop at the playhead.
  await page.evaluate(() => ripple.engine.seek(Math.round(2 * 48000)));
  await page.waitForFunction(() => Math.abs(ripple.engine.position() / 48000 - 2) < 0.01);
  await page.mouse.click(ink.x + (await xOf(6)), ink.y + 4, { button: 'right' });
  await page.waitForSelector('.loop-menu');
  assert.equal(await page.evaluate(() => window.__menuStopped), true);
  assert.deepEqual(await page.$$eval('.loop-menu .br-mi', (b) => b.map((x) => x.dataset.id)), ['start-here', 'end-here', 'start-playhead', 'end-playhead', 'loop-selection', 'loop-toggle', 'punch-in', 'punch-out']);
  await page.click('.loop-menu [data-id="start-playhead"]');
  await page.waitForFunction(() => Math.abs(ripple.song.loop().start - 2) < 1e-6 && ripple.song.loop().on, null, { timeout: 3000 });
  assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Start loop at the playhead');
  // End loop here, at bar 5's start (8 s at 120 bpm, on the grid).
  await page.mouse.click(ink.x + (await xOf(8)), ink.y + 4, { button: 'right' });
  await page.click('.loop-menu [data-id="end-here"]');
  await page.waitForFunction(() => Math.abs(ripple.song.loop().end - 8) < 0.05, null, { timeout: 3000 });
  // The sections strip: Add section at the playhead, then Delete it from its own menu.
  const n0 = await page.evaluate(() => ripple.L.sectionsOf(ripple.song.room).length);
  await page.mouse.click(ink.x + (await xOf(3)), ink.y + (ruler.SECTION_Y + ruler.RULER_H) / 2, { button: 'right' });
  await page.waitForSelector('.marker-menu');
  await page.click('.marker-menu [data-id="add-playhead"]');
  await page.waitForSelector('input.section-name');
  await page.keyboard.press('Enter');
  await page.waitForFunction((n) => ripple.L.sectionsOf(ripple.song.room).length === n + 1, n0, { timeout: 3000 });
  assert.ok(await page.evaluate(() => ripple.L.sectionsOf(ripple.song.room).some((m) => Math.abs(m.t - 2) < 1e-6)), 'at the playhead');
  await page.mouse.click(ink.x + (await xOf(2)) + 1, ink.y + (ruler.SECTION_Y + ruler.RULER_H) / 2, { button: 'right' });
  await page.click('.marker-menu [data-id="delete"]');
  await page.waitForFunction((n) => ripple.L.sectionsOf(ripple.song.room).length === n, n0, { timeout: 3000 });

  // 13: Punch-In and Punch-Out are toggles in the loop settings (the ▾ by the loop button).
  assert.equal(await page.locator('.transport > #punch-in').count(), 0, 'no punch buttons in the bar');
  await page.click('#loop-more');
  assert.ok(await page.isVisible('#loop-pop'));
  await page.click('label:has(#punch-in)');
  await page.waitForFunction(() => ripple.song.loop().punchIn === true, null, { timeout: 3000 });
  assert.ok(await page.evaluate(() => document.getElementById('punch-in').checked && document.activeElement?.id !== 'punch-in'), 'on, and the keys go back');
  await page.click('label:has(#punch-in)');
  await page.waitForFunction(() => !ripple.song.loop().punchIn, null, { timeout: 3000 });
  await page.keyboard.press('Escape');
  await page.mouse.click(ink.x + 400, ink.y + 300);
  assert.ok(await page.evaluate(() => document.getElementById('loop-pop').hidden), 'closes');

  // 15: loop off, no punch: the brace is gone and a press there moves the playhead instead.
  await page.click('#loop-more');
  await page.click('label:has(#loop-on)');
  await page.waitForFunction(() => !ripple.song.loop().on, null, { timeout: 3000 });
  await page.keyboard.press('Escape');
  await page.mouse.click(ink.x + (await xOf(5)), ink.y + 4);
  await page.waitForTimeout(150);
  assert.ok(await page.evaluate(() => !ripple.song.loop().on && Math.abs(ripple.engine.position() / 48000 - 5) < 0.3), 'not clickable: the click moved the playhead');
  assert.ok(await page.evaluate(async () => (await import('./lite/barmenus.js')).loopShown(ripple.song.loop()) === false));

  // 16: Play lights white while playing.
  await page.evaluate(() => ripple.commands.run('play'));
  await page.waitForFunction(() => document.getElementById('play').classList.contains('on'));
  await page.waitForTimeout(300); // its colour eases in
  assert.equal(await page.evaluate(() => getComputedStyle(document.getElementById('play')).backgroundColor), 'rgb(244, 246, 250)');
  await page.evaluate(() => ripple.commands.run('play'));

  // 14: the selection lets go. A box drag makes a time selection; a clip clicked drops it.
  const kick = await page.evaluate(() => { const c = ripple.song.clips().find((k) => k.name === 'Kick'); return { x: ripple.view.x(c.at + 0.5), y: ripple.view.y(c.lane) + 30 }; });
  const pad = await page.evaluate(() => { const c = ripple.song.clips().find((k) => k.name === 'Pad'); return { x: ripple.view.x(c.at + 0.5), y: ripple.view.y(c.lane) + 30 }; });
  await page.evaluate(() => { ripple.ui.range = { start: 0.5, end: 1, lanes: new Set([0]) }; ripple.ui.sel = new Set(); });
  await page.mouse.click(ink.x + pad.x, ink.y + pad.y);
  assert.ok(await page.evaluate(() => ripple.ui.sel.size === 1 && ripple.ui.range === null), 'a clip clicked: it alone, the time selection gone');
  await page.click('.head >> nth=0 >> .name');
  assert.equal(await page.evaluate(() => ripple.ui.sel.size), 0, 'a header click lets the clip go');
  await page.mouse.click(ink.x + kick.x, ink.y + kick.y);
  await page.evaluate(() => { ripple.ui.range = { start: 0, end: 1, lanes: new Set([0]) }; });
  await page.keyboard.press('Delete');
  await page.waitForFunction(() => !ripple.song.clips().some((c) => c.name === 'Kick'), null, { timeout: 3000 });
  assert.ok(await page.evaluate(() => ripple.ui.range === null && ripple.ui.sel.size === 0), 'nothing left selected after Delete');
  await page.keyboard.press('Control+z');
  await page.waitForFunction(() => ripple.song.clips().some((c) => c.name === 'Kick'), null, { timeout: 3000 });

  // 11: Tab switches to the Session View (the grid in the arrangement's place) and back; Q the mixer.
  await page.keyboard.press('Tab');
  await page.waitForSelector('#session:not([hidden])');
  assert.ok(await page.evaluate(() => document.body.classList.contains('session-full') && getComputedStyle(document.querySelector('main')).display === 'none'), 'the grid alone');
  await page.keyboard.press('Tab');
  assert.ok(await page.evaluate(() => document.getElementById('session').hidden && getComputedStyle(document.querySelector('main')).display !== 'none'), 'back to the arrangement');
  await page.keyboard.press('q');
  assert.ok(await page.evaluate(() => !document.getElementById('mixer').hidden), 'Q opens the mixer');
  await page.keyboard.press('q');
  assert.ok(await page.evaluate(() => document.getElementById('mixer').hidden), 'and closes it');

  // 10: the browser's right edge resizes it; double-click resets; kept.
  await page.evaluate(() => ripple.commands.run('browser'));
  await page.waitForSelector('#browser-split', { state: 'visible' });
  const w0 = await page.evaluate(() => document.getElementById('browser').getBoundingClientRect().width);
  const e = await page.locator('#browser-split').boundingBox();
  await page.mouse.move(e.x + e.width / 2, e.y + e.height / 2);
  await page.mouse.down();
  await page.mouse.move(e.x + e.width / 2 + 100, e.y + e.height / 2, { steps: 5 });
  await page.mouse.up();
  const w1 = await page.evaluate(() => document.getElementById('browser').getBoundingClientRect().width);
  assert.ok(Math.abs(w1 - (w0 + 100)) <= 2, `wider by the drag: ${w0} → ${w1}`);
  assert.equal(await page.evaluate(() => JSON.parse(localStorage.getItem('ripple-lite:browser-width'))['']), Math.round(w1), 'kept');
  const stageLeft = await page.evaluate(() => document.getElementById('stage').getBoundingClientRect().left);
  assert.ok(stageLeft >= w1, 'the arrangement moves over');
  await page.dblclick('#browser-split');
  assert.equal(await page.evaluate(() => document.getElementById('browser').getBoundingClientRect().width), 344, 'double-click: back to the default');
  await page.evaluate(() => ripple.commands.run('browser'));

  // 19: return tracks hide (saved with the song) and come back; one undo step each.
  const rets = await page.evaluate(() => ripple.song.returns().length);
  assert.ok(rets > 0, 'the sample song has return tracks');
  {
    await page.click('#returns .ret-toggle');
    await page.waitForFunction(() => ripple.song.room.apps?.workspace?.returnsHidden === true, null, { timeout: 3000 });
    assert.equal(await page.locator('#returns .ret-row:not(.master-row)').count(), 0, 'no return rows');
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Hide return tracks');
    await page.keyboard.press('q');
    assert.equal(await page.locator('#mixer .strip.ret').count(), 0, 'none in the mixer');
    assert.ok(await page.isVisible('#mixer .ret-show'));
    await page.click('#mixer .ret-show');
    await page.waitForFunction(() => !ripple.song.room.apps?.workspace?.returnsHidden, null, { timeout: 3000 });
    assert.equal(await page.locator('#mixer .strip.ret').count(), rets, 'back in the mixer');
    await page.keyboard.press('q');
    await page.evaluate(() => ripple.song.undo());
    await page.waitForFunction(() => ripple.song.room.apps?.workspace?.returnsHidden === true);
    await page.evaluate(() => ripple.song.undo());
    await page.waitForFunction(() => !ripple.song.room.apps?.workspace?.returnsHidden);
    assert.equal(await page.locator('#returns .ret-row:not(.master-row)').count(), rets, 'undone: shown');
    // Its key, Ctrl+Alt+Shift+H (Ctrl+Alt+Shift+R is Restart audio's).
    await page.keyboard.press('Control+Alt+Shift+H');
    await page.waitForFunction(() => ripple.song.room.apps?.workspace?.returnsHidden === true, null, { timeout: 3000 });
    await page.keyboard.press('Control+Alt+Shift+H');
    await page.waitForFunction(() => !ripple.song.room.apps?.workspace?.returnsHidden, null, { timeout: 3000 });
    assert.deepEqual(await page.evaluate(() => ripple.commands.get('returns-shown').keys), ['Ctrl+Alt+Shift+H']);
  }
  await ctx.close();
};

if (require.main === module) {
  const { chromium } = require('playwright');
  (async () => {
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      await module.exports(browser, process.argv[2] || 'http://localhost:8765/app/web/', errors);
      assert.deepEqual(errors, []);
      console.log('uifixes: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
