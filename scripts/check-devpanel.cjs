// The device panel (M25 W3), in a page of its own: the "+" popover (type "rev", Enter adds
// Reverb; recents; categories; Esc and a click outside close it), the splitter (dragged, kept
// over a reload, the piano roll's height apart, double-click resets), and the instrument picker
// as a readable list. Run from check-lite.cjs (checkDevPanel), or alone:
//   node scripts/check-devpanel.cjs [http://localhost:8765/app/web/] [shots-dir]
const assert = require('node:assert/strict');

const inView = (b, vw, vh) => b && b.x >= 0 && b.y >= 0 && b.x + b.width <= vw && b.y + b.height <= vh;

async function checkDevPanel(browser, url, shots) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const errors = [];
  try {
    const page = await ctx.newPage();
    page.on('pageerror', (e) => errors.push(e.message));
    await page.goto(`${url}?demo`);
    await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    await page.evaluate(() => localStorage.removeItem('ripple-lite:recent-devices'));
    await page.click('.head >> nth=0 >> .name');
    await page.waitForSelector('#devices .add-device-btn');
    const devs = () => page.evaluate(() => ripple.song.tracks()[0].devices.map((d) => d.kind));
    const before = await devs();

    // "+" opens a popover over the page, on screen, with the search focused.
    await page.click('#devices > .add-device .add-device-btn');
    const pop = page.locator('#devices .add-device-menu');
    await pop.waitFor();
    assert.ok(inView(await pop.boundingBox(), 1600, 900), 'the popover is on screen');
    assert.ok((await pop.boundingBox()).height > 300, 'and tall enough to read');
    assert.ok(await page.evaluate(() => document.activeElement?.classList.contains('add-filter')), 'the search has the keys');
    assert.ok(await page.locator('#devices .add-cats .add-cat >> text=Dynamics').count() === 1, 'a Dynamics category');
    if (shots) await page.screenshot({ path: `${shots}/add-popover.png` });
    // Typing filters; Space goes to the search, not the transport.
    await page.keyboard.type('rev');
    assert.equal(await page.evaluate(() => ripple.engine.status.playing), false, 'typing a space or letters does not play');
    assert.equal(await pop.locator('.add-entry').first().getAttribute('data-add'), 'reverb', 'Reverb first for "rev"');
    assert.ok(await pop.locator('.add-entry.hi[data-add="reverb"]').count() === 1, 'and highlighted');
    assert.ok(await pop.locator('[data-add="hybrid"]').count() === 1, 'Hybrid Reverb too');
    assert.equal(await pop.locator('[data-add="comp"]').count(), 0, 'not the compressor');
    if (shots) await page.screenshot({ path: `${shots}/add-popover-rev.png` });
    await page.keyboard.press('Enter');
    await page.waitForFunction((n) => ripple.song.tracks()[0].devices.length === n + 1, before.length);
    assert.deepEqual(await devs(), [...before, 'reverb'], 'Enter adds Reverb at the end');
    assert.equal(await page.locator('#devices .add-device-menu').count(), 0, 'and closes the popover');
    // It is one undo step.
    await page.keyboard.press('Control+z');
    await page.waitForFunction((n) => ripple.song.tracks()[0].devices.length === n, before.length);

    // Again: Reverb is under Recent; the arrows move; Esc closes; Space plays again after.
    await page.click('#devices > .add-device .add-device-btn');
    await pop.waitFor();
    assert.equal(await pop.locator('.add-list [data-recent]').first().getAttribute('data-recent'), 'reverb', 'Reverb is recent');
    assert.equal(await pop.locator('.add-head').first().textContent(), 'Recent');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    assert.equal(await pop.locator('.add-entry.hi').count(), 1, 'one entry is highlighted');
    // A category shows only its devices.
    await pop.locator('.add-cat[data-cat="Dynamics"]').click();
    assert.deepEqual(await pop.locator('.add-head').allTextContents(), ['Dynamics']);
    assert.ok(await pop.locator('[data-add="limiter"]').isVisible());
    assert.equal(await pop.locator('[data-add="reverb"]').count(), 0);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('#devices .add-device-menu').count(), 0, 'Esc closes it');
    // A click outside closes it too, and adds nothing.
    await page.click('#devices > .add-device .add-device-btn');
    await pop.waitFor();
    await page.mouse.click(800, 300);
    assert.equal(await page.locator('#devices .add-device-menu').count(), 0, 'a click outside closes it');
    assert.deepEqual(await devs(), before);
    // Nothing matching says so.
    await page.click('#devices > .add-device .add-device-btn');
    await page.keyboard.type('zzzz');
    assert.equal(await pop.locator('.add-none').textContent(), 'Nothing matches');
    await page.keyboard.press('Enter');
    assert.deepEqual(await devs(), before, 'Enter on nothing adds nothing');
    await page.keyboard.press('Escape');

    // The splitter: dragged up 150 px the panel grows by as much, and the timeline gives it room.
    const panelH = () => page.evaluate(() => Math.round(document.getElementById('devices').getBoundingClientRect().height));
    const mainBottom = () => page.evaluate(() => Math.round(document.querySelector('main').getBoundingClientRect().bottom));
    // The default (M26): fitted to the track's tallest device, never below 190 px, every card whole.
    const fit = await panelH();
    assert.ok(fit >= 190, `the default height (${fit})`);
    const cutOff = () => page.evaluate(() => {
      const p = document.getElementById('devices'), b = p.getBoundingClientRect().top + p.clientTop + p.clientHeight;
      return [...p.children].filter((c) => c.matches('.device') && c.getBoundingClientRect().bottom > b + 0.5).map((c) => c.className);
    });
    assert.deepEqual(await cutOff(), [], 'no card is cut off at the bottom');
    const sb = await page.locator('#panel-split').boundingBox();
    assert.ok(sb && Math.abs(sb.y + sb.height / 2 - (900 - fit)) <= 2, 'the splitter sits on the panel edge');
    assert.ok(await page.evaluate(() => getComputedStyle(document.getElementById('panel-split'), '::after').opacity) > 0.5, 'its grip shows without a hover');
    await page.mouse.move(800, sb.y + sb.height / 2);
    await page.mouse.down();
    await page.mouse.move(800, sb.y + sb.height / 2 - 150, { steps: 6 });
    await page.mouse.up();
    assert.equal(await panelH(), fit + 150, 'dragged 150 px up');
    assert.equal(await mainBottom(), 900 - fit - 150, 'the arrangement ends above it');
    if (shots) await page.screenshot({ path: `${shots}/panel-dragged.png` });
    // A dragged height wins over the fitted one: another track keeps it.
    await page.click('.head >> nth=1 >> .name');
    await page.waitForTimeout(100);
    assert.equal(await panelH(), fit + 150, 'the dragged height holds on another track');
    await page.click('.head >> nth=0 >> .name');
    // It can't take the whole window.
    await page.mouse.move(800, 900 - fit - 150);
    await page.mouse.down();
    await page.mouse.move(800, 10, { steps: 4 });
    await page.mouse.up();
    assert.ok(await panelH() <= 900 - 52 - 140, 'the timeline keeps its room');
    // The arrow keys move it.
    await page.focus('#panel-split');
    await page.keyboard.press('End');
    assert.equal(await panelH(), 120, 'End: the smallest');
    await page.keyboard.press('ArrowUp');
    assert.equal(await panelH(), 136);
    for (let i = 0; i < 13; i++) await page.keyboard.press('ArrowUp');
    assert.equal(await panelH(), 344);
    // The piano roll keeps its own height.
    await page.click('.head >> nth=4 >> .name');
    await page.keyboard.press('Control+Shift+M');
    await page.waitForFunction(() => document.body.classList.contains('roll-open'));
    const rollH = () => page.evaluate(() => Math.round(document.getElementById('roll').getBoundingClientRect().height));
    assert.equal(await rollH(), 354, 'the roll at its own default');
    const rs = await page.locator('#panel-split').boundingBox();
    await page.mouse.move(800, rs.y + rs.height / 2);
    await page.mouse.down();
    await page.mouse.move(800, rs.y + rs.height / 2 - 100, { steps: 4 });
    await page.mouse.up();
    assert.equal(await rollH(), 454, 'the roll dragged on its own');
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.body.classList.contains('roll-open'));
    await page.click('.head >> nth=0 >> .name');
    assert.equal(await panelH(), 344, 'the devices keep theirs');

    // Both heights survive a reload.
    await page.reload();
    await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    assert.equal(await panelH(), 344, 'the device panel height is remembered');
    assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('ripple-lite:panel-heights'))), { devices: 344, roll: 454 });

    // The instrument picker: a list, each name readable, scrolling when it outgrows the panel.
    await page.click('.head >> nth=4 >> .name');
    await page.waitForSelector('#devices .inst-pick');
    const pick = await page.evaluate(() => {
      const box = document.querySelector('#devices .inst-pick');
      const rows = [...box.querySelectorAll('.inst-choice')];
      return {
        cols: new Set(rows.map((r) => Math.round(r.getBoundingClientRect().left))).size,
        minH: Math.min(...rows.map((r) => r.getBoundingClientRect().height)),
        cut: rows.filter((r) => r.scrollWidth > r.clientWidth + 1 && !r.title).map((r) => r.textContent),
        titled: rows.every((r) => r.title),
      };
    });
    assert.equal(pick.cols, 1, 'one column');
    assert.ok(pick.minH >= 18, `rows tall enough to read (${pick.minH})`);
    assert.deepEqual(pick.cut, [], 'nothing cut short without its title');
    assert.ok(pick.titled, 'every row has its full name');
    // Double-click resets to the default; at the default the list scrolls.
    await page.dblclick('#panel-split');
    await page.waitForTimeout(100);
    const reset = await panelH();
    assert.ok(reset >= 190 && reset < 344, `double-click resets to the fitted default (${reset})`);
    assert.deepEqual(await cutOff(), [], 'and every card is whole');
    assert.ok(await page.evaluate(() => { const b = document.querySelector('#devices .inst-pick'); return b.scrollHeight > b.clientHeight && getComputedStyle(b).overflowY === 'auto'; }), 'the list scrolls');
    if (shots) await page.screenshot({ path: `${shots}/panel-190.png` });
    // A label cut short shows its whole text on hover.
    const cut = await page.evaluate(() => {
      const el = document.createElement('span');
      el.style.cssText = 'display:block;width:30px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis';
      el.textContent = 'Hat Closed';
      el.id = 'cut-label';
      document.getElementById('devices').append(el);
      return true;
    });
    assert.ok(cut);
    await page.hover('#cut-label');
    assert.equal(await page.getAttribute('#cut-label', 'title'), 'Hat Closed', 'a truncated label gets a title');
    assert.deepEqual(errors, []);
  } finally {
    await ctx.close();
  }
}

module.exports = { checkDevPanel };

if (require.main === module) {
  const { chromium } = require('playwright');
  (async () => {
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    try {
      await checkDevPanel(browser, process.argv[2] || 'http://localhost:8765/app/web/', process.argv[3]);
      console.log('devpanel: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
