// check-lite's check of M30 songinst (docs/song.md "Instruments (M30)"): a track's own
// instrument edited through the real page, each a ripple-song command: Insert MIDI track (one
// step), the Sampler and Drum Rack commands, a pad loaded and cleared from the Drum Rack card,
// Instrument track / audio track, a preset, a modulator's Map list. After each, the page's copy
// and Rust's song are the same; undo takes it back.
// Called from check-lite.cjs: require('./check-lite-songinst.cjs')(browser, url, errors); or
// alone: node scripts/check-lite-songinst.cjs http://localhost:PORT/app/web/
const assert = require('node:assert/strict');

async function checkSongInst(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const p = await ctx.newPage();
  p.on('pageerror', (e) => errors.push(`songinst: ${e.message}`));
  try {
    await p.goto(`${url}?demo`);
    await p.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    const inStep = () => p.evaluate(() => {
      const s = ripple.song;
      const rs = JSON.parse(s.store.rs.snapshot());
      return JSON.stringify(rs.room) === JSON.stringify(s.world.rooms[0]) && JSON.stringify(rs.items) === JSON.stringify(s.world.items);
    });
    const last = () => p.evaluate(() => ripple.song.undos.at(-1)?.label);
    const steps = () => p.evaluate(() => ripple.song.undos.length);

    // Insert MIDI track: the track and its synth in one Rust step.
    const n0 = await steps();
    await p.evaluate(() => { ripple.ui.lane = 0; ripple.ui.lanes = new Set([0]); });
    await p.evaluate(() => ripple.commands.run('insert-midi-track'));
    await p.waitForFunction((n) => ripple.song.undos.length === n + 1, n0, { timeout: 3000 });
    const made = await p.evaluate(() => ripple.ui.lane);
    assert.equal(await last(), 'Insert MIDI track');
    assert.ok(await p.evaluate((l) => { const t = ripple.song.tracks()[l]; return !!t.instrument && t.instrumentKind === 'synth' && t.devices.some((d) => d.kind === 'synth'); }, made), 'a MIDI track plays the synth');
    assert.ok(await inStep(), 'Insert MIDI track: the page and Rust agree');

    // The Sampler, then a Drum Rack (the commands), each one step.
    await p.evaluate(() => ripple.commands.run('sampler'));
    await p.waitForFunction((l) => ripple.song.tracks()[l].instrumentKind === 'sampler', made, { timeout: 3000 });
    assert.equal(await last(), 'Sampler');
    await p.evaluate(() => ripple.commands.run('drum-rack'));
    await p.waitForFunction((l) => ripple.song.tracks()[l].instrumentKind === 'drums', made, { timeout: 3000 });
    assert.ok(await inStep(), 'Sampler and Drum Rack: the page and Rust agree');

    // A pad loaded, then cleared from the Drum Rack card's ×.
    await p.evaluate((l) => ripple.song.command('Load pad', { cmd: 'setPad', lane: l, pad: 0, changes: { media: 'm-check', name: 'Check' } }), made);
    await p.waitForFunction((l) => ripple.song.tracks()[l].drums.pads[0].media === 'm-check', made, { timeout: 3000 });
    assert.ok(await inStep(), 'setPad: the page and Rust agree');
    await p.evaluate(() => ripple.song.undo());
    assert.equal(await p.evaluate((l) => ripple.song.tracks()[l].drums.pads[0].media, made), null, 'undo takes the pad back');

    // A preset (an instrument's settings) and Instrument track / audio track (Ctrl+Alt+I).
    await p.evaluate((l) => ripple.song.command('Load Bright', { cmd: 'applyPreset', lane: l, preset: { kind: 'synth', settings: { cutoff: 900 } } }), made);
    await p.waitForFunction((l) => ripple.song.tracks()[l].instrument?.cutoff === 900 && ripple.song.tracks()[l].instrumentKind === 'synth', made, { timeout: 3000 });
    assert.ok(await inStep(), 'applyPreset: the page and Rust agree');
    await p.evaluate(() => ripple.commands.run('instrument'));
    await p.waitForFunction((l) => !ripple.song.tracks()[l].instrument, made, { timeout: 3000 });
    assert.equal(await last(), 'Audio track');
    assert.ok(await inStep(), 'audio track: the page and Rust agree');
    await p.evaluate(() => ripple.song.undo());
    assert.ok(await p.evaluate((l) => !!ripple.song.tracks()[l].instrument, made), 'undo makes it an instrument track again');

    // A modulator's mappings: added, retargeted and taken away, each its own command.
    await p.evaluate((l) => ripple.song.command('Add', [{ cmd: 'addDevice', lane: l, kind: 'eq' }, { cmd: 'addDevice', lane: l, kind: 'lfo' }]), made);
    const maps = () => p.evaluate((l) => ripple.L.flatDevices(ripple.song.tracks()[l].devices).find((d) => d.kind === 'lfo').maps, made);
    await p.evaluate((l) => ripple.song.command('LFO map', { cmd: 'addModMap', lane: l, id: 'lfo' }), made);
    const one = await maps();
    assert.equal(one.length, 1, 'a mapping added');
    assert.ok(one[0].max > one[0].min, 'with its parameter\'s range');
    await p.evaluate((l) => ripple.song.command('LFO map', { cmd: 'setModMap', lane: l, id: 'lfo', index: 0, max: 0.25 }), made);
    assert.equal((await maps())[0].max, 0.25);
    await p.evaluate((l) => ripple.song.command('LFO map', { cmd: 'removeModMap', lane: l, id: 'lfo', index: 0 }), made);
    assert.equal((await maps()).length, 0, 'taken away');
    assert.ok(await inStep(), 'modulator maps: the page and Rust agree');
    console.log('  songinst: Insert MIDI track, Sampler, Drum Rack, pads, presets, audio/instrument track and modulator maps through Rust commands; page and Rust agree after each');
  } finally {
    await ctx.close();
  }
}

module.exports = checkSongInst;

if (require.main === module) {
  (async () => {
    const { chromium } = require('playwright');
    const url = process.argv[2] || 'http://localhost:8765/app/web/';
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      await checkSongInst(browser, url, errors);
      assert.deepEqual(errors, []);
      console.log('songinst: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
