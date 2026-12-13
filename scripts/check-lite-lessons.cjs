// check-lite's Lessons checks (M25 W5), in a page of their own: Help's Lessons tab lists the six
// lessons; lesson 1 (Play and loop) is done by pressing its keys, each step's ring round a target
// in the window, and the lesson is kept as finished; Show me does a step; every lesson opens its
// template and points at something in the window at its first step. Screenshots go to
// LESSON_SHOTS (a folder) when it is set. Called from check-lite.cjs:
// require('./check-lite-lessons.cjs')(browser, url, errors).
const assert = require('node:assert/strict');

module.exports = async function checkLessons(browser, url, errors, { width = 1600, height = 900, shots = process.env.LESSON_SHOTS } = {}) {
  const ctx = await browser.newContext({ viewport: { width, height } });
  const p = await ctx.newPage();
  p.on('pageerror', (e) => errors.push(`lessons: ${e.message}`));
  p.on('console', (x) => { if (x.type() === 'error' && !/GL Driver|MIDI/.test(x.text())) errors.push(`lessons: ${x.text()}`); });
  p.on('dialog', (d) => d.accept()); // "Start a new song?" when the song has changes
  const shot = async (name) => { if (shots) await p.waitForTimeout(500); if (shots) await p.screenshot({ path: `${shots}/lesson-${name}-${width}.png` }); };
  try {
    await p.goto(`${url}?demo`);
    await p.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    const card = () => p.evaluate(() => {
      const c = document.querySelector('.ls-card');
      const ring = document.querySelector('.ls-ring');
      if (!c) return null;
      const r = c.getBoundingClientRect();
      const g = ring && !ring.hidden ? ring.getBoundingClientRect() : null;
      const inView = (b) => b.left >= 0 && b.top >= 0 && b.right <= innerWidth && b.bottom <= innerHeight;
      return { lesson: c.dataset.lesson, step: c.dataset.step, title: c.querySelector('h3')?.textContent, text: c.textContent, target: c.dataset.target || null, ring: !!g, cardIn: inView(r), ringIn: g ? inView(g) : null, focus: document.activeElement?.tagName };
    });
    const stepIs = (step) => p.waitForFunction((s) => document.querySelector('.ls-card')?.dataset.step === s, String(step), { timeout: 8000 });

    // Help → Lessons: the five lessons, each with Start.
    await p.keyboard.press('F1');
    await p.click('#help .help-nav button[data-page="lessons"]');
    await p.waitForSelector('#help .ls-item', { timeout: 5000 });
    const items = await p.$$eval('#help .ls-item', (xs) => xs.map((x) => ({ id: x.dataset.lesson, title: x.querySelector('b').textContent, start: x.querySelector('.ls-start')?.textContent })));
    assert.deepEqual(items.map((x) => x.id), ['play-and-loop', 'make-a-beat', 'beat-from-empty', 'record-a-take', 'launch-scenes', 'mix-and-export']);
    assert.ok(items.every((x) => x.start === 'Start'), 'none done yet');
    assert.equal(items[0].title, 'Play and loop');
    await shot('list');

    // Lesson 1, driven by its keys. Start opens the Beat template and closes Help.
    await p.click('#help .ls-item[data-lesson="play-and-loop"] .ls-start');
    await stepIs(0);
    await p.waitForFunction(() => ripple.song.room.title === 'New beat', null, { timeout: 10000 });
    assert.ok(await p.evaluate(() => document.getElementById('help').hidden), 'Help closes for the lesson');
    let c = await card();
    assert.equal(c.title, 'Play');
    assert.equal(c.target, 'play', 'the ring is round ▶');
    assert.ok(c.ring && c.ringIn && c.cardIn, `the ring and the card are in the window: ${JSON.stringify(c)}`);
    assert.notEqual(c.focus, 'BUTTON', 'the card does not take the keys');
    await shot('step1');
    const keys = [['Space', 'Turn on the metronome', 'metro'], ['C', 'Let it run on', 'loop'], ['Control+L', 'Loop again', 'loop'], ['Control+L', 'Stop', 'play']];
    for (const [i, [key, next, target]] of keys.entries()) {
      await p.keyboard.press(key);
      await stepIs(i + 1);
      c = await card();
      assert.equal(c.title, next);
      assert.equal(c.target, target);
      assert.ok(c.ringIn && c.cardIn, `step ${i + 2} in the window`);
    }
    assert.ok(await p.evaluate(() => ripple.ui.playing && ripple.ui.metronome && ripple.song.loop().on), 'the song did what the steps said');
    await p.keyboard.press('Space');
    await stepIs('done');
    assert.ok(await p.evaluate(() => !ripple.ui.playing));
    assert.match((await card()).text, /Well done/);
    assert.deepEqual(await p.evaluate(() => JSON.parse(localStorage.getItem('ripple-lite:lessons'))), ['play-and-loop'], 'kept as finished');
    await shot('done');
    // Next lesson starts Make a beat; Show me opens its drum clip in the piano roll.
    await p.click('.ls-card .ls-next');
    await p.waitForFunction(() => document.querySelector('.ls-card')?.dataset.lesson === 'make-a-beat' && document.querySelector('.ls-card').dataset.step === '0', null, { timeout: 10000 });
    await p.click('.ls-card .ls-show');
    await stepIs(1);
    assert.ok(await p.evaluate(() => !!ripple.roll.id), 'the piano roll is open');
    c = await card();
    assert.equal(c.title, 'Add hits');
    assert.ok(c.ringIn && c.cardIn, `the piano roll step in the window: ${JSON.stringify(c)}`);
    await shot('roll');
    await p.click('.ls-card .ls-show');
    await stepIs(2);
    // × ends it.
    await p.click('.ls-card .ls-close');
    assert.equal(await p.evaluate(() => !!document.querySelector('.ls-card, .ls-ring') || !!ripple.help.lessons.active), false, 'ended');

    // The list shows lesson 1 done.
    await p.keyboard.press('F1');
    await p.click('#help .help-nav button[data-page="lessons"]');
    await p.waitForSelector('#help .ls-item.done[data-lesson="play-and-loop"]', { timeout: 5000 });
    await p.keyboard.press('Escape');

    // Every lesson opens its template and points at something in the window (from the palette).
    for (const [id, title, first] of [['record-a-take', 'New song', 'Arm the Lead'], ['launch-scenes', 'New live set', 'Launch a scene'], ['mix-and-export', 'New beat', 'Open the mixer']]) {
      await p.evaluate((x) => ripple.commands.run(`lesson-${x}`), id);
      await p.waitForFunction((x) => document.querySelector('.ls-card')?.dataset.lesson === x, id, { timeout: 10000 });
      await p.waitForFunction((t) => ripple.song.room.title === t, title, { timeout: 10000 });
      c = await card();
      assert.equal(c.title, first);
      assert.ok(c.cardIn && c.ring && c.ringIn, `${id}: its first step in the window: ${JSON.stringify(c)}`);
      await shot(id);
    }
    // Beat from Empty by Show me, from an empty song: a Drum Rack, the Ripple Kit, a clip in the
    // piano roll, hits on it, then play and stop.
    await p.evaluate(() => ripple.commands.run('lesson-beat-from-empty'));
    await p.waitForFunction(() => document.querySelector('.ls-card')?.dataset.lesson === 'beat-from-empty' && ripple.song.room.title === 'Untitled song', null, { timeout: 10000 });
    assert.equal(await p.evaluate(() => ripple.song.clips().length), 0, 'an empty song');
    c = await card();
    assert.equal(c.title, 'Add a Drum Rack');
    assert.ok(c.cardIn && c.ring && c.ringIn, `beat-from-empty: its first step in the window: ${JSON.stringify(c)}`);
    for (const [s, title] of [[1, 'Load a kit'], [2, 'Make a clip'], [3, 'Add hits'], [4, 'Hear it'], [5, 'Stop']]) {
      await p.click('.ls-card .ls-show');
      await stepIs(s);
      c = await card();
      assert.equal(c.title, title);
      assert.ok(c.cardIn, `beat-from-empty step ${s + 1}: the card in the window`);
      if (s === 3) await shot('beat-from-empty-roll');
    }
    const beat = await p.evaluate(() => {
      const t = ripple.song.tracks().find((x) => x.instrumentKind === 'drums');
      const clip = ripple.song.midiClips().find((x) => x.lane === t?.lane);
      return { pads: (t?.drums?.pads || []).filter((x) => x.media).length, notes: clip?.notes?.length || 0, playing: ripple.ui.playing };
    });
    assert.ok(beat.pads >= 8 && beat.notes > 0 && beat.playing, `beat-from-empty: a kit, hits on its clip, playing: ${JSON.stringify(beat)}`);
    await p.click('.ls-card .ls-show');
    await stepIs('done');
    assert.ok(await p.evaluate(() => !ripple.ui.playing));
    await p.evaluate(() => ripple.help.lessons.stop());

    // Launch scenes by Show me: a scene plays, another takes over, all stop.
    await p.evaluate(() => ripple.commands.run('lesson-launch-scenes'));
    await p.waitForFunction(() => ripple.session.open && document.querySelector('.ls-card')?.dataset.lesson === 'launch-scenes', null, { timeout: 10000 });
    for (const s of [1, 2, 3]) { await p.click('.ls-card .ls-show'); await stepIs(s); }
    c = await card();
    assert.equal(c.title, 'Stop the transport');
    await p.evaluate(() => ripple.help.lessons.stop());
    if (await p.evaluate(() => ripple.ui.playing)) await p.evaluate(() => ripple.commands.run('play'));
  } finally {
    await ctx.close();
  }
};

// On its own: node scripts/check-lite-lessons.cjs [url] (LESSON_SHOTS=dir for screenshots at
// 1366, 1600 and 1920 px).
if (require.main === module) {
  (async () => {
    const { chromium } = require('playwright');
    const url = process.argv[2] || 'http://localhost:8765/app/web/';
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      for (const width of [1366, 1600, 1920]) await module.exports(browser, url, errors, { width, height: width === 1920 ? 1080 : 900 });
    } finally { await browser.close(); }
    if (errors.length) { console.error(errors.join('\n')); process.exit(1); }
    console.log('Lessons: ok');
  })().catch((e) => { console.error(e); process.exit(1); });
}
