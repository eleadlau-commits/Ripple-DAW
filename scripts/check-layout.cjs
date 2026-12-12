// A layout that fits (M25): at 1280, 1366, 1600 and 1920 × 900, no control of the top bar and
// no tour target is outside the window, the bar keeps one line, and what gave way is in the "⋯"
// menu, whose rows are on screen and work. The Bin hides while it has nothing to show, and the
// browser build's Plug-ins card is folded. A screenshot of each width goes to the folder given
// (default: no screenshots). Called from check-lite.cjs; on its own:
//   node scripts/check-layout.cjs [http://localhost:8765/app/web/] [screenshot folder]
const assert = require('node:assert/strict');
const path = require('node:path');
const { barClick } = require('./bar.cjs');

const WIDTHS = [1280, 1366, 1600, 1920];

// Every shown control of the bar (its own elements and the transport's) and its box.
const offscreen = () => {
  const out = [];
  const W = window.innerWidth;
  const bar = document.querySelector('header.bar');
  const els = [...bar.children, ...bar.querySelector('.transport').children];
  for (const el of els) {
    if (el.classList.contains('spacer') || el.classList.contains('transport') || !el.checkVisibility()) continue;
    const r = el.getBoundingClientRect();
    if (r.width === 0) continue;
    if (r.left < 0 || r.right > W + 0.5 || r.top < 0 || r.bottom > bar.getBoundingClientRect().bottom + 0.5) out.push(`${el.id || el.className} ${Math.round(r.left)}..${Math.round(r.right)}`);
  }
  if (bar.scrollWidth > bar.clientWidth + 1) out.push(`the bar scrolls: ${bar.scrollWidth} > ${bar.clientWidth}`);
  return out;
};

const frames = (page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));

