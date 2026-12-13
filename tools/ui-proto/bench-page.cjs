// Runs today's page through the UI benchmark (app/web/lite/bench-ui.js) in Chromium and prints
// its report. Serve the repo root first (python3 -m http.server 8790).
//   node tools/ui-proto/bench-page.cjs [url] [--gpu]
const { chromium } = require('playwright');
const url = process.argv.find((a) => a.startsWith('http')) || 'http://localhost:8790/app/web/';
(async () => {
  const args = ['--disable-gpu-vsync', '--disable-frame-rate-limit'];
  const browser = await chromium.launch({ args });
  const page = await browser.newPage({ viewport: { width: 1600, height: 900 } });
  page.on('pageerror', (e) => console.error('page error:', e.message));
  await page.goto(`${url}?bench=ui`);
  await page.waitForFunction(() => window.ripple?.benchResult, null, { timeout: 600000, polling: 1000 });
  const r = await page.evaluate(() => window.ripple.benchResult);
  console.log(JSON.stringify(r));
  await browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
