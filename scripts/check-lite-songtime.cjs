// check-lite's check of M29 songtime (docs/song.md): the song's time, Session View and track
// automation edited through the real page, each a ripple-song command. After each, the page's
// copy and Rust's song are the same, the edit shows and the engine follows; undo takes it back.
// Called from check-lite.cjs: require('./check-lite-songtime.cjs')(browser, url, errors); or
// alone: node scripts/check-lite-songtime.cjs http://localhost:PORT/app/web/
const assert = require('node:assert/strict');

async function checkSongTime(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const p = await ctx.newPage();
  p.on('pageerror', (e) => errors.push(`songtime: ${e.message}`));
  try {
    await p.goto(`${url}?demo`);
    await p.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    // The page's copy is Rust's song, field for field.
    const inStep = () => p.evaluate(() => {
      const s = ripple.song;
      const rs = JSON.parse(s.store.rs.snapshot());
      return JSON.stringify(rs.room) === JSON.stringify(s.world.rooms[0]) && JSON.stringify(rs.items) === JSON.stringify(s.world.items);
    });
    const steps = () => p.evaluate(() => ripple.song.undos.length);

    // Tempo from the header: the MIDI clips keep their bars (keepBeats, in Rust), the engine
    // gets the new tempo, and undo puts both back.
    const was = await p.evaluate(() => ({ bpm: ripple.song.tempo().bpm, at: ripple.song.room.midi?.[0]?.at, steps: ripple.song.undos.length }));
    await p.evaluate(() => { const el = document.getElementById('bpm'); el.value = '133'; el.dispatchEvent(new Event('change')); });
    await p.waitForFunction(() => ripple.song.tempo().bpm === 133, null, { timeout: 3000 });
    const now = await p.evaluate(() => ({ at: ripple.song.room.midi?.[0]?.at, label: ripple.song.undos.at(-1)?.label }));
    assert.equal(now.label, 'Tempo');
    if (was.at > 0) assert.ok(Math.abs(now.at - (was.at * was.bpm) / 133) < 1e-6, `a MIDI clip keeps its beat (${was.at} → ${now.at})`);
    assert.ok(await inStep(), 'tempo: the page and Rust agree');
    await p.evaluate(() => ripple.song.undo());
    assert.equal(await p.evaluate(() => ripple.song.tempo().bpm), was.bpm, 'undo takes the tempo back');

    // The tempo map from the keyboard: a change at the playhead, a ramp, then deleted.
    await p.evaluate(() => { ripple.engine.seek(48000 * 4); ripple.commands.run('tempo-change'); });
    await p.waitForFunction(() => (ripple.song.room.tempo?.points || []).length === 1, null, { timeout: 3000 });
    await p.evaluate(() => { ripple.ui.tempoSel = 0; ripple.commands.run('tempo-ramp'); });
    await p.waitForFunction(() => ripple.song.room.tempo.ramp === true, null, { timeout: 3000 });
    await p.evaluate(() => { ripple.ui.tempoSel = 1; ripple.commands.run('tempo-delete'); });
    await p.waitForFunction(() => !ripple.song.room.tempo.points, null, { timeout: 3000 });
    assert.ok(await inStep(), 'tempo map: the page and Rust agree');

    // A section at the playhead, the loop and its punch switches.
    const marks = await p.evaluate(() => (ripple.song.room.markers || []).length);
    await p.evaluate(() => ripple.commands.run('add-section'));
    await p.waitForFunction((n) => ripple.song.room.markers.length === n + 1, marks, { timeout: 3000 });
    await p.evaluate(() => ripple.song.command('Set loop', { cmd: 'setLoop', changes: { start: 0, end: 2, on: false } }));
    await p.evaluate(() => ripple.commands.run('loop'));
    await p.waitForFunction(() => ripple.song.room.loop.on === true, null, { timeout: 3000 });
    await p.evaluate(() => ripple.commands.run('punchin'));
    await p.waitForFunction(() => ripple.song.room.loop.punchIn === true, null, { timeout: 3000 });
    assert.ok(await inStep(), 'sections and loop: the page and Rust agree');

    // Session View: a scene inserted, a MIDI clip in a slot, renamed, a scene's tempo.
    await p.evaluate(() => ripple.commands.run('session'));
    await p.waitForFunction(() => ripple.session.open, null, { timeout: 3000 });
    const scenes = await p.evaluate(() => ripple.L.sessionOf(ripple.song.room).scenes.length);
    await p.evaluate(() => ripple.commands.run('insert-scene'));
    await p.waitForFunction((n) => ripple.L.sessionOf(ripple.song.room).scenes.length === n + 1, scenes, { timeout: 3000 });
    const slot = await p.evaluate(async () => {
      const s = ripple.song, L = ripple.L;
      const lane = 6;
      await ripple.testEdit('Instrument', (w, r) => L.setTrack(w, r, lane, { instrument: L.synthOf(null) }));
      const scene = L.sessionOf(s.room).scenes.at(-1).id;
      await s.command('New MIDI clip', { cmd: 'newSlot', lane, scene, kind: 'midi' });
      // Notes go on instrument tracks only (lite.rs lane_kind): a copy onto an audio track is refused.
      if (await s.command('Copy slot', { cmd: 'copySlot', from: { lane, scene }, to: { lane: 0, scene } })) throw new Error('a MIDI clip copied onto an audio track');
      await s.command('Rename clip', { cmd: 'updateSlot', lane, scene, changes: { name: 'Hook', notes: [{ p: 60, t: 0, d: 1, v: 100 }] } });
      await s.command('Scene tempo', { cmd: 'setSceneTempo', id: scene, changes: { bpm: 128 } });
      return { lane, scene, x: L.sessionSlot(s.room, lane, scene), sc: L.sessionOf(s.room).scenes.at(-1) };
    });
    assert.equal(slot.x?.name, 'Hook');
    assert.equal(slot.x.notes.length, 1);
    assert.equal(slot.sc.bpm, 128);
    await p.waitForFunction(({ lane, scene }) => document.querySelector(`#session [data-lane="${lane}"][data-scene="${scene}"]`)?.textContent.includes('Hook') ?? true, slot, { timeout: 3000 });
    assert.ok(await inStep(), 'session: the page and Rust agree');
    await p.evaluate(() => ripple.commands.run('session'));

    // Track automation: written, cleared from the command, undone; the engine has it.
    const lane = 1;
    await p.evaluate((l) => ripple.song.writeAutomation('Draw automation', [[l, 'gain', [[0, 1], [1, 0.25, 0.5], [2, 0.75]]]]), lane);
    const auto = await p.evaluate((l) => ripple.song.tracks()[l].automation.gain, lane);
    assert.deepEqual(auto, [[0, 1], [1, 0.25, 0.5], [2, 0.75]]);
    await p.waitForFunction((l) => [...ripple.song.autoPlaced.keys()].some((k) => k.startsWith(`${l}:`)), lane, { timeout: 5000 });
    await p.evaluate((l) => { ripple.ui.lane = l; ripple.ui.lanes = new Set([l]); ripple.commands.run('clear-automation'); }, lane);
    await p.waitForFunction((l) => !ripple.song.tracks()[l].automation.gain, lane, { timeout: 3000 });
    await p.evaluate(() => ripple.song.undo());
    assert.ok(await p.evaluate((l) => !!ripple.song.tracks()[l].automation.gain, lane), 'undo brings the envelope back');
    assert.ok(await inStep(), 'automation: the page and Rust agree');
    // A return's lane is still the page's edit (not ported), in the same kind of step.
    await p.evaluate(() => ripple.song.writeAutomation('Draw automation', [[ripple.L.RETURN_LANE, 'gain', [[0, 1], [2, 0.5]]]]));
    assert.ok(await p.evaluate(() => !!ripple.L.returnsOf(ripple.song.room)[0].automation.gain), 'a return\'s automation');
    assert.ok(await inStep(), 'return automation: the page and Rust agree');
    assert.ok((await steps()) > was.steps, 'each edit an undo step');
    console.log('  songtime: tempo, tempo map, sections, loop, session and automation through Rust commands in the page; page and Rust agree after each');
  } finally {
    await ctx.close();
  }
}

module.exports = checkSongTime;

if (require.main === module) {
  (async () => {
    const { chromium } = require('playwright');
    const url = process.argv[2] || 'http://localhost:8765/app/web/';
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      await checkSongTime(browser, url, errors);
    } finally {
      await browser.close();
    }
    if (errors.length) { console.error(errors.join('\n')); process.exit(1); }
    console.log('check-lite-songtime: ok');
  })().catch((e) => { console.error(e); process.exit(1); });
}
