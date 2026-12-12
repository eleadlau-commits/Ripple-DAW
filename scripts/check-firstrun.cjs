// The first run (M24), on a fresh profile in a context of its own: the flow shows, the audio
// step offers the browser's output, a template is picked and plays, the tour is skipped and
// doesn't come back, and the flow doesn't either. Then empty states, the "+" menu's
// desktop-only devices, What's new and the palette's commands. Called from check-lite.cjs.
const assert = require('node:assert/strict');

module.exports = async function checkFirstRun(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errors.push(`firstrun: ${e.message}`));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(`firstrun: ${m.text()}`); });
  page.on('dialog', (d) => d.accept());
  try {
    await page.goto(url);
    await page.waitForSelector('.fr-flow .fr-card[data-step="audio"]', { timeout: 15000 });
    assert.equal(await page.locator('.fr-flow .fr-output').count(), 1, 'the browser picks its audio output');
    assert.equal(await page.locator('.fr-flow .fr-driver').count(), 0, 'no ASIO in the browser');
    assert.equal(await page.locator('.fr-flow .fr-connect').count(), 1, 'Connect MIDI');
    // Keys go to the flow, not the song: Space doesn't play.
    await page.evaluate(() => document.activeElement?.blur());
    await page.keyboard.press('Space');
    await page.waitForTimeout(400);
    assert.equal(await page.evaluate(() => ripple.engine.position()), 0, 'the song waits behind the flow');
    await page.click('.fr-flow .fr-next');
    await page.waitForSelector('.fr-flow .fr-card[data-step="start"]');
    assert.deepEqual(await page.$$eval('.fr-flow .fr-template', (b) => b.map((x) => x.dataset.template)), ['beat', 'song', 'live', 'empty']);
    await page.click('.fr-flow [data-template="beat"]');
    await page.waitForFunction(() => ripple.song.room?.title === 'New beat' && ripple.song.clips().length === 3, null, { timeout: 15000 });
    await page.waitForSelector('.fr-tour .fr-bubble');
    assert.equal(await page.locator('.fr-flow').count(), 0, 'the flow is done');
    assert.equal(await page.evaluate(() => localStorage.getItem('ripple-lite:firstrun')), 'done');
    assert.equal(await page.textContent('.fr-tour .fr-count'), '1 of 6');
    await page.click('.fr-tour .fr-tour-next');
    assert.equal(await page.textContent('.fr-tour .fr-count'), '2 of 6');
    await page.click('.fr-tour .fr-tour-skip');
    assert.equal(await page.locator('.fr-tour').count(), 0, 'the tour is skipped');
    assert.equal(await page.evaluate(() => localStorage.getItem('ripple-lite:tour')), 'done');
    assert.equal(await page.locator('[data-empty="arrangement"]').count(), 0, 'a song with clips says nothing');
    // The template plays: the drums, bass and chords reach the master.
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.status.position > 48000, null, { timeout: 10000 });
    let peak = 0;
    for (let i = 0; i < 20 && peak <= 0; i++) {
      await page.waitForTimeout(100);
      peak = await page.evaluate(() => Math.max(...ripple.engine.status.master));
    }
    assert.ok(peak > 0, `the template plays (${peak})`);
    await page.keyboard.press('Space');

    // Empty states: an empty song, its Session, a chain without devices, a search with no rows.
    await page.evaluate(() => ripple.commands.run('template-empty'));
    await page.waitForFunction(() => ripple.song.clips().length === 0);
    await page.waitForSelector('#stage [data-empty="arrangement"]');
    assert.match(await page.textContent('#stage [data-empty="arrangement"]'), /Browser/);
    await page.evaluate(() => ripple.commands.run('session'));
    await page.waitForSelector('#session [data-empty="session"]');
    await page.evaluate(() => ripple.commands.run('session'));
    await page.waitForFunction(() => !document.querySelector('[data-empty="session"]'));
    await page.evaluate(async () => { for (const d of ripple.song.tracks()[0].devices) await ripple.song.change('Remove', (w, r) => ripple.L.deleteDevice(w, r, 0, d.id)); });
    await page.waitForSelector('#devices [data-empty="chain"]');
    await page.evaluate(() => ripple.song.undo());
    await page.waitForFunction(() => !document.querySelector('#devices [data-empty="chain"]'));
    await page.evaluate(() => ripple.commands.run('browser'));
    await page.fill('#browser .br-search', 'zzqqxx');
    await page.waitForSelector('#browser [data-empty="browser"]');
    assert.match(await page.textContent('#browser [data-empty="browser"]'), /zzqqxx/);
    await page.fill('#browser .br-search', '');
    await page.waitForFunction(() => !document.querySelector('#browser [data-empty="browser"]'));
    await page.evaluate(() => ripple.commands.run('browser'));

    // The "+" menu in the browser build: what needs the desktop app is greyed, with why.
    await page.click('#devices .add-device-btn');
    const ext = page.locator('#devices .add-device-menu [data-add="externalFx"]');
    assert.ok(await ext.evaluate((b) => b.classList.contains('desktop-only')), 'External Audio Effect is greyed');
    assert.match(await ext.locator('.why').textContent(), /desktop app/);
    assert.ok(await page.locator('#devices .add-device-menu [data-add="reverb"]').evaluate((b) => !b.classList.contains('desktop-only')), 'Reverb is not');
    await page.click('#devices .add-device-btn');

    // A song started from Live set opens in the Session with its scenes.
    await page.evaluate(() => ripple.commands.run('template-live'));
    await page.waitForFunction(() => ripple.song.room.title === 'New live set' && ripple.session.open, null, { timeout: 15000 });
    assert.ok(await page.evaluate(() => Object.values(ripple.L.sessionOf(ripple.song.room).slots).flatMap((r) => Object.keys(r)).length >= 8));
    await page.evaluate(() => ripple.commands.run('session'));

    // What's new, from the CHANGELOG; Esc closes it.
    await page.evaluate(() => ripple.commands.run('whats-new'));
    await page.waitForSelector('.fr-news .fr-release');
    assert.match(await page.textContent('.fr-news .fr-release summary'), /^M\d+ · /);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.fr-news').count(), 0);

    // Opened again: neither the flow nor the tour comes back; the tour is in the palette.
    await page.reload();
    await page.waitForFunction(() => window.ripple?.firstRun);
    await page.waitForTimeout(1000);
    assert.equal(await page.locator('.fr-flow, .fr-tour').count(), 0, 'the first run happens once');
    await page.evaluate(() => ripple.commands.run('tour'));
    await page.waitForSelector('.fr-tour');
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.fr-tour').count(), 0, 'Esc ends the tour');
    // ?firstrun shows the flow anyway, and Esc skips it.
    await page.goto(`${url}?firstrun`);
    await page.waitForSelector('.fr-flow');
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.fr-flow').count(), 0);
  } finally {
    await ctx.close();
  }
};
