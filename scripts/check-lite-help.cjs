// check-lite's Help panel checks (M24 W5), in a page of their own: F1 opens the manual, opens on
// the picked device's page, every manual link reaches a page and a heading the panel draws, the
// device titles tell what they do on hover, the shortcut sheet follows the keys, and search
// finds a section. Called from check-lite.cjs: require('./check-lite-help.cjs')(browser, url, errors).
const assert = require('node:assert/strict');

module.exports = async function checkHelp(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const p = await ctx.newPage();
  p.on('pageerror', (e) => errors.push(`help: ${e.message}`));
  p.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`help: ${x.text()}`); });
  try {
    await p.goto(`${url}?demo`);
    await p.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    const shown = () => p.evaluate(() => { const b = document.getElementById('help'); const pg = b.querySelector('.help-page'); return { open: !b.hidden, page: pg.dataset.page || null, device: pg.dataset.device || null, h1: pg.querySelector('h1')?.textContent || null }; });

    // F1 with nothing picked: the manual's first chapter. Esc closes it.
    await p.mouse.move(800, 300);
    await p.keyboard.press('F1');
    await p.waitForFunction(() => document.querySelector('#help .help-page h1'), null, { timeout: 5000 });
    assert.deepEqual(await shown(), { open: true, page: 'getting-started', device: null, h1: 'Getting started' });
    await p.keyboard.press('Escape');
    assert.equal((await shown()).open, false, 'Esc closes Help');
    // The Help button in the top bar opens it too.
    await p.click('#help-btn');
    assert.equal((await shown()).open, true, 'the Help button opens it');
    await p.click('#help .help-close');
    assert.equal((await shown()).open, false);

    // A device clicked in the panel: F1 opens on its page (made from its registry entry).
    await p.evaluate(() => ripple.song.change('Echo', (w, r) => ripple.L.addDevice(w, r, 0, 'echo')));
    await p.evaluate(() => { ripple.ui.lane = 0; });
    const card = await p.waitForSelector('#devices .device[data-kind="echo"] .dev-title', { timeout: 5000 });
    // Its title says what it does when the mouse rests on it.
    await card.hover();
    const tip = await card.getAttribute('title');
    assert.match(tip, /^Echo: A tape-style delay/, `the card's title tells what Echo does: ${tip}`);
    assert.match(tip, /F1 opens its page/);
    // Picked as a click on the card picks it (devices.js: a pointerdown in the panel).
    await p.evaluate(() => document.querySelector('#devices .device[data-kind="echo"]').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })));
    assert.ok(await p.evaluate(() => !!ripple.ui.device), 'the device is picked');
    await p.mouse.move(800, 300); // off the card: F1 goes by the picked device
    await p.keyboard.press('F1');
    await p.waitForFunction(() => document.querySelector('#help .help-page')?.dataset.device, null, { timeout: 5000 });
    assert.deepEqual(await shown(), { open: true, page: 'device-reference', device: 'echo', h1: 'Echo' });
    assert.ok(await p.evaluate(() => /Parameters you can automate/.test(document.querySelector('#help .help-page').textContent)), 'with its parameters');
    // With the mouse on another device's card, F1 opens that one's page.
    await p.keyboard.press('F1');
    await p.evaluate(() => ripple.song.change('Redux', (w, r) => ripple.L.addDevice(w, r, 0, 'redux')));
    const redux = await p.waitForSelector('#devices .device[data-kind="redux"] .dev-title', { timeout: 5000 });
    await redux.hover();
    await p.keyboard.press('F1');
    await p.waitForFunction(() => document.querySelector('#help .help-page')?.dataset.device === 'redux', null, { timeout: 5000 });
    // A desktop-only device's page says so.
    await p.evaluate(() => ripple.help.device('cvLfo'));
    assert.equal(await p.textContent('#help .help-page .help-tag'), 'Desktop app');

    // Every page of the manual draws, and every link in it reaches a page and a heading there.
    const report = await p.evaluate(async () => {
      const { PAGES, resolveLink } = await import('./lite/manual.js');
      const bad = [];
      let links = 0;
      for (const [id] of PAGES) {
        await ripple.help.go(id);
        const pg = document.querySelector('#help .help-page');
        if (!pg.querySelector('h1') || pg.dataset.page !== id || /Not found/.test(pg.querySelector('h1').textContent)) bad.push(`${id} did not draw`);
        const hrefs = [...pg.querySelectorAll('a[data-href]')].map((a) => a.dataset.href);
        for (const href of hrefs) {
          links++;
          const to = resolveLink(href, id);
          if (!to) { bad.push(`${id}: ${href}`); continue; }
          await ripple.help.go(to.page, to.anchor);
          if (pg.dataset.page !== to.page || (to.anchor && !pg.querySelector(`#help-${to.anchor}`))) bad.push(`${id}: ${href}`);
          await ripple.help.go(id);
        }
      }
      return { bad, links };
    });
    assert.deepEqual(report.bad, [], 'every manual link resolves');
    assert.ok(report.links >= 20, `links checked: ${report.links}`);
    // A link clicked goes there.
    await p.evaluate(() => ripple.help.go('contents'));
    await p.click('#help .help-page a[data-href="mixer.md"]');
    assert.equal((await shown()).page, 'mixer');

    // The shortcut sheet: made from the commands, with the keys they are on now.
    await p.click('#help .help-nav button[data-page="shortcuts"]');
    const sheet = () => p.textContent('#help .help-page');
    assert.match(await sheet(), /Play or stop/);
    assert.match(await sheet(), /F1.*Help: the manual/s);
    await p.evaluate(() => ripple.commands.setKeys('metronome', ['Alt+9']));
    await p.click('#help .help-nav button[data-page="shortcuts"]');
    assert.match(await sheet(), /Alt\+9: Metronome on or off/);
    await p.evaluate(() => ripple.commands.setKeys('metronome', ['C']));

    // The commands as help.test.mjs reads them (fixtures/commands.json: id, name and default
    // keys), so the manual's shortcuts and palette names are checked against the real app. When
    // the commands change, the file is written anew here: commit it with the change.
    const fixture = require('node:path').join(__dirname, '../app/web/lite/fixtures/commands.json');
    const live = await p.evaluate(() => ripple.commands.list.map((c) => ({ id: c.id, name: c.name, keys: [...(c.defaults || [])] })));
    const text = `[\n${live.map((c) => `  ${JSON.stringify(c)}`).join(',\n')}\n]\n`;
    const fs = require('node:fs');
    if (fs.readFileSync(fixture, 'utf8') !== text) {
      fs.writeFileSync(fixture, text);
      assert.fail('app/web/lite/fixtures/commands.json was out of date with the app\'s commands; it has been written anew: run node --test app/web/lite/help.test.mjs and commit it');
    }

    // Search across the manual: a result opens its section.
    await p.fill('#help .help-search', 'return tracks');
    await p.waitForSelector('#help .help-hit', { timeout: 5000 });
    assert.match(await p.textContent('#help .help-hit'), /Return tracks/);
    await p.click('#help .help-hit');
    assert.equal((await shown()).page, 'mixer');
    assert.equal(await p.inputValue('#help .help-search'), '');
    // It finds the lessons' steps too: a hit opens the Lessons tab.
    await p.fill('#help .help-search', 'solo the drums');
    await p.waitForFunction(() => [...document.querySelectorAll('#help .help-hit')].some((a) => /Lesson: Make a beat/.test(a.textContent)), null, { timeout: 5000 });
    await p.click('#help .help-hit:has-text("Lesson: Make a beat")');
    await p.waitForSelector('#help .help-page[data-page="lessons"] .ls-item[data-lesson="make-a-beat"]', { timeout: 5000 });

    // Keys still reach the song while Help is open: Space plays.
    await p.focus('#help .help-page');
    await p.keyboard.press('Space');
    await p.waitForFunction(() => ripple.ui.playing, null, { timeout: 5000 });
    await p.keyboard.press('Space');
    await p.keyboard.press('F1');
    assert.equal((await shown()).open, false, 'F1 again closes it');
    console.log(`  help: F1 opens the manual and the picked device's page; ${report.links} manual links resolve`);
  } finally {
    await ctx.close();
  }
};
