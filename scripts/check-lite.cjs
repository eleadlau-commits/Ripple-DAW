// Opens Ripple Workspace in headless Chromium and checks the M1 basics end to end: the sample song
// opens, plays through the engine, a clip drags to another track, undo puts it back, and a
// recording from the (fake) microphone lands as a clip on the armed track, and a song handed
// over from Flowstate opens.
// Usage: serve the repo root (python3 -m http.server 8765), then
//   node scripts/check-lite.cjs [http://localhost:8765/app/web/] [screenshot.png]
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const { barClick, barSelect } = require('./bar.cjs');

const url = process.argv[2] || 'http://localhost:8765/app/web/';
// An envelope's value at t (core/lite.js valueAt, straight segments), for checks run in Node.
const ripple_value = (pts, t) => {
  if (t <= pts[0][0]) return pts[0][1];
  for (let i = 1; i < pts.length; i++) if (t <= pts[i][0]) { const [ta, va] = pts[i - 1], [tb, vb] = pts[i]; return tb > ta ? va + ((vb - va) * (t - ta)) / (tb - ta) : vb; }
  return pts.at(-1)[1];
};
const shot = process.argv[3];
// The loudest a track's own meter reads while the song plays `ms` from `at` seconds (then
// stopped, the playhead back where it was).
async function trackPeak(page, lane, at = 0, ms = 2000) {
  const was = await page.evaluate((at) => { const was = ripple.engine.position(); ripple.engine.seek(Math.round(at * 48000)); if (!ripple.ui.playing) ripple.commands.run('play'); return was; }, at);
  let peak = 0;
  for (let i = 0; i < ms / 100; i++) {
    await page.waitForTimeout(100);
    peak = Math.max(peak, await page.evaluate((l) => ripple.engine.status.peaks?.[l] || 0, lane));
  }
  await page.evaluate((was) => { if (ripple.ui.playing) ripple.commands.run('play'); ripple.engine.seek(was); }, was);
  await page.waitForTimeout(200);
  return peak;
}

(async () => {
  const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
  // Strict: an edit that is not a Rust command throws (scripts/strict-song.cjs).
  require('./strict-song.cjs')(browser);
  // A context of its own, so a second page shares its storage (autosave and recovery).
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
  const page = await ctx.newPage();
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(m.text()); });
  // A Web MIDI controller the test plays (window.__midiIn([status, data1, data2])).
  await page.addInitScript(() => {
    const input = { name: 'Test controller', onmidimessage: null };
    const access = { inputs: new Map([['test', input]]), outputs: new Map(), onstatechange: null };
    Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
    window.__midiIn = (data) => input.onmidimessage?.({ data: Uint8Array.from(data) });
  });
  try {
    await page.goto(`${url}?demo`);
    await page.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    const clips = () => page.evaluate(() => ripple.song.clips().map((c) => [c.name, c.lane, c.at]));
    assert.deepEqual(await clips(), [['Kick', 0, 0], ['Bass', 1, 2], ['Pad', 2, 4]]);
    assert.equal(await page.evaluate(() => ripple.song.bin().length), 1);
    if (shot) await page.screenshot({ path: shot });

    await page.keyboard.press('Space');
    await page.waitForTimeout(1200);
    const s = await page.evaluate(() => ({ pos: ripple.engine.status.position, master: [...ripple.engine.status.master] }));
    assert.ok(s.pos > 24000, `the playhead moves (${s.pos})`);
    assert.ok(s.master[0] > 0 && s.master[1] > 0, `both master channels sound (${s.master})`);
    await page.keyboard.press('Space');

    const at = await page.evaluate(() => {
      const c = ripple.song.clips()[0];
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x: r.left + ripple.view.x(c.at) + 20, y: r.top + ripple.view.y(c.lane) + 30 };
    });
    await page.mouse.move(at.x, at.y);
    await page.mouse.down();
    await page.mouse.move(at.x + 200, at.y + 72, { steps: 8 });
    await page.mouse.up();
    await page.waitForTimeout(300);
    const moved = (await clips())[0];
    assert.equal(moved[1], 1, 'dragged to track 2');
    assert.ok(moved[2] > 0, 'dragged later');

    await page.keyboard.press('Control+z');
    await page.waitForTimeout(300);
    assert.deepEqual((await clips())[0], ['Kick', 0, 0], 'undo puts it back');

    // Arrangement editing: drag across empty space for a time selection; Insert Time (Ctrl+I)
    // opens it on every track, Delete Time (Ctrl+Shift+Delete) closes it again; Consolidate
    // (Ctrl+J) makes the two halves of the cut kick one new recording; a clip volume envelope
    // drawn in the clip view (Alt+E) is heard in a render. All undone after.
    const inkAt = (t, lane, dy = 40) => page.evaluate(([t, lane, dy]) => {
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x: r.left + ripple.view.x(t), y: r.top + ripple.view.y(lane) + dy };
    }, [t, lane, dy]);
    await page.keyboard.press('Escape');
    const r0 = await inkAt(1, 3), r1 = await inkAt(2, 3);
    await page.mouse.move(r0.x, r0.y);
    await page.mouse.down();
    await page.mouse.move(r1.x, r1.y, { steps: 6 });
    await page.mouse.up();
    const sel = await page.evaluate(() => ripple.ui.range && { start: ripple.ui.range.start, end: ripple.ui.range.end, lanes: [...ripple.ui.range.lanes] });
    assert.ok(sel && Math.abs(sel.start - 1) < 0.01 && Math.abs(sel.end - 2) < 0.01, `a time selection 1..2 s: ${JSON.stringify(sel)}`);
    assert.deepEqual(sel.lanes, [3]);
    await page.keyboard.press('Control+i');
    await page.waitForFunction(() => ripple.song.clips().find((c) => c.name === 'Bass')?.at === 3);
    const opened = await page.evaluate(() => ripple.song.clips().map((c) => [c.name, c.lane, Math.round(c.at * 1000) / 1000, Math.round(c.len * 1000) / 1000]).sort((a, b) => a[1] - b[1] || a[2] - b[2]));
    assert.deepEqual(opened, [['Kick', 0, 0, 1], ['Kick', 0, 2, 3], ['Bass', 1, 3, 4], ['Pad', 2, 5, 4]], 'a second of silence at 1 s, the kick cut there');
    await page.keyboard.press('Control+Shift+Delete');
    await page.waitForFunction(() => ripple.song.clips().find((c) => c.name === 'Bass')?.at === 2);
    const closed = await page.evaluate(() => ripple.song.clips().map((c) => [c.name, c.lane, Math.round(c.at * 1000) / 1000]).sort((a, b) => a[1] - b[1] || a[2] - b[2]));
    assert.deepEqual(closed, [['Kick', 0, 0], ['Kick', 0, 1], ['Bass', 1, 2], ['Pad', 2, 4]], 'and closed again');
    const kickPeak = await page.evaluate(async () => (await ripple.song.media(ripple.song.clips()[0].media)).peaks.reduce((m, x) => Math.max(m, x), 0));
    await page.evaluate(() => { ripple.ui.range = null; ripple.ui.sel = new Set(ripple.song.clips().filter((c) => c.name === 'Kick').map((c) => c.id)); });
    await page.keyboard.press('Control+j');
    await page.waitForFunction(() => ripple.song.clips().filter((c) => c.lane === 0).length === 1);
    const one = await page.evaluate(() => { const c = ripple.song.clips().find((x) => x.lane === 0); return { at: c.at, len: c.len, media: c.media, name: c.name, binned: ripple.song.bin().length }; });
    assert.ok(Math.abs(one.at) < 1e-3 && Math.abs(one.len - 4) < 1e-3, `one clip 0..4 s: ${JSON.stringify(one)}`);
    assert.notEqual(one.media, 'm-kick', 'a new recording');
    assert.equal(one.binned, 3, 'the two halves went to the bin');
    const newPeak = await page.evaluate(async () => { const c = ripple.song.clips().find((x) => x.lane === 0); const a = await ripple.song.media(c.media); let p = 0; for (const x of a.buffer.getChannelData(0)) p = Math.max(p, Math.abs(x)); return p; });
    assert.ok(newPeak > 0.05, `it has the kick in it: ${newPeak} (${kickPeak})`);
    // A volume envelope on the bass, from full to silence across it.
    await page.evaluate(() => { ripple.ui.sel = new Set([ripple.song.clips().find((c) => c.name === 'Bass').id]); });
    await page.keyboard.press('Alt+e');
    await page.waitForSelector('#clipenv:not([hidden]) canvas');
    await page.waitForTimeout(100);
    for (const [fx, fy] of [[0, 1], [1, 0]]) {
      const pt = await page.evaluate(([fx, fy]) => { const r = document.querySelector('#clipenv canvas').getBoundingClientRect(); const p = ripple.clipenv.pointAt(fx, fy); return { x: r.left + p.x, y: r.top + p.y }; }, [fx, fy]);
      await page.mouse.click(pt.x, pt.y);
      await page.waitForTimeout(150);
    }
    const env = await page.evaluate(() => ripple.song.clips().find((c) => c.name === 'Bass').envelopes.gain);
    assert.equal(env.length, 2, JSON.stringify(env));
    assert.ok(env[0][1] > 0.95 && env[1][1] === 0, `full to silence: ${JSON.stringify(env)}`);
    const levels = await page.evaluate(async () => {
      const { render } = await import('./lite/render.js');
      const job = await ripple.song.renderJob(2, 6);
      for (const t of job.tracks) t.mute = t.lane !== 1;
      const out = render(ripple.engine.wasm, job);
      const rms = (a, b) => { let s = 0; for (let i = a; i < b; i++) s += out.left[i] ** 2; return Math.sqrt(s / (b - a)); };
      const q = out.left.length / 4;
      return [rms(0, q), rms(3 * q, 4 * q)];
    });
    assert.ok(levels[0] > 0.01 && levels[1] < levels[0] * 0.25, `the envelope is heard: ${levels}`);
    await page.keyboard.press('Escape');
    assert.ok(await page.evaluate(() => document.getElementById('clipenv').hidden), 'Esc closes the clip view');
    for (let i = 0; i < 5; i++) { await page.keyboard.press('Control+z'); await page.waitForTimeout(120); }
    await page.waitForFunction(() => ripple.song.clips().length === 3 && !ripple.song.clips().some((c) => c.envelopes?.gain));
    assert.deepEqual(await clips(), [['Kick', 0, 0], ['Bass', 1, 2], ['Pad', 2, 4]], 'all undone');
    await page.keyboard.press('Escape');

    // Record: pick track 4, arm it (A), record (R) for a second, stop (Space).
    await page.keyboard.press('Escape');
    await page.locator('.head').nth(3).click({ position: { x: 30, y: 14 } });
    await page.keyboard.press('Home');
    await page.keyboard.press('a');
    await page.waitForFunction(() => document.querySelectorAll('.head .arm.on').length === 1, null, { timeout: 5000 });
    const recT = [Date.now()];
    await page.keyboard.press('r');
    await page.waitForTimeout(1500);
    recT.push(Date.now());
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-recording.png') });
    recT.push(Date.now());
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.song.clips().length === 4, null, { timeout: 5000 });
    recT.push(Date.now());
    const rec = await page.evaluate(() => {
      const c = ripple.song.clips().find((x) => x.name.startsWith('Recording'));
      return { lane: c.lane, at: c.at, len: c.len, mime: ripple.song.files[c.media].mime };
    });
    rec.ms = recT.slice(1).map((t, i) => t - recT[i]);
    assert.equal(rec.lane, 3, 'recorded onto track 4');
    assert.ok(rec.at < 0.2, `starts near the playhead (${rec.at})`);
    // As long as R to Space took (CI's screenshot while recording can add a second or more).
    const span = (rec.ms[0] + rec.ms[1]) / 1000;
    assert.ok(rec.len > 0.8 && Math.abs(rec.len - span) < 0.6, `as long as it was recorded for, ${span.toFixed(2)} s (${JSON.stringify(rec)})`);
    assert.equal(rec.mime, 'audio/wav');
    await page.keyboard.press('Control+z');
    await page.waitForTimeout(200);
    assert.equal(await page.evaluate(() => ripple.song.clips().length), 3, 'undo removes the take');

    // Editing. Select Bass (track 2, 2 s to 6 s) by clicking it.
    const box = await page.evaluate(() => {
      const r = document.getElementById('ink').getBoundingClientRect();
      const at = (t, lane, dy = 45) => ({ x: r.left + ripple.view.x(t), y: r.top + ripple.view.y(lane) + dy });
      return { bass: at(3, 1), bassEnd: at(5.98, 1), empty: at(0.5, 6), ruler: at(1, 0, 0), r };
    });
    const clipsNow = () => page.evaluate(() => ripple.song.clips().map((c) => ({ name: c.name, lane: c.lane, at: c.at, len: c.len, offset: c.offset })).sort((a, b) => a.lane - b.lane || a.at - b.at));
    await page.mouse.click(box.bass.x, box.bass.y);
    // Split at 4 s (Ctrl+E): two clips play the same audio end to end.
    await page.evaluate(() => ripple.engine.seek(4 * 48000));
    await page.keyboard.press('Control+e');
    await page.waitForTimeout(200);
    let bass = (await clipsNow()).filter((c) => c.name === 'Bass');
    assert.deepEqual(bass.map((c) => [c.at, c.len, c.offset]), [[2, 2, 0], [4, 2, 2]], 'split');
    // Duplicate the right half (selected after the split): it lands right after itself.
    await page.keyboard.press('Control+d');
    await page.waitForTimeout(200);
    bass = (await clipsNow()).filter((c) => c.name === 'Bass');
    assert.deepEqual(bass.map((c) => c.at), [2, 4, 6], 'duplicate');
    // Trim the first half's end back by dragging its right edge from 4 s to 3 s.
    const edge = await page.evaluate(() => {
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x: r.left + ripple.view.x(4) - 3, x2: r.left + ripple.view.x(3), y: r.top + ripple.view.y(1) + 45 };
    });
    await page.mouse.move(edge.x, edge.y);
    await page.mouse.down();
    await page.mouse.move(edge.x2, edge.y, { steps: 6 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    bass = (await clipsNow()).filter((c) => c.name === 'Bass');
    assert.deepEqual([bass[0].at, bass[0].len], [2, 1], 'trimmed by its edge');
    // Insert Time over the first second (Rust's editTime, M29): every clip goes a second later,
    // in one undo step.
    const beforeTime = await clipsNow();
    await page.evaluate(() => { ripple.ui.range = { start: 0, end: 1, lanes: new Set([0]) }; return ripple.commands.run('insert-time'); });
    await page.waitForTimeout(200);
    assert.deepEqual((await clipsNow()).map((c) => c.at), beforeTime.map((c) => c.at + 1), 'Insert Time moves every clip');
    await page.keyboard.press('Control+z');
    await page.waitForTimeout(200);
    assert.deepEqual(await clipsNow(), beforeTime, 'Insert Time undone');
    await page.evaluate(() => { ripple.ui.range = null; });
    // A box from empty space selects what it touches.
    await page.keyboard.press('Escape');
    const b2 = await page.evaluate(() => {
      const r = document.getElementById('ink').getBoundingClientRect();
      // (from inside the arrangement: the device panel's height follows its devices)
      return { x0: r.left + ripple.view.x(1.5), y0: r.top + ripple.view.y(0) + 10, x1: r.left + ripple.view.x(4.5), y1: r.top + ripple.view.y(1) + 60, bottom: r.bottom - 4 };
    });
    await page.mouse.move(b2.x1 + 300, b2.y0 + 200);
    await page.mouse.move(b2.x0, Math.min(b2.y1 + 72 * 4, b2.bottom));
    await page.mouse.down();
    await page.mouse.move(b2.x1, b2.y0, { steps: 6 });
    await page.mouse.up();
    const picked = await page.evaluate(() => [...ripple.ui.sel].map((id) => ripple.song.clips().find((c) => c.id === id).name).sort());
    assert.deepEqual(picked, ['Bass', 'Bass', 'Kick', 'Pad'], `box selection: ${picked}`);
    // Loop: drag in the ruler's top strip from bar 2 to bar 3.
    const lp = await page.evaluate(() => {
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x0: r.left + ripple.view.x(2), x1: r.left + ripple.view.x(4), y: r.top + 6 };
    });
    await page.mouse.move(lp.x0, lp.y);
    await page.mouse.down();
    await page.mouse.move(lp.x1, lp.y, { steps: 6 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    assert.deepEqual(await page.evaluate(() => ripple.song.loop()), { start: 2, end: 4, on: true }, 'loop set');
    // Play from 3.5 s: after a second the playhead has wrapped back inside the loop.
    await page.evaluate(() => ripple.engine.seek(3.5 * 48000));
    await page.keyboard.press('c'); // metronome on
    await page.keyboard.press('Space');
    await page.waitForTimeout(1000);
    const p = await page.evaluate(() => ripple.engine.status.position / 48000);
    await page.keyboard.press('Space');
    await page.waitForTimeout(100);
    assert.deepEqual(await page.evaluate(() => [ripple.ui.playing, document.getElementById('play').className]), [false, 'icon play'], 'stopped');
    assert.ok(p >= 2 && p < 4, `looped: ${p}`);
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-editing.png') });
    await page.keyboard.press('Control+l');
    await page.waitForTimeout(100);
    assert.equal(await page.evaluate(() => ripple.song.loop().on), false, 'Ctrl+L turns it off');

    // Mix: drag track 1's volume down 24 px (6 dB) and check the song and the label.
    const vol = page.locator('.head').nth(0).locator('.vol');
    const vb = await vol.boundingBox();
    await page.mouse.move(vb.x + vb.width / 2, vb.y + vb.height / 2);
    await page.mouse.down();
    await page.mouse.move(vb.x + vb.width / 2, vb.y + vb.height / 2 + 24, { steps: 4 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    assert.equal(await page.locator('.head').nth(0).locator('.vol').textContent(), '-6.0 dB');
    assert.ok(Math.abs((await page.evaluate(() => ripple.song.tracks()[0].gain)) - 0.501) < 0.01);

    // Devices: send track 1 to the reverb, switch its EQ on, play, and hear the return.
    await page.click('.head >> nth=0 >> .name');
    await page.waitForTimeout(100);
    const sendA = page.locator('.device.sends .knob').first();
    const sb = await sendA.boundingBox();
    await page.mouse.move(sb.x + sb.width / 2, sb.y + sb.height / 2);
    await page.mouse.down();
    await page.mouse.move(sb.x + sb.width / 2, sb.y - 240, { steps: 6 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    assert.ok((await page.evaluate(() => ripple.song.tracks()[0].sends[0])) > 0.3, 'send A up');
    await page.click('.device.eq .dev-on');
    await page.waitForTimeout(100);
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].eq.on), true, 'EQ on');
    await page.keyboard.press('Home');
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.status.returns?.[0] > 0.01, null, { timeout: 5000 });
    await page.keyboard.press('Space');
    await page.keyboard.press('Control+z');
    await page.waitForTimeout(100);
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].eq.on), false, 'undo the EQ');
    // Return tracks: add one (C) under the arrangement, send track 1 to it, and hear it.
    await page.click('#returns .ret-add');
    await page.waitForSelector('#devices .dev-track.ret');
    assert.equal(await page.evaluate(() => ripple.song.room.returns.length), 3, 'a third return');
    assert.equal(await page.locator('#returns .ret-row:not(.master-row)').count(), 3);
    // Its reverb is the same device a track has, switched on and all wet; "+" offers every effect.
    await page.waitForSelector('#devices .device.reverb-fx');
    assert.equal(await page.locator('#devices .device.reverb-fx .knob').last().textContent(), '100%', 'a return reverb starts all wet');
    await page.click('#devices .add-device-btn');
    for (const k of ['autoFilter', 'chorus', 'phaser', 'delay', 'multiband']) assert.equal(await page.locator(`#devices .add-device-menu [data-add="${k}"]`).count(), 1, `a return offers ${k}`);
    await page.click('#devices .add-device-btn');
    await page.click('.head >> nth=0 >> .name');
    await page.waitForTimeout(100);
    const sendC = page.locator('.device.sends .send .knob').nth(2);
    const cb = await sendC.boundingBox();
    await page.mouse.move(cb.x + cb.width / 2, cb.y + cb.height / 2);
    await page.mouse.down();
    await page.mouse.move(cb.x + cb.width / 2, cb.y - 240, { steps: 6 });
    await page.mouse.up();
    await page.waitForTimeout(200);
    assert.ok((await page.evaluate(() => ripple.song.tracks()[0].sends[2])) > 0.3, 'send C up');
    await page.click('.device.sends .send-pre >> nth=2');
    await page.waitForTimeout(100);
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].sendsPre[2]), true, 'send C before the fader');
    await page.keyboard.press('Home');
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.status.returns?.[2] > 0.01, null, { timeout: 5000 });
    await page.keyboard.press('Space');
    // The mixer: a strip for every track, return and the master; drag track 1's fader down.
    await page.keyboard.press('Control+Alt+m');
    await page.waitForSelector('#mixer .strip');
    const strips = await page.evaluate(() => [document.querySelectorAll('#mixer .strip').length, ripple.song.tracks().length]);
    assert.equal(strips[0], strips[1] + 3 + 1, 'tracks, returns and the master');
    assert.equal(await page.locator('#mixer .strip.track >> nth=0 >> .msend .knob').count(), 3, 'a send knob per return');
    const gainBefore = await page.evaluate(() => ripple.song.tracks()[0].gain);
    const thumb = await page.locator('#mixer .strip >> nth=0 >> .thumb').boundingBox();
    await page.mouse.move(thumb.x + thumb.width / 2, thumb.y + thumb.height / 2);
    await page.mouse.down();
    await page.mouse.move(thumb.x + thumb.width / 2, thumb.y + thumb.height / 2 + 40, { steps: 5 });
    await page.mouse.up();
    await page.waitForTimeout(150);
    const gainAfter = await page.evaluate(() => ripple.song.tracks()[0].gain);
    assert.ok(gainAfter < gainBefore * 0.7, `fader down: ${gainBefore} to ${gainAfter}`);
    assert.match(await page.locator('#mixer .strip >> nth=0 >> .knob.vol').textContent(), /^-\d+\.\d dB$/);
    // Device slots (Live 13's): each strip lists its devices; dragging the last above the first
    // moves it in the chain, one undo step; a click shows it in the devices panel.
    const chainOf = () => page.evaluate(() => ripple.song.tracks()[0].devices.map((d) => d.id));
    const chain0 = await chainOf();
    assert.ok(chain0.length >= 2, `track 1 has devices to move (${chain0})`);
    assert.deepEqual(await page.$$eval('#mixer .strip.track:first-child .mix-slot', (els) => els.map((e) => e.dataset.device)), chain0, 'a slot per device, in order');
    assert.ok(await page.locator('#mixer .strip.master .mix-slot').count() >= 1, 'the master lists its devices');
    assert.ok(await page.locator('#mixer .strip.ret .mix-slot').count() >= 2, 'the returns list theirs');
    const firstSlot = await page.locator('#mixer .strip.track:first-child .mix-slot >> nth=0').boundingBox();
    const lastSlot = await page.locator(`#mixer .strip.track:first-child .mix-slot >> nth=${chain0.length - 1}`).boundingBox();
    await page.mouse.move(lastSlot.x + 10, lastSlot.y + lastSlot.height / 2);
    await page.mouse.down();
    await page.mouse.move(firstSlot.x + 10, firstSlot.y + 2, { steps: 6 });
    await page.mouse.up();
    await page.waitForFunction((want) => JSON.stringify(ripple.song.tracks()[0].devices.map((d) => d.id)) === want, JSON.stringify([chain0.at(-1), ...chain0.slice(0, -1)]), { timeout: 3000 });
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Move device');
    await page.keyboard.press('Control+z');
    await page.waitForFunction((want) => JSON.stringify(ripple.song.tracks()[0].devices.map((d) => d.id)) === want, JSON.stringify(chain0), { timeout: 3000 });
    await page.click(`#mixer .strip.track:first-child .mix-slot[data-device="${chain0[1]}"]`);
    await page.waitForFunction((id) => ripple.ui.lane === 0 && ripple.ui.ret == null && !!document.querySelector(`#devices .device[data-device="${id}"]`), chain0[1], { timeout: 3000 });
    // Meters move in the frame: play, and the return's meter rises.
    await page.keyboard.press('Space');
    await page.waitForFunction(() => /scaleY\(0\.[0-8]/.test(document.querySelector('#mixer .strip.ret:nth-child(3) .meter-v i')?.style.transform || ''), null, { timeout: 5000 });
    // The CPU meters (cpumeter.js), while it plays: the top bar's, Performance Impact on each
    // strip, and the device cards' loads in their titles. (The browser's clock is whole
    // milliseconds, so a light track's reading is mostly 0 here; worklet.test.mjs checks
    // readings, the desktop app's are exact.)
    await page.waitForFunction(() => Number(document.getElementById('cpu').dataset.load) > 0, null, { timeout: 15000 });
    assert.match(await page.textContent('#cpu .cpu-text'), /^(<1|\d+)%$/);
    assert.match(await page.getAttribute('#cpu', 'title'), /^CPU: the audio engine takes/);
    assert.equal(await page.locator('#mixer .strip .impact').count(), strips[0], 'Performance Impact on every strip');
    await page.waitForFunction(() => document.querySelector('#mixer .strip.track .impact')?.dataset.load != null, null, { timeout: 5000 });
    assert.match(await page.getAttribute('#mixer .strip.track >> nth=0 >> .impact', 'title'), /^Performance Impact: (<1|\d+)% of the audio deadline$/);
    assert.equal(await page.evaluate(() => ripple.engine.status.cpu.watch), 0, 'the device view’s lane is watched');
    await page.waitForFunction(() => ['eq', 'comp'].every((k) => /%$/.test(document.querySelector(`#devices .device[data-device="${k}"] .dev-cpu`)?.textContent || '')), null, { timeout: 15000 });
    assert.match(await page.textContent('#devices .device[data-device="eq"] .dev-cpu'), /^(<1|\d+)%$/);
    await page.keyboard.press('Space');
    await page.keyboard.press('Alt+m');
    await page.waitForTimeout(100);
    assert.equal(await page.locator('#mixer').isHidden(), true, 'Alt+M closes the mixer');
    for (let i = 0; i < 4; i++) { await page.keyboard.press('Control+z'); await page.waitForTimeout(60); }
    assert.equal(await page.evaluate(() => ripple.song.returns().length), 2, 'undo back to two returns');
    // The chain: add a saturator from "+", drag it to the front, take it out again.
    await page.click('#devices .add-device-btn');
    await page.click('#devices .add-device-menu [data-add="saturator"]');
    await page.waitForSelector('#devices .device.saturator');
    assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[0].devices.map((d) => d.id)), ['eq', 'comp', 'saturator']);
    assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[0].chain), ['plugins', 'eq', 'comp', 'saturator'], 'the old field, kept for older readers');
    const satTitle = await page.locator('#devices .device.saturator .dev-title').boundingBox();
    const first = await page.locator('#devices .device[data-device]').first().boundingBox();
    await page.mouse.move(satTitle.x + 10, satTitle.y + 5);
    await page.mouse.down();
    await page.mouse.move(first.x + 2, satTitle.y + 5, { steps: 8 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[0].devices[0].id === 'saturator');
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('#devices .device[data-device]')].map((d) => d.dataset.device)), ['saturator', 'eq', 'comp']);
    await page.click('#devices .device.saturator .dev-remove');
    await page.waitForFunction(() => !ripple.song.tracks()[0].chain.includes('saturator'));

    // An old song (per-kind device fields, no devices[]) loads as devices[] and sounds the same
    // through the free chains as through the fixed chain it was made for (render compare).
    const undoAt = await page.evaluate(() => ripple.song.undos.length);
    await page.evaluate(() => ripple.testEdit('Old song', (w, r) => {
      const room = w.rooms.find((x) => x.id === r);
      for (const t of room.tracks) {
        if (t.lane > 2) continue;
        delete t.devices;
        Object.assign(t, {
          eq: { on: true, cut: 40, lowFreq: 120, low: 6, midFreq: 900, mid: -4, midQ: 1.2, highFreq: 6000, high: 3 },
          comp: { on: true, threshold: -30, ratio: 4, attack: 5, release: 80, knee: 6, makeup: 4 },
          saturator: { on: true, curve: 'tape', drive: 9, tone: 2, mix: 0.8, output: -3 },
          chain: ['plugins', 'eq', 'saturator', 'comp'],
        });
      }
    }));
    assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[0].devices.map((d) => d.id)), ['eq', 'saturator', 'comp'], 'migrated on read');
    const compare = await page.evaluate(async () => {
      const { render } = await import('./lite/render.js');
      const job = await ripple.song.renderJob(0, 4);
      const free = render(ripple.engine.wasm, job);
      // The same song as the engine played it before: the fixed chain from the per-kind fields.
      const old = structuredClone(job);
      for (const t of old.tracks) delete t.devicesMsg;
      for (const r of old.returns || []) delete r.devices;
      if (old.masterFx) delete old.masterFx.devices;
      const fixed = render(ripple.engine.wasm, old);
      let diff = 0, peak = 0;
      for (let i = 0; i < free.left.length; i++) {
        diff = Math.max(diff, Math.abs(free.left[i] - fixed.left[i]), Math.abs(free.right[i] - fixed.right[i]));
        peak = Math.max(peak, Math.abs(fixed.left[i]));
      }
      return { diff, peak, n: free.left.length === fixed.left.length };
    });
    assert.ok(compare.n && compare.peak > 0.05 && compare.diff < 1e-4, `an old song sounds the same: ${JSON.stringify(compare)}`);
    while ((await page.evaluate(() => ripple.song.undos.length)) > undoAt) await page.keyboard.press('Control+z');

    // Free chains: a second compressor from "+" (any kind, any number of times), dragged in
    // front of the first; both reach the engine, in that order.
    const devIds = () => page.evaluate(() => ripple.song.tracks()[0].devices.map((d) => d.id));
    const sent0 = () => page.evaluate(() => JSON.parse(ripple.engine.devicesKey.get(0)));
    await page.click('#devices .add-device-btn');
    await page.click('#devices .add-device-menu [data-add="comp"]');
    await page.waitForSelector('#devices .device[data-device="comp-2"]');
    assert.deepEqual(await devIds(), ['eq', 'comp', 'comp-2']);
    assert.equal(await page.locator('#devices .device[data-device="comp-2"] .dev-title').textContent(), 'Compressor 2');
    let m0 = await sent0();
    assert.equal(m0.units.filter((u) => u.code === 2).length, 2, 'two compressors in the engine');
    const c2 = await page.locator('#devices .device[data-device="comp-2"] .dev-title').boundingBox();
    const c1 = await page.locator('#devices .device[data-device="comp"]').boundingBox();
    await page.mouse.move(c2.x + 10, c2.y + 5);
    await page.mouse.down();
    await page.mouse.move(c1.x + 2, c2.y + 5, { steps: 8 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[0].devices[1]?.id === 'comp-2');
    assert.deepEqual(await devIds(), ['eq', 'comp-2', 'comp'], 'reordered by drag');
    m0 = await sent0();
    assert.deepEqual(m0.order.filter((s) => s < 0x8000).map((s) => m0.units.find((u) => u.slot === s).code), [1, 2, 2], 'the engine runs them in that order');
    // Ctrl+D duplicates the device clicked; Delete takes it out.
    await page.click('#devices .device[data-device="comp-2"] .params');
    await page.keyboard.press('Control+d');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.length === 4);
    assert.deepEqual(await devIds(), ['eq', 'comp-2', 'comp-3', 'comp']);
    await page.click('#devices .device[data-device="comp-3"] .params');
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.length === 3);

    // An Audio Effect Rack: a Utility and an EQ in its chain, macro 1 mapped to a setting of
    // each (Map, then click the knobs), and the macro moves both in the engine.
    await page.click('#devices .add-device-btn');
    await page.click('#devices .add-device-menu [data-add="rack"]');
    await page.waitForSelector('#devices .device.rack');
    for (const k of ['utility', 'eq']) {
      await page.click('#devices .device.rack .rack-chain-devices .add-device-btn');
      await page.click(`#devices .device.rack .add-device-menu [data-add="${k}"]`);
      await page.waitForSelector(`#devices .device.rack .device[data-kind="${k}"]`);
    }
    await page.click('#devices .device.rack [data-macro-map="0"]');
    await page.click('#devices .device.rack .device[data-device="utility"] .knob[data-field="gain"]');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').macros[0].maps.length === 1);
    await page.click('#devices .device.rack .device[data-device="eq-2"] .knob[data-field="low"]');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').macros[0].maps.length === 2);
    await page.click('#devices .device.rack [data-macro-map="0"]');
    m0 = await sent0();
    assert.equal(m0.racks[0].maps.length, 2, 'two mappings reach the engine');
    assert.deepEqual(m0.racks[0].chains[0].length, 2, 'the chain holds both devices');
    const loud = async () => page.evaluate(async () => {
      const { render } = await import('./lite/render.js');
      const job = await ripple.song.renderJob(0, 2);
      for (const t of job.tracks) t.mute = t.lane !== 0;
      const out = render(ripple.engine.wasm, job);
      let s = 0;
      for (let i = 0; i < out.left.length; i++) s += out.left[i] ** 2;
      return Math.sqrt(s / out.left.length);
    });
    const low = await loud(); // macro at 0: the utility at -36 dB
    const mk = await page.locator('#devices .device.rack .knob[data-macro="0"]').boundingBox();
    await page.mouse.move(mk.x + mk.width / 2, mk.y + mk.height / 2);
    await page.mouse.down();
    await page.mouse.move(mk.x + mk.width / 2, mk.y - 200, { steps: 8 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').macros[0].value > 0.6);
    m0 = await sent0();
    assert.ok(m0.units.find((u) => u.code === 64).floats[0] > 0.6, 'the macro reaches the engine');
    const high = await loud();
    assert.ok(high > low * 10, `the macro moves the rack's settings: ${low} to ${high}`);
    // Multiband and Mid-Side Racks: the rack's layout strip splits it into three bands (a chain
    // each, named for its band), the split reaches the engine, a crossover knob moves it, the
    // track still sounds; Mid/Side names two chains and leaves the third unfed.
    await page.click('#devices .device.rack [data-split-layout="bands3"]');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').split?.bands === 3);
    assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').chains.map((c) => c.name)), ['Low < 250', '250–2.5k', 'High > 2.5k']);
    assert.equal(await page.locator('#devices .device.rack .rack-split-band').count(), 3);
    m0 = await sent0(); // the split is past 32 macros and 8 chains (ripple_engine::chain::SPLIT_AT)
    assert.deepEqual(m0.units.find((u) => u.code === 64).floats.slice(64, 69), [1, 3, 250, 2500, 8000], 'the split reaches the engine');
    await page.locator('#devices .device.rack [data-crossover="0"] .knob').scrollIntoViewIfNeeded();
    const xb = await page.locator('#devices .device.rack [data-crossover="0"] .knob').boundingBox();
    await page.mouse.move(xb.x + xb.width / 2, xb.y + xb.height / 2);
    await page.mouse.down();
    await page.mouse.move(xb.x + xb.width / 2, xb.y - 60, { steps: 5 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').split.crossovers[0] > 260);
    m0 = await sent0();
    assert.ok(m0.units.find((u) => u.code === 64).floats[66] > 260, 'the crossover reaches the engine');
    assert.ok((await loud()) > low, 'a split rack still sounds');
    // Linear-phase crossovers (Live 13's): the toggle reaches the engine and it still sounds.
    await page.click('#devices .device.rack [data-split-linear]');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').split?.linear === true);
    m0 = await sent0();
    assert.equal(m0.units.find((u) => u.code === 64).floats[69], 1, 'linear phase reaches the engine');
    assert.ok((await loud()) > low, 'a linear-phase split still sounds');
    await page.click('#devices .device.rack [data-split-linear]');
    await page.waitForFunction(() => !ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').split?.linear);
    if (shot) await page.locator('#devices .device.rack').screenshot({ path: shot.replace(/\.png$/, '-split-rack.png') });
    await page.click('#devices .device.rack [data-split-layout="midSide"]');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').split?.kind === 'midSide');
    assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').chains.map((c) => c.name).slice(0, 2)), ['Mid', 'Side']);
    await page.waitForSelector('#devices .device.rack .rack-chain.unfed');
    m0 = await sent0();
    assert.equal(m0.units.find((u) => u.code === 64).floats[64], 2, 'mid and side reach the engine');
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'rack').split?.kind === 'bands');
    while ((await page.evaluate(() => ripple.song.undos.length)) > undoAt) await page.keyboard.press('Control+z');
    await page.waitForFunction(() => ripple.song.tracks()[0].devices.map((d) => d.id).join() === 'eq,comp');
    // Auto Filter, Chorus, Phaser, Reverb, Delay and Multiband: each is added from "+", a knob
    // moves its setting, the track still sounds through it, and it comes out again.
    for (const [key, cls] of [['autoFilter', 'autofilter'], ['chorus', 'chorus'], ['phaser', 'phaser'], ['reverb', 'reverb-fx'], ['delay', 'delay-fx'], ['multiband', 'multiband']]) {
      await page.click('#devices .add-device-btn');
      await page.click(`#devices .add-device-menu [data-add="${key}"]`);
      await page.waitForSelector(`#devices .device.${cls}`);
      const before = await page.evaluate((k) => JSON.stringify(ripple.song.tracks()[0][k]), key);
      assert.ok(JSON.parse(before).on, `${key} starts on`);
      assert.equal(await page.evaluate((k) => ripple.song.tracks()[0].chain.at(-1), key), key);
      await page.locator(`#devices .device.${cls} .knob`).first().scrollIntoViewIfNeeded(); // the card may have scrolled inside the panel
      const kb = await page.locator(`#devices .device.${cls} .knob`).first().boundingBox();
      await page.mouse.move(kb.x + kb.width / 2, kb.y + kb.height / 2);
      await page.mouse.down();
      await page.mouse.move(kb.x + kb.width / 2, kb.y - 40, { steps: 5 });
      await page.mouse.up();
      await page.waitForFunction(([k, b]) => JSON.stringify(ripple.song.tracks()[0][k]) !== b, [key, before], { timeout: 3000 });
      await page.evaluate(() => { ripple.engine.status.peaks[0] = 0; });
      await page.keyboard.press('Home');
      await page.keyboard.press('Space');
      await page.waitForFunction(() => ripple.engine.status.peaks[0] > 0.01, null, { timeout: 5000 });
      await page.keyboard.press('Space');
      await page.click(`#devices .device.${cls} .dev-remove`);
      await page.waitForFunction((k) => !ripple.song.tracks()[0].chain.includes(k), key);
    }
    // The new inserts: Glue Compressor, Limiter, EQ Eight, Redux (and the Saturator at 4x with
    // its fold curve): each is added from "+", its card shows, and set hard it changes the level
    // of what plays through it; then it comes out again.
    const levelOf = async () => {
      await page.keyboard.press('Home');
      await page.keyboard.press('Space');
      const m = await page.evaluate(async () => {
        await new Promise((r) => setTimeout(r, 150));
        let top = 0;
        const t0 = performance.now();
        while (performance.now() - t0 < 700) { top = Math.max(top, ripple.engine.status.peaks[0] || 0); await new Promise((r) => setTimeout(r, 15)); }
        return top;
      });
      await page.keyboard.press('Space');
      return m;
    };
    const plain = await levelOf();
    assert.ok(plain > 0.02, `track 1 plays: ${plain}`);
    const hard = {
      glue: { threshold: -40, ratio: 10, attack: 0.01, range: -70 },
      limiter: { ceiling: -18 },
      eq8: { bands: [{ type: 'lowCut48', freq: 3000, on: true }] },
      redux: { bits: 1, rate: 2000 },
      saturator: { curve: 'fold', oversample: 4, drive: 20, output: -12 },
      // Round two (devices2.js).
      echo: { mix: 1, feedback: 0.7, output: -12 },
      drumBuss: { drive: 1, driveType: 'hard', crunch: 0.8, output: -12 },
      roar: { routing: 'serial', drive1: 30, shape1: 'fold', output: -12 },
      shifter: { mode: 'pitch', pitch: -24, window: 100 },
      vocoder: { carrier: 'noise', bands: 40 },
      hybrid: { mix: 1, space: 'cathedral', decay: 4 },
    };
    const round2 = ['echo', 'drumBuss', 'roar', 'shifter', 'vocoder', 'hybrid'];
    for (const [key, cls] of [['glue', 'glue'], ['limiter', 'limiter'], ['eq8', 'eq8'], ['redux', 'redux'], ['saturator', 'saturator']]) {
      await page.click('#devices .add-device-btn');
      await page.click(`#devices .add-device-menu [data-add="${key}"]`);
      await page.waitForSelector(`#devices .device.${cls}`);
      assert.ok(await page.evaluate((k) => ripple.song.tracks()[0][k].on && ripple.song.tracks()[0].chain.at(-1) === k, key), `${key} on, last`);
      await page.evaluate(async ([k, x]) => {
        const L = await import('/core/lite.js');
        const t = ripple.song.tracks()[0];
        const v = k === 'eq8' ? { bands: L.eq8Of({ bands: x.bands }).bands } : x;
        await ripple.testEdit(k, (w, r) => L.setTrack(w, r, t.lane, { [k]: v }));
      }, [key, hard[key]]);
      const level = await levelOf();
      const change = 20 * Math.log10(level / plain);
      // (Redux at one bit rounds the kick's peak up to full scale: a smaller step.)
      assert.ok(Math.abs(change) > (key === 'redux' ? 1 : 3), `${key} changes the level: ${plain} → ${level}`);
      if (shot && key === 'eq8') await page.screenshot({ path: shot.replace(/\.png$/, '-eq8.png') });
      await page.click(`#devices .device.${cls} .dev-remove`);
      await page.waitForFunction((k) => !ripple.song.tracks()[0].chain.includes(k), key);
    }
    // Round two (free-chain kinds, devices2.js cards): each comes in from "+" as a device of its
    // own, on and last, changes the sound, and goes again.
    for (const key of round2) {
      const cls = key.toLowerCase();
      await page.click('#devices .add-device-btn');
      await page.click(`#devices .add-device-menu [data-add="${key}"]`);
      await page.waitForSelector(`#devices .device.${cls}`);
      const id = await page.evaluate((k) => { const d = ripple.song.tracks()[0].devices.at(-1); return d.kind === k && d.on ? d.id : null; }, key);
      assert.ok(id, `${key} on, last`);
      await page.evaluate(async ([i, x]) => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Device', (w, r) => L.setDevice(w, r, 0, i, x));
      }, [id, hard[key]]);
      const level = await levelOf();
      const change = 20 * Math.log10(level / plain);
      assert.ok(Math.abs(change) > (key === 'shifter' ? 1 : 3), `${key} changes the level: ${plain} → ${level}`);
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${key}.png`) });
      await page.click(`#devices .device.${cls} .dev-remove`);
      await page.waitForFunction((k) => !ripple.song.tracks()[0].devices.some((d) => d.kind === k), key);
    }
    // Round three (free-chain kinds, devices3.js cards): each comes in from "+" with its card and
    // picture, on and last; set to be heard it changes the level; then it goes again.
    const hard3 = {
      beatRepeat: { interval: 0.25, offset: 0, grid: 0.125, gate: 1, mixMode: 'gate', volume: -24 },
      grainDelay: { mix: 1, time: 2000, feedback: 0 },
      amp: { model: 'heavy', gain: 1, output: -24 },
      cabinet: { speaker: '4x12', output: -18 },
      corpus: { mix: 1, gain: -24 },
      spectralResonator: { mix: 1, pitch: 30, harmonics: 1, decay: 10, sharpness: 1 },
      spectralTime: { mix: 1, delayMix: 1, time: 2000, feedback: 0 },
    };
    for (const key of Object.keys(hard3)) {
      const cls = key.toLowerCase();
      await page.click('#devices .add-device-btn');
      await page.click(`#devices .add-device-menu [data-add="${key}"]`);
      await page.waitForSelector(`#devices .device.${cls} canvas.fx-scope`);
      const id = await page.evaluate((k) => { const d = ripple.song.tracks()[0].devices.at(-1); return d.kind === k && d.on ? d.id : null; }, key);
      assert.ok(id, `${key} on, last`);
      await page.evaluate(async ([i, x]) => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Device', (w, r) => L.setDevice(w, r, 0, i, x));
      }, [id, hard3[key]]);
      const level = await levelOf();
      const change = 20 * Math.log10(Math.max(level, 1e-6) / plain);
      assert.ok(Math.abs(change) > 3, `${key} changes the level: ${plain} → ${level}`);
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${key}.png`) });
      await page.click(`#devices .device.${cls} .dev-remove`);
      await page.waitForFunction((k) => !ripple.song.tracks()[0].devices.some((d) => d.kind === k), key);
    }
    // Devices in modules of their own (core/devices/, docs/devices.md): each audio effect comes in
    // from "+" with its card, on and last; its module's `check.heard` settings change the level;
    // then it goes again. A new module is checked here without editing this file.
    const modules = await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      return Object.values(L.DEVICE_MODULES).filter((m) => m.kind.role === 'audio').map((m) => [m.key, m.check?.card || m.key.toLowerCase(), m.check?.heard || null]);
    });
    assert.ok(modules.some(([k]) => k === 'autoPan'), 'Auto Pan is a device module');
    for (const [key, cls, heard] of modules) {
      const mark = await page.evaluate(() => ripple.song.undos.length);
      await page.click('#devices .add-device-btn');
      await page.click(`#devices .add-device-menu [data-add="${key}"]`);
      await page.waitForSelector(`#devices .device.${cls}`);
      const id = await page.evaluate((k) => { const d = ripple.song.tracks()[0].devices.at(-1); return d.kind === k && d.on ? d.id : null; }, key);
      assert.ok(id, `${key} on, last`);
      if (heard) {
        await page.evaluate(async ([i, x]) => {
          const L = await import('/core/lite.js');
          await ripple.testEdit('Device', (w, r) => L.setDevice(w, r, 0, i, x));
        }, [id, heard]);
        const level = await levelOf();
        const change = 20 * Math.log10(Math.max(level, 1e-6) / plain);
        assert.ok(Math.abs(change) > 3, `${key} changes the level: ${plain} → ${level}`);
      }
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${key}.png`) });
      // Undone, so the steps leave the (capped) undo list as it was, however many modules there are.
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction((k) => !ripple.song.tracks()[0].devices.some((d) => d.kind === k), key);
    }
    // The CV set (M23): CV LFO's output picked on its card reaches the engine (its number 13),
    // the browser's card says CV needs the desktop app, and its board slot goes last.
    {
      const mark = await page.evaluate(() => ripple.song.undos.length);
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="cvLfo"]');
      await page.waitForSelector('#devices .device.cv-lfo [data-cv-channel="out"]');
      assert.equal(await page.locator('#devices .device.cv-lfo [data-cv-note]').count(), 1, 'the browser says CV needs the desktop app');
      await page.selectOption('#devices .device.cv-lfo [data-cv-channel="out"]', '3');
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'cvLfo')?.out === 3);
      await page.waitForFunction(() => { const u = JSON.parse(ripple.engine.devicesKey.get(0)).units.find((x) => x.code === 114); return u && u.floats[13] === 3 && u.floats[14] > 0; }, null, { timeout: 3000 });
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'cvLfo'));
    }
    // Clipper's Delta and the Transient Shaper's sidechain (Live 13's): the Delta button and a
    // sidechain source reach the engine; then both go again.
    {
      const mark = await page.evaluate(() => ripple.song.undos.length);
      for (const key of ['clipper', 'transientShaper']) {
        await page.click('#devices .add-device-btn');
        await page.click(`#devices .add-device-menu [data-add="${key}"]`);
      }
      await page.click('#devices .device.clipper button:has-text("Delta")');
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'clipper')?.delta === true);
      assert.equal((await sent0()).units.find((u) => u.code === 91).floats[8], 1, 'Delta reaches the engine');
      assert.equal(await page.locator('#devices .device.transient .sc-sources').count(), 1, 'the Transient Shaper picks a sidechain');
      await page.evaluate(async () => {
        const d = ripple.song.tracks()[0].devices.find((x) => x.kind === 'transientShaper');
        await ripple.testEdit('Sidechain', (w, r) => ripple.L.setDevice(w, r, 0, d.id, { sidechain: { from: [1], pre: false } }));
      });
      await page.waitForFunction(() => JSON.parse(ripple.engine.devicesKey.get(0)).units.find((u) => u.code === 92)?.floats.at(-1) > 0, null, { timeout: 3000 });
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'clipper' || d.kind === 'transientShaper'));
    }
    // A Patch Effect in the browser: Pure Data loads as a module of its own when the song first
    // needs it (ripple_pd.wasm) and the patch plays: its gain parameter turned down is heard.
    // The card has no Edit in Pd here; its views show the parameters' table and the console
    // (no allocation warning for this patch); its Library menu loads a bundled patch as one
    // undo step, with that patch's parameters.
    {
      const mark = await page.evaluate(() => ripple.song.undos.length);
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="pdEffect"]');
      await page.waitForSelector('#devices .device.pdpatch .pd-load');
      await page.waitForFunction(() => ['ready', 'missing'].includes(ripple.engine.pdStatus()), null, { timeout: 20000 });
      assert.equal(await page.evaluate(() => ripple.engine.pdStatus()), 'ready', `Pd loads in the browser: ${await page.evaluate(() => ripple.engine.pdError)}`);
      assert.equal(await page.locator('#devices .device.pdpatch .pd-edit').count(), 0, 'no Edit in Pd in the browser');
      await page.waitForSelector('#devices .device.pdpatch .param >> text=gain');
      const id = await page.evaluate(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').id);
      const unity = await levelOf();
      assert.ok(Math.abs(20 * Math.log10(Math.max(unity, 1e-6) / plain)) < 1, `the Gain patch at 100 dB in Pd is unity: ${plain} → ${unity}`);
      await page.evaluate(async (i) => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Patch gain', (w, r) => L.setDevice(w, r, 0, i, { p1: 0.5 })); // 76 dB in Pd: -24 dB
      }, id);
      const down = await levelOf();
      assert.ok(20 * Math.log10(Math.max(down, 1e-6) / plain) < -12, `the patch plays in the browser: ${plain} → ${down}`);
      await page.click('#devices .device.pdpatch .pd-tab >> text=Parameters');
      await page.waitForSelector('#devices .device.pdpatch .pd-params .pd-recv >> text=[r param-gain]');
      await page.click('#devices .device.pdpatch .pd-tab >> text=Console');
      await page.waitForSelector('#devices .device.pdpatch .pd-alloc >> text=No allocation');
      assert.equal(await page.locator('#devices .device.pdpatch .pd-warn:visible').count(), 0, 'no allocation warning');
      await page.click('#devices .device.pdpatch .pd-tab >> text=Knobs');
      const before = await page.evaluate(() => ripple.song.undos.length);
      await page.selectOption('#devices .device.pdpatch .pd-library', { label: 'Ring Modulator' });
      await page.waitForSelector('#devices .device.pdpatch .param >> text=freq');
      assert.equal(await page.evaluate(() => ripple.song.undos.length), before + 1, 'the library patch is one undo step');
      assert.equal(await page.textContent('#devices .device.pdpatch .pd-name'), 'Ring Modulator.pd');
      await page.evaluate(async () => ripple.song.undo());
      await page.waitForSelector('#devices .device.pdpatch .param >> text=gain');
      // The patch view (pd-view.js): the Patch tab draws the patch; Edit patch opens it over the
      // page, where a box retyped, a box added and wired, a number box set and a box deleted are
      // each one undo step, write the text Pd would (pd-patchtext.js, held to Pd by ripple-pd's
      // edit_tests) and reach the engine; Ctrl+Z in the editor undoes. Every library patch opens.
      {
        const patchText = () => page.evaluate(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch.text);
        const undos = () => page.evaluate(() => ripple.song.undos.length);
        await page.click('#devices .device.pdpatch .pd-tab >> text=Patch');
        const boxes = await page.evaluate(async (t) => (await import('/app/web/lite/pd-patchtext.js')).parsePatch(t).root.boxes.length, await patchText());
        assert.equal(await page.locator('#devices .device.pdpatch .pdv-preview [data-box]').count(), boxes, 'the preview draws every box');
        await page.click('#devices .device.pdpatch .pd-open');
        await page.waitForSelector('.pdv-overlay .pdv-svg [data-box]');
        assert.equal(await page.locator('.pdv-overlay .pdv-svg [data-box]').count(), boxes);
        const original = await patchText();
        // [dbtorms] retyped as [expr $f1*1] (the gain then goes straight through): as in Pd, the
        // retyped box moves to the end.
        const k = await page.evaluate(async (t) => (await import('/app/web/lite/pd-patchtext.js')).parsePatch(t).root.boxes.findIndex((b) => b.atoms[0]?.v === 'dbtorms'), original);
        let u = await undos();
        await page.dblclick(`.pdv-overlay [data-box="${k}"]`);
        await page.waitForSelector('.pdv-overlay .pdv-edit');
        await page.fill('.pdv-overlay .pdv-edit', 'expr $f1*1');
        await page.keyboard.press('Enter');
        await page.waitForFunction((o) => ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch.text !== o, original);
        const retyped = await page.evaluate(async ([t, k]) => { const T = await import('/app/web/lite/pd-patchtext.js'); return T.writePatch(T.retext(T.parsePatch(t), [], k, 'expr $f1*1').patch); }, [original, k]);
        assert.equal(await patchText(), retyped, 'the retyped box is the text Pd writes');
        assert.match(retyped, /#X obj 220 60 expr \$f1\*1;\n#X connect/, 'the last box');
        assert.equal(await undos(), u + 1, 'one undo step');
        await page.waitForFunction((t) => ripple.engine.pdSent?.has(t), retyped, { timeout: 3000 });
        assert.ok(await page.locator('.pdv-overlay .pdv-svg text >> text=expr $f1*1').count(), 'the view shows it');
        // Ctrl+Z in the editor undoes it, and the view follows.
        await page.keyboard.press('Control+z');
        await page.waitForFunction((o) => ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch.text === o, original);
        await page.waitForSelector('.pdv-overlay .pdv-svg text >> text=dbtorms');
        // A new [print], wired from [r param-gain]'s outlet.
        u = await undos();
        const sb = await page.locator('.pdv-overlay .pdv-svg').boundingBox();
        await page.mouse.click(sb.x + 600, sb.y + 330); // nowhere: deselects, and new boxes go about here
        await page.click('.pdv-overlay [data-tool="Object"]');
        await page.waitForSelector('.pdv-overlay .pdv-edit');
        await page.keyboard.type('print gain');
        await page.keyboard.press('Enter');
        await page.waitForFunction((n) => document.querySelectorAll('.pdv-overlay .pdv-svg [data-box]').length === n + 1, boxes);
        assert.equal(await undos(), u + 1);
        const recv = await page.evaluate(async (t) => (await import('/app/web/lite/pd-patchtext.js')).parsePatch(t).root.boxes.findIndex((b) => b.atoms[1]?.v === 'param-gain'), original);
        const out = await page.locator(`.pdv-overlay [data-box="${recv}"] .pdv-outhit`).first().boundingBox();
        const inl = await page.locator(`.pdv-overlay [data-box="${boxes}"] .pdv-in`).first().boundingBox();
        await page.mouse.move(out.x + out.width / 2, out.y + out.height / 2);
        await page.mouse.down();
        await page.mouse.move(inl.x + 3, inl.y + 2, { steps: 5 });
        await page.mouse.up();
        await page.waitForFunction((w) => ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch.text.includes(w), `#X connect ${recv} 0 ${boxes} 0;`);
        assert.equal(await undos(), u + 2);
        // A number box, its settings set; then deleted with the Delete key.
        await page.click('.pdv-overlay [data-tool="Number"]');
        await page.waitForFunction((n) => document.querySelectorAll('.pdv-overlay .pdv-svg [data-box]').length === n + 2, boxes);
        await page.dblclick(`.pdv-overlay [data-box="${boxes + 1}"]`);
        await page.fill('.pdv-overlay .pdv-form input[name="width"]', '7');
        await page.fill('.pdv-overlay .pdv-form input[name="max"]', '127');
        await page.click('.pdv-overlay .pdv-form button[type="submit"]');
        await page.waitForFunction(() => / 7 0 127 0 - - - 0;/.test(ripple.song.tracks()[0].devices.find((d) => d.kind === 'pdEffect').patch.text));
        u = await undos();
        const tracks = await page.evaluate(() => ripple.song.tracks().length);
        await page.click(`.pdv-overlay [data-box="${boxes + 1}"] .pdv-frame`);
        await page.keyboard.press('Delete');
        await page.waitForFunction((n) => document.querySelectorAll('.pdv-overlay .pdv-svg [data-box]').length === n + 1, boxes);
        assert.equal(await undos(), u + 1);
        assert.equal(await page.evaluate(() => ripple.song.tracks().length), tracks, 'Delete stayed in the editor');
        assert.ok(!/floatatom/.test(await patchText()));
        // Esc closes it; the parameter still plays.
        await page.keyboard.press('Escape');
        await page.waitForSelector('.pdv-overlay', { state: 'detached' });
        await page.click('#devices .device.pdpatch .pd-tab >> text=Knobs');
        await page.waitForSelector('#devices .device.pdpatch .param >> text=gain');
        // The 15 library patches open in the editor, every box drawn.
        const opened = await page.evaluate(async () => {
          const T = await import('/app/web/lite/pd-patchtext.js');
          const V = await import('/app/web/lite/pd-view.js');
          const index = await (await fetch('/app/web/patches/index.json')).json();
          const out = [];
          for (const e of index) {
            const text = await (await fetch(`/app/web/patches/${encodeURIComponent(e.file)}`)).text();
            const ed = V.openEditor({ song: null, title: e.name, getPatch: () => ({ name: e.file, text }), save: async () => {} });
            out.push([e.file, document.querySelectorAll('.pdv-overlay .pdv-svg [data-box]').length, T.parsePatch(text).root.boxes.length, document.querySelectorAll('.pdv-overlay .pdv-svg .pdv-wire').length, T.parsePatch(text).root.wires.length]);
            ed.close();
          }
          return out;
        });
        assert.equal(opened.length, 15);
        for (const [file, drawn, n, wires, m] of opened) assert.ok(drawn === n && wires === m && n > 5, `${file}: ${drawn}/${n} boxes, ${wires}/${m} wires`);
      }
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'pdEffect'));
    }
    // The External Audio Effect and External Instrument in the browser (no interface here): the
    // effect's card says it needs the desktop app, Ping is off, Audio To and Audio From list the
    // interface's channels and a choice is one undo step reaching the engine, and the sound
    // passes through at its level; the instrument's card says it is silent here.
    {
      const mark = await page.evaluate(() => ripple.song.undos.length);
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="externalFx"]');
      await page.waitForSelector('#devices .device.external-fx .ext-desktop');
      assert.match(await page.textContent('#devices .device.external-fx .ext-desktop'), /desktop app.*passes through/);
      assert.ok(await page.locator('#devices .device.external-fx .ext-ping').isDisabled(), 'no Ping in the browser');
      const opts = await page.$$eval('#devices .device.external-fx [data-route="audioTo"] option', (o) => o.map((x) => x.textContent));
      assert.deepEqual(opts.slice(0, 2), ['None', '1/2'], opts.join());
      const before = await page.evaluate(() => ripple.song.undos.length);
      await page.selectOption('#devices .device.external-fx [data-route="audioTo"] select', '1/2');
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'externalFx')?.audioTo === '1/2');
      assert.equal(await page.evaluate(() => ripple.song.undos.length), before + 1, 'Audio To is one undo step');
      await page.waitForFunction(() => JSON.parse(ripple.engine.devicesKey.get(0)).units.find((u) => u.code === 69)?.floats[1] === 0, null, { timeout: 3000 });
      const level = await levelOf();
      assert.ok(Math.abs(20 * Math.log10(Math.max(level, 1e-6) / plain)) < 1, `the External Audio Effect passes the sound through: ${plain} → ${level}`);
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'externalFx'));
      await page.evaluate(async () => { await ripple.testEdit('External Instrument', (w, r) => ripple.L.setInstrument(w, r, 0, 'externalInstrument')); });
      await page.waitForSelector('#devices .device.external-instrument .ext-desktop');
      assert.match(await page.textContent('#devices .device.external-instrument .ext-desktop'), /silent/);
      assert.equal(await page.locator('#devices .device.external-instrument [data-route="midiTo"] option').first().textContent(), 'None');
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction(() => ripple.song.tracks()[0].instrumentKind !== 'externalInstrument' || !ripple.song.tracks()[0].instrument);
    }
    // Round four (devices4.js cards): each comes in from "+" with its card and picture, on and
    // last; the ones that colour the sound loudly change the level; then each goes again.
    const hard4 = {
      pedal: { type: 'fuzz', gain: 1, output: -30 }, erosion: { amount: 1 }, vinyl: { traceDrive: 1, crackle: 1 },
      resonators: { mix: 1, output: -30 }, spectrum: {}, tuner: {}, lfo: {}, envFollower: {}, shaper: {},
    };
    const cls4 = { pedal: 'pedal', erosion: 'erosion', vinyl: 'vinyl', resonators: 'resonators', spectrum: 'spectrum', tuner: 'tuner', lfo: 'lfo-mod', envFollower: 'follower-mod', shaper: 'shaper-mod' };
    for (const key of Object.keys(hard4)) {
      await page.click('#devices .add-device-btn');
      await page.click(`#devices .add-device-menu [data-add="${key}"]`);
      await page.waitForSelector(`#devices .device.${cls4[key]} canvas.fx-scope`);
      const id = await page.evaluate((k) => { const d = ripple.song.tracks()[0].devices.at(-1); return d.kind === k && d.on ? d.id : null; }, key);
      assert.ok(id, `${key} on, last`);
      await page.evaluate(async ([i, x]) => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Device', (w, r) => L.setDevice(w, r, 0, i, x));
      }, [id, hard4[key]]);
      if (key === 'pedal' || key === 'resonators') {
        const level = await levelOf();
        const change = 20 * Math.log10(Math.max(level, 1e-6) / plain);
        assert.ok(Math.abs(change) > 3, `${key} changes the level: ${plain} → ${level}`);
      }
      if (key === 'spectrum' || key === 'tuner') {
        // Its probe hears the track while it plays.
        await page.keyboard.press('Home');
        await page.keyboard.press('Space');
        const top = await page.evaluate(async (i) => {
          const L = await import('/core/lite.js');
          await new Promise((r) => setTimeout(r, 400));
          const got = await ripple.engine.probe(L.probeOf(ripple.engine.slotsOf(0), i));
          return got ? Math.max(...got.bands) : null;
        }, id);
        await page.keyboard.press('Space');
        assert.ok(top > -60, `${key}'s probe hears the track: ${top} dB`);
      }
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${key}.png`) });
      await page.click(`#devices .device.${cls4[key]} .dev-remove`);
      await page.waitForFunction((k) => !ripple.song.tracks()[0].devices.some((d) => d.kind === k), key);
    }
    // An LFO maps a Utility's gain from its card: + Map picks the first parameter on the track;
    // at amount 0 it holds the middle of the range it sweeps, so -36..-36 dB silences the track.
    {
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="utility"]');
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.some((d) => d.kind === 'utility'));
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="lfo"]');
      await page.waitForSelector('#devices .device.lfo-mod [data-map-add]');
      const ids = await page.evaluate(() => { const ds = ripple.song.tracks()[0].devices; return { lfo: ds.find((d) => d.kind === 'lfo').id, util: ds.find((d) => d.kind === 'utility').id }; });
      await page.click('#devices .device.lfo-mod [data-map-add]');
      await page.waitForFunction((i) => ripple.song.tracks()[0].devices.find((d) => d.id === i).maps.length === 1, ids.lfo);
      await page.waitForSelector('#devices .device.lfo-mod .mod-map select.mod-target');
      const label = await page.evaluate((u) => [...document.querySelectorAll('#devices .device.lfo-mod .mod-map select.mod-target option')].findIndex((o) => o.textContent.startsWith('Utility') && o.textContent.endsWith('Utility gain')), ids.util);
      assert.ok(label >= 0, 'the Utility’s gain is a target');
      await page.selectOption('#devices .device.lfo-mod .mod-map select.mod-target', { index: label });
      await page.waitForFunction((i) => ripple.song.tracks()[0].devices.find((d) => d.id === i).maps[0].field === 'gain', ids.lfo);
      await page.evaluate(async (i) => {
        const L = await import('/core/lite.js');
        const d = ripple.song.tracks()[0].devices.find((x) => x.id === i);
        await ripple.testEdit('LFO', (w, r) => L.setDevice(w, r, 0, i, { amount: 0, maps: [{ ...d.maps[0], min: -36, max: -36 }] }));
      }, ids.lfo);
      const level = await levelOf();
      assert.ok(20 * Math.log10(Math.max(level, 1e-6) / plain) < -20, `the LFO holds the Utility down: ${plain} → ${level}`);
      for (const id of [ids.lfo, ids.util]) {
        await page.click(`#devices .device[data-device="${id}"] .dev-remove`);
        await page.waitForFunction((i) => !ripple.song.tracks()[0].devices.some((d) => d.id === i), id);
      }
    }
    // A Hybrid Reverb loads an impulse response of its own: kept in the song as a float WAV,
    // its space 'user', handed to the engine's device.
    {
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="hybrid"]');
      await page.waitForSelector('#devices .device.hybrid [data-ir-load]');
      const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#devices .device.hybrid [data-ir-load]')]);
      const n = 9600, buf = Buffer.alloc(44 + 2 * n);
      buf.write('RIFF', 0); buf.writeUInt32LE(36 + 2 * n, 4); buf.write('WAVEfmt ', 8); buf.writeUInt32LE(16, 16); buf.writeUInt16LE(1, 20); buf.writeUInt16LE(1, 22);
      buf.writeUInt32LE(44100, 24); buf.writeUInt32LE(88200, 28); buf.writeUInt16LE(2, 32); buf.writeUInt16LE(16, 34); buf.write('data', 36); buf.writeUInt32LE(2 * n, 40);
      for (let i = 0; i < n; i++) buf.writeInt16LE(Math.round(Math.exp(-i / 2000) * (((i * 7919) % 200) - 100) * 200), 44 + 2 * i);
      await chooser.setFiles({ name: 'Church.wav', mimeType: 'audio/wav', buffer: buf });
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'hybrid')?.ir, null, { timeout: 10000 });
      await page.waitForFunction(() => ripple.engine.irs?.get(0)?.size === 1, null, { timeout: 10000 });
      const got = await page.evaluate(() => {
        const d = ripple.song.tracks()[0].devices.find((x) => x.kind === 'hybrid');
        const f = ripple.song.files[d.ir];
        const bytes = Uint8Array.from(atob(f.data.slice(0, 64)), (c) => c.charCodeAt(0));
        const v = new DataView(bytes.buffer);
        return { space: d.space, name: d.irName, rate: v.getUint32(24, true), format: v.getUint16(20, true), bits: v.getUint16(34, true), sent: [...(ripple.engine.irs?.get(0)?.values() || [])].length };
      });
      assert.deepEqual(got, { space: 'user', name: 'Church', rate: 48000, format: 3, bits: 32, sent: 1 }, 'kept as 48 kHz float, sent to the engine');
      assert.equal(await page.evaluate(() => document.querySelector('#devices .device.hybrid [data-ir-name]').textContent), 'Church');
      await page.click('#devices .device.hybrid .dev-remove');
      await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'hybrid'));
    }
    assert.deepEqual(errors, [], 'no errors from round four');
    // Beat Repeat's Repeat is held: on while pressed, off when let go (and never saved on).
    {
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="beatRepeat"]');
      await page.waitForSelector('#devices .device.beatrepeat [data-hold="repeat"]');
      const b = await page.locator('#devices .device.beatrepeat [data-hold="repeat"]').boundingBox();
      await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
      await page.mouse.down();
      assert.ok(await page.evaluate(() => document.querySelector('#devices .device.beatrepeat [data-hold="repeat"]').classList.contains('on')));
      await page.mouse.up();
      assert.ok(!(await page.evaluate(() => document.querySelector('#devices .device.beatrepeat [data-hold="repeat"]').classList.contains('on'))));
      assert.equal(await page.evaluate(() => ripple.song.tracks()[0].devices.at(-1).repeat), false);
      await page.click('#devices .device.beatrepeat .dev-remove');
      await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'beatRepeat'));
    }
    // A Vocoder's carrier track is its own sidechain: pick track 2 on its card, and the track's
    // routes key it while the Vocoder names that sidechain in its numbers.
    {
      await page.click('#devices .add-device-btn');
      await page.click('#devices .add-device-menu [data-add="vocoder"]');
      await page.waitForSelector('#devices .device.vocoder');
      for (let i = 0; i < 2; i++) await page.click('#devices .device.vocoder [data-choice="carrier"]');
      await page.waitForSelector('#devices .device.vocoder .carrier-track select');
      await page.selectOption('#devices .device.vocoder .carrier-track select >> nth=0', { index: 1 });
      await page.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'vocoder')?.sidechain?.from?.[0] === 1, null, { timeout: 3000 });
      const got = await page.evaluate(async () => {
        const L = await import('/core/lite.js');
        const t = ripple.song.tracks()[0];
        const k = L.sidechainsOf(t.devices).findIndex((d) => d.kind === 'vocoder');
        const slots = new L.DeviceSlots();
        const v = t.devices.find((d) => d.kind === 'vocoder');
        const unit = L.devicesMessage(t.devices, slots).units.find((u) => u.slot === slots.slot(v.id));
        return { k, keys: L.routeOf(t).keys[k], named: unit.floats.at(-1) };
      });
      assert.ok(got.k >= 0, 'the Vocoder takes one of the track sidechains');
      assert.deepEqual(got.keys, [1, -1, -1], 'its sidechain hears track 2');
      assert.equal(got.named, got.k + 1, 'and the Vocoder names it');
      // A second source appears while there is room (summed into the carrier).
      await page.waitForFunction(() => document.querySelectorAll('#devices .device.vocoder .carrier-track select').length === 2);
      await page.click('#devices .device.vocoder .dev-remove');
      await page.waitForFunction(() => !ripple.song.tracks()[0].devices.some((d) => d.kind === 'vocoder'));
    }
    // EQ Eight's dots drag: a bell's gain follows the mouse.
    await page.click('#devices .add-device-btn');
    await page.click('#devices .add-device-menu [data-add="eq8"]');
    await page.waitForSelector('#devices .device.eq8 canvas.eq8-curve');
    const eqc = await page.locator('#devices .device.eq8 canvas.eq8-curve').boundingBox();
    const band = await page.evaluate(async () => { const L = await import('/core/lite.js'); const b = ripple.song.tracks()[0].eq8.bands[4]; return { x: Math.log10(b.freq / 20) / 3 }; });
    await page.mouse.move(eqc.x + band.x * eqc.width, eqc.y + eqc.height / 2);
    await page.mouse.down();
    await page.mouse.move(eqc.x + band.x * eqc.width, eqc.y + eqc.height * 0.2, { steps: 5 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[0].eq8.bands.some((b) => b.gain > 3), null, { timeout: 3000 });
    await page.click('#devices .device.eq8 .dev-remove');
    await page.waitForFunction(() => !ripple.song.tracks()[0].chain.includes('eq8'));
    assert.deepEqual(errors, [], 'no errors from the new devices');
    await page.keyboard.press('Shift+Tab');
    assert.ok(await page.evaluate(() => document.body.classList.contains('no-devices')), 'Shift+Tab hides');
    await page.keyboard.press('Shift+Tab');

    // MIDI: a new clip on track 5 opens the piano roll; draw a note; it plays through the synth.
    await page.click('.head >> nth=4 >> .name');
    await page.waitForTimeout(100);
    await page.keyboard.press('Control+Shift+M');
    await page.waitForTimeout(200);
    assert.ok(await page.evaluate(() => document.body.classList.contains('roll-open')), 'the piano roll opened');
    assert.ok(await page.evaluate(() => !!ripple.song.tracks()[4].instrument), 'track 5 is an instrument track');
    const rb = await page.locator('#roll canvas').boundingBox();
    await page.keyboard.press('b'); // Draw mode: a click draws, as in Ableton
    await page.mouse.move(rb.x + 80, rb.y + 80);
    await page.mouse.down();
    await page.mouse.move(rb.x + 700, rb.y + 80, { steps: 4 });
    await page.mouse.up();
    await page.waitForTimeout(150);
    const notes = await page.evaluate(() => ripple.song.midiClips()[0].notes);
    assert.equal(notes.length, 1, 'one note drawn');
    assert.ok(notes[0].d > 0.5, `dragged long: ${notes[0].d}`);
    await page.keyboard.press('b');
    // ...and it is heard: track 5's own meter, played from the clip's start.
    const drawnAt = await page.evaluate(() => ripple.song.midiClips()[0].at + ripple.song.midiClips()[0].notes[0].t);
    const drawnPeak = await trackPeak(page, 4, drawnAt);
    assert.ok(drawnPeak > 0.02, `the drawn note plays through the synth (track 5 peak ${drawnPeak.toFixed(3)})`);

    // The song the app starts with (no template yet, the engine not started until the first
    // Space): an instrument track made there sounds, as from a template (M25 referee bug 1:
    // silent while its export had the notes). From the startup song with Ctrl+Alt+I, after
    // Alt+N, and with Insert MIDI track; each from a fresh page.
    for (const how of ['startup', 'alt-n', 'insert-midi-track']) {
      const fctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      await fctx.addInitScript(() => { localStorage.setItem('ripple-lite:firstrun', 'done'); localStorage.setItem('ripple-lite:tour', 'done'); });
      const fp = await fctx.newPage();
      fp.on('dialog', (d) => d.accept());
      fp.on('pageerror', (e) => errors.push(`${how}: ${e.message}`));
      await fp.goto(url);
      await fp.waitForFunction(() => window.ripple?.song?.roomId && ripple.song.tracks().length > 1, null, { timeout: 15000 });
      await fp.waitForTimeout(300);
      if (how === 'alt-n') {
        await fp.keyboard.press('Alt+n');
        await fp.waitForTimeout(300);
      }
      if (how === 'insert-midi-track') {
        await fp.click('.head >> nth=0 >> .name');
        await fp.evaluate(() => ripple.commands.run('insert-midi-track'));
      } else {
        await fp.click('.head >> nth=1 >> .name');
        await fp.keyboard.press('Control+Alt+i');
      }
      await fp.waitForTimeout(200);
      const lane = await fp.evaluate(() => ripple.ui.lane);
      assert.equal(lane, 1, `${how}: track 2 is selected`);
      assert.ok(await fp.evaluate((l) => !!ripple.song.tracks()[l].instrument, lane), `${how}: track 2 plays an instrument`);
      await fp.keyboard.press('Home');
      await fp.keyboard.press('Control+Shift+M');
      await fp.waitForTimeout(200);
      await fp.keyboard.press('Escape');
      await fp.evaluate(() => {
        const c = ripple.song.midiClips().find((x) => x.notes.length === 0);
        return ripple.testEdit('Notes', (w) => ripple.L.updateMidi(w, c.id, { notes: [48, 52, 55, 60].map((p, i) => ({ p, t: i * 0.45, d: 0.4, v: 110 })) }));
      });
      const peak = await trackPeak(fp, lane, 0);
      assert.ok(peak > 0.02, `${how}: the new instrument track sounds (track peak ${peak.toFixed(3)})`);
      await fctx.close();
    }

    // MIDI editing: quantise (one undo step), transpose with the arrows, velocity from the field
    // and the velocity lane, scale mode; all checked in the song.
    const raw = () => page.evaluate(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id));
    await page.evaluate(async () => {
      const L = await import('../../core/lite.js');
      await ripple.testEdit('Test notes', (w) => L.updateMidi(w, ripple.roll.id, { notes: [{ p: 60, t: 0.1, d: 0.5, v: 100 }, { p: 64, t: 1.05, d: 0.5, v: 90 }, { p: 67, t: 2.2, d: 0.5, v: 80 }] }));
    });
    await page.mouse.click(rb.x + rb.width - 20, rb.y + 30); // empty space: focus, nothing selected
    await page.keyboard.press('Control+u');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes[0].t === 0);
    assert.deepEqual((await raw()).notes.map((n) => [n.t, n.d]), [[0, 0.5], [1, 0.5], [2.25, 0.5]], 'quantised to 1/16, lengths kept');
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes[0].t === 0.1);
    await page.keyboard.press('Control+Shift+Z');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes[0].t === 0);
    await page.keyboard.press('Control+Shift+U');
    assert.ok(await page.isVisible('#roll .roll-pop'), 'quantise settings open');
    await page.keyboard.press('Escape');
    assert.ok(await page.isHidden('#roll .roll-pop'), 'Esc closes them, not the roll');
    assert.ok(await page.evaluate(() => document.body.classList.contains('roll-open')));
    await page.keyboard.press('Control+a');
    await page.keyboard.press('ArrowUp');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes[0].p === 61);
    await page.keyboard.press('Shift+ArrowDown');
    await page.keyboard.press('ArrowRight');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes[0].t === 0.25);
    assert.deepEqual((await raw()).notes.map((n) => [n.p, n.t]), [[49, 0.25], [53, 1.25], [56, 2.5]], 'up a semitone, down an octave, a grid step later');
    await page.keyboard.press('Alt+v');
    await page.keyboard.type('64');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes.every((n) => n.v === 64));
    // Drag the first note's bar in the velocity lane up to the top: only that note changes.
    const lane = await page.evaluate(() => {
      const r = document.querySelector('#roll canvas').getBoundingClientRect();
      const c = ripple.song.room.midi.find((x) => x.id === ripple.roll.id);
      const beats = c.len / (60 / ripple.song.tempo().bpm);
      return { x: r.left + 52 + (c.notes[0].t - c.offset) * ((r.width - 60) / beats) + 1, y: r.bottom - 20, top: r.bottom - 64 };
    });
    await page.mouse.click(rb.x + rb.width - 20, rb.y + 30); // deselect: one bar, set outright
    await page.mouse.move(lane.x, lane.y);
    await page.mouse.down();
    await page.mouse.move(lane.x, lane.top, { steps: 5 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes[0].v === 127);
    assert.deepEqual((await raw()).notes.map((n) => n.v), [127, 64, 64], 'the velocity lane sets one bar');
    // A cancelled pointer (a pen or touch taken over) mid-drag: nothing is committed, the notes
    // go back to the song's, and the roll keeps following the song.
    const undos = () => page.evaluate(() => [ripple.song.undos.length, ripple.song.undos.at(-1)?.label]);
    const undoBefore = await undos();
    let at1 = null;
    for (let i = 0; i < 60 && !(at1 = await page.evaluate(() => ripple.roll.noteAt(1))); i++) {
      const dir = await page.evaluate(() => (ripple.roll.notes()[1].p < 60 ? 1 : -1)); // rows run high to low
      await page.mouse.move(rb.x + rb.width / 2, rb.y + rb.height / 2);
      await page.mouse.wheel(0, dir * 100);
      await page.waitForTimeout(20);
    }
    assert.ok(at1, 'the second note scrolled into view');
    const y1 = at1.y;
    await page.mouse.move(at1.x, y1);
    await page.mouse.down();
    await page.mouse.move(at1.x + 3 * at1.ppb, y1 + 40, { steps: 4 });
    assert.notDeepEqual(await page.evaluate(() => ripple.roll.notes()[1].t), 1.25, 'the drag moves the note on screen');
    await page.evaluate(({ x, y }) => document.querySelector('#roll canvas').dispatchEvent(new PointerEvent('pointercancel', { clientX: x, clientY: y, pointerId: 1, bubbles: true })), { x: at1.x + 3 * at1.ppb, y: y1 + 40 });
    await page.mouse.up();
    await page.waitForTimeout(50);
    assert.deepEqual((await raw()).notes.map((n) => [n.p, n.t]), [[49, 0.25], [53, 1.25], [56, 2.5]], 'a cancelled drag commits nothing');
    assert.deepEqual(await undos(), undoBefore, 'and adds no undo step');
    await page.evaluate(async () => {
      const L = await import('../../core/lite.js');
      await ripple.testEdit('Test velocity', (w) => L.updateMidi(w, ripple.roll.id, { notes: ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes.map((n, i) => (i === 2 ? { ...n, v: 30 } : n)) }));
    });
    await page.waitForTimeout(50);
    assert.equal(await page.evaluate(() => { ripple.roll.refresh(); return ripple.roll.notes?.()[2]?.v ?? null; }), 30, 'the roll follows the song after a cancel');
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes[2].v === 64);
    await page.keyboard.press('Alt+k');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).scale?.on === true);
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.room.midi.find((c) => c.id === ripple.roll.id).scale?.on);

    // A pitch-bend lane under the velocity lane: drawn in Draw mode across the top half (bent
    // up), saved with the clip and handed to the engine as steps.
    await page.selectOption('#roll .roll-lane', 'bend');
    const lb = await page.evaluate(() => ripple.roll.laneBox());
    assert.ok(lb && lb.bottom > lb.top, 'the lane shows');
    await page.keyboard.press('b');
    const ly = lb.top + (lb.bottom - lb.top) * 0.1;
    await page.mouse.move(lb.left + 4, ly);
    await page.mouse.down();
    await page.mouse.move(lb.left + lb.ppb * 2 - 4, ly, { steps: 6 });
    await page.mouse.up();
    await page.keyboard.press('b');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).cc?.bend?.length >= 2);
    const bend = await raw().then((c) => c.cc.bend);
    assert.ok(bend.length === 2 && bend[0][0] === 0 && bend[1][0] === 2 && bend.every(([, v]) => v > 5000), `drawn high: ${JSON.stringify(bend)}`);
    const steps = await page.evaluate(() => ripple.song.midiClips().find((c) => c.id === ripple.roll.id).controls);
    assert.ok(steps.length >= 1 && steps.every((x) => x[1] === 1 && x[3] > 0.6), 'the engine gets bend steps');
    assert.match(await page.textContent('#roll .roll-lane'), /Pitch Bend •/);
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.room.midi.find((c) => c.id === ripple.roll.id).cc);
    await page.keyboard.press('Control+y');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).cc?.bend);
    // Step sequencer (Live 13): Alt+S shows the clip as steps. Its notes convert (nothing
    // changes); a drum pattern's steps click and paint into ordinary notes, one undo step each;
    // repeats from the parameter lane, a lane's own length (polymeter); To notes keeps them.
    const rollNotes = () => page.evaluate(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes);
    const notesBefore = await rollNotes();
    await page.keyboard.press('Alt+s');
    await page.waitForSelector('#roll .seq-view:not([hidden]) .seq-convert');
    await page.click('#roll .seq-convert');
    await page.waitForFunction(() => !!ripple.song.room.midi.find((c) => c.id === ripple.roll.id).seq);
    assert.deepEqual(await rollNotes(), notesBefore, 'converting to steps changes no note');
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Notes to steps');
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.room.midi.find((c) => c.id === ripple.roll.id).seq);
    await page.evaluate(() => ripple.testEdit('Test steps', (w) => ripple.L.updateMidi(w, ripple.roll.id, { notes: [], seq: ripple.L.newSeq('drum') })));
    await page.waitForSelector('#roll .seq-step[data-lane="0"][data-step="0"]');
    assert.ok(await page.evaluate(() => ripple.roll.steps()?.mode === 'drum'), 'the roll shows the steps');
    await page.click('#roll .seq-step[data-lane="0"][data-step="0"]');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).notes.length > 0);
    const kicks = (await rollNotes()).filter((n) => n.p === 36).map((n) => n.t);
    assert.deepEqual(kicks.slice(0, 1), [0], 'a kick on step 1');
    const undos1 = await page.evaluate(() => ripple.song.undos.length);
    const c4 = await page.locator('#roll .seq-step[data-lane="1"][data-step="4"]').boundingBox();
    const c6 = await page.locator('#roll .seq-step[data-lane="1"][data-step="6"]').boundingBox();
    await page.mouse.move(c4.x + c4.width / 2, c4.y + c4.height / 2);
    await page.mouse.down();
    await page.mouse.move(c6.x + c6.width / 2, c6.y + c6.height / 2, { steps: 6 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).seq.lanes[1].hits.length === 3);
    assert.equal(await page.evaluate(() => ripple.song.undos.length), undos1 + 1, 'a painted run is one undo step');
    assert.deepEqual((await rollNotes()).filter((n) => n.p === 38 && n.t < 2).map((n) => n.t), [1, 1.25, 1.5], 'snares painted as notes');
    // Repeats (ratchets): lane 2 is shown in the parameter lane; drag step 5's bar to the top.
    await page.selectOption('#roll .seq-param', 'r');
    const bar5 = await page.locator('#roll .seq-pbar[data-step="4"]').boundingBox();
    await page.mouse.move(bar5.x + bar5.width / 2, bar5.y + bar5.height - 2);
    await page.mouse.down();
    await page.mouse.move(bar5.x + bar5.width / 2, bar5.y - 20, { steps: 4 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).seq.lanes[1].hits.find((h) => h.s === 4)?.r === 8);
    assert.equal((await rollNotes()).filter((n) => n.p === 38 && n.t >= 1 && n.t < 1.25).length, 8, 'eight repeats in the step');
    // The kick lane three steps long: it drifts against the bar.
    await page.fill('#roll .seq-row[data-lane="0"] .seq-len', '3');
    await page.press('#roll .seq-row[data-lane="0"] .seq-len', 'Enter');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).seq.lanes[0].steps === 3);
    assert.deepEqual((await rollNotes()).filter((n) => n.p === 36).map((n) => n.t).slice(0, 4), [0, 0.75, 1.5, 2.25], 'polymeter');
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id).seq.lanes[0].steps === 16);
    // The Session plays it as any clip: the engine has the notes.
    assert.ok(await page.evaluate(() => ripple.song.midiClips().find((c) => c.id === ripple.roll.id).notes.length >= 9));
    const kept = await rollNotes();
    await page.click('#roll .seq-bar button:has-text("To notes")');
    await page.waitForFunction(() => !ripple.song.room.midi.find((c) => c.id === ripple.roll.id).seq);
    assert.deepEqual(await rollNotes(), kept, 'To notes keeps every note');
    await page.waitForSelector('#roll .seq-convert');
    await page.keyboard.press('Alt+s');
    await page.waitForSelector('#roll .seq-view', { state: 'hidden' });
    await page.mouse.click(rb.x + rb.width - 20, rb.y + 30);
    await page.keyboard.press('Escape');
    assert.ok(await page.evaluate(() => !document.body.classList.contains('roll-open')), 'Esc closes the roll');

    // Multi-clip editing (Live 11): two MIDI clips selected open together on the song's beats;
    // Ctrl+A and an arrow move the notes of both, each staying in its own clip, as one undo step.
    {
      const two = await page.evaluate(async () => {
        const L = ripple.L;
        const first = ripple.song.midiClips().find((c) => c.lane === 4);
        const made = await ripple.testEdit('Second clip', (w, r) => L.addMidiClip(w, r, { lane: 4, at: first.at + first.len + 2, len: 2, name: 'Second', notes: [{ p: 48, t: 0.5, d: 0.5, v: 90 }, { p: 52, t: 1, d: 0.5, v: 90 }] }));
        ripple.ui.sel = new Set([first.id, made.id]);
        ripple.commands.run('piano-roll');
        return { a: first.id, b: made.id };
      });
      await page.waitForFunction(() => document.body.classList.contains('roll-open') && ripple.roll.clips?.length === 2);
      const shown = await page.evaluate(() => ripple.roll.notes());
      assert.ok(shown.some((n) => n.clip === two.a) && shown.filter((n) => n.clip === two.b).length === 2, 'both clips\' notes shown');
      const before = await page.evaluate((ids) => ids.map((id) => ripple.song.room.midi.find((c) => c.id === id).notes.map((n) => [n.p, n.t])), [two.a, two.b]);
      const undos = await page.evaluate(() => ripple.song.undos.length);
      await page.mouse.click(rb.x + rb.width - 20, rb.y + 30);
      await page.keyboard.press('Control+a');
      await page.keyboard.press('ArrowUp');
      await page.waitForFunction((b) => ripple.song.room.midi.find((c) => c.id === b).notes[0].p === 49, two.b);
      const after = await page.evaluate((ids) => ids.map((id) => ripple.song.room.midi.find((c) => c.id === id).notes.map((n) => [n.p, n.t])), [two.a, two.b]);
      assert.deepEqual(after, before.map((list) => list.map(([p, t]) => [p + 1, t])), 'notes of both clips moved up, each in its own clip at its own beats');
      assert.equal(await page.evaluate(() => ripple.song.undos.length), undos + 1, 'one undo step');
      // A transformation over both: Velocity Shaper's crescendo runs across the two clips' notes.
      await page.evaluate(() => ripple.roll.run('velshape-rise'));
      await page.waitForFunction((ids) => { const v = ids.flatMap((id) => ripple.song.room.midi.find((c) => c.id === id).notes.map((n) => n.v)); return v[0] === 40 && v[v.length - 1] === 127; }, [two.a, two.b]);
      await page.keyboard.press('Control+z');
      await page.keyboard.press('Control+z');
      await page.waitForFunction((b) => ripple.song.room.midi.find((c) => c.id === b).notes[0].p === 48, two.b);
      await page.keyboard.press('Escape');
      await page.evaluate((b) => ripple.testEdit('Drop second', (w) => ripple.L.removeClip(w, b)), two.b);
    }
    await page.keyboard.press('Home');
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.status.peaks[4] > 0.01, null, { timeout: 5000 });
    await page.keyboard.press('Space');

    // MIDI map mode (Ctrl+Alt+K): controls light up; click track 1's volume, move CC 7 on the
    // (stub) controller: mapped. Out of map mode CC 7 moves the volume, gliding, one undo step.
    await page.keyboard.press('Control+Alt+k');
    assert.ok(await page.evaluate(() => document.body.classList.contains('midi-map')), 'map mode');
    assert.ok(await page.isVisible('#midimap'), 'the mapping table shows');
    const mapGain0 = await page.evaluate(() => ripple.song.tracks()[0].gain);
    await page.click('.head >> nth=0 >> .vol');
    assert.equal(await page.evaluate(() => ripple.midimap.selected), 'track:0:gain');
    assert.equal(await page.evaluate(() => ripple.song.tracks()[0].gain), mapGain0, 'a click in map mode picks, it doesn\'t change');
    await page.waitForFunction(() => typeof window.__midiIn === 'function' && ripple.midi.state.devices > 0, null, { timeout: 5000 });
    await page.evaluate(() => window.__midiIn([0xb0, 7, 64]));
    await page.waitForFunction(() => ripple.song.room.midiMap?.length === 1);
    assert.deepEqual(await page.evaluate(() => ripple.song.room.midiMap[0]), { type: 'cc', channel: 0, number: 7, target: 'track:0:gain', min: 0, max: 1, device: 'Test controller' });
    assert.match(await page.textContent('#midimap'), /CC 7 · Ch 1.*Track 1: Volume/);
    assert.equal(await page.getAttribute('.head >> nth=0 >> .vol', 'data-mapped'), 'CC 7 · Ch 1');
    await page.keyboard.press('Escape');
    assert.ok(await page.evaluate(() => !document.body.classList.contains('midi-map')), 'Esc leaves map mode');
    await page.evaluate(() => window.__midiIn([0xb0, 7, 0]));
    await page.waitForFunction(() => ripple.song.tracks()[0].gain === 0, null, { timeout: 3000 });
    await page.evaluate(() => window.__midiIn([0xb0, 7, 127]));
    await page.waitForFunction(() => Math.abs(ripple.song.tracks()[0].gain - 10 ** (6 / 20)) < 1e-3, null, { timeout: 3000 });
    assert.equal(await page.textContent('.head >> nth=0 >> .vol'), '+6.0 dB', 'the knob follows');
    // Another channel's CC 7 isn't it; a CC nobody mapped plays on (to armed tracks).
    await page.evaluate(() => window.__midiIn([0xb3, 7, 0]));
    await page.waitForTimeout(150);
    assert.ok(await page.evaluate(() => ripple.song.tracks()[0].gain > 1.9));
    await page.waitForFunction(() => ripple.song.undos.at(-1)?.label === 'MIDI: 1 Track 1: Volume', null, { timeout: 3000 });
    await page.keyboard.press('Control+z');
    await page.waitForFunction((g) => Math.abs(ripple.song.tracks()[0].gain - g) < 1e-6, mapGain0, { timeout: 3000 });
    // Pick-up takeover: the knob was left at the top, the volume is back where it was. Turning
    // the knob down from the top doesn't jump the volume until it passes it, then it follows.
    await page.evaluate(() => ripple.testEdit('MIDI map mode', (w, r) => ripple.L.updateMapping(w, r, 0, { takeover: 'pickup' })));
    await page.evaluate(() => window.__midiIn([0xb0, 7, 120]));
    await page.waitForTimeout(200);
    assert.ok(await page.evaluate((g) => Math.abs(ripple.song.tracks()[0].gain - g) < 1e-6, mapGain0), 'pick-up: no jump');
    await page.evaluate(() => window.__midiIn([0xb0, 7, 40]));
    await page.waitForFunction((g) => ripple.song.tracks()[0].gain < g * 0.5, mapGain0, { timeout: 3000 });
    await page.waitForFunction(() => ripple.song.undos.at(-1)?.label?.startsWith('MIDI:'), null, { timeout: 3000 });
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await page.waitForFunction((g) => Math.abs(ripple.song.tracks()[0].gain - g) < 1e-6 && !ripple.song.room.midiMap[0].takeover, mapGain0, { timeout: 3000 });
    // Map mode learns pitch bend too.
    await page.keyboard.press('Control+Alt+k');
    await page.click('.head >> nth=2 >> .pan');
    await page.evaluate(() => window.__midiIn([0xe1, 0, 100]));
    await page.waitForFunction(() => ripple.song.room.midiMap?.some((m) => m.type === 'bend' && m.channel === 1 && m.target === 'track:2:pan'));
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => ripple.song.room.midiMap?.length === 1);
    await page.keyboard.press('Escape');
    // A key mapped to mute presses it.
    await page.keyboard.press('Control+Alt+k');
    await page.click('.head >> nth=1 >> .mute');
    await page.evaluate(() => { window.__midiIn([0x90, 36, 100]); window.__midiIn([0x80, 36, 0]); });
    await page.waitForFunction(() => ripple.song.room.midiMap?.length === 2);
    await barClick(page, '#midimap-btn');
    const muted = await page.evaluate(() => ripple.song.tracks()[1].mute);
    await page.evaluate(() => window.__midiIn([0x90, 36, 100]));
    await page.waitForFunction((m) => ripple.song.tracks()[1].mute === !m, muted);
    await page.evaluate(() => window.__midiIn([0x80, 36, 0]));
    await page.keyboard.press('Control+z');
    // Delete in map mode takes the picked control's mappings away.
    await page.keyboard.press('Control+Alt+k');
    await page.click('.head >> nth=1 >> .mute');
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => ripple.song.room.midiMap?.length === 1);
    await page.keyboard.press('Escape');

    // Drum Rack: track 6 picks it, a generated WAV dropped on its first pad loads, a click on
    // the pad plays it (the track's meter moves, the pad lights), and undo takes it back.
    await page.click('.head >> nth=5 >> .name');
    await page.waitForFunction(() => ripple.ui.lane === 5);
    await page.click('#devices .inst-choice[data-kind="drums"]');
    await page.waitForSelector('#devices .device.drum-rack .pad[data-note="36"]', { timeout: 5000 });
    assert.deepEqual(await page.evaluate(() => [ripple.song.tracks()[5].instrumentKind, !!ripple.song.tracks()[5].instrument]), ['drums', true]);
    await page.evaluate(() => {
      // A 0.3 s decaying 110 Hz tone as a 16-bit WAV.
      const n = 14400, buf = new ArrayBuffer(44 + 2 * n), v = new DataView(buf);
      const str = (o, t) => [...t].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
      str(0, 'RIFF'); v.setUint32(4, 36 + 2 * n, true); str(8, 'WAVEfmt '); v.setUint32(16, 16, true);
      v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, 48000, true); v.setUint32(28, 96000, true);
      v.setUint16(32, 2, true); v.setUint16(34, 16, true); str(36, 'data'); v.setUint32(40, 2 * n, true);
      for (let i = 0; i < n; i++) v.setInt16(44 + 2 * i, Math.round(Math.sin(i * 2 * Math.PI * 110 / 48000) * Math.exp(-i / 4000) * 30000), true);
      const dt = new DataTransfer();
      dt.items.add(new File([buf], 'Kick.wav', { type: 'audio/wav' }));
      document.querySelector('#devices .pad[data-note="36"]').dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }));
    });
    // The pad's chain plays its Drum Sampler on the chain's engine lane (racks::chain_lane).
    await page.waitForFunction(() => ripple.song.tracks()[5].drums.pads[0].media && ripple.engine.sampled?.get(`pad${ripple.L.CHAIN_LANE + 5 * 128}:0`)?.sample >= 0, null, { timeout: 10000 });
    assert.equal(await page.evaluate(() => ripple.song.tracks()[5].drums.pads[0].name), 'Kick');
    await page.waitForSelector('#devices .pad[data-note="36"].full');
    await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; });
    const pad = await page.locator('#devices .pad[data-note="36"]').boundingBox();
    await page.mouse.move(pad.x + pad.width / 2, pad.y + pad.height / 2);
    await page.mouse.down();
    await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.05, null, { timeout: 5000 });
    // The pad lit (it may have flashed and been redrawn already on a slow machine).
    await page.waitForFunction(() => ripple.padsLit?.lane === 5 && ripple.padsLit.bits & 1, null, { timeout: 5000 });
    await page.mouse.up();
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-drums.png') });
    // The Sampler on the same track: an arrangement clip dragged onto it loads its recording;
    // the clip stays where it was.
    await page.click('#devices .inst-choice[data-kind="sampler"]');
    await page.waitForSelector('#devices .device.sampler canvas.wave-view', { timeout: 5000 });
    const kick = await page.evaluate(() => { const c = ripple.song.clips().find((x) => x.name === 'Kick'); const r = document.getElementById('ink').getBoundingClientRect(); return { media: c.media, at: c.at, lane: c.lane, x: r.left + ripple.view.x(c.at) + 30, y: r.top + ripple.view.y(c.lane) + 40 }; });
    const wave = await page.locator('#devices .device.sampler canvas.wave-view').boundingBox();
    await page.mouse.move(kick.x, kick.y);
    await page.mouse.down();
    await page.mouse.move(wave.x + wave.width / 2, wave.y + wave.height / 2, { steps: 10 });
    await page.mouse.up();
    await page.waitForFunction((m) => ripple.song.tracks()[5].sampler.media === m && ripple.engine.sampled?.get('sampler5')?.sample >= 0, kick.media, { timeout: 5000 });
    assert.deepEqual(await page.evaluate(() => { const c = ripple.song.clips().find((x) => x.name === 'Kick'); return [c.at, c.lane]; }), [kick.at, kick.lane], 'the clip stayed');
    await page.click('#devices .smp-flags [data-flag="loop"]');
    await page.waitForFunction(() => ripple.song.tracks()[5].sampler.loop);
    await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; });
    // The picker's rows grew with the instruments (M22): the panel may have scrolled to the
    // Sampler's button, so bring the card's play button into view first.
    await page.locator('#devices .smp-play').scrollIntoViewIfNeeded();
    const play = await page.locator('#devices .smp-play').boundingBox();
    await page.mouse.move(play.x + 5, play.y + 5);
    await page.mouse.down();
    await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
    await page.mouse.up();
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-sampler.png') });
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].sampler.loop);
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].sampler.media);
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => ripple.song.tracks()[5].instrumentKind === 'drums');
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].drums.pads[0].media);
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);

    // Wavetable: track 6 picks it; held notes sound; dragging the table's picture moves the
    // position (the engine gets it); another table and a Ladder filter; undo walks it back.
    await page.click('#devices .inst-choice[data-kind="wavetable"]');
    await page.waitForSelector('#devices .device.wavetable canvas.wt-table[data-osc="0"]', { timeout: 5000 });
    assert.equal(await page.evaluate(() => ripple.song.tracks()[5].instrumentKind), 'wavetable');
    await page.waitForFunction(() => ripple.engine.wavetables?.get(5)?.floats, null, { timeout: 5000 });
    await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0.9); });
    await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
    const table = await page.locator('#devices canvas.wt-table[data-osc="0"]').boundingBox();
    await page.mouse.move(table.x + table.width / 2, table.y + table.height / 2);
    await page.mouse.down();
    await page.mouse.move(table.x + table.width / 2, table.y + table.height / 2 - 60, { steps: 6 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[5].wavetable.osc[0].position > 0.3);
    await page.waitForFunction(() => JSON.parse(ripple.engine.wavetables.get(5).floats)[1] > 0.3, null, { timeout: 5000 });
    await page.click('#devices .device.wavetable [data-table="0"]');
    await page.waitForFunction(() => ripple.song.tracks()[5].wavetable.osc[0].table === 'pwm');
    await page.click('#devices .device.wavetable [data-choice="filter.0.type"]');
    await page.waitForFunction(() => ripple.song.tracks()[5].wavetable.filter[0].type === 'highpass');
    await page.selectOption('#devices .device.wavetable select[data-mod="mods.0.source"]', 'lfo1');
    await page.selectOption('#devices .device.wavetable select[data-mod="mods.0.dest"]', 'posA');
    await page.waitForFunction(() => ripple.song.tracks()[5].wavetable.mods[0].dest === 'posA');
    await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; });
    await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.01, null, { timeout: 5000 });
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-wavetable.png') });
    await page.evaluate(() => { for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0); });
    for (let i = 0; i < 6; i++) await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);

    // Drift and FM: track 6 picks each; held notes sound; a knob drag and a choice reach the
    // engine; undo takes it back to an audio track.
    for (const kind of ['drift', 'fm']) {
      await page.click(`#devices .inst-choice[data-kind="${kind}"]`);
      await page.waitForSelector(`#devices .device.${kind}`, { timeout: 5000 });
      assert.equal(await page.evaluate(() => ripple.song.tracks()[5].instrumentKind), kind);
      await page.waitForFunction(() => ripple.engine.synth2s?.get(5), null, { timeout: 5000 });
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0.9); });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
      const path = kind === 'drift' ? 'osc1' : 'filter';
      await page.click(`#devices .device.${kind} [data-choice="${path}"]`);
      await page.waitForFunction(([k, p]) => ripple.song.tracks()[5][k][p] !== (k === 'drift' ? 'saw' : 'off'), [kind, path]);
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${kind}.png`) });
      await page.evaluate(() => { for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0); });
      for (let i = 0; i < 2; i++) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
    }
    assert.deepEqual(errors, [], 'no errors from Drift and FM');

    // Round four's instruments, Analog and Electric (and Tension): picked, held notes sound, a choice reaches
    // the engine; undo takes the track back to audio. And the Sampler's Simpler modes.
    for (const kind of ['analog', 'electric', 'tension', 'collision', 'meld', 'poli', 'bass']) {
      await page.click(`#devices .inst-choice[data-kind="${kind}"]`);
      await page.waitForSelector(`#devices .device.${kind} canvas.fx-scope`, { timeout: 5000 });
      assert.equal(await page.evaluate(() => ripple.song.tracks()[5].instrumentKind), kind);
      await page.waitForFunction((k) => ripple.engine.synth3s?.get(5)?.startsWith(`${k}:`), kind, { timeout: 5000 });
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0.9); });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
      // Its knobs are its device's parameters (M20 referee bug 2): right-click automates one.
      const volume = await page.evaluate((k) => document.querySelector(`#devices .device.${k} .knob[data-field="gain"]`)?.dataset.map || '', kind);
      assert.ok(new RegExp(`^track:5:dev:${kind}.*:gain$`).test(volume), `${kind} volume is automatable (${volume})`);
      let undos = 1;
      if (kind === 'analog') {
        await page.click('#devices .device.analog [data-choice="routing"]');
        await page.waitForFunction(() => ripple.song.tracks()[5].analog.routing === 'parallel');
        await page.click('#devices .device.analog [data-flag="filter2"]');
        await page.waitForFunction(() => ripple.song.tracks()[5].analog.filter2 && ripple.engine.synth3s.get(5).split(',')[27] === '1', null, { timeout: 5000 });
        undos = 3;
      }
      if (kind === 'collision') {
        // Collision (M21): the coupling steps from parallel to series and reaches the engine.
        await page.click('#devices .device.collision [data-choice="structure"]');
        await page.waitForFunction(() => ripple.song.tracks()[5].collision.structure === 'series' && ripple.engine.synth3s.get(5).split(',')[18] === '1', null, { timeout: 5000 });
        await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 60, 0.9); });
        await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
        undos = 2;
      }
      if (kind === 'meld') {
        // Meld (M21): oscillator 1's engine picked from its menu (FM), reaches the engine, and its
        // macro knobs take the FM engine's names.
        await page.selectOption('#devices .device.meld [data-select="a.engine"]', '1');
        await page.waitForFunction(() => ripple.song.tracks()[5].meld.a.engine === 'fm' && ripple.engine.synth3s.get(5).startsWith('meld:1,'), null, { timeout: 5000 });
        await page.waitForFunction(() => /Ratio/.test(document.querySelector('#devices .device.meld .knob[data-field="a.macro1"]')?.closest('.param, label, .knob-wrap')?.textContent || document.querySelector('#devices .device.meld')?.textContent || ''), null, { timeout: 5000 });
        await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 60, 0.9); });
        await page.waitForFunction(() => ripple.song.tracks()[5].meld.a.engine === 'fm' && ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
        // M22: one of the seventeen (the string), the scale switched on, and a matrix slot
        // given the LFO: each reaches the engine (its numbers 0, 24 and 35) and still sounds.
        assert.equal(await page.evaluate(() => document.querySelectorAll('#devices .device.meld [data-select="b.engine"] option').length), 17);
        await page.selectOption('#devices .device.meld [data-select="b.engine"]', '10');
        await page.waitForFunction(() => ripple.song.tracks()[5].meld.b.engine === 'string' && ripple.engine.synth3s.get(5).split(',')[6] === '10', null, { timeout: 5000 });
        await page.click('#devices .device.meld [data-flag="scale.on"]');
        await page.waitForFunction(() => ripple.song.tracks()[5].meld.scale.on && ripple.engine.synth3s.get(5).split(',')[24] === '1', null, { timeout: 5000 });
        await page.selectOption('#devices .device.meld [data-select="mods.2.source"]', '7');
        await page.waitForFunction(() => ripple.song.tracks()[5].meld.mods[2].source === 'lfo' && ripple.engine.synth3s.get(5).split(',')[35] === '7', null, { timeout: 5000 });
        const modAmount = await page.evaluate(() => document.querySelector('#devices .device.meld .knob[data-field="mods.2.amount"]')?.dataset.map || '');
        assert.ok(/^track:5:dev:meld.*:mods\.2\.amount$/.test(modAmount), `a Meld matrix amount is automatable (${modAmount})`);
        await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 60, 0.9); });
        await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
        undos = 5;
      }
      if (kind === 'poli') {
        // Poli (M22): the chorus steps from I to II and reaches the engine (its number 22).
        await page.click('#devices .device.poli [data-choice="chorus"]');
        await page.waitForFunction(() => ripple.song.tracks()[5].poli.chorus === 'II' && ripple.engine.synth3s.get(5).split(',')[22] === '2', null, { timeout: 5000 });
        await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 60, 0.9); });
        await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
        undos = 2;
      }
      if (kind === 'bass') {
        // Bass (M22): legato switched off reaches the engine (its number 14); one note at a time.
        await page.click('#devices .device.bass [data-flag="legato"]');
        await page.waitForFunction(() => ripple.song.tracks()[5].bass.legato === false && ripple.engine.synth3s.get(5).split(',')[14] === '0', null, { timeout: 5000 });
        await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 36, 0.9); });
        await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
        await page.evaluate(() => ripple.engine.audition(5, 36, 0));
        undos = 2;
      }
      if (kind === 'tension') {
        // Tension (a physical-model string): the exciter steps from the bow to the hammer.
        await page.click('#devices .device.tension [data-choice="exciter"]');
        await page.waitForFunction(() => ripple.song.tracks()[5].tension.exciter === 'hammer' && ripple.engine.synth3s.get(5).startsWith('tension:1,'), null, { timeout: 5000 });
        undos = 2;
      }
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${kind}.png`) });
      await page.evaluate(() => { for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0); });
      for (let i = 0; i < undos; i++) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
    }
    // CV Instrument and CV Triggers (M23): picked, their cards say they play in the desktop app
    // (silent here, Calibrate off); an output picked reaches the engine's numbers.
    for (const [kind, cls, field, at] of [['cvInstrument', 'cv-instrument', 'pitchOut', 0], ['cvTriggers', 'cv-triggers', 'out0', 8]]) {
      await page.click(`#devices .inst-choice[data-kind="${kind}"]`);
      await page.waitForSelector(`#devices .device.${cls} [data-cv-channel="${field}"]`, { timeout: 5000 });
      assert.equal(await page.locator(`#devices .device.${cls} [data-cv-note]`).count(), 1, `${kind}: needs the desktop app`);
      if (kind === 'cvInstrument') assert.ok(await page.isDisabled('#devices .device.cv-instrument [data-cv-calibrate]'), 'no calibration in the browser');
      await page.selectOption(`#devices .device.${cls} [data-cv-channel="${field}"]`, '3');
      await page.waitForFunction(([k, f, i]) => ripple.song.tracks()[5][k]?.[f] === 3 && ripple.engine.synth3s?.get(5)?.startsWith(`${k}:`) && ripple.engine.synth3s.get(5).slice(k.length + 1).split(',')[i] === '3', [kind, field, at], { timeout: 5000 });
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${kind}.png`) });
      for (let i = 0; i < 2; i++) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
    }
    // The Granulator: picked, a sample loaded from its card (kept in the song as 48 kHz float
    // WAV, sent to the engine as the instrument's sample), held notes sound as grains, a setting
    // and Freeze reach the engine, a factory preset keeps the sample; undo goes back to audio.
    {
      await page.click('#devices .inst-choice[data-kind="granulator"]');
      await page.waitForSelector('#devices .device.granulator canvas.fx-scope', { timeout: 5000 });
      assert.equal(await page.evaluate(() => ripple.song.tracks()[5].instrumentKind), 'granulator');
      await page.waitForFunction(() => ripple.engine.synth3s?.get(5)?.startsWith('granulator:'), null, { timeout: 5000 });
      const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#devices .device.granulator [data-granular-load]')]);
      const n = 44100, buf = Buffer.alloc(44 + 2 * n);
      buf.write('RIFF', 0); buf.writeUInt32LE(36 + 2 * n, 4); buf.write('WAVEfmt ', 8); buf.writeUInt32LE(16, 16); buf.writeUInt16LE(1, 20); buf.writeUInt16LE(1, 22);
      buf.writeUInt32LE(44100, 24); buf.writeUInt32LE(88200, 28); buf.writeUInt16LE(2, 32); buf.writeUInt16LE(16, 34); buf.write('data', 36); buf.writeUInt32LE(2 * n, 40);
      for (let i = 0; i < n; i++) buf.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 220) / 44100) * 20000), 44 + 2 * i);
      await chooser.setFiles({ name: 'Choir.wav', mimeType: 'audio/wav', buffer: buf });
      await page.waitForFunction(() => ripple.song.tracks()[5].granulator.media, null, { timeout: 10000 });
      await page.waitForFunction(() => /^10:\d+$/.test(ripple.engine.instSamples?.get(5) || '') && !ripple.engine.instSamples.get(5).endsWith(':-1'), null, { timeout: 10000 });
      const got = await page.evaluate(() => {
        const g = ripple.song.tracks()[5].granulator;
        const bytes = Uint8Array.from(atob(ripple.song.files[g.media].data.slice(0, 64)), (c) => c.charCodeAt(0));
        const v = new DataView(bytes.buffer);
        return { name: g.name, rate: v.getUint32(24, true), format: v.getUint16(20, true), bits: v.getUint16(34, true), shown: document.querySelector('#devices .device.granulator [data-granular-sample]').textContent };
      });
      assert.deepEqual(got, { name: 'Choir', rate: 48000, format: 3, bits: 32, shown: 'Choir' }, 'kept as 48 kHz float, named on the card');
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0.9); });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
      const gVolume = await page.evaluate(() => document.querySelector('#devices .device.granulator .knob[data-field="gain"]')?.dataset.map || '');
      assert.ok(/^track:5:dev:granulator.*:gain$/.test(gVolume), `the Granulator's volume is automatable (${gVolume})`);
      await page.click('#devices .device.granulator [data-flag="freeze"]');
      await page.waitForFunction(() => ripple.song.tracks()[5].granulator.freeze && ripple.engine.synth3s.get(5).split(',')[9] === '1', null, { timeout: 5000 });
      await page.click('#devices .device.granulator [data-choice="mode"]');
      await page.waitForFunction(() => ripple.song.tracks()[5].granulator.mode === 'cloud' && ripple.engine.synth3s.get(5).startsWith('granulator:1,'), null, { timeout: 5000 });
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-granulator.png') });
      await page.evaluate(() => { for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0); });
      for (let i = 0; i < 4; i++) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
      assert.deepEqual(errors, [], 'no errors from the Granulator');
    }
    // Looplet (M21): picked, a sample loaded from its card (48 kHz float WAV, sent as the
    // instrument's sample), held notes sound, a second head switched on and its mode stepped
    // reach the engine, its knobs are automatable; undo goes back to audio.
    {
      await page.click('#devices .inst-choice[data-kind="looplet"]');
      await page.waitForSelector('#devices .device.looplet canvas.fx-scope', { timeout: 5000 });
      assert.equal(await page.evaluate(() => ripple.song.tracks()[5].instrumentKind), 'looplet');
      await page.waitForFunction(() => ripple.engine.synth3s?.get(5)?.startsWith('looplet:'), null, { timeout: 5000 });
      const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.click('#devices .device.looplet [data-looplet-load]')]);
      const n = 44100, buf = Buffer.alloc(44 + 2 * n);
      buf.write('RIFF', 0); buf.writeUInt32LE(36 + 2 * n, 4); buf.write('WAVEfmt ', 8); buf.writeUInt32LE(16, 16); buf.writeUInt16LE(1, 20); buf.writeUInt16LE(1, 22);
      buf.writeUInt32LE(44100, 24); buf.writeUInt32LE(88200, 28); buf.writeUInt16LE(2, 32); buf.writeUInt16LE(16, 34); buf.write('data', 36); buf.writeUInt32LE(2 * n, 40);
      for (let i = 0; i < n; i++) buf.writeInt16LE(Math.round(Math.sin((i * 2 * Math.PI * 330) / 44100) * 20000), 44 + 2 * i);
      await chooser.setFiles({ name: 'Loop.wav', mimeType: 'audio/wav', buffer: buf });
      await page.waitForFunction(() => ripple.song.tracks()[5].looplet.media, null, { timeout: 10000 });
      await page.waitForFunction(() => /^9:\d+$/.test(ripple.engine.instSamples?.get(5) || '') && !ripple.engine.instSamples.get(5).endsWith(':-1'), null, { timeout: 10000 });
      assert.equal(await page.evaluate(() => document.querySelector('#devices .device.looplet [data-looplet-sample]').textContent), 'Loop');
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0.9); });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
      await page.click('#devices .device.looplet [data-flag="heads.1.on"]');
      await page.waitForFunction(() => ripple.song.tracks()[5].looplet.heads[1].on && ripple.engine.synth3s.get(5).split(',')[17] === '1', null, { timeout: 5000 });
      await page.click('#devices .device.looplet [data-choice="heads.0.mode"]');
      await page.waitForFunction(() => ripple.song.tracks()[5].looplet.heads[0].mode === 'grain' && ripple.engine.synth3s.get(5).split(',')[14] === '1', null, { timeout: 5000 });
      // M25: ping-pong and the tape motor reach the engine after the heads' numbers.
      await page.click('#devices .device.looplet [data-flag="heads.0.pingpong"]');
      await page.waitForFunction(() => ripple.song.tracks()[5].looplet.heads[0].pingpong && ripple.engine.synth3s.get(5).split(',')[47] === '1', null, { timeout: 5000 });
      const stopMap = await page.evaluate(() => document.querySelector('#devices .device.looplet .knob[data-field="stop"]')?.dataset.map || '');
      assert.ok(/^track:5:dev:looplet.*:stop$/.test(stopMap), `Looplet's tape stop is automatable (${stopMap})`);
      await page.evaluate(() => ripple.testEdit('Tape stop', (w, r) => ripple.L.setTrack(w, r, 5, { looplet: { ...ripple.song.tracks()[5].looplet, stop: 1500 } })));
      await page.waitForFunction(() => ripple.engine.synth3s.get(5).split(',')[45] === '1500', null, { timeout: 5000 });
      const lvol = await page.evaluate(() => document.querySelector('#devices .device.looplet .knob[data-field="heads.1.speed"]')?.dataset.map || '');
      assert.ok(/^track:5:dev:looplet.*:heads\.1\.speed$/.test(lvol), `Looplet's head 2 speed is automatable (${lvol})`);
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.005, null, { timeout: 5000 });
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-looplet.png') });
      await page.evaluate(() => { for (const p of [48, 55, 60]) ripple.engine.audition(5, p, 0); });
      for (let i = 0; i < 6; i++) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
      assert.deepEqual(errors, [], 'no errors from Looplet');
    }
    assert.deepEqual(errors, [], 'no errors from Analog and Electric');

    // The Drum Synth and the Mallet (core/drumsynth.js; engine kinds/drum_synth.rs, modal.rs):
    // picked, a hit sounds, a choice reaches the engine, a knob is automatable; automation of
    // the Drum Synth's volume (its parameters' holder) quiets an export; undo takes it back.
    const dsLoud = () => page.evaluate(async () => {
      const { render } = await import('./lite/render.js');
      const job = await ripple.song.renderJob(0, 2);
      for (const t of job.tracks) t.mute = t.lane !== 5;
      const out = render(ripple.engine.wasm, job);
      return Math.sqrt(out.left.reduce((a, v) => a + v * v, 0) / out.left.length);
    });
    for (const kind of ['drumSynth', 'mallet']) {
      const undo0 = await page.evaluate(() => ripple.song.undos.length);
      await page.click(`#devices .inst-choice[data-kind="${kind}"]`);
      await page.waitForSelector(`#devices .device.${kind} canvas.fx-scope`, { timeout: 5000 });
      assert.equal(await page.evaluate(() => ripple.song.tracks()[5].instrumentKind), kind);
      await page.waitForFunction((k) => ripple.engine.synth3s?.get(5)?.startsWith(`${k}:`), kind, { timeout: 5000 });
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 60, 0.9); });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
      await page.evaluate(() => ripple.engine.audition(5, 60, 0));
      const choice = kind === 'drumSynth' ? 'voice' : 'body';
      // The Drum Synth picks its sound type and model from menus (M25); the Mallet's body cycles.
      if (kind === 'drumSynth') await page.selectOption(`#devices .device.${kind} select[data-choice="voice"]`, 'snare');
      else await page.click(`#devices .device.${kind} [data-choice="${choice}"]`);
      await page.waitForFunction(([k, c]) => ripple.song.tracks()[5][k][c] === (c === 'voice' ? 'snare' : 'membrane') && ripple.engine.synth3s.get(5).startsWith(`${k}:${c === 'voice' ? 1 : 3},`), [kind, choice], { timeout: 5000 });
      // Its knobs are its device's parameters: right-click automates one, a controller maps it.
      const knob = await page.evaluate((k) => document.querySelector(`#devices .device.${k} .knob[data-field="decay"]`)?.dataset.map || '', kind);
      assert.ok(/^track:5:dev:.+:decay$/.test(knob), `${kind} decay is automatable (${knob})`);
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, `-${kind}.png`) });
      if (kind === 'drumSynth') {
        // M25: Live 13's nine sound types; FX's Laser model reaches the engine (voice 8,
        // model 3) and its knobs take the model's names; one undo step each.
        const voices = await page.$$eval('#devices .device.drumSynth select[data-choice="voice"] option', (os) => os.map((o) => o.textContent));
        assert.deepEqual(voices, ['Kick', 'Snare', 'Rimshot', 'Hi-Hat', 'Clap', 'Tom', 'Percussion', 'Cymbal', 'FX']);
        await page.selectOption('#devices .device.drumSynth select[data-choice="voice"]', 'fx');
        await page.waitForFunction(() => ripple.engine.synth3s.get(5).startsWith('drumSynth:8,0,'), null, { timeout: 5000 });
        await page.selectOption('#devices .device.drumSynth select[data-choice="model"]', '3');
        await page.waitForFunction(() => ripple.song.tracks()[5].drumSynth.model === 3 && ripple.engine.synth3s.get(5).startsWith('drumSynth:8,3,'), null, { timeout: 5000 });
        const names = await page.$$eval('#devices .device.drumSynth .param small', (xs) => xs.map((x) => x.textContent));
        assert.ok(['Sweep', 'Speed', 'Ring'].every((n) => names.includes(n)), `the Laser's knobs: ${names}`);
        await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 60, 0.9); });
        await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
        await page.evaluate(() => ripple.engine.audition(5, 60, 0));
        if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-drum-synth-fx.png') });
        await page.keyboard.press('Control+z');
        await page.keyboard.press('Control+z');
        await page.waitForFunction(() => ripple.song.tracks()[5].drumSynth.voice === 'snare' && ripple.engine.synth3s.get(5).startsWith('drumSynth:1,'), null, { timeout: 5000 });
        await page.evaluate(() => ripple.testEdit('Hits', (w, r) => ripple.L.addMidiClip(w, r, { lane: 5, at: 0, len: 2, notes: [0, 0.5, 1, 1.5].map((t) => ({ p: 60, t, d: 0.25, v: 110 })) })));
        const plain = await dsLoud();
        assert.ok(plain > 0.005, `the Drum Synth renders (${plain})`);
        await page.evaluate(async () => {
          const L = ripple.L;
          const d = L.topInstrument(ripple.song.tracks()[5].devices);
          await ripple.testEdit('Automate', (w, r) => L.setAutomation(w, r, 5, L.devKey(d.id, 'gain'), [[0, -60], [2, -60]]));
        });
        const quiet = await dsLoud();
        assert.ok(quiet < plain * 0.05, `automating its volume reaches the engine (${plain} -> ${quiet})`);
      }
      while ((await page.evaluate(() => ripple.song.undos.length)) > undo0) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
    }
    // The Drum Synth Kit: a Drum Rack whose pads each play a Drum Synth voice; a pad's hit
    // sounds on its chain's lane, and the selected pad shows its Drum Synth's card.
    {
      const undo0 = await page.evaluate(() => ripple.song.undos.length);
      await page.evaluate(async () => {
        const { FACTORY_DRUM_SYNTH_KIT, applyPreset } = await import('./lite/presets.js');
        await ripple.testEdit('Drum Synth Kit', (w, r) => applyPreset(w, r, 5, FACTORY_DRUM_SYNTH_KIT));
      });
      await page.waitForSelector('#devices .device.drum-rack .pad[data-note="36"]', { timeout: 5000 });
      const kickLane = await page.evaluate(() => ripple.L.chainLane(5, 0));
      await page.waitForFunction((l) => ripple.engine.synth3s?.get(l)?.startsWith('drumSynth:0,'), kickLane, { timeout: 5000 });
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 36, 0.9); });
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.02, null, { timeout: 5000 });
      await page.evaluate(() => ripple.engine.audition(5, 36, 0));
      await page.waitForSelector('#devices .device.drumSynth', { timeout: 5000 });
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-drum-synth-kit.png') });
      while ((await page.evaluate(() => ripple.song.undos.length)) > undo0) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
    }
    assert.deepEqual(errors, [], 'no errors from the Drum Synth and the Mallet');

    await page.click('#devices .inst-choice[data-kind="sampler"]');
    await page.waitForSelector('#devices .device.sampler [data-simpler-mode="slice"]', { timeout: 5000 });
    await page.click('#devices .device.sampler [data-simpler-mode="slice"]');
    await page.waitForFunction(() => ripple.song.tracks()[5].sampler.mode === 'slice' && ripple.engine.synth3s?.get(5)?.startsWith('simpler:2,'), null, { timeout: 5000 });
    await page.waitForSelector('#devices .device.sampler [data-flag="slicePoly"]');
    await page.click('#devices .device.sampler [data-flag="warp"]');
    await page.waitForFunction(() => ripple.song.tracks()[5].sampler.warp === true);
    await page.click('#devices .device.sampler [data-simpler-mode="oneShot"]');
    await page.waitForFunction(() => ripple.song.tracks()[5].sampler.mode === 'oneShot' && ripple.engine.synth3s.get(5).startsWith('simpler:1,'), null, { timeout: 5000 });
    for (let i = 0; i < 4; i++) await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].instrument);
    assert.deepEqual(errors, [], 'no errors from Analog, Electric, Tension and the Simpler modes');

    // Sampler zones: three samples dropped together map a key each from the root (C3) and each
    // key plays its own; a key outside them is silent. Then a loop's transients slice it into
    // zones, and Slice to Drum Rack puts the slices on the pads.
    await page.click('#devices .inst-choice[data-kind="sampler"]');
    await page.waitForSelector('#devices .device.sampler .smp-left', { timeout: 5000 });
    await page.evaluate(() => {
      const wav = (n, fill) => {
        const buf = new ArrayBuffer(44 + 2 * n), v = new DataView(buf);
        const str = (o, t) => [...t].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
        str(0, 'RIFF'); v.setUint32(4, 36 + 2 * n, true); str(8, 'WAVEfmt '); v.setUint32(16, 16, true);
        v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, 48000, true); v.setUint32(28, 96000, true);
        v.setUint16(32, 2, true); v.setUint16(34, 16, true); str(36, 'data'); v.setUint32(40, 2 * n, true);
        for (let i = 0; i < n; i++) v.setInt16(44 + 2 * i, Math.round(fill(i) * 30000), true);
        return buf;
      };
      window.__wav = wav;
      const dt = new DataTransfer();
      [220, 330, 440].forEach((f, k) => dt.items.add(new File([wav(24000, (i) => Math.sin((i * 2 * Math.PI * f) / 48000) * 0.8)], `Tone ${k + 1}.wav`, { type: 'audio/wav' })));
      document.querySelector('#devices .device.sampler .smp-left').dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }));
    });
    await page.waitForFunction(() => ripple.song.tracks()[5].sampler.zones.length === 3, null, { timeout: 10000 });
    assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[5].sampler.zones.map((z) => [z.lo, z.hi, z.root, z.name])), [[60, 60, 60, 'Tone 1'], [61, 61, 61, 'Tone 2'], [62, 62, 62, 'Tone 3']]);
    await page.waitForFunction(() => [0, 1, 2].every((i) => ripple.engine.sampled?.get(`zone5:${i}`)?.sample >= 0), null, { timeout: 10000 });
    await page.waitForSelector('#devices .zone-bar .zone[data-zone="2"]');
    for (const key of [60, 61, 62]) {
      await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; });
      await page.evaluate((k) => ripple.engine.audition(5, k, 0.9), key);
      await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.05, null, { timeout: 5000 });
      await page.evaluate((k) => ripple.engine.audition(5, k, 0), key);
    }
    await page.waitForTimeout(700);
    await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 70, 0.9); });
    await page.waitForTimeout(300);
    assert.ok(await page.evaluate(() => ripple.engine.status.peaks[5] < 0.005), 'a key with no zone is silent');
    await page.evaluate(() => ripple.engine.audition(5, 70, 0));
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-zones.png') });
    // A loop of four hits, half a second apart, sliced by its transients.
    await page.evaluate(() => {
      const dt = new DataTransfer();
      dt.items.add(new File([window.__wav(96000, (i) => { const j = i % 24000; return Math.sin((j * 2 * Math.PI * 180) / 48000) * Math.exp(-j / 1500); })], 'Loop.wav', { type: 'audio/wav' }));
      document.querySelector('#devices .device.sampler .smp-left').dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }));
    });
    await page.waitForFunction(() => ripple.song.tracks()[5].sampler.name === 'Loop', null, { timeout: 10000 });
    await page.waitForSelector('#devices .zone-tools select[data-slice]:not([disabled])');
    await page.selectOption('#devices .zone-tools select[data-slice]', 'transients');
    await page.waitForFunction(() => ripple.song.tracks()[5].sampler.zones.length >= 3 && ripple.song.tracks()[5].sampler.zones[0].name.startsWith('Loop'), null, { timeout: 10000 });
    const slices = await page.evaluate(() => ripple.song.tracks()[5].sampler.zones.map((z) => [z.lo, Math.round(z.start * 4 * 100) / 100]));
    assert.deepEqual(slices.map((s) => s[0]), slices.map((_, i) => 36 + i), 'a key each from C1');
    assert.ok(slices.length === 4 && slices.every((s, i) => Math.abs(s[1] - i) < 0.05), `sliced at the hits: ${JSON.stringify(slices)}`);
    await page.click('#devices .zone-tools [data-zone-rack]');
    await page.waitForFunction(() => ripple.song.tracks()[5].instrumentKind === 'drums');
    assert.deepEqual(await page.evaluate(() => ripple.song.tracks()[5].drums.pads.slice(0, 5).map((p) => !!p.media)), [true, true, true, true, false]);
    await page.waitForFunction(() => ripple.engine.sampled?.get(`pad${ripple.L.CHAIN_LANE + 5 * 128 + 3}:0`)?.sample >= 0, null, { timeout: 5000 });
    await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 38, 0.9); });
    await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.05, null, { timeout: 5000 });
    await page.evaluate(() => ripple.engine.audition(5, 38, 0));
    for (let i = 0; i < 5; i++) await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].instrument, null, { timeout: 5000 });

    // Racks (M18): an Instrument Rack of two synths split at C3 (the low chain panned left, the
    // high one right) plays C2 on the left and C4 on the right; a Drum Rack pad with a reverb in
    // its chain rings on after its sample ends; a macro maps a plug-in's parameter in a pad's
    // chain (a stub plug-in: the browser plays none) and the engine gets the mapping.
    const rackLoud = async (from, to) => page.evaluate(async ([a, b]) => {
      const { render } = await import('./lite/render.js');
      const job = await ripple.song.renderJob(0, 3);
      for (const t of job.tracks) t.mute = t.lane !== 5;
      const out = render(ripple.engine.wasm, job);
      const rms = (x) => Math.sqrt(x.slice(a, b).reduce((s, v) => s + v * v, 0) / (b - a));
      return [rms(out.left), rms(out.right)];
    }, [from, to]);
    const rackUndo = await page.evaluate(() => ripple.song.undos.length);
    await page.evaluate(async () => { const L = await import('/core/lite.js'); window.L5 = () => L.topInstrument(ripple.song.tracks()[5].devices); });
    await page.click('#devices .inst-choice[data-kind="instrumentRack"]');
    await page.waitForSelector('#devices .device.inst-rack .chain-row[data-chain="0"]', { timeout: 5000 });
    await page.click('#devices .device.inst-rack .rack-add-chain');
    await page.waitForSelector('#devices .device.inst-rack .chain-row[data-chain="1"].sel');
    assert.deepEqual(await page.evaluate(() => L5().chains.map((c) => c.devices.map((d) => d.kind))), [['synth'], ['synth']], 'a synth in each chain');
    await page.click('#devices .device.inst-rack [data-zone-tab="vel"]');
    await page.waitForSelector('#devices .device.inst-rack .zone-bar.zone-vel');
    await page.click('#devices .device.inst-rack [data-zone-tab="key"]');
    await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      const r = L5();
      await ripple.testEdit('Split', (w, rr) => {
        L.setRackChain(w, rr, 5, r.id, 0, { key: { lo: 0, hi: 59, fadeLo: 0, fadeHi: 0 }, pan: -1 });
        L.setRackChain(w, rr, 5, r.id, 1, { key: { lo: 60, hi: 127, fadeLo: 0, fadeHi: 0 }, pan: 1 });
        return L.addMidiClip(w, rr, { lane: 5, at: 0, len: 3, notes: [{ p: 48, t: 0, d: 1, v: 110 }, { p: 72, t: 3, d: 1, v: 110 }] });
      });
    });
    await page.waitForFunction(() => JSON.parse(ripple.engine.devicesKey.get(5)).chains?.[0]?.chains === 2);
    const lowSide = await rackLoud(4800, 24000), highSide = await rackLoud(76800, 96000);
    assert.ok(lowSide[0] > 0.01 && lowSide[1] < lowSide[0] * 0.01, `C2 plays the low chain, on the left: ${lowSide}`);
    assert.ok(highSide[1] > 0.01 && highSide[0] < highSide[1] * 0.01, `C4 plays the high chain, on the right: ${highSide}`);
    // Live notes go the same way: a click on a key of the low chain's Synth sounds the track.
    await page.evaluate(() => { ripple.engine.status.peaks[5] = 0; ripple.engine.audition(5, 72, 0.9); });
    await page.waitForFunction(() => ripple.engine.status.peaks[5] > 0.01, null, { timeout: 5000 });
    await page.evaluate(() => ripple.engine.audition(5, 72, 0));
    // A macro (on a Utility in the high chain), stored as a variation, randomised, recalled.
    await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      const r = L5();
      await ripple.testEdit('Map', (w, rr) => { const u = L.insertDevice(w, rr, 5, 'utility', { into: { rack: r.id, chain: 1 } }); return L.mapMacro(w, rr, 5, r.id, 0, u.id, 'gain'); });
    });
    await page.click('#devices .device.inst-rack .rack-store');
    await page.waitForSelector('#devices .device.inst-rack [data-variation="0"]');
    await page.click('#devices .device.inst-rack .rack-rand');
    await page.waitForFunction(() => L5().macros[0].value !== 0);
    await page.click('#devices .device.inst-rack [data-variation="0"]');
    await page.waitForFunction(() => L5().macros[0].value === 0);
    // Racks round three (M21): 8 macros shown, + shows a ninth; Round Robin reaches the engine;
    // macro 1 dragged onto macro 3 takes its mapping there; Map lists it with its curve, the
    // S-curve reaches the engine; a click on macro 1's knob makes macro 3 modulate it.
    assert.equal(await page.locator('#devices .device.inst-rack .rack-macro').count(), 8, 'eight macros shown');
    await page.click('#devices .device.inst-rack [data-macro-count="1"]');
    await page.waitForFunction(() => L5().macroCount === 9);
    assert.equal(await page.locator('#devices .device.inst-rack .rack-macro').count(), 9, 'a ninth');
    await page.click('#devices .device.inst-rack .rack-round-robin');
    await page.waitForFunction(() => L5().roundRobin === true);
    await page.waitForFunction(() => JSON.parse(ripple.engine.devicesKey.get(5)).chains[0].floats.at(-1) === 1, null, { timeout: 5000 });
    await page.dragAndDrop('#devices .device.inst-rack [data-macro-grip="0"]', '#devices .device.inst-rack [data-macro-cell="2"]');
    await page.waitForFunction(() => L5().macros[2].maps.length === 1 && L5().macros[0].maps.length === 0, null, { timeout: 5000 });
    await page.click('#devices .device.inst-rack [data-macro-map="2"]');
    await page.waitForSelector('#devices .device.inst-rack .macro-maps .macro-map-row');
    await page.click('#devices .device.inst-rack .macro-map-row .macro-shape');
    await page.waitForFunction(() => L5().macros[2].maps[0].shape === 's');
    await page.waitForFunction(() => JSON.parse(ripple.engine.devicesKey.get(5)).racks[0].maps.some((m) => m[0] === 2 && m[7] === 1), null, { timeout: 5000 });
    assert.equal(await page.locator('#devices .device.inst-rack .macro-map-row svg.macro-curve path').count(), 1, 'its curve is drawn');
    await page.click('#devices .device.inst-rack .knob[data-macro="0"]');
    await page.waitForFunction(() => L5().macros[2].maps.some((p) => p.device === L5().id && p.field === 'macro0'));
    await page.waitForSelector('#devices .device.inst-rack .knob[data-macro="0"].macro-modulated');
    await page.click('#devices .device.inst-rack [data-macro-map="2"]');
    assert.deepEqual(errors, [], 'no errors from 32 macros');
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-instrument-rack.png') });
    while ((await page.evaluate(() => ripple.song.undos.length)) > rackUndo) await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].instrument, null, { timeout: 5000 });

    await page.click('#devices .inst-choice[data-kind="drums"]');
    await page.waitForSelector('#devices .device.drum-rack .pad[data-note="36"]', { timeout: 5000 });
    await page.evaluate(() => {
      const dt = new DataTransfer();
      dt.items.add(new File([window.__wav(9600, (i) => Math.sin((i * 2 * Math.PI * 220) / 48000) * Math.exp(-i / 2000))], 'Hit.wav', { type: 'audio/wav' }));
      document.querySelector('#devices .pad[data-note="36"]').dispatchEvent(new DragEvent('drop', { dataTransfer: dt, bubbles: true, cancelable: true }));
    });
    await page.waitForSelector('#devices .pad[data-note="36"].full', { timeout: 10000 });
    await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      await ripple.testEdit('Hit', (w, r) => L.addMidiClip(w, r, { lane: 5, at: 0, len: 1, notes: [{ p: 36, t: 0, d: 0.5, v: 110 }] }));
    });
    await page.waitForFunction(() => ripple.engine.sampled?.get(`pad${ripple.L.CHAIN_LANE + 5 * 128}:0`)?.sample >= 0, null, { timeout: 10000 });
    const dryTail = await rackLoud(48000, 72000);
    await page.click('#devices .drum-pad-chain .add-device-btn');
    await page.click('#devices .drum-pad-chain .add-device-menu [data-add="reverb"]');
    await page.waitForSelector('#devices .drum-pad-chain .rack-chain-devices .device[data-kind="reverb"]');
    await page.waitForFunction(() => JSON.parse(ripple.engine.devicesKey.get(5)).chains[0].floats[24] === 1, null, { timeout: 5000 });
    const wetTail = await rackLoud(48000, 72000);
    assert.ok(dryTail[0] < 1e-4 && wetTail[0] > 1e-3, `the pad's reverb rings after the hit: ${dryTail[0]} → ${wetTail[0]}`);
    // A return in the rack, and the pad sends to it.
    await page.click('#devices .drum-add-return');
    await page.waitForSelector('#devices .drum-return[data-ret="0"]');
    // A stub plug-in on the track, moved into the pad's chain, its parameter 7 mapped to macro 1.
    await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      await ripple.testEdit('Plug-in', (w, r) => L.setPlugin(w, r, 5, 0, { path: 'C:/stub.vst3', cid: '0123', name: 'Stub', instrument: false }));
    });
    await page.click('#devices .drum-pad-chain .rack-chain-devices .add-device-btn');
    await page.click('#devices .drum-pad-chain .add-device-menu [data-add-plug="0"]');
    await page.waitForSelector('#devices .drum-pad-chain .device.plugin-entry');
    await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      const r = L5(), plug = L.allPlugins(r.chains[0].devices)[0];
      await ripple.testEdit('Map', (w, rr) => L.mapMacro(w, rr, 5, r.id, 0, plug.id, 'param:7'));
    });
    await page.waitForFunction(() => JSON.parse(ripple.engine.devicesKey.get(5)).racks[0].maps.some((m) => m[0] === 0 && m[1] === 0x8000 && m[2] === 7), null, { timeout: 5000 });
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-drum-rack.png') });
    while ((await page.evaluate(() => ripple.song.undos.length)) > rackUndo) await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.tracks()[5].instrument && !ripple.song.tracks()[5].plugins.length, null, { timeout: 5000 });
    assert.deepEqual(errors, [], 'no errors from racks');

    // Warp: a selected recording follows the tempo, stretched in the worker; the Clip device shows.
    const warpId = await page.evaluate(() => { const c = ripple.song.audioClips()[0]; ripple.ui.sel = new Set([c.id]); return c.id; });
    await page.waitForSelector('#devices .device.clip', { timeout: 5000 });
    await page.keyboard.press('Control+Alt+W');
    await page.waitForFunction((id) => ripple.song.audioClips().find((c) => c.id === id).warp.on, warpId);
    const before = await page.evaluate((id) => { const c = ripple.song.audioClips().find((x) => x.id === id); return { len: c.len, at: c.at, bpm: ripple.song.tempo().bpm }; }, warpId);
    await page.fill('#bpm', String(before.bpm / 2));
    await page.press('#bpm', 'Enter');
    await page.waitForFunction((id) => ripple.song.placed.get(id)?.key.includes('|2|'), warpId, { timeout: 15000 });
    const after = await page.evaluate((id) => ripple.song.audioClips().find((x) => x.id === id), warpId);
    assert.ok(Math.abs(after.len - before.len * 2) < 0.01, `twice as long at half the tempo: ${before.len} → ${after.len}`);
    // Tones is warped in the engine as it plays: the recording goes, with its beats.
    assert.ok(await page.evaluate((id) => ripple.song.placed.get(id)?.warp?.mode === 1, warpId), 'warped in the engine (Tones)');
    await page.keyboard.press('Control+Z');
    await page.waitForFunction((bpm) => ripple.song.tempo().bpm === bpm, before.bpm);

    // Tempo map: the tempo lane (Alt+T), a double-click adds a tempo change at bar 3; a MIDI
    // clip on bar 5 keeps its bar, the bar lines and bar.beat follow, the engine gets the map;
    // the change drags up, ramps (Alt+R) and is deleted (Delete).
    await page.keyboard.press('Escape');
    const midiId = await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      const tm = L.tempoMapOf(ripple.song.room);
      const at = L.timeAt(tm, L.barBeatOf(tm, 4));
      const c = await ripple.testEdit('MIDI', (w, r) => { L.setTrack(w, r, 6, { instrument: L.synthOf(null) }); return L.addMidiClip(w, r, { lane: 6, at, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }, { p: 64, t: 1, d: 1, v: 100 }] }); });
      ripple.view.scrollX = 0;
      ripple.view.pps = 60;
      return c.id;
    });
    await page.keyboard.press('Alt+T');
    await page.waitForFunction(() => ripple.ui.tempoLane && ripple.view.head > 0);
    const lanePt = await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      const tm = L.tempoMapOf(ripple.song.room);
      const r = document.getElementById('ink').getBoundingClientRect();
      // Bar 3, high in the lane: a faster tempo.
      return { x: r.left + ripple.view.x(L.timeAt(tm, L.barBeatOf(tm, 2))), y: r.top + 50 + 14, bpm: ripple.song.tempo().bpm };
    });
    await page.mouse.dblclick(lanePt.x, lanePt.y);
    await page.waitForFunction(() => ripple.song.tempo().points?.length === 1, null, { timeout: 5000 });
    const tm1 = await page.evaluate(async (id) => {
      const L = await import('/core/lite.js');
      const t = ripple.song.tempo(), tm = L.tempoMapOf(ripple.song.room);
      const c = ripple.song.midiClips().find((x) => x.id === id);
      return { point: t.points[0], at: c.at, bar5: L.timeAt(tm, L.barBeatOf(tm, 4)), beat: L.beatAt(tm, c.at), sel: ripple.ui.tempoSel, sent: ripple.song.timingKey };
    }, midiId);
    assert.ok(tm1.point.bpm > lanePt.bpm, `a faster tempo from bar 3: ${JSON.stringify(tm1.point)}`);
    assert.equal(tm1.point.b, 8, 'on bar 3 (beat 8)');
    assert.ok(Math.abs(tm1.at - tm1.bar5) < 0.002 && Math.abs(tm1.beat - 16) < 1e-3, `the MIDI clip stays on bar 5: ${tm1.at} vs ${tm1.bar5}`);
    assert.ok(tm1.sent && JSON.parse(tm1.sent).points.length === 2, 'the engine has the tempo map');
    assert.equal(tm1.sel, 1, 'the new change is selected');
    // Its notes are a beat apart at the new tempo.
    const mNotes = await page.evaluate((id) => ripple.song.midiClips().find((x) => x.id === id).notes.map((n) => n.t), midiId);
    assert.ok(Math.abs(mNotes[1] - 60 / tm1.point.bpm) < 1e-3, `notes follow the tempo: ${mNotes}`);
    // bar.beat at the clip, and a bar line drawn there.
    await page.evaluate((t) => { ripple.engine.seek?.(Math.round(t * 48000)); }, tm1.at);
    await page.evaluate((t) => ripple.engine.status.position = Math.round(t * 48000), tm1.at);
    await page.waitForFunction(() => document.getElementById('barbeat').textContent === '5.1', null, { timeout: 5000 });
    const lines = await page.evaluate(async (t) => {
      const V = await import('/app/web/lite/view.js');
      return V.gridLines(ripple.song.tempo(), 0, t + 1, ripple.view.pps).filter((g) => g.bar).map((g) => [g.n, g.t]);
    }, tm1.at);
    assert.ok(lines.some(([n, t]) => n === 5 && Math.abs(t - tm1.at) < 0.002), `bar 5's line is at the clip: ${JSON.stringify(lines)}`);
    // Up 1 bpm from the keyboard; then a ramp; then drag it down the lane.
    const bpm1 = tm1.point.bpm;
    await page.keyboard.press('ArrowUp');
    await page.waitForFunction((b) => ripple.song.tempo().points[0].bpm === b + 1, bpm1);
    await page.evaluate(() => { ripple.ui.tempoSel = 0; });
    await page.keyboard.press('Alt+R');
    await page.waitForFunction(() => ripple.song.tempo().ramp === true);
    const movedMidi = await page.evaluate(async (id) => {
      const L = await import('/core/lite.js');
      const tm = L.tempoMapOf(ripple.song.room);
      return L.beatAt(tm, ripple.song.midiClips().find((x) => x.id === id).at);
    }, midiId);
    assert.ok(Math.abs(movedMidi - 16) < 2e-3, `still on bar 5 under a ramp: beat ${movedMidi}`);
    const dragFrom = await page.evaluate(async () => {
      const L = await import('/core/lite.js'), V = await import('/app/web/lite/view.js');
      const pts = L.tempoPoints(ripple.song.room), r = document.getElementById('ink').getBoundingClientRect();
      const rg = V.tempoRange(pts);
      return { x: r.left + ripple.view.x(pts[1].t), y: r.top + V.tempoY(pts[1].bpm, rg) };
    });
    await page.mouse.move(dragFrom.x, dragFrom.y);
    await page.mouse.down();
    await page.mouse.move(dragFrom.x, dragFrom.y + 30, { steps: 6 });
    await page.mouse.up();
    await page.waitForFunction((b) => ripple.song.tempo().points[0].bpm < b, bpm1 + 1, { timeout: 5000 });
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => !ripple.song.tempo().points, null, { timeout: 5000 });
    await page.evaluate(async (id) => {
      const L = await import('/core/lite.js');
      await ripple.testEdit('Steady', (w, r) => { L.setTempoRamp(w, r, 0, false); L.removeClip(w, id); L.setInstrument(w, r, 6, null); });
    }, midiId);
    await page.waitForFunction(() => JSON.parse(ripple.song.timingKey).points.length === 0, null, { timeout: 5000 });
    // A 7/8 time signature (M20 bug 4): a double-click on the lane's time-signature row at bar 2
    // opens the field, "7/8" sets it; bar 3 then starts three and a half quarters after bar 2,
    // the engine gets [bar, 7, 8], bar.beat counts eighths, and undo takes it off again.
    const sigPt = await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      const tm = L.tempoMapOf(ripple.song.room);
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x: r.left + ripple.view.x(L.timeAt(tm, L.barBeatOf(tm, 1))) + 6, y: r.top + 50 + 64 - 6 };
    });
    await page.mouse.dblclick(sigPt.x, sigPt.y);
    await page.waitForSelector('input.time-sig', { timeout: 5000 });
    assert.equal(await page.inputValue('input.time-sig'), '4/4');
    await page.fill('input.time-sig', '7/8');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => ripple.song.tempo().sigs?.length === 1, null, { timeout: 5000 });
    const seven = await page.evaluate(async () => {
      const L = await import('/core/lite.js'), V = await import('/app/web/lite/view.js');
      const tm = L.tempoMapOf(ripple.song.room), t = ripple.song.tempo();
      const bars = V.gridLines(t, 0, L.timeAt(tm, 20), ripple.view.pps).filter((g) => g.bar).map((g) => g.t);
      return { sig: t.sigs[0], bar3: L.barBeatOf(tm, 2), bar4: L.barBeatOf(tm, 3), bars: bars.slice(0, 5).map((x) => +x.toFixed(4)), beat: 60 / t.bpm, at: V.barBeat(L.timeAt(tm, 4 + 3), t), sent: JSON.parse(ripple.song.timingKey).meters };
    });
    assert.deepEqual(seven.sig, { bar: 2, beats: 7, unit: 8 });
    assert.equal(seven.bar3, 7.5, `bar 3 is 3.5 quarters after bar 2: ${JSON.stringify(seven)}`);
    assert.equal(seven.bar4, 11);
    assert.ok(Math.abs(seven.bars[2] - 7.5 * seven.beat) < 1e-3, `the bar lines follow: ${JSON.stringify(seven.bars)}`);
    assert.equal(seven.at, '2.7', 'counted in eighths');
    assert.deepEqual(seven.sent, [[0, 4, 4], [1, 7, 8]], 'the engine has the 7/8');
    await page.evaluate(() => ripple.song.undo());
    await page.waitForFunction(() => !ripple.song.tempo().sigs && JSON.parse(ripple.song.timingKey).meters.length === 0, null, { timeout: 5000 });
    await page.keyboard.press('Alt+T');

    // Warp markers: zoomed in on a warped clip, a double-click on its waveform adds one; its
    // handle drags (the audio between its neighbours stretches, only that part is rendered
    // again); Delete removes it. Transients show as ticks.
    await page.keyboard.press('Escape');
    const wc = await page.evaluate(async (id) => {
      const L = await import('/core/lite.js');
      await ripple.testEdit('Warp', (w) => L.setWarp(w, id, { on: true, mode: 'complex' }));
      const c = ripple.song.audioClips().find((x) => x.id === id);
      ripple.view.pps = 200;
      ripple.view.scrollX = c.at;
      ripple.view.scrollY = 0;
      ripple.ui.sel = new Set([id]);
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x: r.left + ripple.view.x(c.at + Math.min(1, c.len / 3)), y: r.top + ripple.view.y(c.lane) + 45, len: c.len };
    }, warpId);
    await page.waitForFunction((id) => ripple.song.hitsNow(ripple.song.audioClips().find((x) => x.id === id).media) !== null, warpId, { timeout: 15000 });
    await page.mouse.dblclick(wc.x, wc.y);
    await page.waitForFunction((id) => ripple.song.audioClips().find((x) => x.id === id).warp.markers?.length === 2, warpId, { timeout: 5000 });
    await page.waitForFunction(() => ripple.ui.warpSel?.i === 1);
    // (The first brought one on the recording's start.) Another after it, so a drag stretches between them.
    await page.mouse.dblclick(wc.x + 40, wc.y);
    await page.waitForFunction((id) => ripple.song.audioClips().find((x) => x.id === id).warp.markers?.length === 3, warpId, { timeout: 5000 });
    await page.mouse.dblclick(wc.x + 80, wc.y);
    await page.waitForFunction((id) => ripple.song.audioClips().find((x) => x.id === id).warp.markers?.length === 4, warpId, { timeout: 5000 });
    // Complex is warped in the engine as it plays (M19): the clip goes with its markers and the
    // recording's hits, and nothing is rendered.
    await page.waitForFunction((id) => { const p = ripple.song.placed.get(id); return p?.warp?.mode === 2 && p.warp.points.length >= 4 && p.warp.marks.length > 0; }, warpId, { timeout: 20000 });
    const handle = await page.evaluate(async (id) => {
      const L = await import('/core/lite.js');
      const c = ripple.song.audioClips().find((x) => x.id === id), m = c.warp.markers[2];
      const r = document.getElementById('ink').getBoundingClientRect();
      return { x: r.left + ripple.view.x(c.at + L.clipOffset(c, m.s) - c.offset), y: r.top + ripple.view.y(c.lane) + 18 + 5, b: m.b, s: m.s, len: c.len, sent: JSON.stringify(ripple.song.placed.get(id).warp.points) };
    }, warpId);
    await page.mouse.move(handle.x, handle.y);
    await page.mouse.down();
    await page.mouse.move(handle.x + 15, handle.y, { steps: 6 });
    await page.mouse.up();
    await page.waitForFunction(([id, b]) => ripple.song.audioClips().find((x) => x.id === id).warp.markers[2].b > b, [warpId, handle.b], { timeout: 5000 });
    const dragged = await page.evaluate((id) => { const c = ripple.song.audioClips().find((x) => x.id === id); return { m: c.warp.markers, len: c.len, map: c.map.length }; }, warpId);
    assert.ok(Math.abs(dragged.m[2].s - handle.s) < 1e-4, 'the marker keeps its place in the recording');
    assert.ok(Math.abs(dragged.len - handle.len) < 1e-3, `outside its neighbours nothing moved: the length holds ${JSON.stringify([dragged, handle])}`);
    assert.ok(dragged.map >= 5, 'the clip plays through its markers');
    // The engine has the moved marker at once, with no render made or waited for.
    await page.waitForFunction(([id, was]) => JSON.stringify(ripple.song.placed.get(id)?.warp?.points) !== was, [warpId, handle.sent], { timeout: 5000 });
    assert.equal(await page.evaluate((id) => ripple.song.rendering.size + (ripple.song.placed.get(id).render ? 1 : 0), warpId), 0, 'nothing rendered');
    // Complex Pro transposes, keeping the formants: the Clip device shows Transpose and Formants.
    await page.evaluate(async (id) => { const L = await import('/core/lite.js'); await ripple.testEdit('Warp', (w) => L.setWarp(w, id, { mode: 'complexpro', transpose: 3 })); }, warpId);
    await page.waitForFunction((id) => { const p = ripple.song.placed.get(id); return p?.warp?.mode === 6 && p.warp.transpose === 3; }, warpId, { timeout: 5000 });
    await page.waitForSelector('#devices [data-warp-transpose]');
    assert.equal(await page.evaluate(() => document.querySelector('#devices [data-warp-mode]').dataset.warpMode), 'complexpro');
    // Texture (M21): grains, with Grain and Flux on the Clip device; the engine plays mode 7.
    await page.evaluate(async (id) => { const L = await import('/core/lite.js'); await ripple.testEdit('Warp', (w) => L.setWarp(w, id, { mode: 'texture', grain: 70, flux: 40 })); }, warpId);
    await page.waitForFunction((id) => { const p = ripple.song.placed.get(id); return p?.warp?.mode === 7 && Math.abs(p.warp.envelope - 0.7) < 1e-6 && Math.abs(p.warp.formants - 0.4) < 1e-6; }, warpId, { timeout: 15000 });
    await page.waitForSelector('#devices [data-warp-grain]');
    await page.waitForSelector('#devices [data-warp-flux]');
    assert.equal(await page.evaluate(() => document.querySelector('#devices [data-warp-mode]').dataset.warpMode), 'texture');
    // Undo it: the undo list is capped, and the session checks below undo back to a mark.
    await page.evaluate(() => ripple.song.undo());
    await page.waitForFunction((id) => ripple.song.placed.get(id)?.warp?.mode === 6, warpId, { timeout: 15000 });
    await page.evaluate(async (id) => { const L = await import('/core/lite.js'); await ripple.testEdit('Warp', (w) => L.setWarp(w, id, { mode: 'complex', transpose: 0 })); }, warpId);
    await page.waitForFunction((id) => ripple.song.placed.get(id)?.warp?.mode === 2, warpId, { timeout: 5000 });
    // Keys: Alt+ArrowRight selects the next marker, ArrowLeft nudges it, Delete removes it.
    await page.keyboard.press('Alt+ArrowRight');
    await page.waitForFunction(() => ripple.ui.warpSel?.i === 3);
    const b1 = await page.evaluate((id) => ripple.song.audioClips().find((x) => x.id === id).warp.markers[3].b, warpId);
    await page.keyboard.press('ArrowLeft');
    await page.waitForFunction(([id, b]) => ripple.song.audioClips().find((x) => x.id === id).warp.markers[3].b < b, [warpId, b1]);
    await page.keyboard.press('Delete');
    await page.waitForFunction((id) => ripple.song.audioClips().find((x) => x.id === id).warp.markers?.length === 3, warpId);
    assert.equal(await page.evaluate(() => ripple.song.clips().length > 0), true, 'Delete took the marker, not the clip');
    // The Clip device shows the mode; it steps to Beats.
    await page.click('#devices [data-warp-mode]');
    await page.waitForFunction((id) => ripple.song.audioClips().find((x) => x.id === id).warp.mode === 'repitch', warpId);
    for (let i = 0; i < 4; i++) await page.keyboard.press('Control+z');
    // Grooves on audio (M29, Live's groove pool on warped clips): the Clip device's groove moves
    // the recording's transients in the warp points the engine plays; Commit writes them as warp
    // markers and takes the groove off; undo takes both back.
    {
      const sent = await page.evaluate((id) => { ripple.ui.sel = new Set([id]); ripple.song.emit(); return JSON.stringify(ripple.song.placed.get(id)?.warp?.points); }, warpId);
      await page.waitForSelector('#devices .dev-groove-select');
      const marks = await page.evaluate((id) => ripple.song.audioClips().find((x) => x.id === id).warp.markers?.length || 0, warpId);
      const mark = await page.evaluate(() => ripple.song.undos.length);
      await page.selectOption('#devices .dev-groove-select', 'swing8-71');
      await page.waitForFunction((id) => ripple.song.world.items.find((i) => i.id === id).groove === 'swing8-71', warpId, { timeout: 5000 });
      await page.waitForFunction(([id, was]) => { const p = ripple.song.placed.get(id)?.warp?.points; return p && JSON.stringify(p) !== was; }, [warpId, sent], { timeout: 15000 });
      await page.click('#devices .dev-groove button:has-text("Commit")');
      await page.waitForFunction((id) => !ripple.song.world.items.find((i) => i.id === id).groove, warpId, { timeout: 15000 });
      const after = await page.evaluate((id) => ripple.song.audioClips().find((x) => x.id === id).warp.markers?.length || 0, warpId);
      assert.ok(after > marks, `Commit wrote warp markers at the transients (${marks} → ${after})`);
      await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
      await page.waitForFunction(([id, n]) => (ripple.song.audioClips().find((x) => x.id === id).warp.markers?.length || 0) === n && !ripple.song.world.items.find((i) => i.id === id).groove, [warpId, marks], { timeout: 5000 });
    }
    await page.evaluate(() => { ripple.view.pps = 60; ripple.view.scrollX = 0; ripple.ui.sel = new Set(); });

    // Automation: Shift+A, click two points into track 1's volume lane, drag one, double-click
    // one away; the engine is sent the envelope and the knob shows it's automated.
    await page.keyboard.press('Escape');
    await page.keyboard.press('Shift+A');
    assert.ok(await page.evaluate(() => ripple.ui.auto && document.querySelector('.head select.auto-param') !== null), 'automation mode');
    const spot = (t, lane, frac) => page.evaluate(([t, lane, frac]) => {
      const r = document.getElementById('ink').getBoundingClientRect(), v = ripple.view;
      return { x: r.left + v.x(t), y: r.top + v.y(lane) + 8 + (1 - frac) * (72 - 16) };
    }, [t, lane, frac]);
    await page.evaluate(() => { ripple.view.scrollX = 0; ripple.view.scrollY = 0; });
    let pt = await spot(1, 1, 0.2);
    await page.mouse.click(pt.x, pt.y);
    await page.waitForFunction(() => ripple.song.tracks()[1].automation.gain?.length === 1);
    pt = await spot(3, 1, 0.7);
    await page.mouse.click(pt.x, pt.y, { modifiers: ['Alt'] }); // Alt: off the grid
    await page.waitForFunction(() => ripple.song.tracks()[1].automation.gain?.length === 2);
    await page.waitForFunction(() => ripple.song.autoPlaced.has('1:0'));
    pt = await spot(1, 1, 0.2);
    const q = await spot(1, 1, 0.6);
    await page.mouse.move(pt.x, pt.y);
    await page.mouse.down();
    await page.mouse.move(q.x, q.y, { steps: 4 });
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[1].automation.gain[0][1] > 0.05);
    assert.ok(await page.evaluate(() => document.querySelectorAll('.head')[1].querySelector('.vol').classList.contains('auto')), 'knob marked automated');
    pt = await spot(3, 1, 0.7);
    await page.waitForTimeout(800);
    await page.mouse.dblclick(pt.x, pt.y);
    await page.waitForFunction(() => ripple.song.tracks()[1].automation.gain?.length === 1);
    await page.keyboard.press('Control+Z');
    await page.waitForFunction(() => ripple.song.tracks()[1].automation.gain?.length === 2);
    assert.equal(await page.evaluate(() => ripple.song.renderJob(0, 1).then((j) => j.automation.length)), 1, 'export takes it');
    // A device setting: the lane's picker lists the chain's devices; right-clicking the EQ's
    // knob shows its lane; a point there reaches the engine as that device's parameter (its
    // instance's key, dev:<id>:<field>, and the engine slot's parameter code).
    assert.ok(await page.evaluate(() => [...document.querySelectorAll('.head')[1].querySelectorAll('select.auto-param optgroup')].some((g) => g.label === 'EQ')), 'devices in the picker');
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('ripple:show-automation', { detail: { lane: 1, key: 'dev:eq:mid' } })));
    assert.equal(await page.evaluate(() => ripple.ui.autoKeys.get(1)), 'dev:eq:mid');
    pt = await spot(2, 1, 0.75);
    await page.waitForTimeout(600);
    await page.mouse.click(pt.x, pt.y);
    await page.waitForFunction(() => ripple.song.tracks()[1].automation['dev:eq:mid']?.length === 1);
    const mid = await page.evaluate(() => ripple.song.tracks()[1].automation['dev:eq:mid'][0][1]);
    assert.ok(mid > 6 && mid < 18, `three quarters up the EQ mid lane (${mid} dB)`);
    await page.waitForFunction(() => ripple.song.autoPlaced.has(`1:${ripple.engine.unitParam(1, 'eq', 'mid')}`));
    await page.keyboard.press('Control+Z');
    await page.waitForFunction(() => !ripple.song.tracks()[1].automation['dev:eq:mid']);

    // Curves: Alt-drag on the volume lane's segment bends it; the engine is sent the curve.
    await page.evaluate(() => { ripple.ui.autoKeys.set(1, 'gain'); ripple.timeline.dirty = true; });
    const segMid = await page.evaluate(() => {
      const pts = ripple.song.tracks()[1].automation.gain, t = (pts[0][0] + pts[1][0]) / 2;
      const r = document.getElementById('ink').getBoundingClientRect(), v = ripple.view;
      return { x: r.left + v.x(t), y: r.top + v.y(1) + 8 + (1 - ripple.L.autoY('gain', ripple.L.valueAt(pts, t))) * (72 - 16) };
    });
    await page.waitForTimeout(600);
    await page.keyboard.down('Alt');
    await page.mouse.move(segMid.x, segMid.y);
    await page.mouse.down();
    await page.mouse.move(segMid.x, segMid.y - 14, { steps: 4 });
    await page.mouse.up();
    await page.keyboard.up('Alt');
    await page.waitForFunction(() => Math.abs(ripple.song.tracks()[1].automation.gain[0][2] || 0) > 0.05);
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Curve automation');
    await page.waitForFunction(() => JSON.parse(ripple.song.autoPlaced.get('1:0') || '[]')[0]?.[2] != null);
    const bent = await page.evaluate(() => { const p = ripple.song.tracks()[1].automation.gain; const t = (p[0][0] + p[1][0]) / 2; return [ripple.L.valueAt(p, t), p[0][1] + (p[1][1] - p[0][1]) / 2]; });
    assert.ok(bent[0] !== bent[1], 'the middle moved off the straight line');
    await page.keyboard.press('Control+Z');
    await page.waitForFunction(() => !ripple.song.tracks()[1].automation.gain[0][2]);

    // Automation from the keyboard (Live 12.2): Alt+click a breakpoint selects it and focuses
    // the lane; Escape cancels; Left/Right walk the insert marker along the grid; Enter makes a
    // breakpoint on the line there, Up raises it (pending until Enter, one undo step); Shift+Tab
    // selects the one before, Right moves it a grid step, Ctrl+Z puts it back and selects it
    // again; a typed value sets it; Delete deletes it; Shift+Alt+Down shows the next parameter.
    {
      const gainBefore = await page.evaluate(() => JSON.stringify(ripple.song.tracks()[1].automation.gain));
      const undosBefore = await page.evaluate(() => ripple.song.undos.length);
      const p0 = await page.evaluate(() => ripple.song.tracks()[1].automation.gain[0]);
      pt = await spot(p0[0], 1, await page.evaluate((v) => ripple.L.autoY('gain', v), p0[1]));
      await page.waitForTimeout(600);
      await page.keyboard.down('Alt');
      await page.mouse.click(pt.x, pt.y);
      await page.keyboard.up('Alt');
      let fc = await page.evaluate(() => ripple.ui.autoFocus && { lane: ripple.ui.autoFocus.lane, at: ripple.ui.autoFocus.at, sel: ripple.ui.autoFocus.sel });
      assert.deepEqual(fc, { lane: 1, at: p0[0], sel: 0 }, 'Alt+click selects the breakpoint');
      assert.equal(await page.evaluate(() => JSON.stringify(ripple.song.tracks()[1].automation.gain)), gainBefore, 'Alt+click adds nothing');
      await page.keyboard.press('Escape');
      assert.equal(await page.evaluate(() => ripple.ui.autoFocus.sel), null, 'Escape deselects');
      // The marker a grid step on: later, on a grid line (a 1/16 of a beat or coarser), at most a bar on.
      await page.keyboard.press('ArrowRight');
      const step = await page.evaluate((t0) => {
        const map = ripple.L.tempoMapOf(ripple.song.room), at = ripple.ui.autoFocus.at, b = ripple.L.beatAt(map, at);
        return { at, onGrid: Math.abs(b * 16 - Math.round(b * 16)) < 1e-6, beats: b - ripple.L.beatAt(map, t0) };
      }, p0[0]);
      assert.ok(step.at > p0[0] && step.onGrid && step.beats <= 4 + 1e-9, `the marker steps along the grid: ${JSON.stringify(step)}`);
      await page.keyboard.press('ArrowRight');
      const at2 = await page.evaluate(() => ripple.ui.autoFocus.at);
      const line = await page.evaluate((t) => ripple.L.autoY('gain', ripple.L.valueAt(ripple.song.tracks()[1].automation.gain, t)), at2);
      await page.keyboard.press('Enter');
      assert.equal(await page.evaluate(() => ripple.ui.autoFocus.sel), 1, 'Enter makes a breakpoint and selects it');
      for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowUp');
      assert.equal(await page.evaluate(() => ripple.song.tracks()[1].automation.gain.length), 2, 'pending until Enter');
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => ripple.song.tracks()[1].automation.gain.length === 3);
      const made = await page.evaluate(() => ripple.song.tracks()[1].automation.gain[1]);
      assert.ok(Math.abs(made[0] - at2) < 0.001, `at the marker: ${made[0]} vs ${at2}`);
      const rose = (await page.evaluate((v) => ripple.L.autoY('gain', v), made[1])) - line;
      assert.ok(Math.abs(rose - 0.05) < 1e-6, `five steps of 1% up: ${rose}`);
      assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Edit automation point');
      assert.equal(await page.evaluate(() => ripple.song.undos.length), undosBefore + 1, 'one undo step');
      await page.waitForFunction(() => JSON.parse(ripple.song.autoPlaced.get('1:0') || '[]').length === 3, null, { timeout: 3000 });
      // Shift+Tab: the breakpoint before the marker; Right moves it a grid step; Enter commits.
      await page.keyboard.press('Shift+Tab');
      fc = await page.evaluate(() => ({ sel: ripple.ui.autoFocus.sel, at: ripple.ui.autoFocus.at }));
      assert.deepEqual(fc, { sel: 0, at: p0[0] });
      await page.keyboard.press('ArrowRight');
      await page.keyboard.press('Enter');
      await page.waitForFunction((t) => ripple.song.tracks()[1].automation.gain[0][0] > t, p0[0]);
      const moved = await page.evaluate(() => ripple.song.tracks()[1].automation.gain[0]);
      assert.ok(Math.abs(moved[0] - step.at) < 0.001 && moved[1] === p0[1], `moved a grid step, value kept: ${moved} vs ${step.at}`);
      // Ctrl+Z: back where it was, and selected again.
      await page.keyboard.press('Control+Z');
      await page.waitForFunction((t) => ripple.song.tracks()[1].automation.gain[0][0] === t, p0[0]);
      assert.equal(await page.evaluate(() => ripple.ui.autoFocus.sel), 0, 'undo selects the breakpoint again');
      // A typed value: -6 dB.
      await page.keyboard.type('-6');
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => Math.abs(ripple.song.tracks()[1].automation.gain[0][1] - 10 ** (-6 / 20)) < 1e-9);
      // Delete: the selected one goes.
      await page.keyboard.press('Tab');
      assert.equal(await page.evaluate(() => ripple.ui.autoFocus.sel), 1, 'Tab from the marker on a breakpoint: the next one');
      await page.keyboard.press('Delete');
      await page.waitForFunction(() => ripple.song.tracks()[1].automation.gain.length === 2);
      assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Delete automation point');
      // The lane's parameter from the keys: the next of all of them (pan), then back.
      await page.keyboard.press('Shift+Alt+ArrowDown');
      assert.equal(await page.evaluate(() => ripple.ui.autoKeys.get(1)), 'pan');
      await page.keyboard.press('Shift+Alt+ArrowUp');
      assert.equal(await page.evaluate(() => ripple.ui.autoKeys.get(1)), 'gain');
      await page.keyboard.press('Escape');
      assert.equal(await page.evaluate(() => ripple.ui.autoFocus), null, 'Escape leaves the lane');
      while (await page.evaluate((n) => ripple.song.undos.length > n, undosBefore)) { await page.keyboard.press('Control+Z'); await page.waitForTimeout(60); }
      assert.equal(await page.evaluate(() => JSON.stringify(ripple.song.tracks()[1].automation.gain)), gainBefore, 'all undone');
    }
    await page.keyboard.press('Shift+A');

    // Automation recording: Automation Arm on, record (no track armed: automation only), drag
    // track 3's volume knob: its moves become a thinned envelope, one undo step, and the lane
    // shows it. Then, out of recording, a hand on it overrides it (greyed, the engine stops
    // playing it) until Re-enable Automation.
    await page.evaluate(() => { for (const l of [...ripple.ui.armed]) ripple.engine.arm(l, false); ripple.ui.armed.clear(); });
    await barClick(page, '#auto-arm');
    assert.ok(await page.evaluate(() => document.getElementById('auto-arm').classList.contains('on')));
    await page.keyboard.press('Home');
    await page.evaluate(() => ripple.commands.run('record'));
    await page.waitForFunction(() => ripple.ui.playing && ripple.ui.recording && !(ripple.engine.status.counting > 0) && ripple.engine.position() > 4800, null, { timeout: 8000 });
    const knob3 = await page.evaluate(() => { const r = document.querySelectorAll('.head')[2].querySelector('.vol').getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; });
    const undos0 = await page.evaluate(() => ripple.song.undos.length);
    await page.mouse.move(knob3.x, knob3.y);
    await page.mouse.down();
    for (let i = 1; i <= 12; i++) { await page.mouse.move(knob3.x, knob3.y - i * 4); await page.waitForTimeout(40); }
    await page.mouse.up();
    await page.waitForFunction(() => ripple.song.tracks()[2].automation.gain?.length >= 2, null, { timeout: 3000 });
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Record automation');
    assert.equal(await page.evaluate(() => ripple.song.undos.length), undos0 + 1, 'one undo step');
    const autoWritten = await page.evaluate(() => ripple.song.tracks()[2].automation.gain);
    assert.ok(autoWritten.length < 12, `thinned: ${autoWritten.length} points`);
    assert.ok(autoWritten.at(-1)[1] > autoWritten[0][1], 'it went up');
    assert.equal(await page.evaluate(() => ripple.ui.autoKeys.get(2)), 'gain', 'the lane shows what was written');
    await page.waitForFunction(() => ripple.song.autoPlaced.has('2:0'));
    await page.keyboard.press('Space');
    await page.waitForFunction(() => !ripple.ui.playing && !ripple.ui.recording);
    await barClick(page, '#auto-arm');
    // Out of recording: an override.
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.ui.playing);
    await page.mouse.move(knob3.x, knob3.y);
    await page.mouse.down();
    await page.mouse.move(knob3.x, knob3.y + 10, { steps: 3 });
    await page.mouse.up();
    await page.waitForFunction(() => document.querySelectorAll('.head')[2].querySelector('.vol').classList.contains('overridden'), null, { timeout: 3000 });
    assert.ok(await page.evaluate(() => !ripple.song.autoPlaced.has('2:0')), 'the engine stops playing it');
    assert.ok(await page.evaluate(() => !document.getElementById('reenable').disabled));
    await barClick(page, '#reenable');
    await page.waitForFunction(() => ripple.song.autoPlaced.has('2:0') && !document.querySelectorAll('.head')[2].querySelector('.vol').classList.contains('overridden'), null, { timeout: 3000 });
    await page.keyboard.press('Space');
    await page.waitForFunction(() => !ripple.ui.playing);
    // Undo the override's own volume change and the written pass.
    while (await page.evaluate(() => !!ripple.song.tracks()[2].automation.gain)) {
      await page.keyboard.press('Control+Z');
      await page.waitForTimeout(100);
    }

    // Capture Automation (Live 13): playing, not recording, Automation Arm off, a hand on track
    // 3's volume; Ctrl+Alt+A writes the moves as its automation, one undo step.
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.ui.playing && ripple.engine.position() > 4800);
    await page.mouse.move(knob3.x, knob3.y);
    await page.mouse.down();
    for (let i = 1; i <= 10; i++) { await page.mouse.move(knob3.x, knob3.y - i * 4); await page.waitForTimeout(40); }
    await page.mouse.up();
    assert.ok(await page.evaluate(() => !ripple.song.tracks()[2].automation.gain), 'nothing written yet');
    const capUndos = await page.evaluate(() => ripple.song.undos.length);
    await page.keyboard.press('Control+Alt+a');
    await page.waitForFunction(() => ripple.song.tracks()[2].automation.gain?.length >= 2, null, { timeout: 3000 });
    assert.equal(await page.evaluate(() => ripple.song.undos.at(-1).label), 'Capture automation');
    assert.equal(await page.evaluate(() => ripple.song.undos.length), capUndos + 1, 'one undo step');
    const captured = await page.evaluate(() => ripple.song.tracks()[2].automation.gain);
    assert.ok(captured.at(-1)[1] > captured[0][1], 'it went up, as the knob did');
    assert.equal(await page.evaluate(() => ripple.ui.autoKeys.get(2)), 'gain', 'the lane shows what was captured');
    await barClick(page, '#capture-auto'); // nothing new since: a toast, no change
    assert.equal(await page.evaluate(() => ripple.song.undos.length), capUndos + 1);
    await page.keyboard.press('Space');
    await page.waitForFunction(() => !ripple.ui.playing);
    while (await page.evaluate(() => !!ripple.song.tracks()[2].automation.gain || ripple.song.undos.at(-1)?.label === 'Volume')) {
      await page.keyboard.press('Control+Z');
      await page.waitForTimeout(100);
    }

    // Sections: Flowstate's markers show in the strip under the bar numbers; a click jumps to
    // one, double-click on empty strip adds one and names it, dragging a mark moves it.
    const secs = await page.evaluate(() => ripple.song.room.markers.length);
    const strip = (t) => page.evaluate((t) => { const r = document.getElementById('ink').getBoundingClientRect(); return { x: r.left + ripple.view.x(t), y: r.top + 41 }; }, t);
    let sp = await strip(2.5);
    await page.mouse.dblclick(sp.x, sp.y);
    await page.waitForSelector('input.section-name');
    await page.keyboard.type('Hook');
    await page.keyboard.press('Enter');
    await page.waitForFunction((n) => ripple.song.room.markers.length === n + 1 && ripple.song.room.markers.some((m) => m.name === 'Hook'), secs);
    const hookT = await page.evaluate(() => ripple.song.room.markers.find((m) => m.name === 'Hook').t);
    sp = await strip(hookT);
    const sq = await strip(hookT + 2);
    await page.mouse.move(sp.x, sp.y);
    await page.mouse.down();
    await page.mouse.move(sq.x, sq.y, { steps: 4 });
    await page.mouse.up();
    await page.waitForFunction((t) => ripple.song.room.markers.find((m) => m.name === 'Hook').t > t + 1, hookT);
    sp = await strip(hookT + 2.3);
    await page.mouse.click(sp.x, sp.y);
    await page.waitForFunction(() => Math.abs(ripple.engine.status.position / 48000 - ripple.song.room.markers.find((m) => m.name === 'Hook').t) < 0.01);

    // The master chain: Ctrl+M shows it; the limiter switches on (one undo step), and playing
    // measures the loudness of what leaves.
    await page.keyboard.press('Control+m');
    await page.waitForSelector('#devices .device.limiter');
    await page.click('#devices .device.limiter .dev-on');
    await page.waitForFunction(() => ripple.song.room.master?.limiter?.on === true);
    await page.keyboard.press('Home');
    await page.keyboard.press('Space');
    await page.waitForFunction(() => Number.isFinite(ripple.engine.status.loudness[0]), null, { timeout: 5000 });
    await page.waitForFunction(() => /LUFS/.test(document.querySelector('#devices .loud b').textContent));
    // The spectrum of what leaves: 96 bands, something above the floor while it plays.
    await page.waitForFunction(async () => {
      const b = await ripple.engine.spectrum();
      return b?.length === 96 && Math.max(...b) > -70;
    }, null, { timeout: 5000, polling: 100 });
    assert.ok(await page.locator('#devices canvas.spec').isVisible());
    await page.keyboard.press('Space');
    assert.ok((await page.evaluate(() => ripple.song.renderJob(0, 1))).masterFx.limiter.on, 'export takes the chain');
    await page.keyboard.press('Control+Z');
    await page.waitForFunction(() => !ripple.song.room.master?.limiter?.on);

    // Groups: pick tracks 1 and 2 (click, Shift+click), Ctrl+G; the group plays them; fold it;
    // a compressor listens to another track; undo it all.
    await page.keyboard.press('Escape');
    await page.click('.head >> nth=0 >> .name');
    await page.click('.head >> nth=1 >> .name', { modifiers: ['Shift'] });
    const lanesBefore = await page.evaluate(() => ripple.song.clips().map((c) => [c.id, c.lane]));
    await page.keyboard.press('Control+g');
    await page.waitForFunction(() => ripple.song.tracks()[0].group === true);
    assert.deepEqual(await page.evaluate(() => [1, 2].map((l) => ripple.song.tracks()[l].output)), [0, 0]);
    assert.deepEqual(await page.evaluate(() => ripple.song.clips().map((c) => [c.id, c.lane])), lanesBefore.map(([id, l]) => [id, l + 1]), 'clips moved down with their tracks');
    await page.keyboard.press('Home');
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.engine.status.peaks?.[0] > 0.01, null, { timeout: 5000 });
    await page.keyboard.press('Space');
    await page.click('.head.group .fold');
    await page.waitForFunction(() => document.querySelectorAll('#head-rows .head[hidden]').length === 2);
    await page.click('#head-rows .head:not([hidden]) >> nth=1 >> .name'); // lane 3, under the folded group
    await page.waitForFunction(() => ripple.ui.lane === 3);
    // The panel may draw itself again while the choice is made: choose until it holds.
    const keyName = '2 ' + (await page.evaluate(() => ripple.song.tracks()[1].name));
    for (let i = 0; i < 10 && !(await page.evaluate(() => ripple.song.tracks()[3].sidechain.comp === 1)); i++) {
      await page.waitForSelector('#devices .device.comp .route select');
      await page.locator('#devices .device.comp .route select').first().selectOption({ label: keyName }).catch(() => {});
      await page.waitForTimeout(300);
    }
    await page.waitForFunction(() => ripple.song.tracks()[3].sidechain.comp === 1);
    // Undo the sidechain, the fold and the group, one step at a time (each lands before the next).
    for (const done of [() => ripple.song.tracks()[3].sidechain.comp == null, () => !ripple.song.tracks()[0].folded, () => !ripple.song.tracks()[0].group]) {
      // Undo until this step is gone: a retried choice can leave an extra step.
      await page.evaluate(() => document.activeElement?.blur()); // a select keeps its keys
      for (let tries = 0; ; tries++) {
        await page.waitForTimeout(300); // let the last change settle (slow CI machines)
        await page.keyboard.press('Control+z');
        try { await page.waitForFunction(done, null, { timeout: 2000 }); break; }
        catch (e) { if (tries >= 3) throw e; }
      }
    }
    assert.deepEqual(await page.evaluate(() => ripple.song.clips().map((c) => [c.id, c.lane])), lanesBefore);

    // Each compressor has its own sidechain: a second one on track 2 picks two tracks in its
    // own selects; the engine gets them as sidechain 1 (the first compressor hears itself),
    // and the device names that sidechain in its numbers.
    await page.click('#head-rows .head >> nth=1 >> .name');
    await page.waitForFunction(() => ripple.ui.lane === 1);
    const comp2 = await page.evaluate(async () => {
      let id;
      await ripple.testEdit('Add Compressor', (w, r) => { id = ripple.L.insertDevice(w, r, 1, 'comp').id; });
      return id;
    });
    const pickSource = async (nth, lane) => {
      const name = `${lane + 1} ` + (await page.evaluate((l) => ripple.song.tracks()[l].name, lane));
      for (let i = 0; i < 10 && !(await page.evaluate(([id, l]) => ripple.L.findDevice(ripple.song.tracks()[1].devices, id).sidechain.from.includes(l), [comp2, lane])); i++) {
        await page.locator(`#devices .device.comp >> nth=1 >> .sc-sources .route select >> nth=${nth}`).selectOption({ label: name }).catch(() => {});
        await page.waitForTimeout(300);
      }
    };
    await pickSource(0, 0);
    await pickSource(1, 2);
    const keyed = await page.evaluate((id) => {
      const t = ripple.song.tracks()[1];
      const m = ripple.L.devicesMessage(t.devices, ripple.engine.slotsOf(1));
      const slot = ripple.engine.slotsOf(1).slot(id);
      return { from: ripple.L.findDevice(t.devices, id).sidechain.from, keys: ripple.L.routeOf(t).keys[0], first: t.sidechain.comp, key: m.units.find((u) => u.slot === slot).floats[7] };
    }, comp2);
    assert.deepEqual(keyed, { from: [0, 2], keys: [0, 2, -1], first: null, key: 1 }, 'the second compressor hears tracks 1 and 3');
    assert.equal(await page.locator('#devices .device.comp >> nth=1 >> .sc-sources .route select').count(), 3, 'room for a third source');
    for (let i = 0; i < 6 && (await page.evaluate((id) => !!ripple.L.findDevice(ripple.song.tracks()[1].devices, id), comp2)); i++) {
      await page.evaluate(() => document.activeElement?.blur());
      await page.keyboard.press('Control+z');
      await page.waitForTimeout(300);
    }
    assert.equal(await page.evaluate((id) => ripple.L.findDevice(ripple.song.tracks()[1].devices, id), comp2), null, 'undone');

    // Session View: Tab opens the grid; an arrangement clip dragged onto a slot is copied in;
    // Enter launches it (the transport starts), 0 stops it at the next bar, and Back to
    // Arrangement gives the track back to the arrangement.
    if (await page.evaluate(() => ripple.ui.playing)) await page.keyboard.press('Space');
    await page.keyboard.press('Escape');
    await page.keyboard.press('Tab');
    await page.waitForSelector('#session:not([hidden]) .slot');
    // Tab: the grid alone, as Live's; Ctrl+Shift+F splits it above the arrangement (remembered),
    // so an arrangement clip can be dragged onto a slot below.
    assert.ok(await page.evaluate(() => document.body.classList.contains('session-full')), 'Tab: the grid in the arrangement\'s place');
    await page.keyboard.press('Control+Shift+F');
    assert.ok(await page.evaluate(() => !document.body.classList.contains('session-full') && getComputedStyle(document.querySelector('main')).display !== 'none'), 'split');
    assert.equal(await page.locator('.ses-head:not(.scenes)').count(), await page.evaluate(() => ripple.ui.tracks.length + ripple.song.returns().length), 'a column per track and per return');
    assert.equal(await page.locator('.scene').count(), 8, 'eight scenes');
    // The mixer under the clips (M19): a strip under each column and the master's, sticky at the
    // bottom; the activator mutes, the Mixer button hides it and shows it again.
    assert.equal(await page.locator('.ses-mix:not(.master)').count(), await page.evaluate(() => ripple.ui.tracks.length + ripple.song.returns().length), 'a mixer cell per column');
    assert.equal(await page.locator('.ses-mix.ret').count(), await page.evaluate(() => ripple.song.returns().length), 'a cell per return');
    assert.equal(await page.locator('.ses-mix.master').count(), 1);
    assert.equal(await page.evaluate(() => getComputedStyle(document.querySelector('.ses-mix')).position), 'sticky');
    const mixLane = await page.evaluate(() => Number(document.querySelector('.ses-mix:not(.master)').dataset.lane));
    await page.click('.ses-mix:not(.master) >> nth=0 >> .sm-act');
    await page.waitForFunction((l) => ripple.song.tracks()[l].mute === true, mixLane);
    await page.click('.ses-mix:not(.master) >> nth=0 >> .sm-act');
    await page.waitForFunction((l) => ripple.song.tracks()[l].mute === false, mixLane);
    const gainKnob = await page.locator('.ses-mix:not(.master) >> nth=0 >> .sm-gain').boundingBox();
    await page.mouse.move(gainKnob.x + gainKnob.width / 2, gainKnob.y + gainKnob.height / 2);
    await page.mouse.down();
    await page.mouse.move(gainKnob.x + gainKnob.width / 2, gainKnob.y + gainKnob.height / 2 + 24, { steps: 3 });
    await page.mouse.up();
    await page.waitForFunction((l) => ripple.song.tracks()[l].gain < 0.99, mixLane);
    await page.click('.ses-mixer-btn');
    await page.waitForFunction(() => !document.querySelector('.ses-mix'));
    await page.click('.ses-mixer-btn');
    await page.waitForSelector('.ses-mix.master');
    await page.evaluate(() => ripple.song.undo());
    // Envelope clips on returns (Live 13's): double-clicking an empty slot of return A makes one
    // and opens its envelopes; with its reverb's dry/wet drawn, it launches and the engine plays
    // it on the return (the returns' session in the status); then it is undone.
    {
      const RET = await page.evaluate(async () => (await import('/core/lite.js')).RETURN_LANE);
      const sc0 = await page.evaluate(() => ripple.L.sessionOf(ripple.song.room).scenes[0].id);
      const undos0 = await page.evaluate(() => ripple.song.undos.length);
      await page.dblclick(`.slot.ret[data-lane="${RET}"][data-scene="${sc0}"]`);
      await page.waitForFunction(({ RET, sc0 }) => ripple.song.room.session?.slots?.[RET]?.[sc0]?.kind === 'env', { RET, sc0 }, { timeout: 3000 });
      await page.waitForSelector('#clipenv:not([hidden])');
      assert.match(await page.textContent('#clipenv .roll-select'), /Reverb dry\/wet/, 'the return\'s devices are its envelopes');
      await page.evaluate(async ({ RET, sc0 }) => {
        const L = await import('/core/lite.js');
        const rev = ripple.song.returns()[0].devices.find((d) => d.kind === 'reverb');
        await ripple.testEdit('Clip envelope', (w, r) => L.updateSlot(w, r, RET, sc0, { envelopes: { [L.devKey(rev.id, 'mix')]: [[0, 0], [4, 1]] } }));
      }, { RET, sc0 });
      await page.click('#clipenv button:has-text("Close")');
      assert.ok(await page.locator(`.slot.ret.env[data-lane="${RET}"][data-scene="${sc0}"]`).count() === 1, 'shown as an envelope clip');
      await page.evaluate(({ RET, sc0 }) => ripple.session.launchSlotOf(RET, sc0), { RET, sc0 });
      await page.waitForFunction(() => ripple.engine.status.returnSession?.[0]?.playing?.scene === 0, null, { timeout: 5000 });
      await page.waitForFunction((RET) => !!ripple.session.state.get(RET)?.playing, RET, { timeout: 5000 });
      await page.waitForFunction((RET) => document.querySelector(`.slot.ret.playing[data-lane="${RET}"]`), RET, { timeout: 3000 });
      await page.evaluate(() => ripple.session.backToArrangement());
      if (await page.evaluate(() => ripple.ui.playing)) await page.keyboard.press('Space');
      await page.waitForFunction(() => !ripple.engine.status.returnSession?.[0]?.playing, null, { timeout: 5000 });
      while (await page.evaluate(() => ripple.song.undos.length) > undos0) await page.evaluate(() => ripple.song.undo());
      assert.equal(await page.evaluate(({ RET }) => ripple.song.room.session?.slots?.[RET] ?? null, { RET }), null, 'undone');
    }
    const drag = await page.evaluate(() => {
      const c = ripple.song.clips().find((k) => !k.midi && !ripple.ui.tracks[k.lane].instrument);
      ripple.view.scrollX = Math.max(0, c.at - 0.2);
      ripple.view.scrollY = Math.max(0, ripple.view.y(c.lane) + ripple.view.scrollY - 60);
      const r = document.getElementById('ink').getBoundingClientRect();
      const scene = ripple.song.room.session?.scenes?.[0]?.id || 'scene-1';
      const slot = document.querySelector(`.slot[data-lane="${c.lane}"][data-scene="${scene}"]`).getBoundingClientRect();
      return { id: c.id, lane: c.lane, scene, media: c.media, from: { x: r.left + ripple.view.x(c.at) + 12, y: r.top + ripple.view.y(c.lane) + 12 }, to: { x: slot.left + slot.width / 2, y: slot.top + slot.height / 2 } };
    });
    await page.waitForTimeout(100);
    await page.mouse.move(drag.from.x, drag.from.y);
    await page.mouse.down();
    await page.mouse.move(drag.to.x, drag.to.y, { steps: 12 });
    await page.mouse.up();
    await page.waitForFunction(({ lane, scene }) => !!ripple.song.room.session?.slots?.[lane]?.[scene], drag, { timeout: 5000 });
    const slotSaved = await page.evaluate(({ lane, scene }) => ripple.song.room.session.slots[lane][scene], drag);
    assert.equal(slotSaved.media, drag.media, 'the slot plays the clip\'s recording');
    assert.ok(await page.evaluate(({ id }) => ripple.song.clips().some((c) => c.id === id), drag), 'the clip stays in the arrangement');
    const slotSel = `.slot[data-lane="${drag.lane}"][data-scene="${drag.scene}"]`;
    await page.waitForSelector(`${slotSel}.full.sel`);
    await page.keyboard.press('Enter');
    await page.waitForSelector(`${slotSel}.playing`, { timeout: 5000 });
    assert.ok(await page.evaluate(() => ripple.ui.playing), 'launching starts the transport');
    await page.waitForTimeout(800);
    const progress = await page.evaluate((sel) => document.querySelector(`${sel} .bar`).style.transform, slotSel);
    assert.match(progress, /scaleX\(0\.[0-9]*[1-9]/, `it shows its progress (${progress})`);
    assert.ok(await page.evaluate((lane) => ripple.engine.status.peaks[lane] > 0, drag.lane), 'it sounds');
    assert.ok(await page.locator('.ses-back.lit').count(), 'Back to Arrangement lights');
    await page.keyboard.press('0');
    await page.waitForFunction((sel) => !document.querySelector(`${sel}.playing`), slotSel, { timeout: 6000 });
    assert.ok(await page.locator(`.ses-head.stopped`).count(), 'the track looks stopped');
    // Session essentials: a follow action (Next, 2 beats after it starts) launches the next
    // slot on its frame; a Gate clip plays while Enter is held; an armed track records into an
    // empty slot from the fake microphone, which then loops; Shift+F9 writes what plays into
    // the arrangement. Everything is undone afterwards.
    const undoMark = await page.evaluate(() => ripple.song.undos.length);
    const sc = await page.evaluate(() => ripple.song.room.session.scenes.map((x) => x.id));
    const lanePlays = (lane) => page.evaluate((l) => { const s = ripple.session.state.get(l); return s?.playing ? { scene: s.playing.scene, start: s.playing.start } : null; }, lane);
    const slotOf = (lane, scene) => `.slot[data-lane="${lane}"][data-scene="${scene}"]`;
    await page.keyboard.press('Control+c');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Control+v');
    await page.waitForFunction(({ lane, s }) => !!ripple.song.room.session.slots[lane]?.[s], { lane: drag.lane, s: sc[1] });
    await barSelect(page, '#quant', '1/4');
    await page.waitForFunction(() => ripple.song.room.session.quant === '1/4');
    const followOf = () => page.evaluate(({ lane, s }) => ripple.song.room.session.slots[lane][s].follow, { lane: drag.lane, s: sc[0] });
    await page.click(`${slotSel} .clip-name`);
    await page.waitForSelector('.ses-props [data-k=on]');
    await page.check('.ses-props [data-k=on]');
    await page.waitForFunction(({ lane, s }) => ripple.song.room.session.slots[lane][s].follow.on, { lane: drag.lane, s: sc[0] });
    await page.selectOption('.ses-props [data-k=linked]', 'unlinked');
    await page.waitForSelector('.ses-props [data-k=time]');
    await page.fill('.ses-props [data-k=time]', '0.2.0');
    await page.press('.ses-props [data-k=time]', 'Enter');
    await page.waitForFunction(({ lane, s }) => ripple.song.room.session.slots[lane][s].follow.time === 2, { lane: drag.lane, s: sc[0] });
    assert.deepEqual(await followOf().then((f) => [f.on, f.linked, f.time, f.a, f.chanceA]), [true, false, 2, 'next', 100]);
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-session-props.png') });
    await page.click(`${slotSel} .clip-name`);
    await page.keyboard.press('Enter');
    await page.waitForFunction(({ lane, s }) => ripple.session.state.get(lane)?.playing?.scene === s, { lane: drag.lane, s: sc[0] }, { timeout: 5000 });
    const twoBeats = await page.evaluate(() => Math.round(2 * (60 / ripple.song.tempo().bpm) * 48000));
    await page.waitForFunction((l) => !!ripple.session.state.get(l)?.queued, drag.lane, { timeout: 3000 });
    // Read once the engine's status shows the first clip playing (a status can briefly lack it).
    await page.waitForFunction(({ lane, s }) => ripple.session.state.get(lane)?.playing?.scene === s, { lane: drag.lane, s: sc[0] }, { timeout: 3000 });
    const firstPlay = await lanePlays(drag.lane);
    const waiting = await page.evaluate((l) => { const q = ripple.session.state.get(l).queued; return q && { scene: q.scene, at: q.at, auto: q.auto }; }, drag.lane);
    assert.deepEqual(waiting, { scene: sc[1], at: firstPlay.start + twoBeats, auto: true }, 'the follow action is sent ahead, for its frame');
    assert.equal(await page.locator(`${slotOf(drag.lane, sc[1])}.queued`).count(), 0, 'a follow action is not shown as waiting');
    await page.waitForFunction(({ lane, s }) => ripple.session.state.get(lane)?.playing?.scene === s, { lane: drag.lane, s: sc[1] }, { timeout: 6000 });
    const secondPlay = await lanePlays(drag.lane);
    assert.equal(secondPlay.start, firstPlay.start + twoBeats, `Next launched on time (${JSON.stringify([firstPlay, secondPlay])})`);
    await page.waitForSelector(`${slotOf(drag.lane, sc[1])}.playing`);
    // The session clock is the engine's: with the second slot following back to the first
    // (Previous, 2 beats), the chain goes on with no animation frames at all (they are held
    // back here), as the engine's status shows.
    await page.evaluate(async ({ lane, s }) => {
      const L = await import('/core/lite.js');
      await ripple.testEdit('Follow action', (w, r) => L.updateSlot(w, r, lane, s, { follow: { on: true, linked: false, time: 2, a: 'previous', chanceA: 100 } }));
    }, { lane: drag.lane, s: sc[1] });
    await page.waitForTimeout(400);
    await page.evaluate(({ lane, s }) => ripple.session.launchSlotOf(lane, s), { lane: drag.lane, s: sc[0] });
    await page.waitForFunction(({ lane }) => ripple.engine.status.session?.[lane]?.playing?.scene === 0, { lane: drag.lane }, { timeout: 5000 });
    const chain = await page.evaluate(async (lane) => {
      const raf = window.requestAnimationFrame, heldBack = [];
      window.requestAnimationFrame = (f) => { heldBack.push(f); return 0; };
      const seen = [];
      const t0 = performance.now();
      await new Promise((done) => {
        const id = setInterval(() => {
          const sc = ripple.engine.status.session?.[lane]?.playing?.scene ?? null;
          if (seen[seen.length - 1] !== sc) seen.push(sc);
          if (performance.now() - t0 > 3500) { clearInterval(id); done(); }
        }, 10);
      });
      const frames = heldBack.length;
      window.requestAnimationFrame = raf;
      for (const f of heldBack.splice(0)) raf(f);
      return { seen, frames };
    }, drag.lane);
    assert.ok(chain.seen.length >= 4 && chain.seen.every((x, i) => x === i % 2), `the follow chain runs in the engine, with no frames: ${JSON.stringify(chain)}`);
    await page.waitForFunction((l) => [0, 1].includes(ripple.session.state.get(l)?.playing ? ripple.song.room.session.scenes.findIndex((x) => x.id === ripple.session.state.get(l).playing.scene) : -1), drag.lane, { timeout: 5000 });
    // Scene tempo: the second scene has a tempo; launched while playing, the engine changes it on
    // the launch line keeping the beat (no jump in bar.beat), and the song takes it once it lands.
    const sceneBpm = await page.evaluate(async (s) => {
      const L = await import('/core/lite.js');
      const bpm = ripple.song.tempo().bpm + 30;
      await ripple.testEdit('Scene tempo', (w, r) => L.setSceneTempo(w, r, s, { bpm }));
      return bpm;
    }, sc[1]);
    const landing = await page.evaluate(async ({ s, bpm }) => {
      const L = await import('/core/lite.js');
      const was = ripple.song.tempo(), next = L.tempoAfter(was, { bpm });
      const mark = (ripple.engine.status.retimed || 0) + 1;
      const beats = [];
      const t0 = performance.now();
      ripple.session.launchSceneOf(s);
      await new Promise((done) => {
        const id = setInterval(() => {
          const st = ripple.engine.status, on = (st.retimed || 0) >= mark;
          beats.push([L.beatAt(L.tempoMap(on ? next : was), st.position / 48000), on]);
          if ((on && ripple.song.tempo().bpm === bpm) || performance.now() - t0 > 4000) { clearInterval(id); done(); }
        }, 5);
      });
      let jump = 0;
      for (let i = 1; i < beats.length; i++) jump = Math.max(jump, Math.abs(beats[i][0] - beats[i - 1][0]));
      return { landed: beats.some((b) => b[1]), song: ripple.song.tempo().bpm, jump, n: beats.length };
    }, { s: sc[1], bpm: sceneBpm });
    assert.ok(landing.landed && landing.song === sceneBpm, `the scene's tempo lands and the song takes it: ${JSON.stringify(landing)}`);
    assert.ok(landing.jump < 0.5, `the beat goes on through the scene's tempo change: ${JSON.stringify(landing)}`);
    await page.evaluate(async ({ lane, s }) => {
      const L = await import('/core/lite.js');
      await ripple.testEdit('Follow action', (w, r) => L.updateSlot(w, r, lane, s, { follow: { on: false } }));
    }, { lane: drag.lane, s: sc[1] });
    // Gate: the second slot plays while Enter is held.
    await page.click(`${slotOf(drag.lane, sc[1])} .clip-name`);
    await page.selectOption('.ses-props [data-k=mode]', 'gate');
    await page.waitForFunction(({ lane, s }) => ripple.song.room.session.slots[lane][s].launch.mode === 'gate', { lane: drag.lane, s: sc[1] });
    await page.click(`${slotOf(drag.lane, sc[1])} .clip-name`);
    await page.keyboard.press('0');
    await page.waitForFunction((l) => !ripple.session.state.get(l)?.playing, drag.lane, { timeout: 5000 });
    await page.keyboard.down('Enter');
    await page.waitForFunction(({ lane, s }) => ripple.session.state.get(lane)?.playing?.scene === s, { lane: drag.lane, s: sc[1] }, { timeout: 5000 });
    await page.waitForTimeout(700);
    assert.equal((await lanePlays(drag.lane))?.scene, sc[1], 'Gate: still playing while held');
    await page.keyboard.up('Enter');
    await page.waitForFunction((l) => !ripple.session.state.get(l)?.playing, drag.lane, { timeout: 5000 });
    // Record into a slot: arm track 4 and press its empty slot's record button in scene 3.
    const recLane = 3;
    await page.locator('.head').nth(recLane).click({ position: { x: 30, y: 14 } });
    await page.keyboard.press('a');
    await page.waitForFunction((l) => ripple.ui.armed.has(l), recLane, { timeout: 5000 });
    const recSel = slotOf(recLane, sc[2]);
    await page.waitForSelector(`${recSel}.armed`);
    await page.click(`${recSel} .go`);
    await page.waitForSelector(`${recSel}.recording`, { timeout: 5000 });
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-session-rec.png') });
    await page.waitForTimeout(1200);
    await page.click(`${recSel} .go`);
    await page.waitForFunction(({ l, s }) => ripple.session.state.get(l)?.playing?.scene === s, { l: recLane, s: sc[2] }, { timeout: 8000 });
    const recSlot = await page.evaluate(({ l, s }) => { const x = ripple.song.room.session.slots[l][s]; return { kind: x.kind, loop: x.loop, seconds: x.seconds, mime: ripple.song.files[x.media]?.mime, media: x.media, beat: 60 / ripple.song.tempo().bpm }; }, { l: recLane, s: sc[2] });
    assert.equal(recSlot.kind, 'audio');
    assert.equal(recSlot.mime, 'audio/wav');
    assert.ok(Number.isInteger(recSlot.loop) && recSlot.loop >= 2, `it ends on a quarter note: ${recSlot.loop} beats`);
    assert.ok(Math.abs(recSlot.seconds - recSlot.loop * recSlot.beat) < 0.002, `the take is the loop: ${JSON.stringify(recSlot)}`);
    await page.waitForSelector(`${recSel}.full.playing`);
    await page.waitForFunction((l) => ripple.engine.status.peaks[l] > 0, recLane, { timeout: 3000 });
    // Shift+F9: what plays is written into the arrangement as clips.
    const clipsBefore = await page.evaluate(() => ripple.song.clips().length);
    await page.keyboard.press('Shift+F9');
    await page.waitForFunction(() => ripple.session.arrangementRecording);
    await page.waitForTimeout(1500);
    await page.keyboard.press('Shift+F9');
    await page.waitForFunction((n) => ripple.song.clips().length > n, clipsBefore, { timeout: 5000 });
    const written = await page.evaluate((media) => ripple.song.clips().filter((c) => c.media === media).map((c) => [c.lane, c.at, c.len]), recSlot.media);
    assert.ok(written.length >= 1 && written.every((c) => c[0] === recLane), `the looping recording is in the arrangement: ${JSON.stringify(written)}`);
    // Back as it was.
    await page.locator('.head').nth(recLane).click({ position: { x: 30, y: 14 } });
    await page.keyboard.press('a');
    await page.waitForFunction((l) => !ripple.ui.armed.has(l), recLane);
    await page.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, undoMark);
    assert.equal(await page.evaluate(() => ripple.song.room.session.quant), '1');
    // Driven by the engine's own session status, not by time: a launch still waiting for its
    // bar is let land, then Back is pressed, and the engine's next statuses must show every
    // track off. If a launch from the steps above (the slot recording's loop) was still on its
    // way and lands after Back, the engine reports it playing again; Back is pressed once more,
    // as a person would.
    for (let i = 0; i < 4; i++) {
      await page.waitForFunction(() => ![...ripple.session.state.values()].some((s) => s.queued), null, { timeout: 20000 });
      await page.click('.ses-back');
      // The engine confirms every track off, or reports a launch that landed after Back.
      const off = await page.waitForFunction(() => {
        if ((ripple.engine.status.session || []).every((v) => !v || !(v.active || v.playing || v.next))) return 'off';
        return document.querySelector('.ses-back.lit') ? 'again' : false;
      }, null, { timeout: 20000 }).then((h) => h.jsonValue());
      if (off === 'off') break;
    }
    await page.waitForFunction(() => !document.querySelector('.ses-back.lit'), null, { timeout: 20000 });
    const stillOn = await page.evaluate(() => JSON.stringify([...ripple.session.state].filter(([, s]) => s.active || s.playing || s.queued)));
    assert.equal(await page.locator('.ses-back.lit').count(), 0, `back to the arrangement (still on: ${stillOn})`);
    await page.keyboard.press('Space');
    await page.keyboard.press('Tab');
    assert.ok(await page.evaluate(() => document.getElementById('session').hidden), 'Tab closes the grid');

    // Beat-locked transport: the tempo changed from the header while playing keeps bar.beat
    // where it was (the engine moves the frame instead), and the bar does not change.
    const bpmRun = await page.evaluate(async () => {
      const L = await import('/core/lite.js');
      const t = ripple.song.tempo(), map = L.tempoMap(t);
      ripple.engine.seek(Math.round(L.timeAt(map, 4 * t.beats + 1.2) * 48000));
      return { bpm: t.bpm, beats: t.beats };
    });
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.ui.playing && ripple.engine.status.playing !== false);
    const beatNow = () => page.evaluate(async () => { const L = await import('/core/lite.js'); return L.beatAt(L.tempoMap(ripple.song.tempo()), ripple.engine.status.position / 48000); });
    const kb0 = await beatNow();
    await page.fill('#bpm', String(bpmRun.bpm + 40));
    await page.press('#bpm', 'Enter');
    await page.waitForFunction((b) => ripple.song.tempo().bpm === b, bpmRun.bpm + 40);
    await page.waitForTimeout(150);
    const kb1 = await beatNow();
    assert.ok(kb1 - kb0 > 0 && kb1 - kb0 < 1.5, `the beat keeps going across a tempo change: ${kb0} → ${kb1}`);
    await page.waitForFunction(() => document.getElementById('barbeat').textContent.startsWith('5.'), null, { timeout: 2000 });
    await page.keyboard.press('Space');
    await page.keyboard.press('Control+z');
    await page.waitForFunction((b) => ripple.song.tempo().bpm === b, bpmRun.bpm);

    // Loop recording into take lanes: loop 2-4 s, record two passes and a bit on track 7, then
    // comp a range from the first take (drag across it, Enter) and step it to the next (↓).
    await page.keyboard.press('Control+l');
    await page.waitForFunction(() => ripple.song.loop().on);
    await page.locator('.head').nth(6).click({ position: { x: 30, y: 14 } });
    await page.evaluate(() => ripple.engine.seek(2 * 48000));
    await page.keyboard.press('a');
    await page.waitForFunction(() => ripple.ui.armed.has(6), null, { timeout: 5000 });
    await page.keyboard.press('r');
    await page.waitForTimeout(4700);
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.ui.takeGroups.some((g) => g.lane === 6), null, { timeout: 8000 });
    const group = await page.evaluate(() => {
      const g = ripple.ui.takeGroups.find((x) => x.lane === 6);
      return { origin: g.origin, length: g.length, takes: g.takes.length, ranges: g.ranges.map((r) => [r.from, r.to, g.takes.findIndex((t) => t.id === r.take)]), lanes: ripple.song.tracks()[6].takeLanes };
    });
    assert.ok(group.takes >= 2, `two passes at least: ${JSON.stringify(group)}`);
    assert.ok(Math.abs(group.origin - 2) < 1e-6 && Math.abs(group.length - 2) < 0.01, `takes span the loop: ${JSON.stringify(group)}`);
    assert.deepEqual(group.ranges, [[group.origin, group.origin + group.length, group.takes - 1]], 'the last take plays');
    assert.ok(group.lanes, 'the take lanes show');
    assert.equal(await page.locator('.take-head').count(), group.takes, 'a lane per take');
    if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-takes.png') });
    // Bring the take lanes into view above the return tracks (wheel over the timeline).
    const ink = await page.locator('#ink').boundingBox();
    await page.mouse.move(ink.x + 200, ink.y + 40);
    for (let i = 0; i < 10; i++) {
      const low = await page.evaluate(() => { const r = document.getElementById('ink').getBoundingClientRect(); return r.top + ripple.view.y(6) + 72 + 30 > r.bottom; });
      if (!low) break;
      await page.mouse.wheel(0, 60);
      await page.waitForTimeout(50);
    }
    const lane0 = await page.evaluate(() => {
      const r = document.getElementById('ink').getBoundingClientRect();
      const y = r.top + ripple.view.y(6) + 72 + 15;
      return { x0: r.left + ripple.view.x(2.5), x1: r.left + ripple.view.x(3), y };
    });
    await page.mouse.move(lane0.x0, lane0.y);
    await page.mouse.down();
    await page.mouse.move(lane0.x1, lane0.y, { steps: 6 });
    await page.mouse.up();
    assert.equal(await page.evaluate(() => ripple.ui.takeSel?.take), 0, 'a range of the first take is selected');
    await page.keyboard.press('Enter');
    const comped = () => page.evaluate(() => {
      const g = ripple.ui.takeGroups.find((x) => x.lane === 6);
      return g.ranges.map((r) => [Math.round(r.from * 100) / 100, Math.round(r.to * 100) / 100, g.takes.findIndex((t) => t.id === r.take)]);
    });
    await page.waitForFunction(() => ripple.ui.takeGroups.find((x) => x.lane === 6).ranges.length === 3);
    const last = group.takes - 1;
    assert.deepEqual(await comped(), [[2, 2.5, last], [2.5, 3, 0], [3, 4, last]], 'Enter comps the range');
    assert.equal(await page.evaluate(() => ripple.song.clips().filter((c) => c.lane === 6).length), 3, 'three segments in the main lane');
    await page.keyboard.press('ArrowDown');
    await page.waitForFunction(() => ripple.ui.takeSel?.take === 1);
    await page.waitForTimeout(200);
    const stepped = await comped();
    assert.deepEqual(stepped[1], [2.5, 3, 1], `↓ picks the next take: ${JSON.stringify(stepped)}`);
    await page.keyboard.press('Control+Alt+U');
    await page.waitForFunction(() => !ripple.song.tracks()[6].takeLanes);
    assert.equal(await page.locator('.take-head').count(), 0, 'Ctrl+Alt+U hides them');
    // Back as it was: undo the lanes, the comps and the recording; disarm; loop off.
    for (let i = 0; i < 4; i++) { await page.keyboard.press('Control+z'); await page.waitForTimeout(150); }
    await page.waitForFunction(() => !ripple.ui.takeGroups.length);
    await page.keyboard.press('Escape');
    await page.keyboard.press('a');
    await page.keyboard.press('Control+l');
    await page.waitForFunction(() => !ripple.song.loop().on && !ripple.ui.armed.size);

    // Routing (M17): track 4 takes Audio From track 1 (Kick) in the mixer, is armed and records
    // the kick's output, not the interface; then the punch locators (the loop brace's ends,
    // loop off) hold a longer recording to the span between them.
    const peakOf = (lane) => page.evaluate((lane) => {
      const c = ripple.song.clips().filter((x) => x.lane === lane).sort((a, b) => a.at - b.at)[0];
      if (!c) return null;
      const bytes = Uint8Array.from(atob(ripple.song.files[c.media].data), (ch) => ch.charCodeAt(0));
      let at = 12;
      while (at < bytes.length - 8 && String.fromCharCode(...bytes.slice(at, at + 4)) !== 'data') at += 8 + new DataView(bytes.buffer).getUint32(at + 4, true);
      const f = new Float32Array(bytes.buffer.slice(at + 8, at + 8 + (new DataView(bytes.buffer).getUint32(at + 4, true) & ~3)));
      return { at: c.at, len: c.len, peak: f.reduce((m, v) => Math.max(m, Math.abs(v)), 0) };
    }, lane);
    await page.keyboard.press('Control+Alt+m');
    await page.waitForSelector('#mixer .strip');
    const fromSel = page.locator('#mixer .strip.track').nth(3).locator('.io-in select');
    assert.equal(await page.evaluate(() => ripple.song.clips().filter((c) => c.lane === 3).length), 0, 'track 4 starts empty');
    const kickOption = await fromSel.evaluate((s) => [...s.options].find((o) => o.text.startsWith('1 ')).value);
    await fromSel.selectOption(kickOption);
    await page.waitForFunction(() => ripple.song.tracks()[3].input?.from === 0);
    assert.equal(await page.locator('#mixer .strip.track').nth(3).locator('.io-tap select').count(), 1, 'the tap choice shows');
    await page.keyboard.press('Alt+m');
    await page.locator('.head').nth(3).click({ position: { x: 30, y: 14 } });
    await page.keyboard.press('Home');
    await page.keyboard.press('a');
    await page.waitForFunction(() => ripple.ui.armed.has(3), null, { timeout: 5000 });
    await page.keyboard.press('r');
    await page.waitForTimeout(1500);
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.song.clips().some((c) => c.lane === 3), null, { timeout: 5000 });
    const routed = await peakOf(3);
    assert.ok(routed.at < 0.2 && routed.len > 0.8, `recorded from the playhead: ${JSON.stringify(routed)}`);
    assert.ok(routed.peak > 0.05, `track 4 recorded the kick: ${JSON.stringify(routed)}`);
    await page.keyboard.press('Control+z');
    await page.waitForFunction(() => !ripple.song.clips().some((c) => c.lane === 3));
    // Punch: the loop brace on 0.5-1.5 s (loop off), Punch-In and Punch-Out on, record 2.2 s.
    await page.evaluate(() => ripple.testEdit('Loop', (w, r) => ripple.L.setLoop(w, r, { start: 0.5, end: 1.5, on: false })));
    // The punch toggles live in the loop settings (the ▾ by the loop button).
    await page.click('#loop-more');
    await page.click('label:has(#punch-in)');
    await page.click('label:has(#punch-out)');
    await page.waitForFunction(() => ripple.song.loop().punchIn && ripple.song.loop().punchOut && !ripple.song.loop().on);
    assert.ok(await page.evaluate(() => document.getElementById('punch-in').checked && document.getElementById('loop-more').classList.contains('punch-on')), 'the punch toggles are on');
    await page.keyboard.press('Escape');
    await page.evaluate(() => ripple.engine.seek(0));
    await page.keyboard.press('r');
    await page.waitForTimeout(2200);
    await page.keyboard.press('Space');
    await page.waitForFunction(() => ripple.song.clips().some((c) => c.lane === 3), null, { timeout: 5000 });
    const punched = await peakOf(3);
    assert.ok(Math.abs(punched.at - 0.5) < 0.02 && Math.abs(punched.len - 1) < 0.02, `held to the punch locators: ${JSON.stringify(punched)}`);
    // Back as it was: the take, the punch, the loop and the routing undone; disarmed.
    for (let i = 0; i < 5; i++) { await page.keyboard.press('Control+z'); await page.waitForTimeout(120); }
    await page.keyboard.press('a');
    await page.waitForFunction(() => !ripple.ui.armed.size && ripple.song.tracks()[3].input?.from == null && !ripple.song.loop().punchIn);

    // Export the whole song as 16-bit FLAC.
    const download = page.waitForEvent('download');
    await page.keyboard.press('Control+Shift+R');
    await page.selectOption('#export-format', 'mp3-320');
    await page.selectOption('#export-loudness', '-14');
    await page.check('#export-draft');
    await page.click('#export-go');
    const file = await download;
    assert.match(file.suggestedFilename(), /^Demo song\.mp3$/);
    const ex = await page.evaluate(() => ripple.lastExport);
    assert.ok(ex.bytes > 10000 && ex.peak > 0.05, JSON.stringify(ex));
    assert.ok(Math.abs(ex.lufs + 14) < 0.35 && 20 * Math.log10(ex.truePeak) <= -0.95, `mastered to -14 LUFS: ${JSON.stringify(ex)}`);
    await page.waitForFunction(() => ripple.song.room.finished?.mime === 'audio/mpeg' && ripple.song.files[ripple.song.room.finished.media]);

    // Stems: every track with clips, each its own 32-bit float WAV, in one .zip, rendered in one
    // pass tapped after the faders; each has its track's sound.
    const zipped = page.waitForEvent('download');
    await page.keyboard.press('Control+Shift+R');
    await page.selectOption('#export-format', 'wav-32');
    await page.selectOption('#export-track', 'all');
    await page.fill('#export-name', '{song} - {track}');
    await page.click('#export-go');
    const zipFile = await zipped;
    assert.match(zipFile.suggestedFilename(), /^Demo song stems\.zip$/);
    const { unzip } = await import(require('node:url').pathToFileURL(require('node:path').join(__dirname, '../app/web/lite/zip.js')).href);
    const stems = unzip(new Uint8Array(require('node:fs').readFileSync(await zipFile.path())));
    const expected = await page.evaluate(() => [
      ...[...new Set(ripple.song.clips().map((c) => c.lane))].sort((a, b) => a - b).map((l) => `Demo song - ${ripple.song.tracks()[l].name}.wav`),
      ...ripple.song.returns().filter((r, i) => ripple.song.tracks().some((t) => !t.mute && t.sends[i] > 0)).map((r) => `Demo song - ${r.key} ${r.name}.wav`),
    ]);
    assert.deepEqual(stems.map((f) => f.name), expected, 'a file a track with clips, and a return something is sent to');
    for (const f of stems) {
      const dv = new DataView(f.bytes.buffer, f.bytes.byteOffset, f.bytes.byteLength);
      let peak = 0;
      for (let i = 44; i + 4 <= f.bytes.length; i += 4) peak = Math.max(peak, Math.abs(dv.getFloat32(i, true)));
      assert.ok(peak > 0.01 && peak < 4, `${f.name} sounds: ${peak}`);
    }
    await page.evaluate(() => { document.getElementById('export-track').value = 'master'; });

    // The render matrix: two ranges (the song and a section) × the master and two tracks, every
    // file in one .zip, named by range and track; what was ticked is kept with the song.
    const mxZip = page.waitForEvent('download');
    await page.keyboard.press('Control+Shift+R');
    await page.check('#export-matrix');
    assert.ok(await page.isHidden('#export-track'), 'the matrix stands in for the track and range');
    const secKey = await page.evaluate(() => `section:${ripple.L.sectionsOf(ripple.song.room).find((x) => x.name === 'Intro').id}`);
    const lanes = await page.evaluate(() => [...new Set(ripple.song.clips().map((c) => c.lane))].sort((a, b) => a - b).slice(0, 2));
    await page.check(`#export-mx-ranges input[data-key="song"]`);
    await page.check(`#export-mx-ranges input[data-key="${secKey}"]`);
    await page.check(`#export-mx-sources input[data-key="master"]`);
    for (const l of lanes) await page.check(`#export-mx-sources input[data-key="track:${l}"]`);
    assert.match(await page.textContent('#export-mx-count'), /^6 files: 2 ranges × 3 tracks/);
    await page.selectOption('#export-format', 'wav-16');
    await page.selectOption('#export-loudness', 'none');
    await page.fill('#export-name', '{range} - {track}');
    await page.click('#export-go');
    const mxFile = await mxZip;
    assert.match(mxFile.suggestedFilename(), /^Demo song renders\.zip$/);
    const mxFiles = unzip(new Uint8Array(require('node:fs').readFileSync(await mxFile.path())));
    const names = await page.evaluate((ls) => ls.map((l) => ripple.song.tracks()[l].name), lanes);
    assert.deepEqual(mxFiles.map((f) => f.name), ['Song - Master.wav', ...names.map((n) => `Song - ${n}.wav`), 'Intro - Master.wav', ...names.map((n) => `Intro - ${n}.wav`)]);
    const seconds = (f) => (f.bytes.length - 44) / 4 / 48000;
    const intro = await page.evaluate(() => { const s = ripple.L.sectionsOf(ripple.song.room); const i = s.findIndex((x) => x.name === 'Intro'); return s[i + 1].t - s[i].t; });
    assert.ok(Math.abs(seconds(mxFiles[3]) - intro) < 0.001, `the section runs to the next one: ${seconds(mxFiles[3])} s`);
    const keptMx = await page.evaluate(() => ripple.L.renderMatrixOf(ripple.song.room));
    assert.equal(keptMx.on, true);
    assert.deepEqual(keptMx.ranges.sort(), ['song', secKey].sort());
    assert.equal(keptMx.pattern, '{range} - {track}');
    // The next export opens on the matrix, ticks as they were; unticking it renders one file again.
    await page.keyboard.press('Control+Shift+R');
    assert.ok(await page.isChecked('#export-matrix') && await page.isChecked(`#export-mx-ranges input[data-key="${secKey}"]`));
    await page.uncheck('#export-matrix');
    await page.click('#export-cancel');

    // Export Tempo and Time Signatures (Live 13): with a tempo ramp and a 3/4 bar in the song,
    // the master comes with "<name> tempo.mid": no notes, the meter and tempo map over the
    // range, each bar line in it where the audio has that bar (within a millisecond), as long
    // as the audio. The choice is kept for the next export.
    {
      const undosBefore = await page.evaluate(() => ripple.song.undos.length);
      await page.evaluate(async () => {
        await ripple.testEdit('Tempo ramp', (w, r) => { ripple.L.addTempoPoint(w, r, 8, 150); ripple.L.setTempoRamp(w, r, 0, true); });
        await ripple.testEdit('Time signature', (w, r) => ripple.L.setTimeSig(w, r, 4, 3, 4));
      });
      const got = [];
      const onDl = (d) => got.push(d);
      page.on('download', onDl);
      await page.evaluate(() => ripple.commands.run('export'));
      await page.waitForSelector('#export-box', { state: 'visible' });
      await page.uncheck('#export-matrix');
      await page.selectOption('#export-format', 'wav-32');
      await page.selectOption('#export-loudness', 'none');
      await page.uncheck('#export-draft');
      await page.check('#export-tempo');
      await page.click('#export-go');
      await page.waitForFunction(() => ripple.lastExport?.tempo, null, { timeout: 60000 });
      await page.waitForFunction(() => document.getElementById('export-box').hidden);
      for (let i = 0; i < 50 && got.length < 2; i++) await page.waitForTimeout(100);
      page.off('download', onDl);
      got.sort((a, b) => (a.suggestedFilename().endsWith('.wav') ? 0 : 1) - (b.suggestedFilename().endsWith('.wav') ? 0 : 1));
      assert.deepEqual(got.map((d) => d.suggestedFilename()), ['Demo song.wav', 'Demo song tempo.mid'], 'the audio and its tempo map (in either order)');
      const smfMod = await import(require('node:url').pathToFileURL(require('node:path').join(__dirname, '../app/web/lite/smf.js')).href);
      const tmid = smfMod.parseSmf(new Uint8Array(require('node:fs').readFileSync(await got[1].path())));
      const wavLen = (require('node:fs').readFileSync(await got[0].path()).length - 44) / 8 / 48000;
      const secs = (tick) => { let sec = 0, at = 0, u = 500000; for (const e of tmid.tempos) { if (e.tick >= tick) break; sec += ((e.tick - at) / tmid.ppq) * u / 1e6; at = e.tick; u = e.uspq; } return sec + ((tick - at) / tmid.ppq) * u / 1e6; };
      assert.equal(tmid.tracks[0].events.length, 0, 'no notes');
      assert.ok(Math.abs(secs(tmid.tracks[0].end) - wavLen) < 0.002, `as long as the audio: ${secs(tmid.tracks[0].end)} vs ${wavLen} s`);
      const bars = await page.evaluate(() => {
        const map = ripple.L.tempoMapOf(ripple.song.room), b0 = ripple.L.beatAt(map, 0), out = [];
        for (let bar = 0; bar < 12; bar++) { const b = ripple.L.barBeatOf(map, bar); out.push({ b: b - b0, t: ripple.L.timeAt(map, b) }); }
        return out;
      });
      const worst = Math.max(...bars.map((x) => Math.abs(secs(Math.round(x.b * tmid.ppq)) - x.t)));
      assert.ok(worst < 0.001, `every bar where the audio has it: off by up to ${(worst * 1000).toFixed(3)} ms`);
      assert.ok(tmid.tempos.length > 8, `the ramp as steps: ${tmid.tempos.length} tempo events`);
      assert.deepEqual(tmid.sigs.map((g) => [g.num, g.den]), [[4, 4], [3, 4]], 'the meter, then the 3/4 bar');
      assert.equal(await page.evaluate(() => localStorage.getItem('ripple-lite:export-tempo')), '1', 'kept for the next export');
      await page.evaluate(() => localStorage.setItem('ripple-lite:export-tempo', '0'));
      while (await page.evaluate((n) => ripple.song.undos.length > n, undosBefore)) { await page.keyboard.press('Control+Z'); await page.waitForTimeout(60); }
    }

    // MIDI files: the song's MIDI as a type 1 file with its tempo map, then imported back as
    // new MIDI tracks (one undo takes the import away).
    const midiLane = await page.evaluate(() => {
      const used = new Set(ripple.song.clips().map((c) => c.lane));
      const lane = ripple.song.tracks().findIndex((t, l) => !used.has(l) && !t.group);
      ripple.testEdit('MIDI clip', (w, r) => { ripple.L.setTrack(w, r, lane, { instrument: ripple.L.synthOf(null) }); return ripple.L.addMidiClip(w, r, { lane, at: 0, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }, { p: 64, t: 1, d: 1, v: 90 }] }); });
      return lane;
    });
    assert.ok(midiLane >= 0);
    const midiDl = page.waitForEvent('download');
    await page.evaluate(() => ripple.commands.run('export-midi-song'));
    const midiFile = await midiDl;
    assert.match(midiFile.suggestedFilename(), /^Demo song\.mid$/);
    const midiBytes = require('node:fs').readFileSync(await midiFile.path());
    assert.equal(midiBytes.subarray(0, 4).toString('latin1'), 'MThd');
    assert.equal(midiBytes.readUInt16BE(8), 1, 'type 1');
    const midiBefore = await page.evaluate(() => ({ midi: ripple.L.midiClipsOf(ripple.song.world, ripple.song.roomId).length, undo: ripple.song.undos.length }));
    await page.setInputFiles('#midi-file', { name: 'back.mid', mimeType: 'audio/midi', buffer: midiBytes });
    await page.waitForFunction((n) => ripple.L.midiClipsOf(ripple.song.world, ripple.song.roomId).length > n, midiBefore.midi);
    const imp = await page.evaluate(() => ripple.lastMidiImport);
    assert.ok(imp.tracks >= 1 && imp.notes > 0 && imp.tempo, JSON.stringify(imp));
    assert.equal(await page.evaluate(() => ripple.song.undos.length), midiBefore.undo + 1, 'one undo step');
    // Each imported part's track plays an instrument (Rust's setTrackInstrument in the same step).
    assert.ok(await page.evaluate((n) => ripple.L.midiClipsOf(ripple.song.world, ripple.song.roomId).slice(n).every((c) => ripple.song.tracks()[c.lane]?.instrument), midiBefore.midi), 'imported tracks are instrument tracks');
    await page.keyboard.press('Control+z');
    await page.waitForFunction((n) => ripple.L.midiClipsOf(ripple.song.world, ripple.song.roomId).length === n, midiBefore.midi);
    await page.evaluate(() => ripple.song.undo()); // the MIDI clip

    // The browser (Ctrl+Alt+B): search "Bass" finds the synth preset first; Enter loads it on the
    // selected track; a sample dragged onto the timeline lands as a clip; the factory kit loads
    // with a double-click and a sample dragged onto a pad loads there; selecting a sample previews
    // it; a device's Save makes a user preset, named in place.
    await page.evaluate(() => { ripple.view.scrollY = 0; ripple.view.scrollX = 0; });
    await page.locator('.head').nth(3).click({ position: { x: 30, y: 14 } });
    await page.keyboard.press('Control+Alt+b');
    await page.waitForSelector('#browser:not([hidden]) .br-row');
    await page.keyboard.press('Control+f');
    await page.keyboard.type('Bass');
    await page.waitForFunction(() => ripple.browser.rows[0]?.id === 'fp-Bass');
    assert.equal(await page.locator('.br-row:not([hidden])').first().locator('.br-name').textContent(), 'Bass');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => ripple.song.tracks()[3].instrumentKind === 'synth' && ripple.song.tracks()[3].instrument?.cutoff === 520);
    await page.fill('.br-search', 'snare');
    await page.waitForFunction(() => ripple.browser.rows[0]?.id === 'smp-snare');
    const clipsBeforeArr = await page.evaluate(() => ripple.song.clips().length);
    const inkBox = await page.locator('#ink').boundingBox();
    const dropAt = await page.evaluate(() => ({ x: ripple.view.x(4) + 5, y: ripple.view.y(5) + 30 }));
    await page.locator('.br-row[data-id="smp-snare"]').dragTo(page.locator('#ink'), { targetPosition: dropAt });
    await page.waitForFunction((n) => ripple.song.clips().length === n + 1, clipsBeforeArr);
    assert.ok(await page.evaluate(() => ripple.song.clips().some((c) => c.name === 'Snare' && c.lane === 5 && Math.abs(c.at - 4) < 0.01)), 'dropped on track 6 at bar 3');
    assert.ok(inkBox.width > 0);
    await page.locator('.head').nth(4).click({ position: { x: 30, y: 14 } });
    await page.fill('.br-search', 'ripple kit');
    await page.waitForFunction(() => ripple.browser.rows[0]?.id === 'fp-kit');
    await page.locator('.br-row[data-id="fp-kit"]').dblclick();
    await page.waitForFunction(() => ripple.song.tracks()[4].instrumentKind === 'drums' && ripple.song.tracks()[4].drums.pads[0].media === 'm-ripple-kick');
    await page.waitForSelector('.pad[data-note="40"]');
    await page.fill('.br-search', 'cowbell');
    // The Cowbell sample (the Drum Synth's Cowbell preset is found too).
    await page.waitForFunction(() => ripple.browser.rows.slice(0, 3).some((r) => r.id === 'smp-cowbell'));
    await page.locator('.br-row[data-id="smp-cowbell"]').dragTo(page.locator('.pad[data-note="40"]'));
    await page.waitForFunction(() => ripple.song.tracks()[4].drums.pads[4].name === 'Cowbell');
    await page.locator('.br-row[data-id="smp-cowbell"]').click();
    await page.waitForFunction(() => ripple.browser.preview.state.name === 'Cowbell');
    await page.waitForFunction(() => ripple.browser.preview.level() > 0.01);
    assert.equal(await page.textContent('.br-now'), '▶ Cowbell');

    // Drum programming (M26 W2): an empty Drum Rack on track 7 ranks Ripple Kit first for
    // "kit" (not the Drum Buss's Punchy Kit), with its name whole; its card loads a kit in one
    // click; Ctrl+Shift+M opens a clip folded to the pads, named, the lowest (Kick) at the
    // bottom; a hit drawn on the first row in view lands on that pad and is heard.
    {
      const undo0 = await page.evaluate(() => ripple.song.undos.length);
      assert.ok(await page.evaluate(() => ripple.song.tracks().length > 6 && !ripple.song.tracks()[6].instrument), 'track 7 is an audio track');
      await page.evaluate(() => { ripple.view.scrollY = 0; });
      await page.locator('.head').nth(6).click({ position: { x: 30, y: 14 } });
      await page.waitForFunction(() => ripple.ui.lane === 6);
      await page.click('#devices .inst-choice[data-kind="drums"]');
      await page.waitForSelector('#devices .device.drum-rack .drum-load-kit[data-kit="Ripple Kit"]', { timeout: 5000 });
      await page.fill('.br-search', 'kit');
      await page.waitForFunction(() => ripple.browser.rows[0]?.id === 'fp-kit');
      const first = page.locator('.br-row:not([hidden])').first().locator('.br-name');
      assert.equal(await first.textContent(), 'Ripple Kit');
      assert.ok(await first.evaluate((e) => e.scrollWidth <= e.clientWidth), 'the name is whole, the path gives way');
      assert.ok(await page.evaluate(() => ripple.browser.rows.findIndex((r) => r.id === 'fp-kit') < ripple.browser.rows.findIndex((r) => r.id === 'fpx-drumBuss-Punchy Kit')), 'the kit before the Drum Buss preset');
      await page.click('#devices .drum-load-kit[data-kit="Ripple Kit"]');
      await page.waitForFunction(() => ripple.L.topInstrument(ripple.song.tracks()[6].devices)?.chains.length === 11 && ripple.engine.sampled?.get(`pad${ripple.L.CHAIN_LANE + 6 * 128}:0`)?.sample >= 0, null, { timeout: 10000 });
      assert.equal(await page.evaluate(() => ripple.song.undos.length), undo0 + 2, 'the rack, then the kit in one step');
      await page.locator('.head').nth(6).click({ position: { x: 30, y: 14 } });
      await page.evaluate(() => ripple.engine.seek(0));
      await page.keyboard.press('Control+Shift+M');
      await page.waitForFunction(() => document.body.classList.contains('roll-open') && ripple.roll.fold === 'pads');
      const shownRows = await page.evaluate(() => ripple.roll.rowsShown());
      assert.ok(shownRows.length >= 4, `pads in view: ${JSON.stringify(shownRows)}`);
      assert.deepEqual([shownRows.at(-1).p, shownRows.at(-1).name], [36, 'Kick'], 'the kick at the bottom');
      assert.ok(shownRows.every((r, i) => i === 0 || r.p < shownRows[i - 1].p), 'the lowest at the bottom');
      const kitNames = await page.evaluate(() => ripple.L.topInstrument(ripple.song.tracks()[6].devices).chains.map((c) => c.name));
      assert.ok(shownRows.every((r) => kitNames.includes(r.name)), `each row named after its pad: ${shownRows.map((r) => r.name)}`);
      if (shot) await page.screenshot({ path: shot.replace(/\.png$/, '-drum-roll.png') });
      await page.keyboard.press('b');
      await page.mouse.click(shownRows[0].x + 12, shownRows[0].y);
      await page.keyboard.press('b');
      await page.waitForFunction(() => ripple.song.room.midi.find((c) => c.id === ripple.roll.id)?.notes.length === 1);
      const hit = await page.evaluate(() => { const c = ripple.song.room.midi.find((x) => x.id === ripple.roll.id); return { p: c.notes[0].p, at: c.at }; });
      assert.equal(hit.p, shownRows[0].p, 'the hit is on the first row\'s pad');
      // Played from the clip's start, the pad is heard on the track (the peak measured).
      await page.evaluate((at) => { ripple.engine.seek(Math.round(at * 48000)); ripple.engine.status.peaks[6] = 0; }, hit.at);
      await page.keyboard.press('Escape');
      await page.keyboard.press('Space');
      const drumPeak = await page.evaluate(async () => {
        let top = 0;
        const t0 = performance.now();
        while (performance.now() - t0 < 1200) { top = Math.max(top, ripple.engine.status.peaks[6] || 0); await new Promise((r) => setTimeout(r, 15)); }
        return top;
      });
      await page.keyboard.press('Space');
      assert.ok(drumPeak > 0.02, `the drawn hit is heard: peak ${drumPeak}`);
      console.log(`  drum roll: rows ${shownRows.map((r) => r.name).join(', ')}; hit on ${shownRows[0].name}, peak ${drumPeak.toFixed(3)}`);
      while ((await page.evaluate(() => ripple.song.undos.length)) > undo0) await page.keyboard.press('Control+z');
      await page.waitForFunction(() => !ripple.song.tracks()[6].instrument);
    }
    await page.locator('.head').nth(3).click({ position: { x: 30, y: 14 } });
    await page.click('.device.synth .dev-save');
    await page.waitForSelector('input.br-rename');
    await page.keyboard.type('My Bass');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => [...ripple.browser.tree.nodes.values()].some((n) => n.user && n.kind === 'preset' && n.name === 'My Bass' && n.parent === 'inst-synth'));
    await page.keyboard.press('Control+Alt+b');
    await page.waitForFunction(() => !ripple.browser.open && !document.body.classList.contains('browser-open'));

    // A song handed over from Flowstate: a page on the same site opens Lite with ?from=flowstate
    // and answers its "ready" with the sample song's text.
    const opener = await browser.newPage();
    await opener.goto(new URL('../../core/samples/', url).href);
    const [lite] = await Promise.all([
      opener.context().waitForEvent('page'),
      opener.evaluate(async (target) => {
        const text = await (await fetch('demo.briktion')).text();
        const win = window.open(target, '_blank');
        window.addEventListener('message', (e) => {
          if (e.source === win && e.data?.type === 'ripple-lite:ready') win.postMessage({ type: 'ripple-lite:song', text, name: 'demo.briktion' }, '*');
        });
      }, `${url}?from=flowstate`),
    ]);
    lite.on('pageerror', (e) => errors.push(`handoff: ${e.message}`));
    await lite.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    assert.equal(await lite.evaluate(() => ripple.song.room.title), 'Demo song');

    // ---- MIDI recording and effects (M16), in a page of its own ----
    {
      const mctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      const m = await mctx.newPage();
      m.on('pageerror', (e) => errors.push(`midi: ${e.message}`));
      m.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`midi: ${x.text()}`); });
      await m.addInitScript(() => {
        const access = { inputs: new Map(), outputs: new Map(), onstatechange: null };
        Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
      });
      await m.goto(`${url}?demo`);
      await m.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
      const midiOn = (lane) => m.evaluate((lane) => ripple.song.room.midi?.filter((c) => c.lane === lane) || [], lane);
      // Track 5 an instrument track, selected and armed; the computer keyboard on.
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Instrument', (w, r) => { L.setTrack(w, r, 4, { instrument: L.synthOf(null) }); L.setTrack(w, r, 5, { instrument: L.synthOf(null) }); });
      });
      await m.click('.head >> nth=4 >> .name');
      await m.waitForFunction(() => ripple.ui.lane === 4);
      await m.evaluate(() => ripple.commands.run('arm'));
      await m.waitForFunction(() => ripple.ui.armed.has(4));
      await m.keyboard.press('Control+Shift+K');
      assert.ok(await m.evaluate(() => ripple.midi.state.computer));
      // Each key on its own beat of one schedule from the first: relative waits would add each
      // key's round trip to the browser to every gap (on a slow runner 10 ms or more, which
      // reads as a slower tempo than was played).
      const play = async (keys, gap) => {
        const t0 = Date.now();
        const at = (ms) => new Promise((r) => setTimeout(r, Math.max(0, t0 + ms - Date.now())));
        for (const [i, k] of [...keys].entries()) {
          await at(i * gap);
          await m.keyboard.down(k);
          await at(i * gap + gap / 2);
          await m.keyboard.up(k);
        }
        await at(keys.length * gap);
      };

      // Capture while stopped, in an empty song: its tempo comes from the playing (eighths at
      // 100 bpm), the clip is a new loop at the playhead.
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Empty', (w) => { for (const c of ripple.song.clips()) L.removeClip(w, c.id); });
      });
      assert.equal(await m.evaluate(() => ripple.song.clips().length), 0);
      await play('ASDFGHJK', 300);
      await m.keyboard.press('Control+Shift+C');
      await m.waitForFunction(() => ripple.song.room.midi?.some((c) => c.name === 'Captured'), null, { timeout: 3000 });
      const cap = await m.evaluate(() => ({ c: ripple.song.room.midi.find((c) => c.name === 'Captured'), bpm: ripple.song.tempo().bpm, loop: ripple.song.loop() }));
      assert.equal(cap.c.lane, 4);
      assert.equal(cap.c.notes.length, 8);
      assert.ok(Math.abs(cap.bpm - 100) < 4, `the tempo found: ${cap.bpm}`);
      assert.ok(Math.abs(cap.c.len - 240 / cap.bpm) < 0.01, `a bar long: eight eighths (${cap.c.len})`);
      assert.ok(cap.loop.on && Math.abs(cap.loop.end - cap.loop.start - cap.c.len) < 1e-3, 'a new loop over it');
      assert.ok(Math.abs(cap.c.notes[1].t - 0.5) < 0.1, `eighths apart (${cap.c.notes[1].t})`);
      // Ctrl+Z takes it back as one step; capturing again finds nothing new.
      await m.keyboard.press('Control+z');
      await m.waitForFunction(() => !ripple.song.room.midi?.some((c) => c.name === 'Captured'));
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Loop off, 120', (w, r) => { L.setLoop(w, r, { on: false }); L.setTempo(w, r, { bpm: 120 }); });
      });

      // Capture while playing: the clip goes where the notes were played, whole bars.
      await m.keyboard.press('Home');
      await m.keyboard.press('Space');
      await m.waitForFunction(() => ripple.engine.position() > 48000 * 2.2, null, { timeout: 5000 });
      await play('ASDF', 200);
      await m.keyboard.press('Space');
      await m.keyboard.press('Control+Shift+C');
      await m.waitForFunction(() => ripple.song.room.midi?.some((c) => c.name === 'Captured'), null, { timeout: 3000 });
      const live = await m.evaluate(() => ripple.song.room.midi.find((c) => c.name === 'Captured'));
      assert.equal(live.notes.length, 4);
      assert.equal(live.at, 2, 'from the bar it was played in (bar 2 at 120 bpm)');
      assert.ok(live.len >= 2 && Math.abs(live.len % 2) < 1e-6, `whole bars (${live.len})`);
      assert.ok(live.notes[0].t >= 0.3, `the first note where it was played (${live.notes[0].t})`);

      // MIDI overdub (+): recording over that clip puts the new notes into it.
      await barClick(m, '#overdub');
      assert.ok(await m.evaluate(() => ripple.ui.overdub));
      await m.evaluate(() => ripple.engine.seek(48000 * 2));
      await m.keyboard.press('r');
      await m.waitForFunction(() => ripple.engine.position() > 48000 * 2.6, null, { timeout: 5000 });
      await play('JK', 200);
      await m.keyboard.press('r');
      await m.keyboard.press('Space');
      await m.waitForFunction((id) => ripple.song.room.midi.find((c) => c.id === id).notes.length === 6, live.id, { timeout: 3000 });
      assert.equal((await midiOn(4)).length, 1, 'merged, not a new clip');
      await barClick(m, '#overdub');

      // Loop recording: each pass adds notes to one clip over the loop (track 6).
      await m.evaluate(() => { ripple.commands.run('arm'); });
      await m.waitForFunction(() => !ripple.ui.armed.has(4));
      await m.click('.head >> nth=5 >> .name');
      await m.evaluate(() => ripple.commands.run('arm'));
      await m.waitForFunction(() => ripple.ui.armed.has(5));
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Loop', (w, r) => L.setLoop(w, r, { start: 0, end: 2, on: true }));
        ripple.engine.seek(0);
      });
      await m.waitForTimeout(200);
      await barSelect(m, '#rec-quant', '1/8');
      await m.keyboard.press('r');
      await m.waitForFunction(() => ripple.engine.position() > 48000 * 0.4, null, { timeout: 5000 });
      await play('A', 200);
      // Into the second pass.
      await m.waitForFunction(() => ripple.engine.position() < 48000 * 0.5, null, { timeout: 5000 });
      await m.waitForFunction(() => ripple.engine.position() > 48000 * 0.9, null, { timeout: 5000 });
      await play('G', 200);
      await m.keyboard.press('r');
      await m.keyboard.press('Space');
      await m.waitForFunction(() => ripple.song.room.midi?.some((c) => c.lane === 5), null, { timeout: 3000 });
      const looped = await midiOn(5);
      assert.equal(looped.length, 1);
      assert.deepEqual([looped[0].at, looped[0].len], [0, 2], 'over the loop');
      assert.deepEqual(looped[0].notes.map((n) => n.p).sort(), [60, 67], 'a note from each pass');
      assert.ok(looped[0].notes.every((n) => Math.abs(n.t * 2 - Math.round(n.t * 2)) < 1e-6), 'on the eighths (record quantisation)');
      // The take is one undo step, ripple-song's recordMidi (M30 songrec).
      assert.equal(await m.evaluate(() => ripple.song.undos.at(-1).label), 'Loop record MIDI');
      await barSelect(m, '#rec-quant', 'none');

      // A tempo followed from outside (MIDI clock, Link): no undo step while it follows (quiet
      // setTempo commands); when following ends, one step (ripple-song's endFollow) whose undo is
      // the tempo following began at, and its redo the tempo followed to.
      const follow = await m.evaluate(async () => {
        const s = ripple.song;
        const bpm = s.tempo().bpm, n = s.undos.length;
        for (const b of [bpm + 3, bpm + 5.5, bpm + 7.25]) s.followTempo(b, 'Tempo (sync)');
        const during = s.undos.length, now = s.tempo().bpm;
        s.endFollow();
        const after = s.undos.length, label = s.undos.at(-1)?.label;
        await s.step(true);
        const undone = s.tempo().bpm;
        await s.step(false);
        const redone = s.tempo().bpm;
        await s.step(true); // the song goes on at its own tempo
        return { bpm, n, during, now, after, label, undone, redone };
      });
      assert.equal(follow.during, follow.n, `following makes no undo step (${JSON.stringify(follow)})`);
      assert.equal(follow.now, follow.bpm + 7.25);
      assert.equal(follow.after, follow.n + 1, 'ending it makes one');
      assert.equal(follow.label, 'Tempo (sync)');
      assert.equal(follow.undone, follow.bpm, 'undone: the tempo it began at');
      assert.equal(follow.redone, follow.now, 'redone: the tempo followed to');
      console.log(`  a followed tempo: ${follow.bpm} → ${follow.now} bpm with no undo step, one when it ends`);

      // An arpeggiator on a synth track plays a held chord at its rate: its meter pulses at
      // each sixteenth (a short, plucked synth, gate 30%).
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Arp', (w, r) => {
          L.setLoop(w, r, { on: false });
          L.setTrack(w, r, 5, { instrument: { amp: { attack: 0.5, decay: 20, sustain: 1, release: 3 } } });
          L.addMidiClip(w, r, { lane: 5, at: 4, len: 4, name: 'Chord', notes: [60, 64, 67].map((p) => ({ p, t: 0, d: 8, v: 100 })) });
          L.addMidiFx(w, r, 5, 'midiArp');
          L.setTrack(w, r, 5, { midiArp: { rate: 0.25, gate: 0.3 } });
        });
      });
      // The device shows before the instrument, with its knobs.
      await m.waitForSelector('#devices .device[data-midifx="midiArp"]', { timeout: 3000 });
      assert.ok(await m.evaluate(() => { const d = [...document.querySelectorAll('#devices .device')]; return d.findIndex((x) => x.dataset.midifx === 'midiArp') < d.findIndex((x) => x.classList.contains('synth')); }), 'before the synth');
      const pulses = async () => m.evaluate(() => new Promise((resolve) => {
        const seen = [];
        const off = ripple.engine.onStatus(() => seen.push(ripple.engine.status.peaks[5]));
        ripple.engine.seek(48000 * 4);
        ripple.engine.play();
        setTimeout(() => {
          off();
          ripple.engine.stop();
          const top = Math.max(...seen);
          let edges = 0, high = false;
          for (const v of seen) { if (!high && v > top * 0.5) { edges++; high = true; } else if (high && v < top * 0.15) high = false; }
          resolve({ edges, top, n: seen.length });
        }, 2000);
      }));
      const arp = await pulses();
      assert.ok(arp.edges >= 11 && arp.edges <= 20, `about 16 notes in two seconds (${JSON.stringify(arp)})`);
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Arp off', (w, r) => L.setTrack(w, r, 5, { midiArp: { on: false } }));
      });
      const held = await pulses();
      assert.ok(held.edges <= 2, `without it, one held chord (${JSON.stringify(held)})`);
      // The add-device menu offers the MIDI effects; the browser has a category for them.
      await m.click('#devices .add-device-btn');
      assert.ok(await m.isVisible('#devices [data-add-midi="midiChord"]'));
      await m.click('#devices [data-add-midi="midiChord"]');
      await m.waitForFunction(() => ripple.song.tracks()[5].midiChain.join() === 'midiArp,midiChord');
      // The MIDI Shaper (M21): from "+", its own card with its shape and Map list, before the
      // instrument; mapped to an EQ on the track it is a modulator (the engine runs its maps).
      await m.click('#devices .add-device-btn');
      await m.click('#devices [data-add-midi="midiShaper"]');
      await m.waitForSelector('#devices .device[data-midifx="midiShaper"] canvas.fx-scope', { timeout: 3000 });
      assert.ok(await m.evaluate(() => { const d = [...document.querySelectorAll('#devices .device')]; return d.findIndex((x) => x.dataset.midifx === 'midiShaper') < d.findIndex((x) => x.classList.contains('synth')); }), 'the MIDI Shaper sits before the synth');
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('EQ', (w, r) => L.insertDevice(w, r, 5, 'channelEq'));
      });
      await m.waitForSelector('#devices .device.channel-eq');
      await m.click('#devices .device[data-midifx="midiShaper"] [data-map-add]');
      await m.waitForFunction(() => ripple.song.tracks()[5].devices.find((d) => d.kind === 'midiShaper')?.maps.length === 1, null, { timeout: 3000 });
      await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Tidy', (w, r) => { L.removeDevice(w, r, 5, 'midiShaper'); L.removeDevice(w, r, 5, 'channelEq'); });
      });
      await m.waitForFunction(() => !ripple.song.tracks()[5].devices.some((d) => d.kind === 'midiShaper' || d.kind === 'channelEq'));
      // Effects round six's MIDI devices (M22): each from "+" with its card, before the
      // instrument, then gone again; MPE Control, a modulator, maps to a device on the track.
      for (const key of ['ccControl', 'midiPitch', 'noteEcho', 'mpeControl', 'expressionControl', 'envelopeMidi']) {
        const mark = await m.evaluate(() => ripple.song.undos.length);
        await m.click('#devices .add-device-btn');
        await m.click(`#devices [data-add-midi="${key}"]`);
        await m.waitForSelector(`#devices .device[data-midifx="${key}"]`, { timeout: 3000 });
        assert.ok(await m.evaluate((k) => { const d = [...document.querySelectorAll('#devices .device')]; return d.findIndex((x) => x.dataset.midifx === k) < d.findIndex((x) => x.classList.contains('synth')); }, key), `${key} sits before the synth`);
        if (key === 'mpeControl') {
          await m.evaluate(async () => {
            const L = await import('/core/lite.js');
            await ripple.testEdit('Utility', (w, r) => L.insertDevice(w, r, 5, 'utility'));
          });
          await m.click('#devices .device[data-midifx="mpeControl"] [data-map-add]');
          await m.waitForFunction(() => ripple.song.tracks()[5].devices.find((d) => d.kind === 'mpeControl')?.maps.length === 1, null, { timeout: 3000 });
        }
        await m.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
        await m.waitForFunction((k) => !ripple.song.tracks()[5].devices.some((d) => d.kind === k || d.kind === 'utility'), key);
      }
      // MIDI Monitor (M23): from "+", before the instrument; notes played reach its list.
      {
        const mark = await m.evaluate(() => ripple.song.undos.length);
        await m.click('#devices .add-device-btn');
        await m.click('#devices [data-add-midi="midiMonitor"]');
        await m.waitForSelector('#devices .device[data-midifx="midiMonitor"] [data-midi-monitor]', { timeout: 3000 });
        // A played note reaches a track that listens: track 6 armed for it, and disarmed after if it was not.
        assert.equal(await m.evaluate(() => ripple.ui.lane), 5);
        const armed = await m.evaluate(() => ripple.ui.armed.has(5));
        if (!armed) { await m.evaluate(() => ripple.commands.run('arm')); await m.waitForFunction(() => ripple.ui.armed.has(5)); }
        await m.evaluate(() => ripple.midi.noteOn(60, 100));
        await m.waitForFunction(() => /Note On/.test(document.querySelector('#devices [data-midi-monitor]')?.textContent || ''), null, { timeout: 5000 });
        await m.evaluate(() => ripple.midi.noteOff(60));
        assert.ok(/C3/.test(await m.textContent('#devices [data-midi-monitor]')), 'the note is named');
        // M24: a second track's MIDI Monitor (not armed, nothing played) lists only its own
        // notes: none. Each device has a song-unique uid, and its own board slot.
        {
          const other = await m.evaluate(async () => {
            const L = await import('/core/lite.js');
            let t = ripple.song.tracks().find((x) => x.instrument && !x.group && x.lane !== 5 && !ripple.ui.armed.has(x.lane));
            if (!t) {
              const lane = ripple.song.tracks().find((x) => !x.group && x.lane !== 5 && !ripple.ui.armed.has(x.lane)).lane;
              await ripple.testEdit('Instrument', (w, r) => L.setTrack(w, r, lane, { instrument: L.synthOf(null) }));
              t = ripple.song.tracks()[lane];
            }
            await ripple.testEdit('MIDI Monitor', (w, r) => L.insertDevice(w, r, t.lane, 'midiMonitor'));
            return t.lane;
          });
          const uids = await m.evaluate((lane) => [5, lane].map((l) => ripple.song.tracks()[l].devices.find((d) => d.kind === 'midiMonitor')), other);
          assert.equal(uids[0].id, uids[1].id, 'the same id on both tracks');
          assert.notEqual(uids[0].uid, uids[1].uid, 'but song-unique uids');
          const slots = await m.evaluate(async (ds) => { const { boardSlot } = await import('/core/devices/cv-card.js'); return ds.map((d) => boardSlot(d)); }, uids);
          assert.ok(slots[0] > 0 && slots[1] > 0 && slots[0] !== slots[1], `board slots ${slots}`);
          await m.evaluate((lane) => { ripple.ui.master = false; ripple.ui.ret = null; ripple.ui.lane = lane; ripple.song.emit(); }, other);
          await m.waitForFunction((lane) => ripple.ui.lane === lane && !!document.querySelector('#devices [data-midi-monitor]'), other, { timeout: 3000 });
          await m.waitForTimeout(400);
          const text = await m.textContent('#devices [data-midi-monitor]');
          assert.ok(!/Note On/.test(text) && /Nothing yet/.test(text), `the other track's Monitor lists only its own notes: ${text}`);
          await m.evaluate(() => { ripple.ui.lane = 5; ripple.song.emit(); });
          await m.waitForFunction(() => /Note On/.test(document.querySelector('#devices [data-midi-monitor]')?.textContent || ''), null, { timeout: 3000 });
        }
        if (!armed) { await m.evaluate(() => ripple.commands.run('arm')); await m.waitForFunction(() => !ripple.ui.armed.has(5)); }
        await m.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
        await m.waitForFunction(() => !ripple.song.tracks()[5].devices.some((d) => d.kind === 'midiMonitor'));
      }
      // Auto Shift's MIDI sidechain (M22): on an audio track with MIDI on, its card offers the
      // synth track as "Notes from", and picking it sets the track's MIDI From.
      {
        const mark = await m.evaluate(() => ripple.song.undos.length);
        const lane = await m.evaluate(async () => {
          const L = await import('/core/lite.js');
          const t = ripple.song.tracks().find((x) => !x.instrument && !x.group && x.lane !== 5);
          await ripple.testEdit('Auto Shift', (w, r) => L.insertDevice(w, r, t.lane, 'autoShift', { settings: { midi: true } }));
          ripple.ui.master = false; ripple.ui.ret = null; ripple.ui.lane = t.lane; ripple.ui.sel = new Set(); ripple.song.emit();
          return t.lane;
        });
        await m.waitForSelector('#devices .device.auto-shift [data-midi-from] select', { timeout: 3000 });
        const pick = await m.evaluate(() => [...document.querySelectorAll('#devices .device.auto-shift [data-midi-from] option')].findIndex((o) => o.textContent.startsWith('6 ')));
        assert.ok(pick > 0, 'the synth track is offered');
        await m.selectOption('#devices .device.auto-shift [data-midi-from] select', String(pick));
        await m.waitForFunction((l) => ripple.song.tracks()[l].midiFrom === 5, lane, { timeout: 3000 });
        await m.evaluate(async (n) => { while (ripple.song.undos.length > n) await ripple.song.undo(); }, mark);
        await m.waitForFunction((l) => !ripple.song.tracks()[l].devices.some((d) => d.kind === 'autoShift') && ripple.song.tracks()[l].midiFrom == null, lane);
        await m.evaluate(() => { ripple.ui.lane = 5; ripple.song.emit(); });
      }

      // A groove moves the off-beats as the clip plays (what goes to the engine), and Commit
      // writes it into the notes.
      const id = await m.evaluate(async () => {
        const L = await import('/core/lite.js');
        return (await ripple.testEdit('Groove', (w, r) => {
          const c = L.addMidiClip(w, r, { lane: 4, at: 16, len: 2, name: 'Eighths', notes: [0, 0.5, 1, 1.5].map((t) => ({ p: 60, t, d: 0.25, v: 100 })) });
          L.updateMidi(w, c.id, { groove: 'swing8-66' });
          return c;
        })).id;
      });
      const played = await m.evaluate((id) => ripple.song.midiClips().find((c) => c.id === id).notes.map((n) => +(n.t * 2).toFixed(3)), id);
      assert.deepEqual(played, [0, 0.66, 1, 1.66], 'beats as they play: the off-beats late');
      await m.evaluate((id) => ripple.ui.sel = new Set([id]), id);
      await m.evaluate((id) => ripple.commands.run('piano-roll'), id);
      await m.waitForSelector('#roll .roll-groove', { timeout: 3000 });
      assert.equal(await m.inputValue('#roll .roll-groove'), 'swing8-66');
      await m.click('#roll button:has-text("Commit")');
      await m.waitForFunction((id) => !ripple.song.room.midi.find((c) => c.id === id).groove, id, { timeout: 3000 });
      assert.deepEqual(await m.evaluate((id) => ripple.song.room.midi.find((c) => c.id === id).notes.map((n) => +n.t.toFixed(3)), id), [0, 0.66, 1, 1.66]);
      // Extract Groove (M29): the clip's timing and accents as a new groove of the pool, which the
      // clip then plays; its Base from the pool's panel; Remove takes it out and frees the clip.
      await m.click('#roll .roll-more[title^="The groove pool"]');
      await m.click('#roll [data-groove-extract]');
      await m.waitForFunction((id) => (ripple.song.room.groove?.custom || []).length === 1 && ripple.song.room.midi.find((c) => c.id === id).groove === ripple.song.room.groove.custom[0].id, id, { timeout: 5000 });
      const gid = await m.evaluate(() => ripple.song.room.groove.custom[0].id);
      await m.waitForFunction((g) => document.querySelector('#roll .roll-groove').value === g, gid, { timeout: 3000 });
      assert.equal(await m.evaluate(() => ripple.song.room.groove.custom[0].hits.length), 4, 'a hit for each note');
      await m.selectOption('#roll .groove-base', String(0.5));
      await m.waitForFunction((g) => ripple.song.room.groove.grooves[g].base === 0.5, gid, { timeout: 3000 });
      await m.click('#roll [data-groove-remove]');
      await m.waitForFunction((id) => !ripple.song.room.groove.custom.length && !ripple.song.room.midi.find((c) => c.id === id).groove, id, { timeout: 3000 });
      await mctx.close();
    }

    // Tempo changes keep notes: a pad holds through header tempo edits and a drag of the tempo
    // (one change after another), and its meter never drops. Then warped clips: a tempo edit
    // never blocks the page (no long task over budget), their renders are marked while made,
    // and they swap in.
    {
      const tctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      const tp = await tctx.newPage();
      tp.on('pageerror', (e) => errors.push(`tempo: ${e.message}`));
      await tp.goto(`${url}?demo`);
      await tp.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
      await tp.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Pad', (w, r) => {
          L.setTrack(w, r, 6, { instrument: L.synthOf({ amp: { attack: 5, decay: 50, sustain: 0.8, release: 200 } }) });
          L.addMidiClip(w, r, { lane: 6, at: 0, len: 64, notes: [{ p: 57, t: 0, d: 60, v: 110 }] });
        });
      });
      const held = await tp.evaluate(async () => {
        const L = await import('/core/lite.js');
        const e = ripple.engine;
        const seen = [];
        e.seek(0);
        e.play();
        await new Promise((r) => setTimeout(r, 700));
        const off = e.onStatus(() => seen.push(e.status.peaks[6]));
        const bpm0 = ripple.song.tempo().bpm;
        const tempo = (bpm) => ripple.testEdit('Tempo', (w, r) => L.setTempo(w, r, { bpm }));
        await tempo(bpm0 - 25); // the header
        await new Promise((r) => setTimeout(r, 300));
        for (let i = 1; i <= 12; i++) { tempo(bpm0 - 25 + i * 4); await new Promise((r) => setTimeout(r, 40)); } // a drag
        await new Promise((r) => setTimeout(r, 400));
        off();
        e.stop();
        const top = Math.max(...seen);
        return { min: Math.min(...seen), top, n: seen.length, pos: e.status.position };
      });
      assert.ok(held.n > 30 && held.top > 0.05, `the pad sounds: ${JSON.stringify(held)}`);
      assert.ok(held.min > held.top * 0.4, `the pad's meter never drops through the tempo changes: ${JSON.stringify(held)}`);

      // Eight Complex-warped clips of 20 s (distinct tempos) on tracks 1..8, warped in the engine
      // as they play (M19): a tempo edit sends nothing new and renders nothing.
      await tp.evaluate(async () => {
        const L = await import('/core/lite.js');
        const M = await import('/core/model.js');
        const { wavFloat32 } = await import('/app/web/lite/wav.js');
        const n = 48000 * 20, left = new Float32Array(n);
        let x = 1;
        for (let i = 0; i < n; i++) { x = (x * 1103515245 + 12345) >>> 0; left[i] = 0.2 * Math.sin(i * 0.031) + ((i % 12000) < 200 ? ((x / 2 ** 32) - 0.5) * 0.6 : 0); }
        await ripple.song.addFileAs('m-warp-test', wavFloat32(left), 'audio/wav');
        await ripple.song.media('m-warp-test');
        await ripple.testEdit('Warped', (w, r) => {
          L.setTempo(w, r, { bpm: 120 });
          for (const c of L.clipsOf(w, r)) L.removeClip(w, c.id);
          for (let i = 0; i < 8; i++) {
            const item = M.makeItem(w, r, { kind: 'memo', media: 'm-warp-test', mime: 'audio/wav', seconds: 20, takeName: 'Take 1', text: `Warp ${i}`, at: 0, lane: i });
            L.setWarp(w, item.id, { on: true, bpm: 100 + i, mode: 'complex' });
          }
        });
      });
      await tp.waitForFunction(() => ripple.song.audioClips().length === 8 && ripple.song.placed.size === 8 && [...ripple.song.placed.values()].every((p) => p.warp?.mode === 2), null, { timeout: 60000 });
      const edit = await tp.evaluate(async () => {
        const L = await import('/core/lite.js');
        const long = [];
        const obs = new PerformanceObserver((l) => { for (const e of l.getEntries()) long.push(Math.round(e.duration)); });
        obs.observe({ type: 'longtask' });
        ripple.engine.seek(0);
        ripple.engine.play();
        await new Promise((r) => setTimeout(r, 300));
        const sentBefore = [...ripple.song.placed.values()].map((p) => p.warp);
        const t0 = performance.now();
        const changed = ripple.testEdit('Tempo', (w, r) => L.setTempo(w, r, { bpm: 90 }));
        const sync = performance.now() - t0; // the change and the sync it starts, until it returns
        await changed;
        const marked = ripple.song.rendering.size;
        while (ripple.song.rendering.size && performance.now() - t0 < 60000) await new Promise((r) => setTimeout(r, 20));
        const done = performance.now() - t0;
        await new Promise((r) => setTimeout(r, 200));
        obs.disconnect();
        ripple.engine.stop();
        const placed = [...ripple.song.placed.values()];
        const kept = placed.filter((p, i) => p.warp === sentBefore[i]).length;
        const renders = placed.filter((p) => p.render).length;
        return { sync: Math.round(sync), marked, done: Math.round(done), long, renders, kept };
      });
      console.log(`  tempo edit with 8 Complex clips of 20 s warped in the engine: ${edit.sync} ms on the page, all at the new tempo after ${edit.done} ms; long tasks: ${JSON.stringify(edit.long)}`);
      assert.equal(edit.marked, 0, `nothing waits for a render: ${JSON.stringify(edit)}`);
      assert.equal(edit.kept, 8, `a tempo change sends none of them again (the engine follows it): ${JSON.stringify(edit)}`);
      assert.ok(edit.sync < 50, `the tempo edit returns at once: ${JSON.stringify(edit)}`);
      assert.ok(Math.max(0, ...edit.long) < 200, `no long task over 200 ms: ${JSON.stringify(edit)}`);
      assert.equal(edit.renders, 0, 'no clip plays a render');
      await tctx.close();
    }

    // Browser round four (M23), in a page of its own: a fixture library of 200 sounds analysed
    // in the background, then Swap to similar on a Sampler over it.
    {
      const bctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      const q = await bctx.newPage();
      q.on('pageerror', (e) => errors.push(`browser4: ${e.message}`));
      await q.goto(`${url}?demo`);
      await q.waitForFunction(() => window.ripple?.song.placed.size === 3 && window.ripple.browser, null, { timeout: 15000 });
      // The factory's sounds, analysed in the background soon after the page opens, first.
      await q.waitForFunction(() => ripple.browser.scanner.size >= 12 && !ripple.browser.scanner.progress.total, null, { timeout: 30000 });
      await q.waitForTimeout(500);
      // A fixture library of 200 sounds (a pack) is analysed in the background, with its
      // progress in the browser's foot, and no long task over 50 ms on the page meanwhile.
      const lib200 = await q.evaluate(async () => {
        const { zip } = await import('./lite/zip.js');
        const { wavFloat32 } = await import('./lite/wav.js');
        const files = [{ name: 'Fixture 200/pack.json', bytes: new TextEncoder().encode(JSON.stringify({ name: 'Fixture 200' })) }];
        let seed = 7;
        const rnd = () => { seed = (seed * 1103515245 + 12345) >>> 0; return seed / 4294967296; };
        for (let i = 0; i < 200; i++) {
          const n = 12000, x = new Float32Array(n);
          const f = 40 * 2 ** (i % 25 / 3.5), decay = 4 + (i % 7) * 6, noisy = (i % 4) / 3;
          let ph = 0, lp = 0;
          for (let j = 0; j < n; j++) {
            const t = j / 48000;
            ph += (2 * Math.PI * f * (1 + 2 * Math.exp(-t * 30) * (i % 3 === 0))) / 48000;
            lp += 0.2 * (rnd() * 2 - 1 - lp);
            x[j] = Math.exp(-t * decay) * ((1 - noisy) * Math.sin(ph) + noisy * (i % 2 ? lp * 3 : rnd() * 2 - 1)) * 0.7;
          }
          files.push({ name: `Fixture 200/Samples/Sound ${String(i).padStart(3, '0')}.wav`, bytes: wavFloat32(x) });
        }
        const bytes = zip(files);
        // Watched from here: the progress shown, and every long task until the library is through.
        const long = [];
        const obs = new PerformanceObserver((l) => { for (const e of l.getEntries()) long.push(Math.round(e.duration)); });
        const rec = await ripple.browser.importPack(bytes, 'fixture.zip');
        // (The import's own task, which lists the pack, ends first: what follows is the analysis.)
        await new Promise((r) => setTimeout(r, 0));
        obs.observe({ type: 'longtask' });
        const ids = [...ripple.browser.tree.nodes.values()].filter((n) => n.kind === 'sample' && n.id.startsWith(`pk-${rec.key}`)).map((n) => n.id);
        let shown = 0, most = 0;
        const t0 = performance.now();
        while (performance.now() - t0 < 120000) {
          const box = document.querySelector('#browser .br-scan');
          if (!box.hidden) { shown++; most = Math.max(most, ripple.browser.scanner.progress.total); }
          if (ids.every((id) => ripple.browser.scanner.has(id)) && !ripple.browser.scanner.progress.total) break;
          await new Promise((r) => setTimeout(r, 30));
        }
        const seconds = (performance.now() - t0) / 1000;
        await new Promise((r) => setTimeout(r, 200));
        obs.disconnect();
        return { n: ids.length, analysed: ids.filter((id) => ripple.browser.scanner.has(id)).length, shown, most, long, seconds: Math.round(seconds * 10) / 10, hidden: document.querySelector('#browser .br-scan').hidden };
      });
      console.log(`  200 sounds analysed in the background in ${lib200.seconds} s; long tasks: ${JSON.stringify(lib200.long)}`);
      assert.equal(lib200.n, 200);
      assert.equal(lib200.analysed, 200, `every sound analysed: ${JSON.stringify(lib200)}`);
      assert.ok(lib200.shown > 0 && lib200.most >= 200, `the progress showed: ${JSON.stringify(lib200)}`);
      assert.ok(lib200.hidden, 'and went once through');
      assert.ok(!lib200.long.some((d) => d > 50), `no long task over 50 ms: ${JSON.stringify(lib200.long)}`);

      // Swap to similar (Live 12): the Sampler's › loads the nearest sample to the one it began
      // from, then the next; ‹ steps back; Ctrl+Z undoes a step and › goes on from there.
      const sl = await q.evaluate(async () => { const n = ripple.song.tracks().length; await ripple.testEdit('MIDI track', (w, r) => ripple.L.insertTrack(w, r, n, { midi: true })); return n; });
      assert.ok(await q.evaluate((l) => !!ripple.song.tracks()[l]?.instrument, sl), 'a MIDI track');
      await q.evaluate((l) => ripple.browser.load('smp-kick', { type: 'sampler', lane: l }), sl);
      await q.waitForFunction((l) => ripple.song.tracks()[l].instrumentKind === 'sampler' && ripple.song.tracks()[l].sampler.name === 'Kick', sl);
      await q.evaluate((l) => { ripple.ui.master = false; ripple.ui.ret = null; ripple.ui.lane = l; ripple.ui.sel = new Set(); }, sl);
      await q.waitForSelector('#devices .device.sampler .swap-next:not([disabled])');
      const order = await q.evaluate(async (l) => (await ripple.browser.similarSamples(ripple.song.tracks()[l].sampler.media)).map((id) => ripple.browser.tree.get(id).name), sl);
      assert.ok(order.length >= 20 && !order.includes('Kick'), `the nearest, without itself: ${order.slice(0, 5)}`);
      const smpName = () => q.evaluate((l) => ripple.song.tracks()[l].sampler.name, sl);
      const swap = async (dir, want) => {
        await q.waitForSelector(`#devices .device.sampler .swap-${dir}:not([disabled])`);
        await q.click(`#devices .device.sampler .swap-${dir}`);
        await q.waitForFunction(([l, w]) => ripple.song.tracks()[l].sampler.name === w, [sl, want], { timeout: 10000 });
        await q.waitForTimeout(60);
      };
      await swap('next', order[0]);
      await swap('next', order[1]);
      await swap('next', order[2]);
      await swap('prev', order[1]);
      await q.evaluate(() => ripple.commands.run('undo'));
      await q.waitForFunction(([l, w]) => ripple.song.tracks()[l].sampler.name === w, [sl, order[2]]);
      await q.waitForTimeout(60);
      await swap('next', order[3]);
      for (let i = 0; i < 4; i++) await q.evaluate(() => ripple.commands.run('undo'));
      await q.waitForFunction((l) => ripple.song.tracks()[l].sampler.name === 'Kick', sl);
      assert.equal(await smpName(), 'Kick', 'undone back to where it began');
      await q.evaluate(() => ripple.commands.run('undo'));
      await q.waitForFunction((l) => ripple.song.tracks()[l].sampler?.name !== 'Kick', sl);

      await bctx.close();
    }

    // Session clips at parity and automation round two (M17), in a page of their own: a slot's
    // clip volume envelope is heard on each time round its loop; Capture MIDI goes into the
    // selected slot; Session to Arrangement with the Automation Arm writes an envelope; a return
    // fader is automated and plays back; Latch holds the last value; a sine shape is inserted.
    {
      const sctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      const q = await sctx.newPage();
      q.on('pageerror', (e) => errors.push(`session: ${e.message}`));
      q.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`session: ${x.text()}`); });
      await q.addInitScript(() => {
        const access = { inputs: new Map(), outputs: new Map(), onstatechange: null };
        Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
      });
      await q.goto(`${url}?demo`);
      await q.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });

      // A slot from the Pad (a held sound), two beats long, silent for the first half of its
      // loop by its clip volume envelope: heard only in the second half, each time round.
      const slotInfo = await q.evaluate(async () => {
        const L = await import('/core/lite.js');
        const c = ripple.song.clips().find((k) => k.name === 'Pad');
        const scene = L.sessionOf(ripple.song.room).scenes[0].id;
        await ripple.testEdit('Slot', (w, r) => {
          L.clipToSlot(w, r, c.id, c.lane, scene);
          const x = L.sessionSlot(ripple.song.room, c.lane, scene) || L.sessionOf(w.rooms.find((y) => y.id === r)).slots[c.lane][scene];
          const half = (60 / ripple.song.tempo().bpm) * (x.warp.on ? ripple.song.tempo().bpm / x.warp.bpm : 1);
          L.updateSlot(w, r, c.lane, scene, { loop: 2, envelopes: { gain: [[x.offset, 0], [x.offset + half - 0.01, 0], [x.offset + half, 1]] } });
        });
        return { lane: c.lane, scene };
      });
      await q.keyboard.press('Tab');
      await q.waitForSelector('#session:not([hidden]) .slot');
      await q.click(`.slot[data-lane="${slotInfo.lane}"][data-scene="${slotInfo.scene}"]`);
      await q.waitForSelector('#session .ses-props [data-k=env]');
      assert.match(await q.textContent('#session .ses-props [data-k=env]'), /Envelopes · 1/);
      await q.evaluate(({ lane, scene }) => ripple.session.launchSlotOf(lane, scene), slotInfo);
      await q.waitForFunction((l) => ripple.session.state.get(l)?.playing, slotInfo.lane, { timeout: 5000 });
      const halves = await q.evaluate(async (lane) => {
        const { phaseOfPlaying } = await import('/app/web/lite/session.js');
        const quiet = [], loud = [];
        const t0 = performance.now();
        while (performance.now() - t0 < 3200) {
          await new Promise((r) => setTimeout(r, 25));
          const p = ripple.session.state.get(lane)?.playing;
          const ph = p && phaseOfPlaying(p, ripple.engine.position());
          const peak = ripple.engine.status.peaks[lane];
          if (ph == null) continue;
          if (ph > 0.15 && ph < 0.42) quiet.push(peak);
          if (ph > 0.65 && ph < 0.92) loud.push(peak);
        }
        const mid = (a) => { const s = [...a].sort((x, y) => x - y); return s[Math.floor(s.length / 2)] ?? 0; };
        return { quiet: mid(quiet), loud: mid(loud), n: [quiet.length, loud.length] };
      }, slotInfo.lane);
      assert.ok(halves.n[0] > 5 && halves.n[1] > 5, `heard both halves several times (${JSON.stringify(halves)})`);
      // Capture Automation over a playing Session clip: the moves go into its envelopes.
      await q.waitForFunction(() => ripple.ui.playing);
      await q.evaluate(async (lane) => { for (let i = 0; i <= 10; i++) { ripple.autorec.move(lane, 'pan', -1 + i / 5); await new Promise((r) => setTimeout(r, 30)); } }, slotInfo.lane);
      await q.evaluate(() => ripple.commands.run('capture-automation'));
      await q.waitForFunction(({ lane, scene }) => ripple.L.sessionSlot(ripple.song.room, lane, scene)?.envelopes?.pan?.length >= 2, slotInfo, { timeout: 3000 });
      assert.ok(await q.evaluate(() => !ripple.song.tracks()[ripple.song.clips().find((k) => k.name === 'Pad').lane].automation?.pan), 'not the track\'s automation');
      await q.keyboard.press('Control+z');
      await q.waitForFunction(({ lane, scene }) => !ripple.L.sessionSlot(ripple.song.room, lane, scene)?.envelopes?.pan, slotInfo, { timeout: 3000 });
      assert.ok(halves.loud > 0.01 && halves.quiet < halves.loud * 0.3, `the envelope is heard on its loop (${JSON.stringify(halves)})`);

      // Session to Arrangement with the Automation Arm: a move while it records writes the
      // track's automation (S3).
      await barClick(q, '#auto-arm');
      await q.evaluate(() => ripple.session.toggleArrangementRecord());
      await q.waitForFunction(() => ripple.session.arrangementRecording && ripple.ui.playing);
      await q.waitForTimeout(300);
      for (let i = 0; i < 10; i++) {
        await q.evaluate(([lane, i]) => ripple.autorec.move(lane, 'pan', -0.8 + i * 0.15, { held: true }), [slotInfo.lane, i]);
        await q.waitForTimeout(40);
      }
      await q.evaluate((lane) => ripple.autorec.end(lane, 'pan'), slotInfo.lane);
      await q.waitForFunction((lane) => ripple.song.tracks()[lane].automation.pan?.length >= 2, slotInfo.lane, { timeout: 3000 });
      assert.equal(await q.evaluate(() => ripple.song.undos.at(-1).label), 'Record automation');
      await q.evaluate(() => ripple.session.toggleArrangementRecord());
      await q.waitForFunction(() => !ripple.session.arrangementRecording);
      await q.waitForFunction(() => ripple.song.undos.some((u) => u.label === 'Record Session into Arrangement'), null, { timeout: 5000 });

      // Capture MIDI in Session View: into the selected slot of the armed instrument track, and
      // it launches.
      await q.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Instrument', (w, r) => L.setTrack(w, r, 4, { instrument: L.synthOf(null) }));
      });
      await q.waitForSelector('.ses-head:not(.scenes) >> nth=4');
      await q.click(`.slot[data-lane="4"][data-scene="${slotInfo.scene}"]`);
      await q.evaluate(() => { ripple.ui.lane = 4; return ripple.ui.armed.has(4) ? null : ripple.commands.run('arm'); });
      await q.waitForFunction(() => ripple.ui.armed.has(4));
      await q.keyboard.press('Control+Shift+K');
      for (const k of 'ASDF') { await q.keyboard.down(k); await q.waitForTimeout(120); await q.keyboard.up(k); await q.waitForTimeout(120); }
      await q.evaluate(() => ripple.commands.run('capture-midi'));
      await q.waitForFunction((scene) => ripple.song.room.session.slots[4]?.[scene]?.notes?.length === 4, slotInfo.scene, { timeout: 4000 });
      await q.waitForFunction(() => ripple.session.state.get(4)?.playing || ripple.session.state.get(4)?.queued, null, { timeout: 4000 });
      await q.keyboard.press('Control+Shift+K');
      if (await q.evaluate(() => ripple.ui.playing)) await q.keyboard.press('Space');
      await q.waitForFunction(() => !ripple.ui.playing);
      await q.evaluate(() => ripple.session.backToArrangement());
      await q.keyboard.press('Tab');
      await q.waitForFunction(() => !ripple.session.open);

      // A return fader (Return A) moved while recording with the arm: written (one step), kept
      // in the song, and sent to the engine to play back (A1).
      const RET = await q.evaluate(() => ripple.L.RETURN_LANE);
      await q.keyboard.press('Home');
      await q.evaluate(() => ripple.commands.run('record'));
      await q.waitForFunction(() => ripple.ui.recording && ripple.ui.playing && !(ripple.engine.status.counting > 0) && ripple.engine.position() > 4800, null, { timeout: 8000 });
      const undosR = await q.evaluate(() => ripple.song.undos.length);
      for (let i = 0; i < 10; i++) {
        await q.evaluate(([t, i]) => ripple.autorec.knobHook.move(t, 0.3 + i * 0.07), [`track:${RET}:gain`, i]);
        await q.waitForTimeout(40);
      }
      assert.ok(await q.evaluate((t) => ripple.autorec.knobHook.end(t), `track:${RET}:gain`), 'the move was written');
      await q.waitForFunction(() => ripple.song.returns()[0].automation.gain?.length >= 2, null, { timeout: 3000 });
      assert.equal(await q.evaluate(() => ripple.song.undos.length), undosR + 1, 'one undo step');
      assert.ok(await q.evaluate(() => ripple.song.room.returns[0].automation.gain.length >= 2), 'saved with the return');
      await q.waitForFunction((k) => ripple.song.autoPlaced.has(k), `${RET}:0`, { timeout: 3000 });
      await q.keyboard.press('Space');
      await q.waitForFunction(() => !ripple.ui.playing && !ripple.ui.recording);
      const job = await q.evaluate(() => ripple.song.renderJob(0, 4));
      assert.ok(job.automation.some((a) => a.track === RET && a.param === 0), 'exports play it back');

      // Devices on the master and on a return are automated by instance (dev:<id>:<field>) and
      // played by their engine slots, as a track's; the master's knob shows it's automated.
      const MASTER = await q.evaluate(() => ripple.L.MASTER_LANE);
      const devAuto = await q.evaluate(async ([RET, MASTER]) => {
        const L = ripple.L;
        const rd = ripple.song.returns()[0].devices.find((d) => d.kind !== 'plugin' && L.kindParams(d.kind).length);
        const p = L.kindParams(rd.kind)[0];
        const rkey = L.devKey(rd.id, p.field);
        await ripple.testEdit('Automate', (w, r) => {
          L.setAutomation(w, r, MASTER, 'dev:eq:low', [[0, -6], [2, 6]]);
          L.setAutomation(w, r, RET, rkey, [[0, p.min], [2, p.max]]);
        });
        await ripple.song.sync();
        return { rkey, master: ripple.engine.unitParam(MASTER, 'eq', 'low'), ret: ripple.engine.unitParam(RET, rd.id, p.field) };
      }, [RET, MASTER]);
      assert.ok(devAuto.master >= 0x10000 && devAuto.ret >= 0x10000, `by slot (${JSON.stringify(devAuto)})`);
      assert.ok(await q.evaluate(([a, b]) => ripple.song.autoPlaced.has(a) && ripple.song.autoPlaced.has(b), [`${MASTER}:${devAuto.master}`, `${RET}:${devAuto.ret}`]), 'sent to the engine');
      const job2 = await q.evaluate(() => ripple.song.renderJob(0, 4));
      assert.ok(job2.masterFx.auto.some((a) => a.param === devAuto.master), 'the export plays the master device');
      assert.ok(job2.automation.some((a) => a.track === RET && a.param === devAuto.ret), 'and the return device');
      await q.evaluate(() => ripple.commands.run('master'));
      await q.waitForSelector('#devices .dev-track.master');
      const knob = await q.evaluate(() => { const k = document.querySelector('#devices [data-dev="eq"][data-field="low"]'); return k && { auto: k.classList.contains('auto'), map: k.dataset.map }; });
      assert.deepEqual(knob, { auto: true, map: `track:${MASTER}:dev:eq:low` });
      await q.evaluate(() => ripple.commands.run('master'));

      // Latch: let go, it goes on writing the last value until playback stops.
      await barSelect(q, '#auto-mode', 'latch');
      assert.equal(await q.evaluate(() => ripple.autorec.mode), 'latch');
      await q.keyboard.press('Home');
      await q.evaluate(() => ripple.commands.run('record'));
      await q.waitForFunction(() => ripple.ui.recording && ripple.ui.playing && !(ripple.engine.status.counting > 0) && ripple.engine.position() > 4800, null, { timeout: 8000 });
      for (let i = 0; i < 6; i++) { await q.evaluate((i) => ripple.autorec.move(1, 'pan', 0.1 * i, { held: true }), i); await q.waitForTimeout(40); }
      const letGo = await q.evaluate(() => { ripple.autorec.end(1, 'pan'); return ripple.engine.position() / 48000; });
      await q.waitForTimeout(1200);
      assert.ok(await q.evaluate(() => ripple.autorec.touching(1, 'pan')), 'still writing after letting go');
      const stopAt = await q.evaluate(() => ripple.engine.position() / 48000);
      await q.keyboard.press('Space');
      await q.waitForFunction(() => ripple.song.tracks()[1].automation.pan?.length >= 2, null, { timeout: 3000 });
      const latched = await q.evaluate(() => ripple.song.tracks()[1].automation.pan);
      const lastT = latched.at(-1)[0];
      assert.ok(lastT > letGo + 0.8 && lastT >= stopAt - 0.05, `held on past the let-go (${letGo.toFixed(2)} → ${lastT.toFixed(2)})`);
      assert.ok(Math.abs(ripple_value(latched, (letGo + stopAt) / 2) - 0.5) < 1e-6, 'at the last value');
      await barSelect(q, '#auto-mode', 'touch');

      // A sine over a time selection on track 2's volume lane (Live 12's Insert Shape).
      await q.evaluate(() => { ripple.ui.range = { start: 1, end: 3, lanes: new Set([1]) }; ripple.ui.autoKeys.set(1, 'gain'); });
      await q.evaluate(() => ripple.commands.run('shape-sine'));
      await q.waitForFunction(() => (ripple.song.tracks()[1].automation.gain?.length || 0) >= 16, null, { timeout: 3000 });
      assert.match(await q.evaluate(() => ripple.song.undos.at(-1).label), /Insert sine/);
      const sine = await q.evaluate(() => ripple.song.tracks()[1].automation.gain);
      const vals = sine.filter((p) => p[0] >= 1 && p[0] <= 3).map((p) => p[1]);
      assert.ok(Math.max(...vals) > 1.5 && Math.min(...vals) < 0.01, `it swings across the lane (${Math.min(...vals)}..${Math.max(...vals)})`);
      await q.waitForFunction(() => ripple.song.autoPlaced.has('1:0'));
      await sctx.close();
    }

    // Comping across Session takes (M22), in a page of its own: Session loop recording with a
    // one-bar length and Takes keeps each pass as a take of the slot; a swipe across a take in
    // the clip view comps that stretch; a take is auditioned in the slot; the comp is
    // consolidated into a slot of its own and put in the arrangement as take lanes; each step
    // undoes. MIDI passes are takes too.
    {
      const tctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      const q = await tctx.newPage();
      q.on('pageerror', (e) => errors.push(`session takes: ${e.message}`));
      q.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`session takes: ${x.text()}`); });
      await q.addInitScript(() => {
        const access = { inputs: new Map(), outputs: new Map(), onstatechange: null };
        Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
      });
      await q.goto(`${url}?demo`);
      await q.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
      // 240 bpm: a bar is a second. Track 4 armed (the fake microphone).
      await q.evaluate(async () => {
        const L = await import('/core/lite.js');
        await ripple.testEdit('Tempo', (w, r) => { L.setTempo(w, r, { bpm: 240 }); L.setTrack(w, r, 4, { instrument: L.synthOf(null) }); });
      });
      const lane = 3;
      await q.click('.head >> nth=3 >> .name');
      await q.waitForFunction((l) => ripple.ui.lane === l, lane);
      await q.evaluate(() => ripple.commands.run('arm'));
      await q.waitForFunction((l) => ripple.ui.armed.has(l), lane);
      await q.keyboard.press('Tab');
      await q.waitForSelector('#session:not([hidden]) .slot');
      // The mixer under the clips off, so the slots have the room.
      if (await q.locator('#session .ses-mixer-btn.on').count()) await q.click('#session .ses-mixer-btn');
      await q.selectOption('#session .ses-len', '1');
      await q.evaluate(() => ripple.session.setRecLength(1, true));
      assert.deepEqual(await q.evaluate(() => ripple.session.recLength), { bars: 1, takes: true });
      const scene = await q.evaluate(() => ripple.L.sessionOf(ripple.song.room).scenes[1].id);
      const cellSel = (l, s) => `.slot[data-lane="${l}"][data-scene="${s}"]`;
      const undoMark = await q.evaluate(() => ripple.song.undos.length);
      await q.click(`${cellSel(lane, scene)} .go`);
      await q.waitForSelector(`${cellSel(lane, scene)}.recording`, { timeout: 5000 });
      // Each pass is named as it records; stopped in the third, it ends with that pass.
      await q.waitForFunction((sel) => document.querySelector(`${sel} .clip-name`)?.textContent === 'Take 3', cellSel(lane, scene), { timeout: 8000 });
      await q.click(`${cellSel(lane, scene)} .go`);
      await q.waitForFunction(({ l, s }) => ripple.L.sessionSlot(ripple.song.room, l, s)?.takes, { l: lane, s: scene }, { timeout: 8000 });
      const rec = await q.evaluate(({ l, s }) => ripple.L.sessionSlot(ripple.song.room, l, s), { l: lane, s: scene });
      assert.equal(rec.takes.length, 3, `three loop passes make three takes: ${JSON.stringify(rec.takes)}`);
      assert.equal(rec.loop, 4, 'a bar loop');
      assert.ok(rec.takes.every((t) => Math.abs(t.seconds - 1) < 0.002), 'each take is the loop');
      assert.deepEqual(rec.comp, [{ from: 0, to: rec.takes[2].seconds, take: rec.takes[2].id }], 'the last pass plays');
      assert.equal(rec.media, rec.takes[2].media);
      assert.equal(await q.evaluate(() => ripple.song.undos.at(-1).label), 'Loop record into slot');
      await q.waitForFunction((l) => ripple.session.state.get(l)?.playing, lane, { timeout: 5000 });
      // The clip view shows the takes as lanes under the comp.
      await q.click(`${cellSel(lane, scene)} .clip-name`);
      await q.waitForSelector('#session .pp-takes');
      assert.equal(await q.locator('#session .pt-row[data-take]').count(), 3, 'a lane per take');
      if (shot) await q.screenshot({ path: shot.replace(/\.png$/, '-session-takes.png') });
      // Swipe across the first take from a quarter to a half: that stretch plays it.
      const box = await q.locator('#session .pt-row[data-take] canvas').first().boundingBox();
      await q.mouse.move(box.x + box.width * 0.25, box.y + box.height / 2);
      await q.mouse.down();
      await q.mouse.move(box.x + box.width * 0.5, box.y + box.height / 2, { steps: 6 });
      await q.mouse.up();
      await q.waitForFunction(({ l, s }) => ripple.L.sessionSlot(ripple.song.room, l, s).comp.length === 3, { l: lane, s: scene }, { timeout: 5000 });
      const comped = await q.evaluate(({ l, s }) => { const x = ripple.L.sessionSlot(ripple.song.room, l, s); return { comp: x.comp.map((c) => [c.from, c.to, x.takes.findIndex((t) => t.id === c.take)]), media: x.media, takes: x.takes.map((t) => t.media), seconds: x.seconds, file: !!ripple.song.files[x.media] }; }, { l: lane, s: scene });
      assert.deepEqual(comped.comp, [[0, 0.25, 2], [0.25, 0.5, 0], [0.5, 1, 2]], `the swipe comps the stretch (snapped to sixteenths): ${JSON.stringify(comped.comp)}`);
      assert.ok(!comped.takes.includes(comped.media) && comped.file, 'the comp plays a recording rendered from the takes');
      assert.ok(Math.abs(comped.seconds - 1) < 0.002);
      assert.equal(await q.evaluate(() => ripple.song.undos.at(-1).label), 'Comp');
      // A click on the third take: the comp's stretch under it (0.25..0.5) plays it.
      await q.mouse.click(box.x + box.width * 0.4, box.y + box.height / 2 + 2 * (box.height + 2));
      await q.waitForFunction(({ l, s }) => { const x = ripple.L.sessionSlot(ripple.song.room, l, s); return x.comp.length === 1; }, { l: lane, s: scene }, { timeout: 5000 });
      await q.keyboard.press('Control+z');
      await q.waitForFunction(({ l, s }) => ripple.L.sessionSlot(ripple.song.room, l, s).comp.length === 3, { l: lane, s: scene }, { timeout: 5000 });
      // Audition the second take: it plays in the slot; again, the comp.
      await q.click('#session .pt-row[data-take] >> nth=1 >> .pt-aud');
      await q.waitForFunction(() => ripple.session.auditioning?.take === 't2');
      await q.waitForSelector('#session .pt-row[data-take="t2"] .pt-aud.on');
      await q.click('#session .pt-row[data-take] >> nth=1 >> .pt-aud');
      await q.waitForFunction(() => !ripple.session.auditioning);
      // Consolidate: the comp in the slot below, with no takes.
      await q.click('#session .pp-takes [data-k=consolidate]');
      const below = await q.evaluate(() => ripple.L.sessionOf(ripple.song.room).scenes[2].id);
      await q.waitForFunction(({ l, s }) => !!ripple.L.sessionSlot(ripple.song.room, l, s), { l: lane, s: below }, { timeout: 5000 });
      const cons = await q.evaluate(({ l, s }) => ripple.L.sessionSlot(ripple.song.room, l, s), { l: lane, s: below });
      assert.equal(cons.media, comped.media);
      assert.equal(cons.takes, undefined, 'no takes');
      // Comp to Arrangement: the takes in take lanes on track 4, the main lane playing the comp.
      await q.evaluate(({ l, s }) => ripple.session.compToArrangement(l, s), { l: lane, s: scene });
      await q.waitForFunction((l) => ripple.ui.takeGroups.some((g) => g.lane === l), lane, { timeout: 5000 });
      const g = await q.evaluate((l) => { const x = ripple.ui.takeGroups.find((y) => y.lane === l); return { takes: x.takes.length, ranges: x.ranges.map((r) => [Math.round((r.from - x.origin) * 1000) / 1000, Math.round((r.to - x.origin) * 1000) / 1000, x.takes.findIndex((t) => t.id === r.take)]) }; }, lane);
      assert.equal(g.takes, 3);
      assert.deepEqual(g.ranges, [[0, 0.25, 2], [0.25, 0.5, 0], [0.5, 1, 2]], `the arrangement's comp is the slot's: ${JSON.stringify(g)}`);
      // Undo each step: the arrangement, the consolidated slot, the comp, the recording.
      await q.keyboard.press('Control+z');
      await q.waitForFunction((l) => !ripple.ui.takeGroups.some((x) => x.lane === l), lane, { timeout: 5000 });
      await q.keyboard.press('Control+z');
      await q.waitForFunction(({ l, s }) => !ripple.L.sessionSlot(ripple.song.room, l, s), { l: lane, s: below }, { timeout: 5000 });
      await q.keyboard.press('Control+z');
      await q.waitForFunction(({ l, s }) => ripple.L.sessionSlot(ripple.song.room, l, s)?.comp.length === 1, { l: lane, s: scene }, { timeout: 5000 });
      await q.keyboard.press('Control+z');
      await q.waitForFunction(({ l, s }) => !ripple.L.sessionSlot(ripple.song.room, l, s), { l: lane, s: scene }, { timeout: 5000 });
      assert.equal(await q.evaluate(() => ripple.song.undos.length), undoMark, 'back as it was');
      await q.evaluate(() => ripple.commands.run('arm'));
      await q.waitForFunction((l) => !ripple.ui.armed.has(l), lane);

      // MIDI takes: track 5 (an instrument) records two passes from the computer keyboard.
      await q.keyboard.press('Space');
      await q.waitForFunction(() => !ripple.ui.playing);
      // The grid has the window (Tab): its column head picks the track, as in Live.
      await q.click('#session .ses-head:not(.scenes) >> nth=4');
      await q.waitForFunction(() => ripple.ui.lane === 4);
      await q.evaluate(() => ripple.commands.run('arm'));
      await q.waitForFunction(() => ripple.ui.armed.has(4));
      await q.keyboard.press('Control+Shift+K');
      await q.waitForFunction(() => ripple.midi.state.computer);
      await q.click(`${cellSel(4, scene)} .go`);
      await q.waitForSelector(`${cellSel(4, scene)}.recording`, { timeout: 5000 });
      const key = async (k) => { await q.keyboard.down(k); await q.waitForTimeout(120); await q.keyboard.up(k); };
      await q.waitForFunction((sel) => document.querySelector(`${sel} .clip-name`)?.textContent === 'Take 1', cellSel(4, scene));
      await key('a');
      await q.waitForFunction((sel) => document.querySelector(`${sel} .clip-name`)?.textContent === 'Take 2', cellSel(4, scene), { timeout: 5000 });
      await q.waitForTimeout(100);
      await key('g');
      await q.click(`${cellSel(4, scene)} .go`);
      await q.waitForFunction(({ s }) => ripple.L.sessionSlot(ripple.song.room, 4, s)?.takes, { s: scene }, { timeout: 8000 });
      const mid = await q.evaluate(({ s }) => ripple.L.sessionSlot(ripple.song.room, 4, s), { s: scene });
      assert.equal(mid.kind, 'midi');
      assert.equal(mid.takes.length, 2, `two passes, two takes: ${JSON.stringify(mid.takes)}`);
      assert.ok(mid.takes[0].notes.length === 1 && mid.takes[1].notes.length === 1 && mid.takes[0].notes[0].p !== mid.takes[1].notes[0].p, `each pass its own note: ${JSON.stringify(mid.takes)}`);
      assert.deepEqual(mid.notes.map((n) => n.p), mid.takes[1].notes.map((n) => n.p), 'the last pass plays');
      // Comp the whole of the first take in.
      const ok = await q.evaluate(async ({ s }) => { await ripple.session.compSlot(4, s, 't1', 0, 4); return ripple.L.sessionSlot(ripple.song.room, 4, s).notes.map((n) => n.p); }, { s: scene });
      assert.deepEqual(ok, mid.takes[0].notes.map((n) => n.p), 'the comp plays the first take\'s notes');
      await q.keyboard.press('Space');
      await tctx.close();
    }

    // M18 (lanes): return and master automation lanes drawn and heard in a render; Monitor In
    // on an unarmed Audio From track; the tempo changing while recording MIDI (and locked while
    // recording audio); tags, collections, a pack and hot-swap in the browser; preview Sync by
    // warping; the Info View; a scene's follow action; full-screen Session; ← → along the chain.
    {
      const lctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      const q = await lctx.newPage();
      q.on('pageerror', (e) => errors.push(`lanes: ${e.message}`));
      q.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`lanes: ${x.text()}`); });
      await q.addInitScript(() => {
        const access = { inputs: new Map(), outputs: new Map(), onstatechange: null };
        Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
      });
      await q.goto(`${url}?demo`);
      await q.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
      const RET = await q.evaluate(() => ripple.L.RETURN_LANE);

      // The Pad only through return A (its fader down, its send before the fader).
      await q.evaluate(() => ripple.testEdit('Pad to A', (w, r) => ripple.L.setTrack(w, r, 2, { gain: 0, sends: [1, 0], sendsPre: [true, false] })));
      const retRms = () => q.evaluate(async () => {
        const { render } = await import('./lite/render.js');
        await ripple.song.sync();
        const job = await ripple.song.renderJob(4, 6);
        for (const t of job.tracks) t.mute = t.lane !== 2;
        const out = render(ripple.engine.wasm, job);
        let s = 0;
        for (const v of out.left) s += v * v;
        return Math.sqrt(s / out.left.length);
      });
      const before = await retRms();
      assert.ok(before > 0.003, `return A sounds: ${before}`);
      // Automation mode: lanes under return A, B and the master. Two points at the lane's
      // bottom on return A's volume, drawn with the mouse.
      await q.keyboard.press('Shift+A');
      await q.waitForSelector(`canvas.ret-auto[data-lane="${RET}"]`);
      assert.equal(await q.locator('canvas.ret-auto').count(), 3, 'a lane for each return and the master');
      const laneAt = (lane, t, y) => q.evaluate(([lane, t, y]) => { const r = document.querySelector(`canvas.ret-auto[data-lane="${lane}"]`).getBoundingClientRect(); return { x: r.left + ripple.view.x(t), y: r.top + y }; }, [lane, t, y]);
      for (const t of [0.2, 7]) {
        const pt = await laneAt(RET, t, 63.5);
        await q.mouse.click(pt.x, pt.y);
        await q.waitForTimeout(150);
      }
      const drawn = await q.evaluate(() => ripple.song.returns()[0].automation.gain);
      assert.equal(drawn?.length, 2, `two points: ${JSON.stringify(drawn)}`);
      assert.ok(drawn.every((p) => p[1] < 0.01), `at silence: ${JSON.stringify(drawn)}`);
      const after = await retRms();
      assert.ok(after < before * 0.05, `the lane is heard in the render (${before} → ${after})`);
      // A point dragged up, then deleted with a double-click.
      const p0 = await laneAt(RET, drawn[1][0], 63.5);
      await q.mouse.move(p0.x, p0.y);
      await q.mouse.down();
      await q.mouse.move(p0.x, p0.y - 30, { steps: 4 });
      await q.mouse.up();
      await q.waitForFunction(() => ripple.song.returns()[0].automation.gain[1][1] > 0.05);
      await q.waitForTimeout(800);
      const p1 = await laneAt(RET, drawn[1][0], 63.5 - 30);
      await q.mouse.dblclick(p1.x, p1.y);
      await q.waitForFunction(() => ripple.song.returns()[0].automation.gain?.length === 1, null, { timeout: 3000 });
      // The master's lane: a ramp over a time selection dragged in its top strip; then
      // Simplify and Clear with the master shown.
      const MASTER = await q.evaluate(() => ripple.L.MASTER_LANE);
      const s0 = await laneAt(MASTER, 1, 6), s1 = await laneAt(MASTER, 3, 6);
      await q.mouse.move(s0.x, s0.y);
      await q.mouse.down();
      await q.mouse.move(s1.x, s1.y, { steps: 5 });
      await q.mouse.up();
      const range = await q.evaluate(() => ripple.ui.range && { start: ripple.ui.range.start, end: ripple.ui.range.end, lanes: [...ripple.ui.range.lanes] });
      assert.ok(range && Math.abs(range.start - 1) < 0.05 && Math.abs(range.end - 3) < 0.05 && range.lanes[0] === MASTER, `a time selection on the master: ${JSON.stringify(range)}`);
      await q.evaluate(() => ripple.commands.run('shape-sine'));
      await q.waitForFunction(() => (ripple.L.masterOf(ripple.song.room).automation.gain?.length || 0) > 10, null, { timeout: 3000 });
      assert.equal(await q.evaluate(() => ripple.ui.master), true, 'pressing the master lane shows the master');
      assert.ok(await q.evaluate(() => ripple.commands.run('simplify-automation')), 'simplify runs on the master');
      assert.ok(await q.evaluate(() => ripple.commands.run('clear-all-automation')), 'clear runs on the master');
      await q.waitForFunction(() => !ripple.L.masterOf(ripple.song.room).automation.gain);
      await q.keyboard.press('Shift+A');

      // Monitor In on an unarmed Audio From track: track 4 listens to the Kick.
      await q.evaluate(() => ripple.testEdit('Audio From', (w, r) => ripple.L.setTrack(w, r, 3, { input: { from: 0, tap: 'mixer' } })));
      const peak4 = async () => {
        await q.evaluate(() => { ripple.engine.seek(0); });
        await q.keyboard.press('Space');
        let m = 0;
        for (let i = 0; i < 12; i++) { await q.waitForTimeout(80); m = Math.max(m, await q.evaluate(() => ripple.engine.status.peaks[3] || 0)); }
        await q.keyboard.press('Space');
        await q.waitForFunction(() => !ripple.ui.playing);
        return m;
      };
      const auto = await peak4();
      await q.locator('.head[data-lane="3"] .mon-in').click();
      await q.waitForFunction(() => ripple.song.tracks()[3].monitor === 'in' && ripple.song.monitorPlaced.get(3) === 'in');
      assert.ok(!(await q.evaluate(() => ripple.ui.armed.has(3))), 'not armed');
      const heard = await peak4();
      assert.ok(auto < 0.001 && heard > 0.05, `Monitor In is heard unarmed (Auto ${auto}, In ${heard})`);
      assert.ok(await q.evaluate(() => ripple.song.room.tracks.find((t) => t.lane === 3).monitor === 'in'), 'saved with the track');
      await q.keyboard.press('Control+Alt+m');
      assert.equal(await q.locator('#mixer .strip.track').nth(3).locator('.mon-in.on').count(), 1, 'the mixer strip shows it');
      await q.keyboard.press('Control+Alt+m');

      // The tempo changes while recording MIDI (notes keep their beats); recording audio, it's
      // locked, and the toast says why.
      await q.evaluate(() => ripple.testEdit('Synth', (w, r) => ripple.L.setTrack(w, r, 4, { instrument: ripple.L.synthOf(null) })));
      await q.locator('.head[data-lane="4"] .arm').click();
      await q.waitForFunction(() => ripple.ui.armed.has(4));
      await q.evaluate(() => { ripple.engine.seek(0); ripple.commands.run('record'); });
      await q.waitForFunction(() => ripple.ui.recording && ripple.ui.playing && !(ripple.engine.status.counting > 0) && ripple.engine.position() > 0.4 * 48000, null, { timeout: 8000 });
      const n1 = await q.evaluate(() => { const t = ripple.engine.position() / 48000; const from = ripple.ui.recording.from; ripple.midi.noteOn(60, 100); return { t, from }; });
      await q.waitForTimeout(250);
      await q.evaluate(() => ripple.midi.noteOff(60));
      await q.evaluate(() => ripple.testEdit('Tempo', (w, r) => ripple.L.setTempo(w, r, { bpm: 90 })));
      assert.equal(await q.evaluate(() => ripple.song.tempo().bpm), 90, 'the tempo changed while recording MIDI');
      await q.waitForTimeout(400);
      const t2 = await q.evaluate(() => { const t = ripple.engine.position() / 48000; ripple.midi.noteOn(64, 100); return t; });
      await q.waitForTimeout(200);
      await q.evaluate(() => ripple.midi.noteOff(64));
      await q.keyboard.press('Space');
      await q.waitForFunction(() => ripple.song.midiClips().some((c) => c.lane === 4), null, { timeout: 5000 });
      const rec = await q.evaluate((t2) => {
        const c = ripple.song.midiClips().find((x) => x.lane === 4);
        const map = ripple.L.tempoMapOf(ripple.song.room);
        // (The clip's notes in seconds from its start: back to beats at 90 bpm.)
        return { notes: c.notes.map((n) => [n.p, ripple.L.beatAt(map, c.at + n.t) - ripple.L.beatAt(map, c.at)]), second: ripple.L.beatAt(map, t2) - ripple.L.beatAt(map, c.at) };
      }, t2);
      assert.equal(rec.notes.length, 2, JSON.stringify(rec));
      assert.ok(Math.abs(rec.notes[0][1] - (n1.t - n1.from) * 2) < 0.1, `the first note keeps its beat: ${JSON.stringify(rec)} ${JSON.stringify(n1)}`);
      assert.ok(Math.abs(rec.notes[1][1] - rec.second) < 0.1, `the second lands on its beat at 90 bpm: ${JSON.stringify(rec)}`);
      // MPE (M20 bug 3): a controller that configures itself plays two notes on channels 2 and
      // 3, then bends channel 2 only; recording keeps the bend on that note, and no track lane.
      {
        const old = await q.evaluate(() => ripple.song.midiClips().filter((c) => c.lane === 4).map((c) => c.id));
        const was = await q.evaluate(() => ({ pos: ripple.engine.position(), scroll: ripple.view.scrollX }));
        await q.evaluate(() => { ripple.engine.seek(30 * 48000); ripple.commands.run('record'); });
        await q.waitForFunction(() => ripple.ui.recording && ripple.ui.playing && !(ripple.engine.status.counting > 0) && ripple.engine.position() > 30.3 * 48000, null, { timeout: 8000 });
        const sent = await q.evaluate(() => {
          const got = [];
          const control = ripple.engine.control.bind(ripple.engine);
          ripple.engine.control = (...a) => { got.push(a); return control(...a); };
          const m = (b) => ripple.midi.message(b, 'Seaboard');
          [[0xb0, 101, 0], [0xb0, 100, 6], [0xb0, 6, 15], [0x91, 60, 100], [0x92, 64, 100]].forEach(m);
          window.__mpeSent = got;
          window.__mpeControl = control;
          return ripple.midi.mpe;
        });
        assert.ok(sent, 'the configuration message turns MPE on');
        await q.waitForTimeout(150);
        await q.evaluate(() => { for (let k = 1; k <= 8; k++) ripple.midi.message([0xe1, 0, 64 + k * 2], 'Seaboard'); ripple.midi.message([0xb2, 74, 100], 'Seaboard'); });
        await q.waitForTimeout(150);
        await q.evaluate(() => { ripple.midi.message([0x81, 60, 0], 'Seaboard'); ripple.midi.message([0x82, 64, 0], 'Seaboard'); ripple.engine.control = window.__mpeControl; });
        await q.keyboard.press('Space');
        await q.waitForFunction((old) => ripple.song.midiClips().some((c) => c.lane === 4 && !old.includes(c.id)), old, { timeout: 5000 });
        const got = await q.evaluate((old) => {
          const c = ripple.song.room.midi.find((x) => x.lane === 4 && !old.includes(x.id));
          return { notes: c.notes, cc: c.cc || null, played: window.__mpeSent, engine: ripple.song.midiClips().find((x) => x.id === c.id).controls.filter((s) => s[1] === 3) };
        }, old);
        const n60 = got.notes.find((n) => n.p === 60), n64 = got.notes.find((n) => n.p === 64);
        assert.ok(n60?.bend?.length >= 1 && Math.abs(n60.bend.at(-1)[1] - 16 / 64 * 48) < 0.01, `note 60 keeps its bend: ${JSON.stringify(n60)}`);
        assert.ok(!n64?.bend && n64?.slide?.length === 1, `note 64 its slide only: ${JSON.stringify(n64)}`);
        assert.equal(got.cc, null, 'no track lane');
        assert.ok(got.played.length >= 9 && got.played.every((a) => a[0] === 4 && a[1] >= 3), 'played as the notes\' own');
        assert.ok(got.engine.length >= 1 && got.engine.every((s) => s[2] === 60), 'the engine plays the bend back on note 60');
        await q.evaluate(() => ripple.commands.run('mpe-input'));
        assert.ok(await q.evaluate(() => ripple.midi.state.mpe && localStorage.getItem('ripple-lite:mpe') === '1'), 'the MPE setting');
        await q.evaluate(() => ripple.commands.run('mpe-input'));
        assert.ok(await q.evaluate(() => !ripple.midi.state.mpe));
        // Back as it was: the clip gone, the playhead and the view at the start.
        await q.evaluate((old) => ripple.testEdit('Drop MPE clip', (w) => { for (const c of ripple.song.room.midi.filter((x) => x.lane === 4 && !old.includes(x.id))) ripple.L.removeClip(w, c.id); }), old);
        await q.evaluate((was) => { ripple.engine.seek(was.pos); ripple.view.scrollX = was.scroll; }, was);
      }
      await q.locator('.head[data-lane="4"] .arm').click();
      await q.locator('.head[data-lane="3"] .arm').click();
      await q.waitForFunction(() => ripple.ui.armed.has(3) && !ripple.ui.armed.has(4));
      await q.evaluate(() => ripple.commands.run('record'));
      await q.waitForFunction(() => ripple.ui.recording && ripple.ui.playing);
      await q.evaluate(() => ripple.testEdit('Tempo', (w, r) => ripple.L.setTempo(w, r, { bpm: 130 })));
      assert.equal(await q.evaluate(() => ripple.song.tempo().bpm), 90, 'locked while recording audio');
      assert.match(await q.textContent('#toast'), /locked while recording audio/);
      await q.keyboard.press('Space');
      await q.waitForFunction(() => !ripple.ui.recording && !ripple.ui.playing);
      await q.locator('.head[data-lane="3"] .arm').click();

      // Browser: tag a preset (T), put it in a collection (1), filter by the tag.
      await q.keyboard.press('Control+Alt+b');
      await q.waitForSelector('#browser:not([hidden])');
      const PID = 'fpx-echo-Dub Delay';
      await q.evaluate((id) => ripple.browser.select(id), PID);
      await q.waitForFunction((id) => ripple.browser.selected?.id === id, PID);
      await q.locator('#browser .br-list').focus();
      await q.keyboard.press('t');
      await q.waitForSelector('#browser input.br-rename');
      await q.keyboard.type('Warm');
      await q.keyboard.press('Enter');
      await q.waitForFunction((id) => ripple.browser.marks.get(id)?.tags.includes('warm') && document.activeElement?.classList.contains('br-list'), PID);
      await q.keyboard.press('1');
      await q.waitForFunction((id) => ripple.browser.marks.get(id)?.colors.includes(1), PID);
      await q.click('#browser .br-tag[data-tag="warm"]');
      assert.deepEqual(await q.evaluate(() => ripple.browser.rows.map((r) => r.id)), [PID], 'the tag shows only what has it');
      await q.click('#browser .br-tag[data-tag="warm"]');
      assert.deepEqual(await q.evaluate(() => ripple.browser.search('#warm')), [PID], '#warm in the search too');
      assert.deepEqual(await q.evaluate(() => ripple.browser.search('dub #warm')), [PID]);
      assert.deepEqual(await q.evaluate(() => ripple.browser.search('tape #warm')), []);
      await q.evaluate(() => ripple.browser.search(''));
      assert.deepEqual(await q.evaluate(() => ripple.browser.showCollection(1)), [PID], 'and in the Favorites collection');
      assert.ok(await q.evaluate(async () => (await (await import('./lite/library.js')).idbLibrary().all('tags')).some((r) => r.tags.includes('warm'))), 'kept in the library');

      // Hot-swap: an Echo on track 1; its ⇄ opens the browser on Echo presets, ↓ and Enter
      // load Dub Delay in its place (the same device, its place in the chain kept).
      await q.evaluate(() => ripple.testEdit('Echo', (w, r) => ripple.L.addDevice(w, r, 0, 'echo')));
      await q.evaluate(() => { ripple.ui.master = false; ripple.ui.ret = null; ripple.ui.lane = 0; ripple.ui.sel = new Set(); });
      await q.waitForSelector('#devices .device[data-kind="echo"] .dev-swap');
      const chainBefore = await q.evaluate(() => ripple.song.tracks()[0].devices.map((d) => [d.id, d.kind]));
      await q.click('#devices .device[data-kind="echo"] .dev-swap');
      await q.waitForFunction(() => ripple.browser.hot?.kind === 'echo' && ripple.browser.selected?.kind === 'preset');
      assert.ok(await q.evaluate(() => !document.querySelector('#browser .br-hot').hidden), 'the hot-swap bar shows');
      await q.evaluate(() => ripple.browser.select('fpx-echo-Tape Slap'));
      await q.locator('#browser .br-list').focus();
      await q.keyboard.press('ArrowDown');
      await q.waitForFunction(() => ripple.browser.selected?.name === 'Dub Delay');
      await q.keyboard.press('Enter');
      await q.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'echo')?.feedback === 0.8, null, { timeout: 3000 });
      assert.deepEqual(await q.evaluate(() => ripple.song.tracks()[0].devices.map((d) => [d.id, d.kind])), chainBefore, 'in its place');
      assert.ok(await q.evaluate(() => document.querySelector('#devices .device[data-kind="echo"]').classList.contains('hot')), 'the device shows it is hot-swapped');
      await q.keyboard.press('Escape');
      assert.equal(await q.evaluate(() => ripple.browser.hot), null, 'Esc ends hot-swap');

      // Contextual Browsing (Live 13): a click on the Echo's title opens the browser on what fits
      // there (Echo and its presets first, then the other audio effects, no instruments); → jumps
      // to the next kind, ← back; ↓ and Enter load Tape Slap in its place; Esc ends.
      await q.click('#devices .device[data-kind="echo"] .dev-head .dev-title');
      await q.waitForFunction(() => ripple.browser.context?.kind === 'echo' && ripple.browser.rows.length > 5 && document.activeElement?.classList.contains('br-list'));
      const ctxIds = await q.evaluate(() => ripple.browser.rows.map((r) => r.id));
      assert.equal(ctxIds[0], 'dev-echo', 'its own kind first');
      assert.ok(ctxIds.some((id) => id.startsWith('dev-') && id !== 'dev-echo'), 'other effects');
      assert.ok(!ctxIds.some((id) => /^(inst-|mfx-|smp-|fp-)/.test(id)), 'nothing that doesn\'t fit');
      assert.ok(await q.evaluate(() => !document.querySelector('#browser .br-mode').hidden), 'the contextual bar shows');
      assert.equal(await q.evaluate(() => ripple.browser.selected?.id), 'dev-echo');
      await q.keyboard.press('ArrowRight');
      assert.notEqual(await q.evaluate(() => ripple.browser.selected?.preset?.kind ?? ripple.browser.selected?.device), 'echo', '→ the next kind');
      await q.keyboard.press('ArrowLeft');
      assert.equal(await q.evaluate(() => ripple.browser.selected?.id), 'dev-echo', '← back');
      await q.keyboard.press('ArrowDown');
      assert.equal(await q.evaluate(() => ripple.browser.selected?.name), 'Tape Slap');
      await q.keyboard.press('Enter');
      await q.waitForFunction(() => ripple.song.tracks()[0].devices.find((d) => d.kind === 'echo')?.timeL === 110, null, { timeout: 3000 });
      assert.deepEqual(await q.evaluate(() => ripple.song.tracks()[0].devices.map((d) => [d.id, d.kind])), chainBefore, 'in its place');
      await q.keyboard.press('Escape');
      assert.equal(await q.evaluate(() => ripple.browser.context), null, 'Esc ends it');
      // The mixer slots' hook: an empty slot (index 0) takes the device Enter picks there.
      const devCount = await q.evaluate(() => ripple.song.tracks()[0].devices.length);
      await q.evaluate(async () => (await import('./lite/contextual.js')).openContextual({ lane: 0, id: null, index: 0 }));
      await q.waitForFunction(() => ripple.browser.context?.side === 'audio' && ripple.browser.rows.some((r) => r.id === 'dev-utility'));
      await q.evaluate(() => ripple.browser.select('dev-utility'));
      await q.evaluate(() => ripple.browser.swapIn('dev-utility'));
      await q.waitForFunction((n) => ripple.song.tracks()[0].devices.length === n + 1 && ripple.song.tracks()[0].devices[0].kind === 'utility', devCount);
      assert.equal(await q.evaluate(() => ripple.browser.hot?.kind), 'utility', 'then it is the one Enter replaces');
      await q.evaluate(() => ripple.browser.endHot());
      await q.evaluate(() => ripple.commands.run('undo'));
      await q.waitForFunction((n) => ripple.song.tracks()[0].devices.length === n, devCount);
      // From the mixer (Ctrl+Alt+M): a right-click on a slot opens Contextual Browsing on that
      // device, by name (not the hot-swap bar); an empty strip's slot browses into its chain.
      await q.evaluate(() => ripple.commands.run('mixer'));
      await q.waitForSelector('#mixer .strip.track .mix-slot');
      const slotDev = await q.evaluate(() => document.querySelector('#mixer .strip.track .mix-slot').dataset.device);
      await q.click('#mixer .strip.track .mix-slot >> nth=0', { button: 'right' });
      await q.waitForFunction(() => ripple.browser.context != null && document.activeElement?.classList.contains('br-list'), null, { timeout: 3000 });
      assert.ok(await q.evaluate(() => document.querySelector('#browser .br-hot').hidden), 'no hot-swap bar');
      const slotBar = await q.evaluate(() => document.querySelector('#browser .br-mode').textContent);
      const slotName = await q.evaluate((id) => ripple.L.deviceName(ripple.song.tracks()[0].devices.find((d) => d.id === id)), slotDev);
      assert.ok(!/undefined/.test(slotBar) && slotBar.includes(slotName), `the contextual bar names it: ${slotBar}`);
      assert.equal(await q.evaluate(() => ripple.browser.rows[0]?.rank), 0, 'its own kind first');
      await q.keyboard.press('Escape');
      assert.equal(await q.evaluate(() => ripple.browser.context), null);
      const nT = await q.evaluate(() => ripple.song.tracks().length);
      const laneWas = await q.evaluate(() => ripple.ui.lane);
      await q.evaluate(() => { ripple.ui.lane = ripple.song.tracks().length - 1; ripple.ui.lanes = new Set([ripple.ui.lane]); });
      await q.evaluate(() => ripple.commands.run('insert-track'));
      await q.waitForFunction((n) => ripple.song.tracks().length === n + 1, nT, { timeout: 3000 });
      // A new track has the default EQ and compressor: take them out, for an empty chain.
      await q.evaluate((n) => ripple.testEdit('Empty the chain', (w, r) => { for (const d of ripple.L.tracksOf(w, r)[n].devices) ripple.L.removeDevice(w, r, n, d.id); return true; }), nT);
      await q.waitForSelector('#mixer .strip.track .mix-slot.empty');
      await q.click('#mixer .strip.track .mix-slot.empty', { button: 'right' });
      await q.waitForFunction(() => ripple.browser.context?.side === 'audio' && ripple.browser.hot?.id === null && ripple.browser.hot?.index === 0, null, { timeout: 3000 });
      assert.match(await q.evaluate(() => document.querySelector('#browser .br-mode').textContent), /^Into the empty slot on /);
      await q.evaluate(() => ripple.browser.swapIn('dev-utility'));
      await q.waitForFunction((n) => ripple.song.tracks()[n].devices.map((d) => d.kind).join() === 'utility', nT);
      await q.keyboard.press('Escape');
      for (let i = 0; i < 3; i++) await q.evaluate(() => ripple.commands.run('undo'));
      await q.waitForFunction((n) => ripple.song.tracks().length === n, nT, { timeout: 3000 });
      await q.evaluate(() => ripple.commands.run('mixer'));
      await q.evaluate((l) => { ripple.ui.lane = l; ripple.ui.lanes = new Set([l]); }, laneWas);
      await q.click(`.head[data-lane="${laneWas}"] .name`);
      await q.waitForFunction((l) => ripple.ui.lane === l && document.querySelectorAll('#devices .device[data-device]').length > 0, laneWas);
      await q.waitForFunction(() => getComputedStyle(document.getElementById('mixer')).display === 'none' || document.getElementById('mixer').hidden);

      // Show Similar (Live 12): the factory Kick, analysed in the ML worker; the list starts with
      // it, then the sounds most like it. Its features are kept in the library.
      const simIds = await q.evaluate(() => ripple.browser.showSimilar('smp-kick'));
      assert.equal(simIds[0], 'smp-kick');
      await q.waitForFunction(() => ripple.browser.rows.length > 4 && ripple.browser.rows[0].id === 'smp-kick', null, { timeout: 20000 });
      assert.ok(await q.evaluate(() => !document.querySelector('#browser .br-mode').hidden && /Similar to Kick/.test(document.querySelector('#browser .br-mode').textContent)));
      assert.deepEqual(await q.evaluate(() => ripple.browser.autoTags('smp-kick')), ['one-shot', 'kick'], 'tagged a kick');
      assert.equal(await q.evaluate(() => ripple.browser.scanner.get('smp-kick')?.f.length), 34);
      await q.waitForFunction(async () => (await (await import('./lite/library.js')).idbLibrary().all('features')).some((r) => r.key === 'smp-kick'));
      await q.locator('#browser .br-list').focus();
      await q.keyboard.press('Escape');
      assert.equal(await q.evaluate(() => ripple.browser.similar), null, 'Esc ends it');
      // A preset's: its own kind's closest settings first.
      const presetSim = await q.evaluate(() => ripple.browser.showSimilar('fp-Bass'));
      assert.equal(presetSim[0], 'fp-Bass');
      assert.ok(presetSim.slice(1, 4).includes('fp-Sub Bass'), `Sub Bass near Bass: ${presetSim.slice(0, 5)}`);
      await q.evaluate(() => ripple.browser.endSimilar());

      // The tag filters: the drum hits, analysed, filtered to hats; then the Type group's chips
      // (kick or hat) in the panel.
      await q.evaluate(() => ripple.browser.select('smp-kick'));
      await q.evaluate(() => ripple.browser.filter(['hat']));
      await q.waitForFunction(() => { const ids = ripple.browser.rows.map((r) => r.id); return ids.includes('smp-hatClosed') && ids.includes('smp-hatOpen') && !ids.includes('smp-kick'); }, null, { timeout: 20000 });
      await q.evaluate(() => ripple.browser.showFilters(true));
      await q.click('#browser .br-ftag[data-tag="kick"]');
      await q.waitForFunction(() => { const ids = ripple.browser.rows.map((r) => r.id); return ids.includes('smp-kick') && ids.includes('smp-hatClosed') && !ids.includes('smp-snare'); });
      assert.ok(await q.evaluate(() => ripple.browser.search('kick').includes('smp-kick')), 'and with a search');
      assert.ok(!(await q.evaluate(() => ripple.browser.search('snare').length)), 'a search the filters leave nothing of');
      await q.evaluate(() => { ripple.browser.search(''); ripple.browser.filter([]); ripple.browser.showFilters(false); });

      // Browser round four (M23). Contextual Browsing from a track's header (right-click): an
      // audio track's opens on its chain's end, a MIDI track's on its instrument.
      await q.evaluate(() => ripple.browser.setOpen(false));
      await q.click('#heads .head[data-lane="0"] .name', { button: 'right' });
      await q.waitForFunction(() => ripple.browser.context?.lane === 0 && ripple.browser.rows.length > 3);
      const headCtx = await q.evaluate(() => ({ c: ripple.browser.context, t: ripple.song.tracks()[0] }));
      assert.equal(headCtx.c.side, headCtx.t.instrument ? 'instrument' : 'audio', `the track's side: ${JSON.stringify(headCtx.c)}`);
      await q.locator('#browser .br-list').focus();
      await q.keyboard.press('Escape');
      assert.equal(await q.evaluate(() => ripple.browser.context), null);
      // Into the chain's end: right-click the chain's "+"; Utility, picked, goes last.
      await q.evaluate(() => { ripple.ui.master = false; ripple.ui.ret = null; ripple.ui.lane = 0; });
      await q.waitForSelector('#devices > .add-device > .add-device-btn');
      const endBefore = await q.evaluate(() => ripple.song.tracks()[0].devices.map((d) => d.kind));
      await q.click('#devices > .add-device > .add-device-btn', { button: 'right' });
      await q.waitForFunction(() => ripple.browser.context?.side === 'audio' && ripple.browser.context.id === null && ripple.browser.rows.some((r) => r.id === 'dev-utility'));
      assert.ok(/Into the empty slot/.test(await q.evaluate(() => document.querySelector('#browser .br-mode').textContent)));
      await q.evaluate(() => ripple.browser.select('dev-utility'));
      await q.locator('#browser .br-list').focus();
      await q.keyboard.press('Enter');
      await q.waitForFunction((n) => ripple.song.tracks()[0].devices.length === n + 1, endBefore.length);
      assert.equal(await q.evaluate(() => ripple.song.tracks()[0].devices.at(-1).kind), 'utility', 'at the end of the chain');
      await q.keyboard.press('Escape');
      await q.evaluate(() => ripple.commands.run('undo'));
      await q.waitForFunction((n) => ripple.song.tracks()[0].devices.length === n, endBefore.length);

      // A row dropped on a mixer strip's device slots goes where the line shows: Utility on the
      // upper half of the Echo's slot lands just before the Echo (one undo step).
      await q.keyboard.press('Control+Alt+m');
      await q.waitForSelector('.mix-slots[data-lane="0"] .mix-slot[data-device]');
      const dropped = await q.evaluate(async () => {
        const kinds = () => ripple.song.tracks()[0].devices.map((d) => d.kind);
        const before = kinds();
        const echo = ripple.song.tracks()[0].devices.find((d) => d.kind === 'echo');
        const slot = document.querySelector(`.mix-slots[data-lane="0"] .mix-slot[data-device="${echo.id}"]`);
        const r = slot.getBoundingClientRect();
        const dt = new DataTransfer();
        dt.setData('text/x-ripple-browser', 'dev-utility');
        const at = { bubbles: true, cancelable: true, dataTransfer: dt, clientX: r.left + 5, clientY: r.top + 3 };
        const over = new DragEvent('dragover', at);
        slot.dispatchEvent(over);
        const marked = slot.classList.contains('drop-before') && over.defaultPrevented;
        slot.dispatchEvent(new DragEvent('drop', at));
        const t0 = performance.now();
        while (kinds().length === before.length && performance.now() - t0 < 3000) await new Promise((res) => setTimeout(res, 20));
        return { before, after: kinds(), marked, cleared: !document.querySelector('.mix-slot.drop-before') };
      });
      assert.ok(dropped.marked && dropped.cleared, `the drop line shows, then goes: ${JSON.stringify(dropped)}`);
      const echoAt = dropped.after.indexOf('echo');
      assert.equal(dropped.after[echoAt - 1], 'utility', `just before the Echo: ${JSON.stringify(dropped)}`);
      assert.equal(dropped.after.length, dropped.before.length + 1);
      await q.evaluate(() => ripple.commands.run('undo'));
      await q.waitForFunction((n) => ripple.song.tracks()[0].devices.length === n, dropped.before.length);
      await q.keyboard.press('Control+Alt+m');

      // Keyboard along the chain: a device clicked, → picks the next.
      const devs = await q.evaluate(() => [...document.querySelectorAll('#devices .device[data-device]')].map((d) => d.dataset.device));
      await q.click(`#devices .device[data-device="${devs[0]}"] .dev-head`, { position: { x: 4, y: 4 } });
      assert.equal(await q.evaluate(() => ripple.ui.device?.id), devs[0]);
      await q.keyboard.press('ArrowRight');
      assert.equal(await q.evaluate(() => ripple.ui.device?.id), devs[1], '→ the next device');
      await q.keyboard.press('End');
      assert.equal(await q.evaluate(() => ripple.ui.device?.id), devs.at(-1));
      await q.keyboard.press('ArrowLeft');
      assert.equal(await q.evaluate(() => ripple.ui.device?.id), devs.at(-2), '← the one before');

      // A pack from a .zip: its preset, sample and MIDI clip show under Packs and load.
      const pk = await q.evaluate(async () => {
        const { zip } = await import('./lite/zip.js');
        const { makePreset } = await import('./lite/presets.js');
        const { soundWav } = await import('./lite/kit.js');
        const enc = new TextEncoder();
        const bytes = zip([
          { name: 'Test Pack/pack.json', bytes: enc.encode(JSON.stringify({ name: 'Test Pack', author: 'Check' })) },
          { name: 'Test Pack/Presets/Glue.json', bytes: enc.encode(JSON.stringify(makePreset('glue', 'Pack Glue', { threshold: -20 }))) },
          { name: 'Test Pack/Samples/Hit.wav', bytes: soundWav('kick') },
          { name: 'Test Pack/Clips/Riff.json', bytes: enc.encode(JSON.stringify({ format: 'ripple-clip', name: 'Riff', loop: 4, notes: [{ p: 48, t: 0, d: 1, v: 100 }] })) },
        ]);
        const rec = await ripple.browser.importPack(bytes, 'test.zip');
        const ids = [...ripple.browser.tree.nodes.keys()].filter((k) => k.startsWith(`pk-${rec.key}`));
        return { key: rec.key, ids };
      });
      assert.equal(pk.ids.length, 7, `the pack, its 3 folders and 3 items: ${JSON.stringify(pk.ids)}`);
      const glue = pk.ids.find((k) => k.endsWith('Glue.json'));
      assert.ok(await q.evaluate(async (id) => { const n = ripple.browser.tree.get(id); return n.kind === 'preset' && n.preset.kind === 'glue'; }, glue));
      const riff = pk.ids.find((k) => k.endsWith('Riff.json'));
      assert.ok(await q.evaluate(async (id) => ripple.browser.load(id, { type: 'track', lane: 5, at: 0 }), riff), 'its MIDI clip loads');
      await q.waitForFunction(() => ripple.song.midiClips().some((c) => c.lane === 5 && c.notes[0]?.p === 48));

      // Preview Sync warps: a loop at another tempo plays at its speed with its pitch kept.
      const pv = await q.evaluate(async () => {
        const p = ripple.browser.preview;
        p.setOn(true);
        p.setSync(true);
        const { soundWav, BEAT_BPM } = await import('./lite/kit.js');
        await ripple.browser.preview.play('beat-check', 'Beat', async () => soundWav('beat'));
        return { last: p.state.last, bpm: ripple.song.tempo().bpm, beat: BEAT_BPM };
      });
      assert.ok(pv.last && Math.abs(pv.last.rate - 1) > 0.01, `the loop needs speeding: ${JSON.stringify(pv)}`);
      assert.equal(pv.last.playbackRate, 1, 'played at its own pitch');
      assert.ok(Math.abs(pv.last.frames - pv.last.source / pv.last.rate) < 0.02 * pv.last.source, `warped to the tempo: ${JSON.stringify(pv)}`);
      await q.evaluate(() => ripple.browser.preview.stop());
      await q.keyboard.press('Control+Alt+b');

      // The Info View (Shift+?): help for what is under the mouse.
      await q.keyboard.press('Shift+?');
      await q.waitForSelector('#info:not([hidden])');
      const play = await q.locator('#play').boundingBox();
      await q.mouse.move(play.x + 5, play.y + 5);
      await q.mouse.move(play.x + 8, play.y + 8);
      await q.waitForFunction(() => /Play or stop/.test(document.getElementById('info').textContent));
      const kick = await q.evaluate(() => { const c = ripple.song.clips().find((x) => x.name === 'Kick'); const r = document.getElementById('ink').getBoundingClientRect(); return { x: r.left + ripple.view.x(c.at + 0.5), y: r.top + ripple.view.y(c.lane) + 40 }; });
      await q.mouse.move(kick.x, kick.y);
      await q.mouse.move(kick.x + 3, kick.y);
      await q.waitForFunction(() => /Audio clip Kick/.test(document.getElementById('info').textContent));
      await q.keyboard.press('Shift+?');
      assert.ok(await q.evaluate(() => document.getElementById('info').hidden), 'Shift+? hides it');

      // A scene's follow action: scene 1 (the Pad) goes on to scene 2 (the Kick) after a bar.
      const scenes = await q.evaluate(async () => {
        const L = ripple.L;
        const ids = L.sessionOf(ripple.song.room).scenes.map((s) => s.id);
        const pad = ripple.song.clips().find((c) => c.name === 'Pad'), k = ripple.song.clips().find((c) => c.name === 'Kick');
        await ripple.testEdit('Scenes', (w, r) => {
          L.clipToSlot(w, r, pad.id, pad.lane, ids[0]);
          L.clipToSlot(w, r, k.id, k.lane, ids[1]);
          L.setSceneFollow(w, r, ids[0], { on: true, time: 4, a: 'next', chanceA: 100, chanceB: 0 });
        });
        return { ids, pad: pad.lane, kick: k.lane };
      });
      await q.keyboard.press('Tab');
      await q.evaluate((id) => ripple.session.launchSceneOf(id), scenes.ids[0]);
      await q.waitForFunction((l) => ripple.session.state.get(l)?.playing, scenes.pad, { timeout: 5000 });
      await q.waitForFunction(({ l, id }) => ripple.session.state.get(l)?.playing?.scene === id, { l: scenes.kick, id: scenes.ids[1] }, { timeout: 6000 });
      // Tab opened the grid alone (it fills the window); Ctrl+Shift+F splits it and back.
      assert.ok(await q.evaluate(() => document.body.classList.contains('session-full') && getComputedStyle(document.querySelector('main')).display === 'none'), 'the grid fills the window');
      await q.keyboard.press('Control+Shift+F');
      assert.ok(await q.evaluate(() => !document.body.classList.contains('session-full') && getComputedStyle(document.querySelector('main')).display !== 'none'), 'split above the arrangement');
      await q.keyboard.press('Control+Shift+F');
      await q.keyboard.press('Space');
      await lctx.close();
    }

    // Freeze: the track's sound renders (in the export worker) to a recording that plays in
    // place of its clips; its head shows it frozen and its devices are greyed with an Unfreeze
    // button; Unfreeze brings everything back.
    {
      const lane = await page.evaluate(() => ripple.song.audioClips()[0].lane);
      await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('freeze'); }, lane);
      await page.waitForFunction((l) => !!ripple.song.tracks()[l].frozen, lane, { timeout: 30000 });
      const f = await page.evaluate((l) => ripple.song.tracks()[l].frozen, lane);
      assert.ok(f.len > 1 && f.at === 0, `a recording of the track (${JSON.stringify(f)})`);
      assert.match(await page.evaluate(() => ripple.song.undos.at(-1).label), /Freeze track/);
      await page.waitForFunction((l) => ripple.song.placed.has(`frozen-${l}`) && ![...ripple.song.placed].some(([id, p]) => p.lane === l && id !== `frozen-${l}`), lane, { timeout: 10000 });
      await page.waitForSelector(`.head.frozen[data-lane="${lane}"] .frozen-tag`, { timeout: 5000 });
      if (await page.evaluate(() => !document.body.classList.contains('no-devices'))) {
        await page.waitForSelector('#devices .frozen-banner', { timeout: 5000 });
        assert.ok(await page.evaluate(() => document.querySelector('#devices .frozen-chain')?.inert), 'the chain is greyed and can\'t be changed');
      }
      await page.keyboard.press('Space');
      await page.waitForTimeout(800);
      const fm = await page.evaluate(() => [...ripple.engine.status.master]);
      await page.keyboard.press('Space');
      assert.ok(fm[0] > 0, `a frozen song still plays (${fm})`);
      // The frozen recording follows the tempo: at another tempo the engine warps it by beats.
      const bpm0 = await page.evaluate(() => ripple.song.tempo().bpm);
      await page.evaluate((b) => ripple.testEdit('Tempo', (w, r) => ripple.L.setTempo(w, r, { bpm: b / 2 })), bpm0);
      // In Complex (bug 8), starting afresh on the recording's own hits.
      await page.waitForFunction((l) => ripple.song.placed.get(`frozen-${l}`)?.warp?.mode === 2, lane, { timeout: 10000 });
      await page.evaluate((b) => ripple.testEdit('Tempo', (w, r) => ripple.L.setTempo(w, r, { bpm: b })), bpm0);
      await page.waitForFunction((l) => ripple.song.placed.has(`frozen-${l}`) && !ripple.song.placed.get(`frozen-${l}`).warp, lane, { timeout: 10000 });
      // Its clips can't be edited: a move is refused, and the toast offers Unfreeze.
      const fc = await page.evaluate((l) => ripple.song.audioClips().find((c) => c.lane === l), lane);
      await page.evaluate((c) => ripple.testEdit('Move clip', (w) => ripple.L.moveClip(w, c.id, { at: c.at + 1.5, lane: c.lane })), fc);
      await page.waitForSelector('#toast.show .toast-action', { timeout: 3000 });
      assert.match(await page.evaluate(() => document.querySelector('#toast').textContent), /is frozen/);
      assert.equal(await page.evaluate((id) => ripple.song.audioClips().find((c) => c.id === id).at, fc.id), fc.at, 'the clip stayed');
      await page.click('#toast .toast-action');
      await page.waitForFunction((l) => !ripple.song.tracks()[l].frozen && !ripple.song.placed.has(`frozen-${l}`), lane, { timeout: 10000 });
      assert.ok(await page.evaluate(() => !document.querySelector('.head.frozen')), 'no head shows frozen');
    }

    // Hardware in renders (M23 bug 2): a track with an External Audio Effect can't be frozen
    // or exported in the browser (its hardware isn't there): the refusal says so, the export
    // dialog says it before Export, and nothing is frozen or rendered.
    {
      const lane = await page.evaluate(() => ripple.song.audioClips()[0].lane);
      await page.evaluate((l) => ripple.testEdit('Add device', (w, r) => ripple.L.insertDevice(w, r, l, 'externalFx')), lane);
      await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('freeze'); }, lane);
      await page.waitForFunction(() => /This track plays hardware: render it in the desktop app/.test(document.querySelector('#toast.show')?.textContent || ''), null, { timeout: 5000 });
      await page.waitForTimeout(300);
      assert.ok(await page.evaluate((l) => !ripple.song.tracks()[l].frozen, lane), 'not frozen');
      await page.keyboard.press('Control+Shift+R');
      await page.waitForSelector('#export-box:not([hidden]) .export-hw:not([hidden])', { timeout: 5000 });
      assert.match(await page.evaluate(() => document.querySelector('.export-hw').textContent), /export it in the desktop app/);
      const exported = await page.evaluate(() => ripple.lastExport);
      await page.click('#export-go');
      await page.waitForFunction(() => /This song plays hardware/.test(document.querySelector('#toast.show')?.textContent || ''), null, { timeout: 5000 });
      assert.deepEqual(await page.evaluate(() => ripple.lastExport), exported, 'nothing exported');
      await page.click('#export-cancel');
      await page.evaluate(() => ripple.song.undo());
      await page.waitForFunction((l) => !ripple.L.flatDevices(ripple.song.tracks()[l].devices).some((d) => d.kind === 'externalFx'), lane);
    }

    // Group freeze (M21): a group of one audio track freezes its bus; the track inside rests
    // (the engine skips it: its head is dimmed and its devices show the group's banner), and
    // Unfreeze brings it back. Then Deactivate: Ctrl+Alt+0 switches a track off (dimmed, ⏻ in
    // its head, the engine told), and the ⏻ switches it on again.
    {
      const lane = await page.evaluate(() => ripple.song.audioClips()[0].lane);
      // (Its Session slots, from earlier checks, go first: a group whose tracks have some
      // isn't frozen, since they could not play while it is.)
      const g = await page.evaluate((l) => ripple.testEdit('Group', (w, r) => {
        for (const id of Object.keys(ripple.L.sessionOf(ripple.song.room).slots[l] || {})) ripple.L.clearSlot(w, r, l, id);
        // (No sends either, first: a track that sends is frozen with the group, below.)
        ripple.L.setTrack(w, r, l, { sends: [], automation: Object.fromEntries(Object.entries(ripple.L.tracksOf(w, r)[l].automation || {}).filter(([k]) => !/^send[A-Z]/.test(k))) });
        return ripple.L.groupTracks(w, r, [l], 'Bus');
      }), lane);
      const member = g + 1;
      await page.evaluate((x) => { ripple.ui.lane = x; ripple.commands.run('freeze'); }, g);
      await page.waitForFunction((x) => !!ripple.song.tracks()[x].frozen, g, { timeout: 30000 })
        .catch(async (e) => { throw new Error(`the group froze not: ${await page.evaluate(() => document.querySelector('#toast').textContent)} (${e.message})`); });
      await page.waitForFunction(([x, m]) => ripple.song.placed.has(`frozen-${x}`) && ![...ripple.song.placed].some(([, p]) => p.lane === m), [g, member], { timeout: 10000 });
      await page.waitForFunction((m) => ripple.engine.trackSent.get(m)?.on === false, member, { timeout: 5000 });
      await page.waitForSelector(`.head.frozen[data-lane="${g}"] .frozen-tag`, { timeout: 5000 });
      await page.waitForSelector(`.head.inactive[data-lane="${member}"]`, { timeout: 5000 });
      if (await page.evaluate(() => !document.body.classList.contains('no-devices'))) {
        await page.evaluate((m) => { ripple.ui.lane = m; ripple.song.emit(); }, member);
        await page.waitForFunction(() => /which is frozen/.test(document.querySelector('#devices .frozen-banner')?.textContent || ''), null, { timeout: 5000 });
      }
      await page.keyboard.press('Space');
      await page.waitForTimeout(600);
      const gm = await page.evaluate(() => [...ripple.engine.status.master]);
      await page.keyboard.press('Space');
      assert.ok(gm[0] > 0, `a frozen group still plays (${gm})`);
      await page.evaluate((x) => { ripple.ui.lane = x; ripple.commands.run('freeze'); }, g);
      await page.waitForFunction(([x, m]) => !ripple.song.tracks()[x].frozen && ripple.engine.trackSent.get(m)?.on !== false, [g, member], { timeout: 10000 });
      // A track that sends to a return is frozen with its group, for its sends (M21 referee
      // bug 1): it plays its own recording into them only, and its banner says so.
      await page.evaluate((m) => ripple.testEdit('Send', (w, r) => ripple.L.setTrack(w, r, m, { sends: [0.5] })), member);
      await page.evaluate((x) => { ripple.ui.lane = x; ripple.commands.run('freeze'); }, g);
      await page.waitForFunction(([x, m]) => !!ripple.song.tracks()[x].frozen && ripple.song.tracks()[m].frozen?.sends, [g, member], { timeout: 30000 });
      await page.waitForFunction((m) => ripple.engine.trackSent.get(m)?.on !== false && ripple.engine.trackSent.get(m)?.only === true, member, { timeout: 5000 });
      if (await page.evaluate(() => !document.body.classList.contains('no-devices'))) {
        await page.evaluate((m) => { ripple.ui.lane = m; ripple.song.emit(); }, member);
        await page.waitForFunction(() => /into its sends/.test(document.querySelector('#devices .frozen-banner')?.textContent || ''), null, { timeout: 5000 });
      }
      await page.evaluate((x) => { ripple.ui.lane = x; ripple.commands.run('freeze'); }, g);
      await page.waitForFunction(([x, m]) => !ripple.song.tracks()[x].frozen && !ripple.song.tracks()[m].frozen && ripple.engine.trackSent.get(m)?.only === false, [g, member], { timeout: 10000 });
      // Unfreeze, Freeze and Group undone (the history may be at its cap: by what they did).
      for (let i = 0; i < 6 && await page.evaluate(() => ripple.song.tracks().some((t) => t.group && t.name === 'Bus')); i++) await page.evaluate(() => ripple.song.undo());
      assert.ok(await page.evaluate(() => !ripple.song.tracks().some((t) => t.group && t.name === 'Bus')), 'the group is undone');

      await page.evaluate((l) => { ripple.ui.lane = l; ripple.ui.lanes = new Set([l]); }, lane);
      await page.keyboard.press('Control+Alt+0');
      await page.waitForFunction((l) => ripple.song.tracks()[l].active === false && ripple.engine.trackSent.get(l)?.on === false, lane, { timeout: 5000 });
      await page.waitForSelector(`.head.inactive[data-lane="${lane}"] .inactive-tag`, { timeout: 5000 });
      assert.match(await page.evaluate(() => ripple.song.undos.at(-1).label), /Deactivate track/);
      await page.click(`.head[data-lane="${lane}"] .inactive-tag`);
      await page.waitForFunction((l) => ripple.song.tracks()[l].active !== false && ripple.engine.trackSent.get(l)?.on === true, lane, { timeout: 5000 });
      assert.ok(await page.evaluate((l) => !document.querySelector(`.head.inactive[data-lane="${l}"]`), lane), 'its head is lit again');
      await page.evaluate(() => { ripple.song.undo(); ripple.song.undo(); });
    }

    // Bounce (bounce.js, Live 12.2 and 12.3's): an effect track bounced in place, a group bounced
    // in place, clips to a new track (Ctrl+B) and Paste Bounced Audio (Ctrl+Alt+Shift+V). Each
    // one undo step, and the song renders as it did live (the offline render null-tested; the
    // track's meter while playing reads as it did).
    {
      const undoAt = await page.evaluate(() => ripple.song.undos.length);
      const lane = await page.evaluate(() => ripple.song.audioClips()[0].lane);
      // An effect on it (a delay, whose tail must stay), and no Session clips (a group of a
      // track with some isn't bounced whole, as it isn't frozen).
      await page.evaluate((l) => ripple.testEdit('Bounce setup', (w, r) => {
        for (const id of Object.keys(ripple.L.sessionOf(ripple.song.room).slots[l] || {})) ripple.L.clearSlot(w, r, l, id);
        ripple.L.insertDevice(w, r, l, 'delay');
      }), lane);
      const mixNow = () => page.evaluate(async () => {
        const { render } = await import('./lite/render.js');
        const r = render(ripple.engine.wasm, await ripple.song.renderJob(0, 8));
        window.__bounceMix = r;
        let peak = 0;
        for (let i = 0; i < r.left.length; i++) peak = Math.max(peak, Math.abs(r.left[i]), Math.abs(r.right[i]));
        return peak;
      });
      const against = () => page.evaluate(async () => {
        const was = window.__bounceMix;
        const { render } = await import('./lite/render.js');
        const r = render(ripple.engine.wasm, await ripple.song.renderJob(0, 8));
        let diff = 0, peak = 0;
        for (let i = 0; i < r.left.length; i++) {
          diff = Math.max(diff, Math.abs(r.left[i] - was.left[i]), Math.abs(r.right[i] - was.right[i]));
          peak = Math.max(peak, Math.abs(r.left[i]), Math.abs(r.right[i]));
        }
        return { diff, peak };
      });
      const livePeak = await mixNow();
      assert.ok(livePeak > 0.02, `the song sounds (${livePeak})`);
      const meterLive = await trackPeak(page, lane, 0, 1500);
      const ran = (id, label) => page.waitForFunction(([label]) => ripple.song.undos.at(-1)?.label === label, [label], { timeout: 30000 })
        .catch(async (e) => { throw new Error(`${id}: ${await page.evaluate(() => document.querySelector('#toast').textContent)} (${e.message})`); });
      await page.evaluate((l) => { ripple.ui.lane = l; ripple.commands.run('bounce-in-place'); }, lane);
      await ran('bounce-in-place', 'Bounce track in place');
      const t = await page.evaluate((l) => ripple.song.tracks()[l], lane);
      assert.ok(t.devices.some((d) => d.kind === 'delay' && d.on === false) && !t.frozen, 'its delay is kept, switched off');
      assert.ok(await page.evaluate((l) => ripple.song.audioClips().filter((c) => c.lane === l).every((c) => /\(Bounce\)$/.test(c.name)), lane), 'its clips are named (Bounce)');
      let cmp = await against();
      assert.ok(cmp.diff < 1e-4 && Math.abs(cmp.peak - livePeak) < 1e-4, `an effect track bounced in place sounds as it did: ${JSON.stringify(cmp)}`);
      const meterBounced = await trackPeak(page, lane, 0, 1500);
      assert.ok(meterBounced > meterLive * 0.7 && meterBounced < meterLive * 1.4, `its meter reads as it did live (${meterLive} → ${meterBounced})`);
      await page.evaluate(() => ripple.song.undo());
      await page.waitForFunction((l) => ripple.song.tracks()[l].devices.some((d) => d.kind === 'delay' && d.on !== false), lane);

      // A group of it, with a saturator: bounced in place, its bus is one audio track. (Its
      // track's sends to the returns go with the track, as in Live, and the toast says so; for
      // the null test it sends nothing.)
      const g = await page.evaluate((l) => ripple.testEdit('Group', (w, r) => {
        ripple.L.setTrack(w, r, l, { sends: ripple.song.tracks()[l].sends.map(() => 0) });
        const g = ripple.L.groupTracks(w, r, [l], 'Bounce Bus');
        ripple.L.insertDevice(w, r, g, 'saturator');
        return g;
      }), lane);
      await mixNow();
      await page.evaluate((x) => { ripple.ui.lane = x; ripple.commands.run('bounce-in-place'); }, g);
      await ran('bounce-in-place (group)', 'Bounce group in place');
      assert.ok(await page.evaluate((x) => { const t = ripple.song.tracks()[x]; return t.name === 'Bounce Bus' && !t.group; }, g), 'the group is an audio track');
      cmp = await against();
      assert.ok(cmp.diff < 1e-4 && cmp.peak > 0.02, `a group bounced in place sounds as it did: ${JSON.stringify(cmp)}`);
      assert.doesNotMatch(await page.textContent('#toast'), /sends of/, 'no sends went');
      await page.evaluate(() => ripple.song.undo());
      await page.waitForFunction((x) => ripple.song.tracks()[x]?.group, g);
      // (The group goes too: through its saturator the float noise of any two renders of the
      // same sound grows past the null test's -80 dB.)
      await page.evaluate(() => ripple.song.undo());
      await page.waitForFunction(() => !ripple.song.tracks().some((t) => t.name === 'Bounce Bus'));

      // Its clips to a new track (Ctrl+B): the original kept, switched off.
      const member = lane;
      const out0 = await page.evaluate((l) => ripple.song.tracks()[l].output ?? null, lane);
      await mixNow();
      await page.evaluate((m) => { ripple.ui.range = null; ripple.ui.sel = new Set(ripple.song.audioClips().filter((c) => c.lane === m).map((c) => c.id)); ripple.ui.lane = m; }, member);
      await page.keyboard.press('Control+b');
      await ran('bounce-new', 'Bounce to new track');
      const made = await page.evaluate((m) => ({ t: ripple.song.tracks()[m + 1], src: ripple.song.tracks()[m] }), member);
      assert.match(made.t.name, /\(Bounce\)$/);
      assert.equal(made.t.output ?? null, out0, 'where the original plays');
      assert.equal(made.src.active, false, 'the original is switched off');
      cmp = await against();
      assert.ok(cmp.diff < 1e-4 && cmp.peak > 0.02, `bounced to a new track, the song sounds as it did: ${JSON.stringify(cmp)}`);

      // Paste Bounced Audio: a copied clip pasted onto an empty audio track as audio.
      const empty = await page.evaluate(() => { const used = new Set(ripple.song.clips().map((c) => c.lane)); return ripple.song.tracks().find((t) => !used.has(t.lane) && !t.instrument && !t.group && !ripple.L.groupsOf(ripple.song.tracks(), t.lane).length)?.lane; });
      assert.ok(empty != null, 'an empty audio track');
      await page.evaluate((m) => { ripple.ui.sel = new Set([ripple.song.audioClips().find((c) => c.lane === m).id]); ripple.ui.range = null; }, member + 1);
      await page.keyboard.press('Control+c');
      await page.evaluate((e) => { ripple.ui.lane = e; ripple.ui.takeSel = null; }, empty);
      await page.keyboard.press('Control+Alt+Shift+V');
      await ran('paste-bounced', 'Paste bounced audio');
      assert.ok(await page.evaluate((e) => ripple.song.audioClips().some((c) => c.lane === e && /\(Bounce\) \(Bounce\)$/.test(c.name)), empty), 'pasted as audio');
      for (let i = 0; i < 8 && (await page.evaluate(() => ripple.song.undos.length)) > undoAt; i++) await page.evaluate(() => ripple.song.undo());
      assert.ok(await page.evaluate(() => !ripple.song.tracks().some((t) => t.name === 'Bounce Bus')), 'all undone');
    }

    // Project versions: save a named one, change the song, restore it from the list (one undo
    // step), and Undo brings the change back.
    {
      await page.evaluate(() => ripple.commands.run('versions'));
      await page.waitForSelector('#versions-box:not([hidden])', { timeout: 3000 });
      await page.fill('#version-name', 'Before rename');
      await page.click('#version-save');
      await page.waitForFunction(() => document.querySelectorAll('#versions-list li[data-id]').length === 1, null, { timeout: 5000 });
      const was = await page.evaluate(() => ripple.song.room.title);
      await page.evaluate(() => ripple.testEdit('Rename song', (w, r) => { w.rooms.find((x) => x.id === r).title = 'Renamed later'; }));
      await page.click('#versions-list li[data-id] .restore');
      await page.waitForFunction((t) => ripple.song.room.title === t, was, { timeout: 5000 });
      assert.match(await page.evaluate(() => ripple.song.undos.at(-1).label), /Restore version "Before rename"/);
      await page.evaluate(() => ripple.song.undo());
      assert.equal(await page.evaluate(() => ripple.song.room.title), 'Renamed later');
      await page.click('#versions-close');
      assert.ok(await page.evaluate(() => document.getElementById('versions-box').hidden));
      await page.evaluate(() => ripple.song.undo()); // the rename too, so the song is as it was
    }

    // Separate to Stems and Convert to MIDI (convert.js), with the networks mocked
    // (window.__rippleMlMock: no model is downloaded; the separator gives each stem a quarter
    // of the mix, the harmony model hears a C major chord): right-click an audio clip, its menu,
    // the quality and download prompt, progress, four stem tracks that add up to the clip and
    // a muted original, one undo; Cancel leaves the song as it was; harmony, melody and drums
    // each make a MIDI track below the clip (drums on a Drum Rack).
    {
      const sctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      const q = await sctx.newPage();
      q.on('pageerror', (e) => errors.push(`stems: ${e.message}`));
      q.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`stems: ${x.text()}`); });
      await q.addInitScript(() => {
        const access = { inputs: new Map(), outputs: new Map(), onstatechange: null };
        Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
        window.__rippleMlMock = true;
      });
      await q.goto(`${url}?demo`);
      await q.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
      const clipAt = (name) => q.evaluate((n) => {
        const c = ripple.song.clips().find((x) => x.name === n);
        const r = document.getElementById('ink').getBoundingClientRect();
        return { x: r.left + ripple.view.x(c.at) + 20, y: r.top + ripple.view.y(c.lane) + 30 };
      }, name);
      const menu = async (name, entry) => {
        const p = await clipAt(name);
        await q.mouse.click(p.x, p.y, { button: 'right' });
        await q.waitForSelector('.ml-menu');
        await q.click(`.ml-menu button:has-text("${entry}")`);
      };
      const before = await q.evaluate(() => ripple.song.snapshot());
      const undos = await q.evaluate(() => ripple.song.undos.length);
      // Cancel at the prompt: nothing changes.
      await menu('Bass', 'Separate to Stems');
      await q.waitForSelector('.ml-box .ml-go');
      assert.match(await q.textContent('.ml-box'), /Demucs/);
      assert.match(await q.textContent('.ml-box'), /MB/, 'the download size is shown');
      await q.click('.ml-box button:has-text("Cancel")');
      assert.equal(await q.evaluate(() => document.querySelector('.ml-box')), null);
      // Only what the clip plays is separated: trim it to its middle first.
      await q.evaluate(() => ripple.testEdit('Trim', (w) => ripple.L.trimClip(w, ripple.song.clips().find((c) => c.name === 'Bass').id, { start: 0.5, end: 3.5 })));
      const trimmed = await q.evaluate(() => ripple.song.snapshot());
      // Separate (Best: two passes).
      await menu('Bass', 'Separate to Stems');
      await q.selectOption('.ml-box .ml-quality', 'best');
      await q.click('.ml-box .ml-go');
      await q.waitForFunction(() => ripple.song.clips().length === 7, null, { timeout: 60000 });
      // Heard, not just placed: the stems' tracks rendered together against the original's
      // track alone over the clip (its mute lifted for the render).
      const heard = (lanes, a, b) => q.evaluate(async ([lanes, a, b]) => {
        const { render } = await import('./lite/render.js');
        const job = await ripple.song.renderJob(a, b);
        for (const t of job.tracks) t.mute = !lanes.includes(t.lane);
        return Array.from(render(ripple.engine.wasm, job).left);
      }, [lanes, a, b]);
      const sep = await q.evaluate(async () => {
        const tracks = ripple.song.tracks();
        const stems = ripple.song.clips().filter((c) => / \((Vocals|Drums|Bass|Other)\)$/.test(c.name));
        const src = ripple.song.clips().find((c) => c.name === 'Bass');
        const media = (await ripple.song.media(stems[0].media)).buffer.length;
        const wav = ripple.song.files[stems[0].media];
        return {
          lanes: stems.map((c) => [c.name, c.lane, c.at, c.len]), names: tracks.slice(2, 6).map((t) => t.name), muted: tracks[1].mute,
          pad: ripple.song.clips().find((c) => c.name === 'Pad').lane, src: [src.at, src.len], wav: wav.mime, label: ripple.song.undos.at(-1).label,
          media, part: Math.round((src.src[1] - src.src[0]) * 48000),
        };
      });
      assert.ok(Math.abs(sep.media - sep.part) <= 2, `only the audible part is separated (${sep.media} frames for ${sep.part})`);
      {
        const [a, b] = [sep.src[0], sep.src[0] + sep.src[1]];
        const orig = await heard([1], a, b), stems = await heard([2, 3, 4, 5], a, b);
        let e = 0, p = 0;
        for (let i = 0; i < orig.length; i++) { e += (stems[i] - orig[i]) ** 2; p += orig[i] ** 2; }
        assert.ok(p > 1 && 10 * Math.log10(e / p) < -40, `the stems played add up to the clip played (${(10 * Math.log10(e / p)).toFixed(1)} dB)`);
      }
      assert.deepEqual(sep.lanes.map((x) => x[1]), [2, 3, 4, 5]);
      assert.deepEqual(sep.lanes.map((x) => x[0]), ['Bass (Vocals)', 'Bass (Drums)', 'Bass (Bass)', 'Bass (Other)']);
      for (const x of sep.lanes) assert.deepEqual(x.slice(2), sep.src, 'each stem lines up with the clip');
      assert.ok(sep.names.every((n) => / (Vocals|Drums|Bass|Other)$/.test(n)), `stem tracks named (${sep.names})`);
      assert.ok(sep.muted, 'the original track is muted');
      assert.equal(sep.pad, 6, 'the tracks below moved down');
      assert.equal(sep.wav, 'audio/wav');
      assert.equal(sep.label, 'Separate to stems');
      await q.evaluate(() => ripple.song.undo());
      assert.equal(await q.evaluate(() => ripple.song.snapshot()), trimmed, 'one undo takes it all back');
      // Separate Stems for Time Selection (Live 12.4), three stems merged to one track: only
      // the selected part is separated, the merged clip plays three quarters of it (the mocked
      // network gives each stem a quarter), the original's part falls silent and the rest of it
      // plays on, on a track that isn't muted.
      {
        const src = await q.evaluate(() => { const c = ripple.song.clips().find((x) => x.name === 'Bass'); return { at: c.at, len: c.len, lane: c.lane }; });
        const r = { start: src.at + src.len * 0.25, end: src.at + src.len * 0.6 };
        const whole = await heard([1], src.at, src.at + src.len);
        await q.evaluate(([r, lane]) => { ripple.ui.range = { ...r, lanes: new Set([lane]) }; }, [r, src.lane]);
        await menu('Bass', 'Separate Stems for Time Selection');
        await q.waitForSelector('.ml-box .ml-stem');
        assert.ok(await q.isDisabled('.ml-box .ml-merge'), 'Merge needs two or three stems');
        await q.uncheck('.ml-box .ml-stem[data-stem="vocals"]');
        assert.ok(!(await q.isDisabled('.ml-box .ml-merge')));
        await q.check('.ml-box .ml-merge');
        await q.click('.ml-box .ml-go');
        await q.waitForFunction(() => ripple.song.undos.at(-1)?.label === 'Separate stems for time selection', null, { timeout: 60000 });
        const got = await q.evaluate(() => {
          const t = ripple.song.tracks();
          const m = ripple.song.clips().filter((c) => c.lane === 2);
          return { names: t.slice(1, 4).map((x) => x.name), mute: t[1].mute, merged: m.map((c) => [c.name, c.at, c.len]), bass: ripple.song.clips().filter((c) => c.lane === 1).length };
        });
        assert.match(got.names[1], / Drums \+ Bass \+ Other$/, `one merged track (${got.names})`);
        assert.equal(got.merged.length, 1);
        assert.ok(Math.abs(got.merged[0][1] - r.start) < 1e-4 && Math.abs(got.merged[0][2] - (r.end - r.start)) < 1e-3, `over the selection only (${got.merged[0]})`);
        assert.ok(!got.mute, 'the original track still plays');
        assert.equal(got.bass, 3, 'the original split around the selection');
        const after = await heard([1], src.at, src.at + src.len), merged = await heard([2], src.at, src.at + src.len);
        const i0 = Math.ceil((r.start - src.at) * 48000) + 200, i1 = Math.floor((r.end - src.at) * 48000) - 200;
        let e = 0, p = 0, inside = 0, outside = 0, base = 0, mergedOut = 0;
        for (let i = 0; i < whole.length; i++) {
          if (i >= i0 && i < i1) { e += (merged[i] - 0.75 * whole[i]) ** 2; p += (0.75 * whole[i]) ** 2; inside = Math.max(inside, Math.abs(after[i])); }
          else if (i < i0 - 400 || i >= i1 + 400) { outside += (after[i] - whole[i]) ** 2; base += whole[i] ** 2; mergedOut = Math.max(mergedOut, Math.abs(merged[i])); }
        }
        assert.ok(p > 0.1 && 10 * Math.log10(e / p) < -40, `the merged stems are three quarters of the part (${(10 * Math.log10(e / p)).toFixed(1)} dB)`);
        assert.ok(inside < 1e-4, `the original's part is silent (${inside})`);
        assert.ok(base > 0.1 && outside / base < 1e-6, `the rest of the original plays as before (${outside / base})`);
        assert.ok(mergedOut < 1e-4, `the merged track is silent outside the selection (${mergedOut})`);
        await q.evaluate(() => { ripple.song.undo(); ripple.ui.range = null; });
        assert.equal(await q.evaluate(() => ripple.song.snapshot()), trimmed, 'one undo takes it back');
        await q.evaluate(() => ripple.song.undo()); // the trim
        assert.equal(await q.evaluate(() => ripple.song.snapshot()), before);
      }
      // Cancel while it runs.
      await menu('Bass', 'Separate to Stems');
      await q.click('.ml-box .ml-go');
      await q.waitForSelector('.ml-box .ml-cancel');
      await q.click('.ml-box .ml-cancel');
      await q.waitForTimeout(300);
      assert.equal(await q.evaluate(() => ripple.song.clips().length), 3, 'cancelled: no stems');
      // Convert to MIDI: harmony (mocked: a C major chord), melody and drums (Ripple's own DSP).
      for (const [entry, kind] of [['Harmony', 'harmony'], ['Melody', 'melody'], ['Drums', 'drums']]) {
        const name = kind === 'drums' ? 'Kick' : 'Bass';
        await menu(name, `Convert ${entry}`);
        const go = await q.waitForSelector('.ml-box .ml-go', { timeout: 1500 }).catch(() => null);
        if (go) await go.click();
        await q.waitForFunction((l) => ripple.song.undos.at(-1)?.label === l, `Convert ${kind} to MIDI`, { timeout: 30000 });
        const made = await q.evaluate(() => {
          const m = ripple.song.midiClips().at(-1);
          const t = ripple.song.tracks()[m.lane];
          return { lane: m.lane, at: m.at, len: m.len, notes: m.notes.map((n) => n.p), inst: !!t.instrument, kind: t.instrumentKind, name: t.name };
        });
        const src = await q.evaluate((n) => { const c = ripple.song.clips().find((x) => x.name === n); return [c.lane, c.at, c.len]; }, name);
        assert.equal(made.lane, src[0] + 1, `${kind}: the new track is below the clip's`);
        assert.deepEqual([made.at, made.len], [src[1], src[2]], `${kind}: over the clip's span`);
        assert.ok(made.inst, `${kind}: an instrument track`);
        if (kind === 'harmony') assert.deepEqual([...new Set(made.notes)].sort(), [60, 64, 67]);
        if (kind === 'drums') { assert.equal(made.kind, 'drums'); assert.ok(made.notes.includes(36), `kicks found (${made.notes})`); }
        await q.evaluate(() => ripple.song.undo());
      }
      assert.equal(await q.evaluate(() => ripple.song.snapshot()), before, 'all undone');
      assert.equal(await q.evaluate(() => ripple.song.undos.length), undos);
      await sctx.close();
    }

    // Shortcuts, the command palette, track insert / move / delete, the big-set speed gate and
    // panels in their own windows.
    {
      const kctx = await browser.newContext({ viewport: { width: 1600, height: 900 } });
      let q = await kctx.newPage();
      const watch = (p, tag) => {
        p.on('pageerror', (e) => errors.push(`${tag}: ${e.message}`));
        p.on('console', (x) => { if (x.type() === 'error' && !/GL Driver/.test(x.text())) errors.push(`${tag}: ${x.text()}`); });
      };
      watch(q, 'keys');
      await kctx.addInitScript(() => {
        const access = { inputs: new Map(), outputs: new Map(), onstatechange: null };
        Object.defineProperty(navigator, 'requestMIDIAccess', { value: async () => access, configurable: true });
      });
      const open = async () => {
        await q.goto(`${url}?demo`);
        await q.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
      };
      await open();

      // The palette: Ctrl+Shift+P and Ctrl+K open it; a fuzzy query finds a command and shows its
      // key; a command run from it comes first next time.
      await q.keyboard.press('Control+Shift+P');
      assert.ok(await q.evaluate(() => !document.getElementById('palette').hidden), 'Ctrl+Shift+P opens the palette');
      await q.keyboard.type('mtrnm');
      assert.equal(await q.evaluate(() => document.querySelector('#palette-list li').dataset.id), 'metronome', 'fuzzy: "mtrnm" finds the metronome');
      assert.equal(await q.evaluate(() => document.querySelector('#palette-list li kbd').textContent), 'C', 'with its key');
      assert.ok(await q.evaluate(() => document.querySelectorAll('#palette-list li:first-child b').length > 0), 'the matched letters marked');
      const met0 = await q.evaluate(() => ripple.ui.metronome);
      await q.keyboard.press('Enter');
      assert.equal(await q.evaluate(() => ripple.ui.metronome), !met0, 'Enter runs it');
      assert.ok(await q.evaluate(() => document.getElementById('palette').hidden));
      await q.keyboard.press('Control+K');
      assert.ok(await q.evaluate(() => !document.getElementById('palette').hidden), 'Ctrl+K opens it too');
      assert.deepEqual(await q.evaluate(() => { const li = document.querySelector('#palette-list li'); return [li.dataset.id, li.classList.contains('recent')]; }), ['metronome', true], 'the recent command first');
      assert.ok(await q.evaluate(() => document.querySelectorAll('#palette-list li').length > 150), 'every command listed');
      await q.keyboard.press('Escape');
      await q.evaluate(() => ripple.commands.run('metronome'));

      // The shortcut editor: every command listed; a key already in use warns, and "Give it to
      // ... only" moves it; the change survives a reload; Reset puts it back; import and export.
      await q.keyboard.press('Control+Comma');
      await q.waitForSelector('#keys-box:not([hidden])', { timeout: 3000 });
      const listed = await q.evaluate(() => [document.querySelectorAll('#keys-list li').length, new Set(ripple.commands.list.map((c) => c.id)).size]);
      assert.equal(listed[0], listed[1], `every command in the editor (${listed})`);
      await q.fill('#keys-search', 'metronome');
      await q.click('#keys-list li[data-id="metronome"] .keys-add');
      await q.keyboard.press('Control+k');
      await q.waitForSelector('#keys-box .keys-warn:not([hidden]) .keys-take', { timeout: 3000 });
      assert.match(await q.textContent('#keys-box .keys-warn'), /already on: Show all commands/);
      await q.click('#keys-box .keys-take');
      assert.deepEqual(await q.evaluate(() => [ripple.commands.get('metronome').keys, ripple.commands.get('palette').keys]), [['C', 'Ctrl+K'], ['Ctrl+Shift+P']]);
      // Keep both: a second key on another command.
      await q.fill('#keys-search', 'loop');
      const loopId = await q.evaluate(() => document.querySelector('#keys-list li').dataset.id);
      await q.click(`#keys-list li[data-id="${loopId}"] .keys-add`);
      await q.keyboard.press('Control+Shift+P');
      await q.click('#keys-box .keys-both');
      assert.ok(await q.evaluate((id) => ripple.commands.get(id).keys.includes('Ctrl+Shift+P') && ripple.commands.get('palette').keys.includes('Ctrl+Shift+P'), loopId), 'both keep it');
      await q.click(`#keys-list li[data-id="${loopId}"] .keys-reset`);
      assert.ok(await q.evaluate((id) => !ripple.commands.get(id).keys.includes('Ctrl+Shift+P'), loopId), 'Reset puts one back');
      await q.click('#keys-box .keys-close');
      await q.keyboard.press('Control+K');
      assert.ok(await q.evaluate(() => document.getElementById('palette').hidden), 'Ctrl+K no longer opens the palette');
      assert.equal(await q.evaluate(() => ripple.ui.metronome), !met0, 'it runs the metronome');
      await q.keyboard.press('Control+K');
      // Saved on this computer: a reload keeps it, and the button shows the palette's new key.
      await open();
      assert.deepEqual(await q.evaluate(() => ripple.commands.get('palette').keys), ['Ctrl+Shift+P'], 'kept across a reload');
      assert.equal(await q.textContent('#palette-btn'), 'Ctrl+Shift+P');
      const exported = await q.evaluate(async () => (await import('./lite/keymap.js')).exportKeys((await import('./lite/keymap.js')).overridesOf(ripple.commands.list)));
      assert.deepEqual(JSON.parse(exported).bindings, { metronome: ['C', 'Ctrl+K'], palette: ['Ctrl+Shift+P'] });
      await q.evaluate(() => ripple.commands.run('keys'));
      await q.click('#keys-box .keys-reset-all');
      assert.deepEqual(await q.evaluate(() => [ripple.commands.get('metronome').keys, ripple.commands.get('palette').keys]), [['C'], ['Ctrl+K', 'Ctrl+Shift+P']], 'Reset all');
      assert.ok(await q.evaluate((t) => ripple.keysEditor.importText(t), exported), 'import');
      assert.deepEqual(await q.evaluate(() => ripple.commands.get('palette').keys), ['Ctrl+Shift+P'], 'imported');
      assert.ok(!(await q.evaluate(() => ripple.keysEditor.importText('{"nope":1}'))), 'a file that is not shortcuts is refused');
      await q.click('#keys-box .keys-reset-all');
      await q.keyboard.press('Escape');
      assert.ok(await q.evaluate(() => document.getElementById('keys-box').hidden));

      // Insert, move and delete tracks: Ctrl+T after the selected one (the clips below move
      // down), a head dragged to another place, Ctrl+Alt+Up, Ctrl+Delete (clips to the bin).
      const lanesOf = () => q.evaluate(() => Object.fromEntries(ripple.song.clips().map((c) => [c.name, c.lane])));
      const n0 = await q.evaluate(() => ripple.song.tracks().length);
      await q.evaluate(() => { ripple.ui.lane = 0; ripple.ui.lanes = new Set([0]); });
      await q.keyboard.press('Control+t');
      await q.waitForFunction((n) => ripple.song.tracks().length === n + 1, n0, { timeout: 3000 });
      assert.deepEqual(await lanesOf(), { Kick: 0, Bass: 2, Pad: 3 }, 'a track after the Kick');
      assert.equal(await q.evaluate(() => ripple.song.tracks()[1].name), 'Audio');
      await q.waitForSelector('.head[data-lane="1"]');
      // Drag the Kick's head below the Bass.
      const hd = await q.evaluate(() => { const r = (l) => document.querySelector(`.head[data-lane="${l}"]`).getBoundingClientRect(); return [r(0), r(3)].map((b) => ({ x: b.left + 6, y: b.top + 4 })); });
      await q.mouse.move(hd[0].x, hd[0].y);
      await q.mouse.down();
      await q.mouse.move(hd[1].x, hd[1].y + 2, { steps: 8 });
      assert.ok(await q.evaluate(() => document.body.classList.contains('moving-track') && !!document.querySelector('.head-drop')), 'a line shows where it goes');
      await q.mouse.up();
      await q.waitForFunction(() => ripple.song.clips().find((c) => c.name === 'Kick').lane === 2, null, { timeout: 3000 });
      assert.deepEqual(await lanesOf(), { Kick: 2, Bass: 1, Pad: 3 }, 'the Kick dragged below the Bass');
      await q.evaluate(() => { ripple.ui.lane = 2; ripple.ui.lanes = new Set([2]); });
      await q.keyboard.press('Control+Alt+ArrowUp');
      assert.deepEqual(await lanesOf(), { Kick: 1, Bass: 2, Pad: 3 }, 'Ctrl+Alt+Up');
      await q.evaluate(() => { ripple.ui.lane = 0; ripple.ui.lanes = new Set([0]); });
      const bin0 = await q.evaluate(() => ripple.song.bin().length);
      await q.keyboard.press('Control+Delete');
      assert.deepEqual(await lanesOf(), { Kick: 0, Bass: 1, Pad: 2 }, 'the empty track deleted');
      assert.equal(await q.evaluate(() => ripple.song.tracks().length), n0);
      await q.evaluate(() => { ripple.ui.lane = 0; ripple.ui.lanes = new Set([0]); });
      await q.keyboard.press('Control+Delete');
      assert.deepEqual(await lanesOf(), { Bass: 0, Pad: 1 }, 'the Kick\'s track deleted');
      assert.equal(await q.evaluate(() => ripple.song.bin().length), bin0 + 1, 'its recording in the bin');
      for (let i = 0; i < 5; i++) await q.evaluate(() => ripple.song.undo());
      assert.deepEqual(await lanesOf(), { Kick: 0, Bass: 1, Pad: 2 }, 'undone');
      // Live's keys (M26 W3): Ctrl+Shift+T inserts a MIDI track that plays the synth, Ctrl+Alt+T a
      // return, Ctrl+Alt+U the take lanes, Ctrl+N a new song (Alt+N and Ctrl+Alt+Shift+T kept).
      await q.evaluate(() => { ripple.ui.lane = 0; ripple.ui.lanes = new Set([0]); });
      await q.keyboard.press('Control+Shift+T');
      await q.waitForFunction((n) => ripple.song.tracks().length === n + 1, n0, { timeout: 3000 });
      assert.equal(await q.evaluate(() => ripple.song.tracks()[1].name), 'MIDI', 'Ctrl+Shift+T inserts a MIDI track');
      await q.evaluate(() => ripple.song.undo());
      const r0 = await q.evaluate(() => ripple.song.returns().length);
      await q.keyboard.press('Control+Alt+T');
      await q.waitForFunction((n) => ripple.song.returns().length === n + 1, r0, { timeout: 3000 });
      await q.evaluate(() => ripple.song.undo());
      assert.deepEqual(await q.evaluate(() => [ripple.song.tracks().length, ripple.song.returns().length]), [n0, r0], 'both undone');
      assert.deepEqual(await q.evaluate(() => ['new', 'insert-midi-track', 'take-lanes', 'add-return'].map((id) => ripple.commands.get(id).keys)),
        [['Ctrl+N', 'Alt+N'], ['Ctrl+Shift+T', 'Ctrl+Alt+Shift+T'], ['Ctrl+Alt+U'], ['Ctrl+Alt+T']], 'Live\'s keys first, the old ones kept');

      // Panels in their own windows: the mixer opens in a popup and works there (a mute, Ctrl+Z
      // in it); closing the window puts it back. The devices and the browser too.
      {
        const pop = kctx.waitForEvent('page');
        await q.keyboard.press('Control+Alt+Shift+M');
        const w = await pop;
        watch(w, 'mixer window');
        await w.waitForSelector('#mixer .strip.track', { timeout: 5000 });
        assert.ok(await q.evaluate(() => !document.getElementById('mixer') && document.body.classList.contains('mixer-detached')), 'the mixer left the main window');
        await w.click('#mixer .strip.track >> nth=1 >> .mute');
        await q.waitForFunction(() => ripple.song.tracks()[1].mute, null, { timeout: 3000 });
        await w.keyboard.press('Control+z');
        await q.waitForFunction(() => !ripple.song.tracks()[1].mute, null, { timeout: 3000 });
        await w.close();
        await q.waitForFunction(() => !!document.getElementById('mixer') && !document.body.classList.contains('mixer-detached'), null, { timeout: 3000 });
        for (const [k, name, sel] of [['D', 'devices', '#devices'], ['B', 'browser', '#browser']]) {
          const p2 = kctx.waitForEvent('page');
          await q.keyboard.press(`Control+Alt+Shift+${k}`);
          const w2 = await p2;
          watch(w2, `${name} window`);
          await w2.waitForSelector(`body.${name}-window > ${sel}`, { timeout: 5000 });
          assert.ok(await w2.evaluate((s) => document.querySelector(s).getBoundingClientRect().width > 300, sel), `the ${name} fill their window`);
          await q.keyboard.press(`Control+Alt+Shift+${k}`);
          await q.waitForFunction(([n, s]) => !!document.querySelector(s) && !document.body.classList.contains(`${n}-detached`), [name, sel], { timeout: 3000 });
        }
      }

      // Big-set speed: in a 500-track song, inserting a track, moving one, grouping 10 and
      // changing a routing each take under 50 ms (the change and the next frame's work; the
      // median of 11), on the reference machine.
      await q.evaluate(async () => {
        const { song, L } = ripple;
        await ripple.testEdit('Big set', (w, r) => {
          for (let l = 0; l < 500; l++) {
            L.setTrack(w, r, l, { name: `T${l}`, ...(l % 2 ? { instrument: L.synthOf(null) } : {}) });
            if (l % 2) L.addMidiClip(w, r, { lane: l, at: l % 8, len: 2, notes: [{ p: 60, t: 0, d: 1, v: 100 }] });
          }
        });
        await new Promise((r) => setTimeout(r, 500));
      });
      assert.equal(await q.evaluate(() => ripple.song.tracks().length), 500);
      // The median of 11 (after one to warm up). The machine running this is shared: a median
      // over the limit is measured again (up to three times) before it counts, and every try
      // is printed.
      const timedOnce = (fn) => q.evaluate(async (fn) => {
        const f = new Function('ripple', `return (${fn})(ripple)`);
        const runs = [];
        for (let i = 0; i < 12; i++) {
          const t = performance.now();
          await f(ripple);
          const a = performance.now() - t;
          const frame = await new Promise((r) => requestAnimationFrame(() => { const s = performance.now(); const ch = new MessageChannel(); ch.port1.onmessage = () => r(performance.now() - s); ch.port2.postMessage(0); }));
          if (i) runs.push(a + frame); // the first warms up
          await ripple.song.undo();
          await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        }
        return runs.sort((x, y) => x - y)[5];
      }, fn.toString());
      // The gate is 50 ms on the reference machine (the M21 referee's: a fixed piece of plain
      // JavaScript, copying this 500-track song ten times, takes 13 ms there). A slower runner
      // gets the same gate scaled by how much slower that piece runs on it (at most 2.5 times),
      // so the gate follows the code, not the runner; both are printed.
      const REF_MS = 13;
      const calib = await q.evaluate(() => {
        const runs = [];
        for (let k = 0; k < 9; k++) {
          const t = performance.now();
          for (let i = 0; i < 10; i++) JSON.parse(JSON.stringify(ripple.song.room));
          runs.push(performance.now() - t);
        }
        return runs.sort((a, b) => a - b)[4];
      });
      const speed = Math.min(2.5, Math.max(1, calib / REF_MS));
      const gate = 50 * speed;
      const timed = async (fn) => {
        const tries = [];
        while (tries.length < 3 && !(tries.at(-1) < gate)) tries.push(await timedOnce(fn));
        return tries;
      };
      // The song's own page stands still meanwhile (another context plays nothing over it).
      const mainPlayed = await page.evaluate(() => { const p = !!ripple.ui.playing; if (p) ripple.commands.run('play'); return p; });
      const tries = {
        insert: await timed((r) => { r.ui.lane = 3; r.ui.lanes = new Set([3]); return r.commands.get('insert-track').run(); }),
        // M30 songinst: Insert MIDI track, the track and its synth one Rust command.
        insertMidi: await timed((r) => { r.ui.lane = 3; r.ui.lanes = new Set([3]); return r.commands.get('insert-midi-track').run(); }),
        move: await timed((r) => r.tracks.moveTo([2], 20)),
        // (Ctrl+G and Audio To as the page makes them: Rust's groupTracks and setTrack, M29.)
        group10: await timed((r) => { r.ui.lanes = new Set([10, 11, 12, 13, 14, 15, 16, 17, 18, 19]); return r.song.command('Group', { cmd: 'groupTracks', lanes: [...r.ui.lanes] }); }),
        route: await timed((r) => r.song.setTrack('Output', 5, { output: 1 })),
        // Clip and time edits as Rust commands (M29 songclips): a split, and Insert Time across all.
        split: await timed((r) => r.song.command('Split', { cmd: 'splitClip', id: r.song.room.midi.find((c) => c.lane === 1).id, t: 2 })),
        insertTime: await timed((r) => r.song.command('Insert time', { cmd: 'editTime', kind: 'insert', a: 4, b: 6 })),
        // M29 songtime: an envelope drawn on a track (ripple-song's setAutomation).
        auto: await timed((r) => r.song.writeAutomation('Draw automation', [[7, 'gain', [[0, 1], [2, 0.5, 0.3], [4, 0.8]]]])),
      };
      console.log(`  500 tracks: this machine ${calib.toFixed(1)} ms for the reference copy (${REF_MS} ms on the reference machine), gate ${gate.toFixed(1)} ms`);
      console.log(`  500 tracks (ms, median of 11${Object.values(tries).some((t) => t.length > 1) ? '; tries' : ''}): ${Object.entries(tries).map(([k, v]) => `${k} ${v.map((x) => x.toFixed(1)).join(' / ')}`).join(', ')}`);
      for (const [k, v] of Object.entries(tries)) assert.ok(v.at(-1) < gate, `${k} in a 500-track song took ${v.map((x) => x.toFixed(1)).join(', ')} ms (gate ${gate.toFixed(1)} ms: 50 ms on the reference machine)`);
      assert.ok(await q.evaluate(() => !ripple.song.tracks()[10].group && ripple.song.tracks().length === 500), 'every timed change undone');
      await kctx.close();
      if (mainPlayed) await page.evaluate(() => ripple.commands.run('play'));
    }

    // Help (M24): the manual, the device reference and the shortcuts, in a page of its own.
    await require('./check-lite-help.cjs')(browser, url, errors);

    // Lessons (M25): Help's Lessons tab, lesson 1 done by its keys, Show me, every lesson's start.
    await require('./check-lite-lessons.cjs')(browser, url, errors);

    // The controller surface (M23): a stand-in Push 2, in a page of its own.
    await require('./check-lite-surface.cjs')(browser, url, errors);

    // The song in Rust (M28): 12,000 clips added one at a time, in a page of its own.
    await require('./check-lite-songswitch.cjs')(browser, url, errors);

    // M29 songtime: tempo, sections, the loop, Session View and automation as Rust commands.
    await require('./check-lite-songtime.cjs')(browser, url, errors);

    // M30 songinst: a track's own instrument, pads, presets and modulator maps as Rust commands.
    await require('./check-lite-songinst.cjs')(browser, url, errors);

    // The first run (M24): the flow, a template that plays, the tour skipped for good, empty
    // states and the "+" menu's desktop-only devices, on a fresh profile of its own.
    await require('./check-firstrun.cjs')(browser, url, errors);

    // A layout that fits (M25): the top bar and the tour's targets on screen from 1280 px, the
    // "⋯" menu, the Bin hidden while empty, the folded Plug-ins card.
    await require('./check-layout.cjs')(browser, url, errors);

    // The mixer as Live 13 (M28 W5: Unsolo, sends as sliders, Configure Mixer) and at 1280 × 800.
    await require('./check-mixer.cjs')(browser, url, errors);

    // Track Delay in the mixer (M29 W1) and the keyboard-automation focus across songs (M28 bug 2).
    await require('./check-trackdelay.cjs')(browser, url, errors);

    // Returns, the master, Freeze and Flatten as ripple-song commands (M30 songreturns).
    await require('./check-lite-returns.cjs')(browser, url, errors);

    // E's list of 21 Dec: Settings from the logo, Tab and X, the loop settings and menus, no
    // web-view menu, the selection letting go, the browser's width, return tracks hidden.
    await require('./check-lite-uifixes.cjs')(browser, url, errors);

    // The Live user's first song (M26): the referee's task from the startup song and from Empty.
    await require('./check-firstsong.cjs')(browser, url, errors);

    // Autosave: a change is kept within 30 s (the timer is set; flushed here instead of waiting),
    // and a page opened after this one is gone (crashed) offers it back.
    await page.evaluate(() => ripple.testEdit('Rename song', (w, r) => { w.rooms.find((x) => x.id === r).title = 'Kept safe'; }));
    assert.ok(await page.evaluate(() => ripple.song.dirty && ripple.autosave.timer != null), 'an autosave is on its way');
    await page.evaluate(() => ripple.autosave.flush());
    const keptClips = await page.evaluate(() => ripple.song.clips().length);
    await page.close({ runBeforeUnload: false });
    const again = await ctx.newPage();
    again.on('pageerror', (e) => errors.push(`recover: ${e.message}`));
    await again.goto(`${url}?demo`);
    await again.waitForFunction(() => window.ripple?.song.placed.size === 3, null, { timeout: 15000 });
    await again.waitForSelector('#recover:not([hidden])', { timeout: 5000 });
    assert.match(await again.textContent('#recover-text'), /Kept safe.*today at/);
    await again.click('#recover-go');
    // Opened, marked unsaved, kept by this page, and the old copy gone.
    await again.waitForFunction(() => ripple.song.room.title === 'Kept safe' && ripple.song.dirty, null, { timeout: 20000 });
    await again.waitForFunction(async () => (await ripple.autosave.pending()).length === 0 && (await ripple.autosave.store.records()).length === 1, null, { timeout: 10000 });
    assert.equal(await again.evaluate(() => ripple.song.clips().length), keptClips, 'with every clip');
    assert.ok(await again.evaluate(() => ripple.song.dirty), 'still unsaved');
    assert.ok(await again.evaluate(() => ripple.song.room.finished?.media && !!ripple.song.files[ripple.song.room.finished.media]), 'and its files');
    assert.ok(await again.evaluate(() => document.getElementById('recover').hidden), 'nothing more to recover');

    // Crash recovery (M24): the app is killed with unsaved changes; opened again empty, it
    // brings the song back by itself, with a "Recovered" note, unsaved and kept from then on.
    await again.evaluate(() => ripple.testEdit('Rename song', (w, r) => { w.rooms.find((x) => x.id === r).title = 'After the crash'; }));
    await again.evaluate(() => ripple.autosave.flush());
    await again.close({ runBeforeUnload: false });
    const back = await ctx.newPage();
    back.on('pageerror', (e) => errors.push(`recovered: ${e.message}`));
    await back.goto(url);
    await back.waitForSelector('#recover.recovered:not([hidden])', { timeout: 15000 });
    assert.match(await back.textContent('#recover-text'), /^Recovered “After the crash” from today at .*It isn't saved yet\.$/);
    assert.equal(await back.textContent('#recover-go'), 'OK');
    assert.ok(await back.evaluate(() => ripple.song.room.title === 'After the crash' && ripple.song.dirty), 'opened, unsaved');
    assert.equal(await back.evaluate(() => ripple.song.clips().length), keptClips, 'with every clip');
    await back.waitForFunction(async () => (await ripple.autosave.pending()).length === 0 && (await ripple.autosave.store.records()).length === 1, null, { timeout: 10000 });
    await back.click('#recover-go');
    assert.ok(await back.evaluate(() => document.getElementById('recover').hidden), 'the note goes');
    // Discard from the note goes back to an empty song and keeps nothing.
    await back.evaluate(() => ripple.autosave.flush());
    await back.close({ runBeforeUnload: false });
    const fresh = await ctx.newPage();
    fresh.on('pageerror', (e) => errors.push(`discard recovered: ${e.message}`));
    await fresh.goto(url);
    await fresh.waitForSelector('#recover.recovered:not([hidden])', { timeout: 15000 });
    fresh.once('dialog', (d) => d.accept());
    await fresh.click('#recover-discard');
    await fresh.waitForFunction(async () => !ripple.song.dirty && ripple.song.clips().length === 0 && (await ripple.autosave.store.records()).length === 0, null, { timeout: 10000 });
    assert.ok(await fresh.evaluate(() => document.getElementById('recover').hidden), 'nothing left to recover');
    await fresh.close();

    // The device panel (M25): the "+" popover, the splitter, the instrument list.
    await require('./check-devpanel.cjs').checkDevPanel(browser, url);

    // The engine's worker threads in the browser (M23), in a context of their own.
    await require('./check-threads.cjs').checkThreads(browser, url);

    assert.deepEqual(errors, []);
    console.log('lite: ok');
  } finally {
    await browser.close();
  }
})().catch((e) => { console.error(e); process.exit(1); });
