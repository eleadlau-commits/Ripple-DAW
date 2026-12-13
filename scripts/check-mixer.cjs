// The mixer as Live 13 has it (M28 W5) and at small windows (M26 referee bug 2). On a fresh
// profile of its own, with the Song template:
// - at 1280 × 800 and 1366 × 768 with the device panel open, every strip's track buttons
//   (activator, solo, arm) are inside its strip and can be reached in the mixer;
// - Unsolo on the master strip (and the command) takes every solo off in one undo step, and the
//   tracks that were silenced by the solos are heard again;
// - sends as sliders (right-click a send) and Configure Mixer's sections (right-click a strip),
//   kept on this computer, in the mixer and in the Session's mixer.
// Called from check-lite.cjs; on its own:
//   node scripts/check-mixer.cjs [http://localhost:8765/app/web/] [screenshot folder]
const assert = require('node:assert/strict');
const path = require('node:path');

const frames = (page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));

// Each strip whose buttons are cut off: its name, its box's bottom and its buttons'.
const cutStrips = () => [...document.querySelectorAll('#mixer .strip:not(.blank)')].filter((s) => !s.hidden).flatMap((s) => {
  const b = s.getBoundingClientRect();
  return [...s.querySelectorAll('.strip-btns button')].filter((x) => x.getBoundingClientRect().bottom > b.bottom + 0.5 || x.getBoundingClientRect().height < 10)
    .map((x) => `${s.querySelector('.label').textContent} ${x.className}: ${Math.round(x.getBoundingClientRect().bottom)} > ${Math.round(b.bottom)}`);
});

async function songPage(browser, url, errors, [width, height], tag) {
  const ctx = await browser.newContext({ viewport: { width, height } });
  await ctx.addInitScript(() => {
    localStorage.setItem('ripple-lite:firstrun', 'done');
    localStorage.setItem('ripple-lite:tour', 'done');
  });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errors.push(`${tag}: ${e.message}`));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(`${tag}: ${m.text()}`); });
  await page.goto(url);
  await page.waitForFunction(() => window.ripple?.layout && document.getElementById('help-btn'), null, { timeout: 15000 });
  await page.evaluate(() => ripple.commands.run('template-song'));
  await page.waitForFunction(() => ripple.song.room?.title === 'New song' && ripple.song.tracks().length >= 8, null, { timeout: 15000 });
  return { ctx, page };
}

// The loudest each of `lanes` reads on its own meter while the song plays `ms` from bar 3.
async function peaks(page, lanes, ms = 1500) {
  await page.evaluate(() => document.activeElement?.blur?.());
  await page.keyboard.press('Home');
  if (!(await page.evaluate(() => ripple.ui.playing))) await page.keyboard.press('Space');
  await page.waitForFunction(() => ripple.ui.playing, null, { timeout: 10000 });
  // From bar 3, where the drums and bass come in under the pad (100 bpm: 4.8 s).
  await page.evaluate(() => ripple.engine.seek(Math.round(4.8 * 48000)));
  const top = lanes.map(() => 0);
  for (let i = 0; i < ms / 100; i++) {
    await page.waitForTimeout(100);
    const now = await page.evaluate((ls) => ls.map((l) => ripple.engine.status.peaks?.[l] || 0), lanes);
    now.forEach((p, i) => { top[i] = Math.max(top[i], p); });
  }
  await page.keyboard.press('Space');
  await page.waitForFunction(() => !ripple.ui.playing);
  return top;
}