module.exports = async function checkLayout(browser, url, errors, shots = null) {
  for (const width of WIDTHS) {
    const ctx = await browser.newContext({ viewport: { width, height: 900 } });
    await ctx.addInitScript(() => {
      localStorage.setItem('ripple-lite:firstrun', 'done');
      localStorage.setItem('ripple-lite:tour', 'done');
    });
    const page = await ctx.newPage();
    page.on('pageerror', (e) => errors.push(`layout ${width}: ${e.message}`));
    page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(`layout ${width}: ${m.text()}`); });
    try {
      await page.goto(url);
      await page.waitForFunction(() => window.ripple?.layout && document.getElementById('help-btn'), null, { timeout: 15000 });
      await frames(page);
      assert.deepEqual(await page.evaluate(offscreen), [], `${width}: every control of the bar is on screen`);
      // It settles: nothing flaps between the bar and the menu.
      const settled = await page.evaluate(async () => {
        const a = ripple.layout.measure().applied;
        for (let i = 0; i < 12; i++) await new Promise((r) => requestAnimationFrame(r));
        return ripple.layout.measure().applied - a;
      });
      assert.equal(settled, 0, `${width}: the bar settles`);
      // The tour's targets.
      const tour = await page.evaluate(async () => {
        const { TOUR } = await import('./lite/firstrun.js');
        return TOUR.map(({ at }) => {
          const el = document.querySelector(at);
          const r = el?.getBoundingClientRect();
          const ok = !!r && el.checkVisibility() && r.width > 0 && r.left >= 0 && r.top >= 0 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5;
          return ok ? null : at;
        }).filter(Boolean);
      });
      assert.deepEqual(tour, [], `${width}: every tour target is on screen`);
      // The controls a new user needs first never give way.
      for (const id of ['play', 'rec', 'loop', 'metro', 'open', 'save', 'export', 'browser-btn', 'session-btn', 'mixer-btn', 'help-btn', 'palette-btn', 'master-vol', 'title', 'bpm']) {
        assert.ok(await page.evaluate((i) => document.getElementById(i).checkVisibility() && !document.getElementById('more-menu').contains(document.getElementById(i)), id), `${width}: ${id} stays in the bar`);
      }
      const hidden = await page.evaluate(() => ripple.layout.hidden());
      const inMenu = hidden.filter((id) => id !== 'logo');
      assert.equal(await page.isVisible('#more-btn'), inMenu.length > 0, `${width}: "⋯" shows only when something gave way`);
      if (width === 1920) assert.deepEqual(inMenu, [], `at 1920 every control fits: ${JSON.stringify(await page.evaluate(() => ripple.layout.measure()))}`);
      // A desktop-sized status (Link on, a long latency) still fits.
      await page.evaluate(() => { document.getElementById('link-btn').hidden = false; document.getElementById('audio').textContent = '12.3 ms'; });
      await frames(page);
      await frames(page);
      assert.deepEqual(await page.evaluate(offscreen), [], `${width}: with Link and a long latency`);
      await page.evaluate(() => { document.getElementById('link-btn').hidden = true; });
      await frames(page);
      await frames(page);
      if (inMenu.length) {
        await page.click('#more-btn');
        await page.waitForSelector('#more-menu:not([hidden])');
        const rows = await page.evaluate(() => [...document.querySelectorAll('#more-menu .more-row')].filter((r) => !r.hidden).map((r) => {
          const b = r.getBoundingClientRect();
          return { id: r.dataset.item, on: b.left >= 0 && b.right <= innerWidth && b.top >= 0 && b.bottom <= innerHeight };
        }));
        assert.ok(rows.length >= 1, `${width}: the menu has rows`);
        for (const r of rows) assert.ok(r.on, `${width}: ${r.id} in the menu is on screen`);
        if (shots) await page.screenshot({ path: path.join(shots, `layout-${width}-menu.png`) });
        // Escape closes it.
        await page.keyboard.press('Escape');
        assert.ok(await page.isHidden('#more-menu'), `${width}: Escape closes the menu`);
        // A control in the menu still works: MIDI overdub from the menu.
        if (inMenu.includes('overdub')) {
          await barClick(page, '#overdub');
          assert.ok(await page.evaluate(() => document.getElementById('overdub').classList.contains('on')), `${width}: overdub from the menu`);
          await barClick(page, '#overdub');
        }
      }
      // The Bin: hidden with nothing in it; shown when asked, and that is kept.
      if (width === 1600) {
        assert.ok(await page.evaluate(() => document.querySelector('main').classList.contains('no-bin')), 'an empty Bin is hidden');
        assert.ok(await page.isHidden('aside.bin'));
        // The browser build's Plug-ins card is folded to one line; it unfolds, and folds again.
        await page.waitForSelector('#devices .device.plugins.folded');
        const w = await page.evaluate(() => document.querySelector('#devices .device.plugins.folded').getBoundingClientRect().width);
        assert.ok(w <= 40, `the folded Plug-ins card is narrow (${w})`);
        await page.click('#devices .device.plugins.folded');
        await page.waitForSelector('#devices .device.plugins:not(.folded) .plug-fold');
        await page.click('#devices .device.plugins .plug-fold');
        await page.waitForSelector('#devices .device.plugins.folded');
        await page.evaluate(() => ripple.commands.run('show-bin'));
        assert.ok(await page.isVisible('aside.bin'), 'the palette shows the Bin');
        await page.reload();
        await page.waitForFunction(() => window.ripple?.layout, null, { timeout: 15000 });
        assert.ok(await page.isVisible('aside.bin'), 'and it stays after a reload');
        await page.evaluate(() => ripple.commands.run('show-bin'));
        assert.ok(await page.isHidden('aside.bin'), 'and hides again');
      }
      if (shots) await page.screenshot({ path: path.join(shots, `layout-${width}.png`) });
    } finally {
      await ctx.close();
    }
  }
};

if (require.main === module) {
  (async () => {
    const { chromium } = require('playwright');
    const url = process.argv[2] || 'http://localhost:8765/app/web/';
    const shots = process.argv[3] || null;
    if (shots) require('node:fs').mkdirSync(shots, { recursive: true });
    const browser = await chromium.launch({ args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      await module.exports(browser, url, errors, shots);
      assert.deepEqual(errors, [], 'no page errors');
      console.log('check-layout: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
