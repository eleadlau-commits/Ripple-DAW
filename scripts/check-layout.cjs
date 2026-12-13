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

// A device panel that fits (M26): at these sizes (a small window last), the Beat template's Drum
// Rack is whole in the panel, a device picked or added is scrolled into view, the Patch view and
// the Patch editor are inside the window (the editor still after a drag past the corner), and
// the piano roll's tool bar keeps every control on screen, the rest in its "⋯" menu.
const PANEL_SIZES = [[1366, 768], [1600, 900], [1920, 1080], [1100, 700]];

// The box of `sel` and whether it is inside the window and inside what its panel shows.
const boxIn = ([sel, within]) => {
  const el = document.querySelector(sel);
  if (!el) return { missing: sel };
  const r = el.getBoundingClientRect();
  const p = within && document.querySelector(within);
  const v = p ? (() => { const b = p.getBoundingClientRect(); return { l: b.left + p.clientLeft, t: b.top + p.clientTop, r: b.left + p.clientLeft + p.clientWidth, b: b.top + p.clientTop + p.clientHeight }; })() : { l: 0, t: 0, r: innerWidth, b: innerHeight };
  const ok = r.width > 0 && r.left >= Math.max(0, v.l) - 0.5 && r.top >= Math.max(0, v.t) - 0.5 && r.right <= Math.min(innerWidth, v.r) + 0.5 && r.bottom <= Math.min(innerHeight, v.b) + 0.5;
  return { ok, box: [Math.round(r.left), Math.round(r.top), Math.round(r.right), Math.round(r.bottom)], view: [Math.round(v.l), Math.round(v.t), Math.round(v.r), Math.round(v.b)] };
};