module.exports = async function checkMixer(browser, url, errors, shots = null) {
  // Bug 2: small windows, the device panel open (the template shows it).
  for (const size of [[1280, 800], [1366, 768]]) {
    const tag = `mixer ${size.join('×')}`;
    const { ctx, page } = await songPage(browser, url, errors, size, tag);
    try {
      await page.keyboard.press('Control+Alt+m');
      await page.waitForSelector('#mixer .strip.master');
      await frames(page);
      assert.ok(await page.evaluate(() => document.getElementById('devices').getBoundingClientRect().height > 100), `${tag}: the device panel is open`);
      assert.deepEqual(await page.evaluate(cutStrips), [], `${tag}: every strip's buttons are inside it`);
      // The instrument tracks (they have the MIDI To row) show activator, solo and arm.
      const inst = await page.evaluate(() => ripple.song.tracks().filter((t) => t.instrument && !t.group).map((t) => t.lane));
      assert.ok(inst.length >= 4, `${tag}: the template has instrument tracks`);
      for (const lane of inst) {
        const strip = page.locator('#mixer .mix-tracks > .strip').nth(lane);
        for (const b of ['.mute', '.solo', '.arm']) {
          const btn = strip.locator(`.strip-btns ${b}`);
          await btn.scrollIntoViewIfNeeded();
          const box = await btn.boundingBox();
          assert.ok(box && box.height >= 16 && box.y + box.height <= size[1], `${tag}: track ${lane + 1}'s ${b} can be reached (${JSON.stringify(box)})`);
        }
      }
      // Its solo works from there.
      await page.locator('#mixer .mix-tracks > .strip').nth(inst[0]).locator('.strip-btns .solo').click();
      await page.waitForFunction((l) => ripple.song.tracks()[l].solo, inst[0]);
      if (shots) await page.screenshot({ path: path.join(shots, `mixer-${size.join('x')}.png`) });
    } finally {
      await ctx.close();
    }
  }

  // Live 13: Unsolo, sends as sliders, Configure Mixer.
  const tag = 'mixer 1600×900';
  const { ctx, page } = await songPage(browser, url, errors, [1600, 900], tag);
  try {
    await page.keyboard.press('Control+Alt+m');
    await page.waitForSelector('#mixer .strip.master .unsolo');
    assert.equal(await page.locator('#mixer .strip.master .unsolo:disabled').count(), 1, 'Unsolo is off while nothing is soloed');
    // Pad, Lead and Vocals soloed: Drums and Bass, which play from bar 3, go quiet.
    const solos = [2, 3, 4], heard = [0, 1];
    const before = await peaks(page, heard);
    assert.ok(before.every((p) => p > 0.01), `Drums and Bass play from bar 3 (${before.map((p) => p.toFixed(3))})`);
    const mark = await page.evaluate(() => ripple.song.undos.length);
    for (const l of solos) await page.locator('#mixer .mix-tracks > .strip').nth(l).locator('.strip-btns .solo').click();
    await page.waitForFunction((ls) => ls.every((l) => ripple.song.tracks()[l].solo), solos);
    await page.waitForSelector('#mixer .strip.master .unsolo.on:not(:disabled)');
    const soloed = await peaks(page, heard);
    assert.ok(soloed.every((p) => p < 0.005), `the other tracks are silent while three are soloed (${soloed.map((p) => p.toFixed(3))})`);
    // Unsolo: every solo off, one undo step, all heard again.
    await page.click('#mixer .strip.master .unsolo');
    await page.waitForFunction(() => ripple.song.tracks().every((t) => !t.solo));
    assert.equal(await page.evaluate(() => ripple.song.undos.length), mark + solos.length + 1, 'one undo step');
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Unsolo all');
    await page.waitForSelector('#mixer .strip.master .unsolo:disabled');
    const after = await peaks(page, heard);
    assert.ok(after.every((p) => p > 0.01), `heard again after Unsolo (${after.map((p) => p.toFixed(3))})`);
    // Undo brings the three solos back; the command takes them off again.
    await page.keyboard.press('Control+z');
    await page.waitForFunction((ls) => ls.every((l) => ripple.song.tracks()[l].solo), solos);
    await page.evaluate(() => ripple.song.change('Solo return', (w, r) => ripple.L.setReturn(w, r, 0, { solo: true })));
    await page.evaluate(() => ripple.commands.run('unsolo-all'));
    await page.waitForFunction(() => ripple.song.tracks().every((t) => !t.solo) && ripple.song.returns().every((r) => !r.solo));

    // Sends as sliders: right-click a send.
    const send = page.locator('#mixer .strip.track').first().locator('.msend .knob').first();
    assert.equal(await send.evaluate((e) => e.classList.contains('slider')), false, 'sends are dials at first');
    await send.click({ button: 'right' });
    await page.click('.mix-menu [data-act="sliders"]');
    await page.waitForSelector('#mixer .strip.track .msend .knob.slider');
    assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('ripple.mixerView'))), { hidden: [], sendsSliders: true }, 'kept on this computer');
    // Dragging a slider right turns the send up, one undo step.
    const lane0 = 0; // the first track strip
    const s0 = await page.evaluate((l) => ripple.song.tracks()[l].sends[0], lane0);
    const box = await page.locator('#mixer .strip.track').first().locator('.msend .knob.slider').first().boundingBox();
    await page.mouse.move(box.x + 4, box.y + box.height / 2);
    await page.mouse.down();
    await page.mouse.move(box.x + 60, box.y + box.height / 2, { steps: 4 });
    await page.mouse.up();
    await page.waitForFunction(([l, s]) => ripple.song.tracks()[l].sends[0] > s, [lane0, s0]);
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Send');
    assert.match(await page.locator('#mixer .strip.track').first().locator('.msend .knob.slider').first().evaluate((e) => e.style.getPropertyValue('--fill')), /^\d+%$/);
    // Back to dials, from the command.
    await page.evaluate(() => ripple.commands.run('mixer-sends-sliders'));
    await page.waitForFunction(() => !document.querySelector('#mixer .msend .knob.slider'));

    // Configure Mixer: right-click a strip; hide Sends and Device Slots; Hide Section on In/Out.
    const strips = await page.locator('#mixer .strip').count();
    await page.locator('#mixer .strip.track .strip-name').first().click({ button: 'right' });
    await page.waitForSelector('.mix-menu .mix-menu-head >> text=Configure Mixer');
    await page.click('.mix-menu [data-act="section:sends"]');
    await page.waitForFunction(() => !document.querySelector('#mixer .strip-sends'));
    await page.locator('#mixer .strip.track').first().click({ button: 'right' });
    await page.click('.mix-menu [data-act="section:slots"]');
    await page.waitForFunction(() => !document.querySelector('#mixer .mix-slots'));
    await page.locator('#mixer .strip.track [data-section="io"]').first().click({ button: 'right' });
    await page.click('.mix-menu [data-act="hide"]');
    await page.waitForFunction(() => !document.querySelector('#mixer .strip-io'));
    await page.locator('#mixer .strip.track').first().click({ button: 'right' });
    await page.click('.mix-menu [data-act="section:returns"]');
    await page.waitForFunction(() => !document.querySelector('#mixer .strip.ret'));
    assert.equal(await page.locator('#mixer .strip').count(), strips - 2, 'the returns\' strips hidden');
    assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('ripple.mixerView')).hidden), ['slots', 'io', 'sends', 'returns']);
    // With less in them the faders grow, and the song is untouched.
    const undos = await page.evaluate(() => ripple.song.undos.length);
    await page.locator('#mixer .strip.master').click({ button: 'right' });
    await page.click('.mix-menu [data-act="all"]');
    await page.waitForSelector('#mixer .strip-sends');
    await page.waitForSelector('#mixer .strip.ret');
    assert.equal(await page.evaluate(() => ripple.song.undos.length), undos, 'a view, not a change to the song');
    // Escape closes the menu.
    await page.locator('#mixer .strip.master').click({ button: 'right' });
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.mix-menu').count(), 0);
    if (shots) await page.screenshot({ path: path.join(shots, 'mixer-live13.png') });

    // The Session's mixer: the same view (right-click a cell), and Unsolo under the scene column.
    await page.keyboard.press('Alt+m');
    await page.evaluate(() => ripple.commands.run('session'));
    await page.waitForSelector('.ses-mix.master .sm-unsolo:disabled');
    await page.locator('.ses-mix:not(.master)').first().locator('.sm-sends').click({ button: 'right' });
    await page.click('.mix-menu [data-act="sliders"]');
    await page.waitForSelector('.ses-mix .sm-send.slider');
    await page.locator('.ses-mix:not(.master)').first().click({ button: 'right' });
    await page.click('.mix-menu [data-act="section:sends"]');
    await page.waitForFunction(() => !document.querySelector('.ses-mix .sm-send'));
    await page.locator('.ses-mix:not(.master)').nth(1).locator('.sm-solo').click();
    await page.waitForSelector('.ses-mix.master .sm-unsolo.on:not(:disabled)');
    await page.click('.ses-mix.master .sm-unsolo');
    await page.waitForFunction(() => ripple.song.tracks().every((t) => !t.solo));
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Unsolo all');
    if (shots) await page.screenshot({ path: path.join(shots, 'mixer-session.png') });
  } finally {
    await ctx.close();
  }
};

if (require.main === module) {
  const { chromium } = require('playwright');
  (async () => {
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      await module.exports(browser, process.argv[2] || 'http://localhost:8765/app/web/', errors, process.argv[3] || null);
      assert.deepEqual(errors, [], 'no page errors');
      console.log('mixer: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
