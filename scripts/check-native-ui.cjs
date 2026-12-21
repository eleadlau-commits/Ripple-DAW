// The native UI in the browser (engine/crates/ripple-ui built by scripts/build-native-web.sh):
// the page starts it on its canvas (WebGPU, or WebGL2 on SwiftShader here), nothing throws, and
// it draws the Workspace (the top bar's panel colour, a track's colour strip), and it plays the
// demo through the page's engine (ripple-bridge's WebBridge on engine-worklet.js and
// ripple_wasm.wasm, built by scripts/build-web.sh): after Space the playhead moves and the master
// meter reads sound. The UI's own behaviour is checked natively (cargo test in the crate:
// egui_kittest on its AccessKit tree).
// Usage: serve the repo root, then node scripts/check-native-ui.cjs [url] [screenshot.png]
const { chromium } = require('playwright');
const assert = require('node:assert/strict');

const url = process.argv[2] || 'http://localhost:8765/app/web/native/';
const shot = process.argv[3];

(async () => {
  const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver|WebGPU|webgpu/i.test(m.text())) errors.push(m.text()); });
  await page.goto(url);
  await page.waitForFunction(() => !document.getElementById('loading') || /couldn/.test(document.getElementById('loading').textContent), null, { timeout: 60000 });
  const note = await page.evaluate(() => document.getElementById('loading')?.textContent || '');
  assert.equal(note, '', 'the app started');
  // A few frames, then Space (play) and the palette (Ctrl+K), which must not throw.
  await page.waitForTimeout(1500);
  await page.mouse.click(800, 500);
  // The click (in the arrangement's lanes, so it moved the playhead there) started the engine
  // (a gesture); Home puts the playhead back at the start, Space plays the demo through it.
  await page.keyboard.press('Home');
  await page.waitForTimeout(200);
  await page.keyboard.press('Space');
  await page.waitForFunction(() => { const s = window.rippleEngineState(); return s.error || (s.playing && s.seconds > 1 && s.heard > 0.01); }, null, { timeout: 30000 })
    .catch(() => {});
  const played = await page.evaluate(() => window.rippleEngineState());
  assert.equal(played.error, null, 'the engine started');
  assert.ok(played.playing, 'it plays');
  assert.ok(played.seconds > 1, `the playhead moves (${played.seconds} s)`);
  assert.ok(played.heard > 0.01, `the master meter reads sound (${played.heard})`);
  await page.keyboard.press('Space');
  await page.waitForFunction(() => !window.rippleEngineState().playing, null, { timeout: 15000 }).catch(() => {});
  assert.equal((await page.evaluate(() => window.rippleEngineState())).playing, false, 'Space stops it');
  await page.keyboard.press('Control+K');
  await page.keyboard.type('undo');
  await page.waitForTimeout(500);
  await page.keyboard.press('Escape');
  await page.waitForTimeout(300);
  const png = await page.screenshot(shot ? { path: shot } : {});
  // The pixels: the top bar's panel (#12141a) and the first track's strip (#46d1e0) are there.
  const seen = await page.evaluate(async (b64) => {
    const img = new Image();
    img.src = 'data:image/png;base64,' + b64;
    await img.decode();
    const c = new OffscreenCanvas(img.width, img.height);
    const g = c.getContext('2d');
    g.drawImage(img, 0, 0);
    const d = g.getImageData(0, 0, img.width, img.height).data;
    const has = (r, gg, b) => { for (let i = 0; i < d.length; i += 4) if (Math.abs(d[i] - r) < 6 && Math.abs(d[i + 1] - gg) < 6 && Math.abs(d[i + 2] - b) < 6) return true; return false; };
    return { panel: has(0x12, 0x14, 0x1a), strip: has(0x46, 0xd1, 0xe0) };
  }, png.toString('base64'));
  assert.ok(seen.panel, 'the top bar is drawn');
  assert.ok(seen.strip, 'the first track\'s colour is drawn');
  assert.deepEqual(errors, [], 'no errors');
  await browser.close();
  console.log(`native UI in the browser: ok (played to ${played.seconds.toFixed(2)} s, master peak ${played.heard.toFixed(3)})`);
})().catch((e) => { console.error(e); process.exit(1); });