async function checkPanels(browser, url, errors, shots) {
  for (const [width, height] of PANEL_SIZES) {
    const tag = `panel ${width}×${height}`;
    const ctx = await browser.newContext({ viewport: { width, height } });
    await ctx.addInitScript(() => {
      localStorage.setItem('ripple-lite:firstrun', 'done');
      localStorage.setItem('ripple-lite:tour', 'done');
    });
    const page = await ctx.newPage();
    page.on('pageerror', (e) => errors.push(`${tag}: ${e.message}`));
    page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(`${tag}: ${m.text()}`); });
    const inside = async (sel, what, within = '#devices') => {
      const b = await page.evaluate(boxIn, [sel, within]);
      assert.ok(b.ok, `${tag}: ${what} is in view (${JSON.stringify(b)})`);
    };
    try {
      await page.goto(url);
      await page.waitForFunction(() => window.ripple?.layout && document.getElementById('help-btn'), null, { timeout: 15000 });
      // Beat: Drums is selected, its Drum Rack whole in the panel.
      await page.evaluate(() => ripple.commands.run('template-beat'));
      await page.waitForFunction(() => ripple.song.room?.title === 'New beat', null, { timeout: 15000 });
      await page.click('.head >> nth=0 >> .name');
      await page.waitForSelector('#devices .device.drum-rack');
      await frames(page);
      const cut = await page.evaluate(() => {
        const p = document.getElementById('devices'), b = p.getBoundingClientRect().top + p.clientTop + p.clientHeight;
        return [...p.children].filter((c) => c.matches('.device') && c.getBoundingClientRect().bottom > b + 0.5).map((c) => c.className);
      });
      assert.deepEqual(cut, [], `${tag}: the Drum Rack and every card are whole at the default height`);
      // The pad's Drum Sampler picked: in view.
      await page.click('#devices .drum-rack .device.drum-sampler .dev-title');
      await frames(page);
      await inside('#devices .drum-rack .device.drum-sampler', 'the picked Drum Sampler');
      if (shots) await page.screenshot({ path: path.join(shots, `panel-${width}-drums.png`) });
      // A device added at the end of the chain: in view.
      await page.click('#devices > .add-device .add-device-btn');
      await page.keyboard.type('reverb');
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.at(-1)?.kind === 'reverb');
      const rev = await page.evaluate(() => ripple.song.tracks()[0].devices.at(-1).id);
      await page.waitForSelector(`#devices > .device[data-device="${rev}"]`);
      await frames(page);
      await inside(`#devices > .device[data-device="${rev}"]`, 'the Reverb just added');
      // A Patch Effect, its Patch view, and its editor.
      await page.click('#devices > .add-device .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="pdEffect"]');
      await page.waitForSelector('#devices .device.pdpatch .pd-load');
      await frames(page);
      await inside('#devices .device.pdpatch', 'the Patch Effect just added');
      await page.click('#devices .device.pdpatch .pd-tab >> text=Patch');
      await page.waitForSelector('#devices .device.pdpatch .pdv-preview');
      await frames(page);
      await frames(page);
      await inside('#devices .device.pdpatch', 'the Patch Effect showing its patch');
      if (shots) await page.screenshot({ path: path.join(shots, `panel-${width}-patch.png`) });
      await page.click('#devices .device.pdpatch .pd-open');
      await page.waitForSelector('.pdv-panel');
      await inside('.pdv-panel', 'the Patch editor', null);
      const head = await page.locator('.pdv-head h2').boundingBox();
      await page.mouse.move(head.x + 4, head.y + 4);
      await page.mouse.down();
      await page.mouse.move(width + 300, height + 300, { steps: 4 });
      await page.mouse.up();
      await inside('.pdv-panel', 'the Patch editor dragged past the corner', null);
      if (shots) await page.screenshot({ path: path.join(shots, `panel-${width}-editor.png`) });
      await page.click('.pdv-panel .pdv-close');
      await page.waitForSelector('.pdv-overlay', { state: 'detached' });
      // The piano roll on the Bassline: every control of its bar on screen, the rest in "⋯".
      await page.evaluate(() => { const c = ripple.song.clips().find((x) => x.name === 'Bassline'); ripple.ui.sel = new Set([c.id]); ripple.commands.run('piano-roll'); });
      await page.waitForFunction(() => document.body.classList.contains('roll-open'));
      await frames(page);
      await frames(page);
      const off = await page.evaluate(() => {
        const bar = document.querySelector('#roll .roll-bar');
        const b = bar.getBoundingClientRect();
        const bad = [...bar.children].filter((c) => !c.classList.contains('spacer') && c.offsetWidth > 0).filter((c) => {
          const r = c.getBoundingClientRect();
          return r.left < b.left - 0.5 || r.right > Math.min(b.right, innerWidth) + 0.5;
        }).map((c) => c.className || c.tagName);
        const out = [...document.querySelectorAll('#roll .roll-more-row')].map((r) => r.dataset.item);
        return { bad, scrolls: bar.scrollWidth > bar.clientWidth + 1, more: !document.querySelector('#roll .roll-overflow').hidden, out };
      });
      assert.deepEqual(off.bad, [], `${tag}: every control of the roll's bar is on screen`);
      assert.ok(!off.scrolls, `${tag}: the roll's bar doesn't run past its end`);
      if (width === 1920) assert.deepEqual(off.out.filter((id) => !['expr', 'edit'].includes(id)), [], `at 1920 little gives way: ${off.out}`);
      if (width <= 1366) assert.ok(off.more, `${tag}: the roll's "⋯" holds what gave way`);
      if (off.more) {
        await page.click('#roll .roll-overflow');
        await page.waitForSelector('#roll .roll-more-menu:not([hidden])');
        await inside('#roll .roll-more-menu', 'the roll\'s "⋯" menu', null);
        const rows = await page.evaluate(() => [...document.querySelectorAll('#roll .roll-more-row')].map((r) => { const b = r.getBoundingClientRect(); return b.right <= innerWidth + 0.5 && b.bottom <= innerHeight + 0.5 && b.left >= 0; }));
        assert.ok(rows.length && rows.every(Boolean), `${tag}: its rows on screen`);
        if (shots) await page.screenshot({ path: path.join(shots, `panel-${width}-roll-menu.png`) });
        // A control in the menu works: Legato, if it gave way, is one undo step.
        if (await page.isVisible('#roll .roll-more-row[data-item="edit"]')) {
          const n = await page.evaluate(() => ripple.song.undos.length);
          await page.click('#roll .roll-more-row[data-item="edit"] button >> text=Legato');
          await page.waitForFunction((k) => ripple.song.undos.length === k + 1, n);
        }
        await page.click('#roll .roll-overflow');
        assert.ok(await page.isHidden('#roll .roll-more-menu'), `${tag}: "⋯" closes it`);
      }
      if (shots) await page.screenshot({ path: path.join(shots, `panel-${width}-roll.png`) });
    } finally {
      await ctx.close();
    }
  }
}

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
  await checkPanels(browser, url, errors, shots);
};
module.exports.checkPanels = checkPanels;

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
