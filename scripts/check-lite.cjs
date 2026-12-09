// Opens Ripple Lite in headless Chromium and checks the M1 basics end to end: the sample song
// opens, plays through the engine, a clip drags to another track, undo puts it back, and a
// recording from the (fake) microphone lands as a clip on the armed track.
// Usage: serve the repo root (python3 -m http.server 8765), then
//   node scripts/check-lite.cjs [http://localhost:8765/app/web/] [screenshot.png]
const { chromium } = require('playwright');
const assert = require('node:assert/strict');

const url = process.argv[2] || 'http://localhost:8765/app/web/';
const shot = process.argv[3];

(async () => {
  const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(m.text()); });
  try {
    await page.goto(`${url}?demo`);
    await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    const clips = () => page.evaluate(() => ripple.song.clips().map((c) => [c.name, c.lane, c.at]));
    assert.deepEqual(await clips(), [['Kick', 0, 0], ['Bass', 1, 2], ['Pad', 2, 4]]);
    assert.equal(await page.evaluate(() => ripple.song.bin().length), 1);
    if (shot) await page.screenshot({ path: shot });

    await page.keyboard.press('Space');
    await page.waitForTimeout(1200);
    const s = await page.evaluate(() => ({ pos: ripple.engine.status.position, master: [...ripple.engine.status.master] }));
    assert.ok(s.pos > 24000, `the playhead moves (${s.pos})`);
    assert.ok(s.master[0] > 0 && s.master[1] > 0, `both master channels sound (${s.master})`);
    await page.keyboard.press('Space');

    const at = await page.evaluate(() => {
      const c = ripple.song.clips()[0];
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x: r.left + ripple.view.x(c.at) + 20, y: r.top + ripple.view.y(c.lane) + 30 };
    });
    await page.mouse.move(at.x, at.y);
    await page.mouse.down();
    await page.mouse.move(at.x + 200, at.y + 72, { steps: 8 });
    await page.mouse.up();
    await page.waitForTimeout(300);
    const moved = (await clips())[0];
    assert.equal(moved[1], 1, 'dragged to track 2');
    assert.ok(moved[2] > 0, 'dragged later');

    await page.keyboard.press('Control+z');
    await page.waitForTimeout(300);
    assert.deepEqual((await clips())[0], ['Kick', 0, 0], 'undo puts it back');

    // Record: pick track 4, arm it (A), record (R) for a second, stop (Space).
    await page.keyboard.press('Escape');
    await page.locator('.head').nth(3).click({ position: { x: 30, y: 50 } });
    await page.keyboard.press('Home');
    await page.keyboard.press('a');
    await page.waitForFunction(() => document.querySelectorAll('.head .arm.on').length === 1, null, { timeout: 5000 });
    await page.keyboard.press('r');
    await page.waitForTimeout(1500);
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-recording.png') });
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.song.clips().length === 4, null, { timeout: 5000 });
    const rec = await page.evaluate(() => {
      const c = ripple.song.clips().find((x) => x.name.startsWith('Recording'));
      return { lane: c.lane, at: c.at, len: c.len, mime: ripple.song.files[c.media].mime };
    });
    assert.equal(rec.lane, 3, 'recorded onto track 4');
    assert.ok(rec.at < 0.2, `starts near the playhead (${rec.at})`);
    assert.ok(rec.len > 0.8 && rec.len < 2.5, `about a second long (${rec.len})`);
    assert.equal(rec.mime, 'audio/wav');
    await page.keyboard.press('Control+z');
    await page.waitForTimeout(200);
    assert.equal(await page.evaluate(() => ripple.song.clips().length), 3, 'undo removes the take');
    assert.deepEqual(errors, []);
    console.log('lite: ok');
  } finally {
    await browser.close();
  }
})().catch((e) => { console.error(e); process.exit(1); });
