// check-lite's controller surface checks (M23 W7), in a page of their own: a stand-in Push 2
// on Web MIDI (its User port in and out, and its Live port) plays the app. Called from
// check-lite.cjs: require('./check-lite-surface.cjs')(browser, url, errors).
const assert = require('node:assert/strict');

module.exports = async function checkSurface(browser, url, errors) {
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const p = await ctx.newPage();
  p.on('pageerror', (e) => errors.push(`surface: ${e.message}`));
  p.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`surface: ${x.text()}`); });
  await p.addInitScript(() => {
    const input = { name: 'MIDIIN2 (Ableton Push 2)', onmidimessage: null };
    const live = { name: 'Ableton Push 2', onmidimessage: null };
    window.__pushOut = [];
    const out = (name) => ({ name, send: (d) => window.__pushOut.push([name, [...d]]) });
    const access = { inputs: new Map([['u', input], ['l', live]]), outputs: new Map([['u', out('MIDIOUT2 (Ableton Push 2)')], ['l', out('Ableton Push 2')]]), onstatechange: null, sysexEnabled: true };
    Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
    window.__push = (data) => input.onmidimessage?.({ data: Uint8Array.from(data), timeStamp: performance.now() });
  });
  try {
    await p.goto(`${url}?demo`);
    await p.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    // Track 5 an instrument, selected and armed.
    await p.evaluate(async () => {
      const L = await import('/core/lite.js');
      await ripple.song.change('Instrument', (w, r) => L.setTrack(w, r, 4, { instrument: L.synthOf(null) }));
    });
    await p.click('.head >> nth=4 >> .name');
    await p.waitForFunction(() => ripple.ui.lane === 4);
    await p.evaluate(() => ripple.commands.run('arm'));
    await p.waitForFunction(() => ripple.ui.armed.has(4));
    await p.evaluate(() => ripple.midi.connect());
    // Its User port's output appears: User mode by SysEx, a Start for its LED animations.
    await p.waitForFunction(() => window.__pushOut.length > 2, null, { timeout: 5000 });
    const first = await p.evaluate(() => window.__pushOut.slice(0, 2));
    assert.deepEqual(first, [['MIDIOUT2 (Ableton Push 2)', [0xf0, 0, 0x21, 0x1d, 1, 1, 0x0a, 1, 0xf7]], ['MIDIOUT2 (Ableton Push 2)', [0xfa]]]);
    assert.ok(await p.evaluate(() => window.__pushOut.every((m) => m[0] === 'MIDIOUT2 (Ableton Push 2)')), 'nothing to the Live port');
    assert.equal(await p.evaluate(() => window.rippleSurface.surfaces.state.surface.id), 'push-2');
    const tap = (bytes) => p.evaluate((b) => { window.__push(b); window.__push(b[0] === 0x90 ? [0x80, b[1], 0] : [b[0], b[1], 0]); }, bytes);

    // Note mode: the bottom row plays C major from C3, on the armed track, with its light.
    await p.evaluate(() => { window.__notes = []; const on = ripple.engine.noteOn.bind(ripple.engine); ripple.engine.noteOn = (lane, pitch, v, id) => { window.__notes.push([lane, pitch]); return on(lane, pitch, v, id); }; });
    await tap([0xb0, 50, 127]);
    assert.equal(await p.evaluate(() => window.rippleSurface.surfaces.state.mode), 'note');
    for (let n = 36; n <= 43; n++) await tap([0x90, n, 100]);
    assert.deepEqual(await p.evaluate(() => window.__notes.map((x) => x[1])), [48, 50, 52, 53, 55, 57, 59, 60]);
    assert.ok(await p.evaluate(() => window.__notes.every((x) => x[0] === 4)), 'on the armed track');
    await p.evaluate(() => { window.__pushOut.length = 0; window.__push([0x90, 36, 100]); });
    await p.waitForFunction(() => window.__pushOut.some((m) => m[1][0] === 0x90 && m[1][1] === 36), null, { timeout: 3000 });
    await p.evaluate(() => window.__push([0x80, 36, 0]));

    // Steps: Layout twice (drum, steps); steps 1, 5, 9, 13 of the kick go into a new clip on the
    // armed track, one undo step a press; the piano roll's Steps view shows the same pattern.
    await tap([0xb0, 31, 127]);
    await tap([0xb0, 31, 127]);
    assert.equal(await p.evaluate(() => window.rippleSurface.surfaces.state.mode), 'steps');
    const before = await p.evaluate(() => (ripple.song.room.midi || []).length);
    for (const n of [92, 96, 84, 88]) await tap([0x90, n, 100]);
    await p.waitForFunction((b) => (ripple.song.room.midi || []).length === b + 1 && ripple.song.room.midi.at(-1).notes.length === 4, before, { timeout: 3000 });
    const clip = await p.evaluate(() => ripple.song.room.midi.at(-1));
    assert.equal(clip.lane, 4);
    assert.deepEqual(clip.seq.lanes.find((l) => l.p === 36).hits.map((h) => h.s), [0, 4, 8, 12]);
    assert.deepEqual(clip.notes.map((n) => n.t), [0, 1, 2, 3]);
    assert.equal(await p.evaluate(() => ripple.song.undos.at(-1).label), 'Step (controller)');
    await p.keyboard.press('Control+z');
    await p.waitForFunction(() => ripple.song.room.midi.at(-1).notes.length === 3);
    await tap([0x90, 88, 100]);
    await p.waitForFunction(() => ripple.song.room.midi.at(-1).notes.length === 4);

    // Mix: the first encoder turns the box's first track's volume up by 8 steps.
    await tap([0xb0, 112, 127]);
    const g0 = await p.evaluate(() => ripple.song.tracks()[0].gain);
    await p.evaluate(() => window.__push([0xb0, 71, 8]));
    await p.waitForFunction((g) => ripple.song.tracks()[0].gain > g, g0, { timeout: 3000 });
    await p.waitForFunction(() => ripple.song.undos.at(-1)?.label?.startsWith('MIDI:'), null, { timeout: 3000 });

    // The Control Surface panel: a Custom Layout from the pads (Note mode's notes), one pad
    // changed by typing, played from the controller, undone, saved with the song.
    await p.evaluate(() => ripple.commands.run('control-surface'));
    await p.waitForSelector('#surface-box:not([hidden])');
    assert.match(await p.textContent('#surface-box .surface-status'), /Push 2 · Steps · encoders: Mix/);
    await p.click('#surface-box [data-mode="note"]');
    assert.equal(await p.evaluate(() => window.rippleSurface.surfaces.state.mode), 'note', 'the panel\'s mode buttons');
    await p.click('#surface-box button:has-text("New from pads")');
    await p.waitForFunction(() => ripple.song.room.surfaceLayouts?.length === 1);
    assert.deepEqual(await p.evaluate(() => ripple.song.room.surfaceLayouts[0].pads.slice(56)), [48, 50, 52, 53, 55, 57, 59, 60], 'the bottom row as Note mode plays it');
    await p.click('#surface-box [data-pad="56"]');
    await p.fill('#surface-box .surface-pad-note', 'D#2');
    await p.press('#surface-box .surface-pad-note', 'Enter');
    await p.waitForFunction(() => ripple.song.room.surfaceLayouts[0].pads[56] === 39);
    assert.equal(await p.textContent('#surface-box [data-pad="56"]'), 'D#2');
    // Custom on the controller (Layout: note, drum, steps, custom): the bottom left pad plays D#2.
    for (let i = 0; i < 3; i++) await tap([0xb0, 31, 127]);
    assert.equal(await p.evaluate(() => window.rippleSurface.surfaces.state.mode), 'custom');
    await p.evaluate(() => { window.__notes.length = 0; });
    await tap([0x90, 36, 100]);
    assert.deepEqual(await p.evaluate(() => window.__notes.map((x) => x[1])), [39]);
    await p.evaluate(() => ripple.song.undo());
    await p.waitForFunction(() => ripple.song.room.surfaceLayouts[0].pads[56] === 48);
    // Saved and opened again.
    const kept = await p.evaluate(async () => { const { text } = ripple.song.save(); await ripple.song.open(text); return ripple.song.room.surfaceLayouts; });
    assert.equal(kept.length, 1);
    assert.equal(kept[0].pads[56], 48);
    await p.click('#surface-box [data-pad="0"]');
    await p.keyboard.press('Escape');
    assert.ok(await p.evaluate(() => document.getElementById('surface-box').hidden), 'Esc closes the panel');
    console.log('  surface: Push 2 User mode, scale, steps into a clip, mixer encoder, Custom Layout');
  } finally {
    await ctx.close();
  }
};
