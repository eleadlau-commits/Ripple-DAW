// The Live user's first song (M26 W7), as a check: the referee's section 9 task done twice on
// fresh profiles, once from the startup song (Escape out of the first run) and once from the
// Empty template. Tempo 124, a Drum Rack with a kit, a one-bar clip with four hits and the
// Euclid generator, Ctrl+D to 8 bars, a MIDI track with the Bass and an 8-note bassline
// duplicated to 8 bars, Auto Filter from "+", Glue and Saturator on the drums, right-click
// Freq for its lane and two points, Ctrl+A Ctrl+D twice to 32 bars, play, Ctrl+Shift+R and
// export. Keys are pressed only where Live has the same key; the rest is done with the mouse,
// as a Live user would. At each step the track and master peaks are measured on the live
// engine, and the export's peak is read from the file.
//
// Steps that wait on another workstream's fix are flagged PENDING_W<n>: until it merges, a
// failure there is a warning (and the walk takes the old way on) instead of an error. All three
// are in (M26), so the flags are false and every step is strict; FIRSTSONG_STRICT=1 does the same.
//
// Called from check-lite.cjs; or on its own (serve the repo root first):
//   node scripts/check-firstsong.cjs [http://localhost:8765/app/web/]
const assert = require('node:assert/strict');
const fs = require('node:fs');

const STRICT = process.env.FIRSTSONG_STRICT === '1';
// Bug 1: the startup song (and Ctrl+N/Alt+N before any template) plays new instrument tracks
// in silence.
const PENDING_W1 = false; // merged in M26
// Bug 2: a Drum Rack clip opens on piano keys (hits land on no pad), the Euclid generator
// defaults to C1 or the selection rather than the kick pad; bug 5: "kit" ranks Drum Buss first.
const PENDING_W2 = false; // merged in M26
// Bug 6: Live's keys, Ctrl+Shift+T inserts a MIDI track and Ctrl+N starts a new song.
const PENDING_W3 = false; // merged in M26

const BPM = 124;
const BAR = (4 * 60) / BPM; // seconds

// One expectation: an error when it fails, or a warning while the workstream it waits on
// (`pending`: 'PENDING_W1', several joined by '+', or false) hasn't merged.
function expect(pending, ok, what, warnings) {
  if (ok) return true;
  if (!pending) assert.fail(what);
  const msg = `${pending}: ${what}`;
  warnings.push(msg);
  console.warn(`  warning ${msg}`);
  return false;
}

// The peak of a WAV file's samples (PCM 16/24-bit or 32-bit float), and its length in seconds.
function wavPeak(buf) {
  assert.equal(buf.toString('ascii', 0, 4), 'RIFF');
  assert.equal(buf.toString('ascii', 8, 12), 'WAVE');
  let at = 12, fmt = null;
  while (at + 8 <= buf.length) {
    const id = buf.toString('ascii', at, at + 4), size = buf.readUInt32LE(at + 4), body = at + 8;
    if (id === 'fmt ') fmt = { format: buf.readUInt16LE(body), channels: buf.readUInt16LE(body + 2), rate: buf.readUInt32LE(body + 4), bits: buf.readUInt16LE(body + 14) };
    if (id === 'data') {
      assert.ok(fmt, 'a fmt chunk before the data');
      const bytes = fmt.bits / 8, end = Math.min(buf.length, body + size);
      const float = fmt.format === 3 || (fmt.format === 0xfffe && fmt.bits === 32);
      let peak = 0;
      for (let i = body; i + bytes <= end; i += bytes) {
        const v = float ? buf.readFloatLE(i) : fmt.bits === 24 ? buf.readIntLE(i, 3) / 8388608 : buf.readInt16LE(i) / 32768;
        if (Math.abs(v) > peak) peak = Math.abs(v);
      }
      return { peak, seconds: (end - body) / bytes / fmt.channels / fmt.rate, ...fmt };
    }
    at = body + size + (size & 1);
  }
  throw new Error('no data chunk');
}

const db = (x) => (x > 0 ? `${(20 * Math.log10(x)).toFixed(1)} dBFS` : '-inf');

async function walk(browser, url, errors, from) {
  const warnings = [];
  const ctx = await browser.newContext({ viewport: { width: 1600, height: 900 }, acceptDownloads: true });
  const page = await ctx.newPage();
  page.on('pageerror', (e) => errors.push(`firstsong ${from}: ${e.message}`));
  page.on('console', (m) => { if (m.type() === 'error' && !/GL Driver/.test(m.text())) errors.push(`firstsong ${from}: ${m.text()}`); });
  page.on('dialog', (d) => d.accept());
  const ev = (fn, arg) => page.evaluate(fn, arg);
  const table = [];
  // Every sound check in the startup song waits on bug 1.
  const W1 = from === 'startup' ? PENDING_W1 : false;
  const both = (...flags) => flags.filter(Boolean).join('+') || false;

  // Plays `ms` from the start on the live engine and returns each track's and the master's
  // highest peak. (Measuring, not a user's step: the commands, not keys.)
  async function listen(step, ms = 1800) {
    await ev(() => { ripple.commands.run('home'); ripple.commands.run('play'); });
    // (The playhead not moving shows as silence, which the steps' own checks catch.)
    const moved = await page.waitForFunction(() => ripple.engine.status.position > 4800, null, { timeout: 5000 }).then(() => true, () => false);
    const lanes = await ev(() => ripple.song.tracks().length);
    const tracks = new Array(lanes).fill(0);
    let master = 0;
    for (let t = 0; t < ms; t += 100) {
      await page.waitForTimeout(100);
      const s = await ev(() => ({ peaks: ripple.song.tracks().map((t) => +(ripple.engine.status.peaks?.[t.lane] || 0)), master: Math.max(...ripple.engine.status.master) }));
      s.peaks.forEach((v, i) => { tracks[i] = Math.max(tracks[i], v); });
      master = Math.max(master, s.master);
    }
    await ev(() => { ripple.commands.run('play'); ripple.commands.run('home'); });
    await page.waitForTimeout(150);
    table.push({ step: moved ? step : `${step} (the playhead stood still)`, tracks: Object.fromEntries(tracks.map((v, i) => [i, v]).filter(([, v]) => v > 0)), master });
    return { tracks, master };
  }
  const nameOf = (lane) => page.locator('#heads .head .name').nth(lane);
  const selectTrack = async (lane) => { await nameOf(lane).click(); await page.waitForFunction((l) => ripple.ui.lane === l, lane); };
  // A clip's middle on the arrangement, in page coordinates.
  const clipSpot = (id) => ev((id) => {
    const c = ripple.song.clips().concat(ripple.song.midiClips()).find((x) => x.id === id);
    const r = document.getElementById('ink').getBoundingClientRect();
    return { x: r.left + ripple.view.x(c.at + Math.min(c.len, 1) / 2), y: r.top + ripple.view.y(c.lane) + 30 };
  }, id);
  const midi = (lane) => ev((lane) => ripple.song.midiClips().filter((c) => c.lane === lane).map((c) => ({ id: c.id, at: c.at, len: c.len, notes: c.notes.map((n) => n.p) })).sort((a, b) => a.at - b.at), lane);
  // Draws notes with B in the open roll: one per `beats`, on the lowest whole row in view or
  // `rowsUp` rows above it.
  async function drawNotes(beats, rowsUp = () => 0) {
    await page.keyboard.press('b');
    const box = await page.locator('#roll canvas').boundingBox();
    // The notes' bottom edge: above the velocity strip (64 px, pianoroll.js VEL_H), which sits
    // on the controller lane when one shows.
    const bottom = await ev(() => (ripple.roll.laneBox()?.top ?? document.querySelector('#roll canvas').getBoundingClientRect().bottom) - 64);
    // The first note fixes where beat 0 and one beat are (the roll's own geometry). The lowest
    // row may show only in part (the roll says where a note is only once its row is whole): then
    // undo it and take the row above, which is whole.
    let y0 = bottom - 4;
    // Just right of the keys (a Drum Rack's pad names are wider than the piano keys).
    const x0 = (await ev(() => ripple.roll.rowsShown()[0]?.x)) ?? box.x + 52;
    await page.mouse.click(x0 + 18, y0 - rowsUp(0) * 11);
    await page.waitForFunction(() => ripple.roll.notes().length === 1);
    if (!(await ev(() => ripple.roll.noteAt(0)))) {
      await page.keyboard.press('Control+z');
      await page.waitForFunction(() => ripple.roll.notes().length === 0);
      y0 -= 11;
      await page.mouse.click(x0 + 18, y0 - rowsUp(0) * 11);
      await page.waitForFunction(() => ripple.roll.notes().length === 1);
    }
    const n0 = await ev(() => ({ ...ripple.roll.noteAt(0), t: ripple.roll.notes()[0].t }));
    assert.ok(n0.ppb > 4, `the roll shows beats (${JSON.stringify(n0)})`);
    for (let i = 1; i < beats.length; i++) {
      await page.mouse.click(n0.x + (beats[i] - n0.t) * n0.ppb + 2, y0 - rowsUp(i) * 11);
      await page.waitForFunction((n) => ripple.roll.notes().length === n, i + 1);
    }
    await page.keyboard.press('b');
    return ev(() => ripple.roll.notes().map((n) => ({ p: n.p, t: n.t })));
  }
  // Ctrl+D `n` times on the selected clip, and waits for the copies.
  async function duplicate(lane, n) {
    const before = (await midi(lane)).length;
    for (let i = 0; i < n; i++) {
      await page.keyboard.press('Control+d');
      await page.waitForFunction(([lane, k]) => ripple.song.midiClips().filter((c) => c.lane === lane).length === k, [lane, before + i + 1]);
    }
  }
  // "+" on the selected track's device chain, typed, Enter (the popover's own keys).
  async function addDevice(query, kind, lane) {
    await page.locator('#devices .add-device-btn').last().click();
    await page.waitForSelector('.add-device-menu');
    await page.keyboard.type(query);
    await page.waitForTimeout(150);
    await page.keyboard.press('Enter');
    await page.waitForFunction(([lane, kind]) => ripple.song.tracks().find((t) => t.lane === lane).devices.some((d) => d.kind === kind), [lane, kind]);
  }

  try {
    await page.goto(url);
    await page.waitForSelector('.fr-flow .fr-card', { timeout: 20000 });
    if (from === 'startup') {
      // Escape, the flow's most obvious way out, leads to the startup song.
      await page.keyboard.press('Escape');
      await page.waitForSelector('.fr-flow', { state: 'detached' });
    } else {
      await page.click('.fr-flow .fr-next');
      await page.click('.fr-flow [data-template="empty"]');
      await page.waitForSelector('.fr-tour .fr-tour-skip');
      await page.click('.fr-tour .fr-tour-skip');
    }
    await page.waitForFunction(() => ripple.song.room && ripple.song.tracks().length > 1, null, { timeout: 15000 });
    await page.waitForTimeout(300);

    // The first sound, before anything else (bug 1's repro): Track 1 made a Synth from the
    // instrument list, a clip (Ctrl+Shift+M) with four notes drawn (B), heard. Then the clip is
    // deleted (Delete) and the walk goes on; the Drum Rack replaces the Synth below.
    await selectTrack(0);
    await page.click('#devices .inst-choice[data-kind="synth"]');
    await page.waitForFunction(() => ripple.song.tracks()[0].instrument && ripple.song.tracks()[0].instrumentKind === 'synth');
    await page.keyboard.press('Control+Shift+M');
    await page.waitForFunction(() => document.body.classList.contains('roll-open') && ripple.roll.id);
    await page.waitForTimeout(250);
    await drawNotes([0, 1, 2, 3], () => 10);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.body.classList.contains('roll-open'));
    let heard = await listen('first sound: Synth on track 1');
    expect(W1, heard.tracks[0] > 0.02, `the first instrument track sounds (track 1 ${heard.tracks[0].toFixed(3)}, master ${heard.master.toFixed(3)})`, warnings);
    const firstClip = (await midi(0))[0];
    let at = await clipSpot(firstClip.id);
    await page.mouse.click(at.x, at.y);
    await page.waitForFunction((id) => ripple.ui.sel.has(id), firstClip.id);
    await page.keyboard.press('Delete');
    await page.waitForFunction(() => ripple.song.midiClips().length === 0);

    // Tempo: double-click the field, type 124, Enter.
    await page.dblclick('#bpm');
    await page.keyboard.press('Control+a');
    await page.keyboard.type(String(BPM));
    await page.keyboard.press('Enter');
    await page.waitForFunction((b) => ripple.song.tempo().bpm === b, BPM);

    // Drums on track 1: Ctrl+F "drum rack", Enter puts it on the selected track; Ctrl+F "kit",
    // Enter loads a kit into it.
    const DR = 0;
    await selectTrack(DR);
    await page.keyboard.press('Control+f');
    await page.waitForFunction(() => document.activeElement?.classList.contains('br-search'));
    await page.keyboard.type('drum rack');
    await page.waitForFunction(() => document.querySelector('.br-row.sel .br-name')?.textContent === 'Drum Rack');
    await page.keyboard.press('Enter');
    await page.waitForFunction((l) => ripple.song.tracks()[l].instrumentKind === 'drums', DR);
    await page.keyboard.press('Control+f');
    await page.keyboard.press('Control+a');
    await page.keyboard.type('kit');
    await page.waitForFunction(() => document.querySelectorAll('.br-row:not([hidden])').length > 1);
    await page.waitForTimeout(200);
    const first = await ev(() => { const r = document.querySelector('.br-row.sel'); return { name: r?.querySelector('.br-name').textContent, hint: r?.querySelector('.br-hint').textContent }; });
    if (!expect(PENDING_W2, /Kit$/.test(first.name) && /Drum Rack/.test(first.hint), `"kit" with an empty Drum Rack selected ranks a kit first (got ${first.name}, ${first.hint})`, warnings)) {
      // The old way on: down to the Ripple Kit.
      for (let i = 0; i < 10 && (await ev(() => document.querySelector('.br-row.sel .br-name')?.textContent)) !== 'Ripple Kit'; i++) await page.keyboard.press('ArrowDown');
    }
    await page.keyboard.press('Enter');
    await page.waitForFunction((l) => ripple.song.tracks()[l].drums.pads.filter((p) => p.media).length >= 8, DR, { timeout: 15000 });
    assert.ok(!(await ev((l) => ripple.song.tracks()[l].devices.some((d) => d.kind === 'drumBuss'), DR)), 'the kit, not Drum Buss');
    const pads = await ev((l) => ripple.song.tracks()[l].drums.pads.map((p, i) => (p.media ? 36 + i : null)).filter((x) => x != null), DR);
    await selectTrack(DR);

    // A one-bar clip (Ctrl+Shift+M), four hits drawn on the first row the roll shows (B),
    // then the Euclid generator from the roll's Generate menu.
    await page.keyboard.press('Control+Shift+M');
    await page.waitForFunction(() => document.body.classList.contains('roll-open') && ripple.roll.id);
    await page.waitForTimeout(250);
    const hits = await drawNotes([0, 1, 2, 3]);
    assert.equal(hits.length, 4, 'four hits drawn');
    const onPads = hits.every((n) => pads.includes(n.p));
    expect(PENDING_W2, onPads, `a Drum Rack clip opens on its pads: the first row is a pad with a sound (drawn at ${[...new Set(hits.map((n) => n.p))]}, pads ${pads})`, warnings);
    heard = await listen('four hits');
    if (onPads) expect(both(W1, false), heard.tracks[DR] > 0.05, `the four hits sound (drums ${heard.tracks[DR].toFixed(3)})`, warnings);
    const gen = page.locator('#roll select.roll-select', { has: page.locator('option[value="gen-euclid"]') });
    // On a narrow roll the generators give way into the bar's "⋯" menu (rollbar.js).
    const inMore = !(await gen.isVisible());
    if (inMore) await page.click('#roll .roll-overflow');
    await gen.selectOption('gen-euclid');
    if (inMore) await page.click('#roll .roll-overflow');
    await page.waitForFunction(() => ripple.roll.notes().length > 4);
    const euclid = (await ev(() => ripple.roll.notes().map((n) => n.p))).slice(4);
    expect(PENDING_W2, euclid.every((p) => p === pads[0]), `Euclid lands on the kick pad (${pads[0]}): ${[...new Set(euclid)]}`, warnings);
    heard = await listen('Euclid');
    const drumsSound = expect(both(W1, !(onPads || euclid.every((p) => pads.includes(p))) && PENDING_W2), heard.tracks[DR] > 0.05, `the drum clip sounds (drums ${heard.tracks[DR].toFixed(3)})`, warnings);
    if (drumsSound) assert.ok(heard.tracks[DR] < 1 && heard.master < 1, `the kit has headroom (drums ${heard.tracks[DR]}, master ${heard.master})`);

    // Escape the roll, click the clip, Ctrl+D seven times: 8 bars.
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.body.classList.contains('roll-open'));
    let clips = await midi(DR);
    assert.equal(clips.length, 1);
    assert.ok(Math.abs(clips[0].len - BAR) < 1e-3, `one bar at ${BPM} (${clips[0].len} s)`);
    at = await clipSpot(clips[0].id);
    await page.mouse.click(at.x, at.y);
    await page.waitForFunction((id) => ripple.ui.sel.has(id), clips[0].id);
    await duplicate(DR, 7);
    clips = await midi(DR);
    assert.ok(clips.every((c, i) => Math.abs(c.at - i * BAR) < 0.01), `8 bars of drums end to end: ${clips.map((c) => c.at.toFixed(2))}`);

    // A MIDI track for the bass: Ctrl+Shift+T inserts one after the selected track (Live's key),
    // then the Bass from the instrument list.
    const tracksBefore = await ev(() => ripple.song.tracks().length);
    await page.keyboard.press('Control+Shift+T');
    await page.waitForTimeout(300);
    const inserted = await ev((n) => ripple.song.tracks().length === n + 1 && !!ripple.song.tracks()[1].instrument, tracksBefore);
    if (!expect(PENDING_W3, inserted, 'Ctrl+Shift+T inserts a MIDI track', warnings)) {
      // Today's key shows the take lanes: press it again to hide them, then insert the old way.
      await page.keyboard.press('Control+Shift+T');
      await ev(() => ripple.commands.run('insert-midi-track'));
      await page.waitForFunction((n) => ripple.song.tracks().length === n + 1, tracksBefore);
    }
    const BS = 1;
    await page.waitForFunction((l) => ripple.ui.lane === l && ripple.song.tracks()[l].instrument, BS);
    await page.click('#devices .inst-choice[data-kind="bass"]');
    await page.waitForFunction((l) => ripple.song.tracks()[l].instrumentKind === 'bass', BS);
    // The drums kept their lane (a track inserted after them).
    assert.equal((await midi(DR)).length, 8, 'the drums stay on track 1');

    // The bassline: Ctrl+Shift+M at the start, eight notes drawn (B) a half beat apart, a few
    // rows apart, then Ctrl+D seven times.
    await ev(() => ripple.commands.run('home'));
    await selectTrack(BS);
    await page.keyboard.press('Control+Shift+M');
    await page.waitForFunction((l) => document.body.classList.contains('roll-open') && ripple.song.midiClips().some((c) => c.lane === l), BS);
    await page.waitForTimeout(250);
    const line = await drawNotes([0, 0.5, 1, 1.5, 2, 2.5, 3, 3.5], (i) => 6 + [0, 0, 3, 0, 5, 0, 3, 7][i]);
    assert.equal(line.length, 8, `an 8-note bassline: ${JSON.stringify(line)}`);
    heard = await listen('bassline');
    expect(W1, heard.tracks[BS] > 0.02, `the new MIDI track's Bass sounds (bass ${heard.tracks[BS].toFixed(3)}, master ${heard.master.toFixed(3)})`, warnings);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => !document.body.classList.contains('roll-open'));
    clips = await midi(BS);
    at = await clipSpot(clips[0].id);
    await page.mouse.click(at.x, at.y);
    await page.waitForFunction((id) => ripple.ui.sel.has(id) && ripple.ui.sel.size === 1, clips[0].id);
    await duplicate(BS, 7);
    assert.ok((await midi(BS)).every((c, i) => Math.abs(c.at - i * BAR) < 0.01), '8 bars of bass end to end');

    // Auto Filter on the bass, Glue and Saturator on the drums, each from "+".
    await addDevice('auto filter', 'autoFilter', BS);
    heard = await listen('Auto Filter on the bass');
    expect(W1, heard.tracks[BS] > 0.01, `the bass sounds through Auto Filter (${heard.tracks[BS].toFixed(3)})`, warnings);
    await selectTrack(DR);
    await addDevice('glue', 'glue', DR);
    await addDevice('satur', 'saturator', DR);
    heard = await listen('Glue and Saturator on the drums');
    if (drumsSound) {
      assert.ok(heard.tracks[DR] > 0.05, `the drums sound through Glue and Saturator (${heard.tracks[DR].toFixed(3)})`);
      assert.ok(heard.tracks[DR] < 1, `with headroom (${heard.tracks[DR].toFixed(3)})`);
    }

    // Right-click the Auto Filter's Freq: automation mode, its lane shown; two points clicked.
    await selectTrack(BS);
    const freq = page.locator('#devices .device.autofilter .knob').first();
    assert.match(await freq.getAttribute('title'), /^Freq/);
    await freq.click({ button: 'right' });
    await page.waitForFunction(() => ripple.ui.auto);
    const key = 'dev:autoFilter:cutoff';
    assert.ok(await ev(([l, k]) => [...document.querySelectorAll('#heads .head')][l].querySelector('select.auto-param')?.value === k, [BS, key]), 'the Freq lane shows on the bass');
    for (const [t, frac] of [[BAR * 0.5, 0.2], [BAR * 3.5, 0.8]]) {
      // (Kept in the window: the later point where 3.5 bars would be, or at 80% of its width.)
      const pt = await ev(([t, l, frac]) => { const r = document.getElementById('ink').getBoundingClientRect(), v = ripple.view; return { x: r.left + Math.min(v.x(t), r.width * 0.8), y: r.top + v.y(l) + 24 + (1 - frac) * 36 }; }, [t, BS, frac]);
      await page.mouse.click(pt.x, pt.y);
      await page.waitForTimeout(150);
    }
    const points = await ev(([l, k]) => ripple.song.tracks()[l].automation[k] || [], [BS, key]);
    assert.equal(points.length, 2, `two Freq points: ${JSON.stringify(points)}`);
    assert.ok(points[1][1] > points[0][1], `rising: ${JSON.stringify(points)}`);
    // Out of automation mode (Ripple's key is Shift+A, Live's is A: the command, as from a menu).
    await ev(() => ripple.commands.run('automation'));
    await page.waitForFunction(() => !ripple.ui.auto);
    heard = await listen('Freq automated');
    expect(W1, heard.tracks[BS] > 0.005, `the automated bass sounds (${heard.tracks[BS].toFixed(3)})`, warnings);

    // Ctrl+A, Ctrl+D twice: 32 bars.
    await page.click('#ink', { position: { x: 400, y: 5 } }).catch(() => {});
    await page.keyboard.press('Escape');
    for (const n of [32, 64]) {
      await page.keyboard.press('Control+a');
      await page.keyboard.press('Control+d');
      await page.waitForFunction((n) => ripple.song.midiClips().length === n, n);
    }
    const end = await ev(() => Math.max(...ripple.song.midiClips().map((c) => c.at + c.len)));
    // MIDI clips keep their start to the millisecond (core/lite.js normMidi), so each Ctrl+D at
    // 124 bpm (1.93548… s a bar) can lose up to half of one: about 15 ms by bar 32. Held to
    // 25 ms here and reported; a beat-based clip start would make it exact.
    const drift = end - 32 * BAR;
    assert.ok(Math.abs(drift) < 0.025, `32 bars: ends at ${end.toFixed(3)} s, not ${(32 * BAR).toFixed(3)}`);
    if (Math.abs(drift) > 0.001) console.log(`  note: after Ctrl+D to 32 bars the clips end ${(drift * 1000).toFixed(1)} ms off the bar line`);

    // Space from the start: the song.
    const song = await listen('the 32 bars', 3000);
    const sounds = expect(W1, song.master > 0.05, `the song sounds (master ${song.master.toFixed(3)})`, warnings);
    if (sounds) assert.ok(song.master < 1, `the master has headroom (${song.master.toFixed(3)})`);
    expect(W1, song.tracks[BS] > 0.005, `the bass plays in the song (${song.tracks[BS].toFixed(3)})`, warnings);

    // Ctrl+Shift+R, 32-bit float WAV (so clipping would show), Export.
    await page.keyboard.press('Control+Shift+R');
    await page.waitForSelector('#export-box:not([hidden])');
    await page.selectOption('#export-format', 'wav-32');
    const download = page.waitForEvent('download', { timeout: 180000 });
    await page.click('#export-go');
    const file = await (await download).path();
    const wav = wavPeak(fs.readFileSync(file));
    assert.equal(wav.rate, 48000);
    assert.ok(wav.seconds >= 32 * BAR - 0.05, `the export is the whole song (${wav.seconds.toFixed(2)} s)`);
    table.push({ step: 'export', tracks: {}, master: wav.peak });
    // The export has the notes even where the live engine doesn't play them (bug 1).
    assert.ok(wav.peak > 0.05, `the export sounds (peak ${wav.peak.toFixed(3)})`);
    assert.ok(wav.peak <= 1, `the export doesn't clip (peak ${wav.peak.toFixed(3)}, ${db(wav.peak)})`);
    if (sounds) expect(W1, Math.abs(20 * Math.log10(wav.peak / song.master)) < 9, `the export is about as loud as the song played (${db(wav.peak)} against ${db(song.master)})`, warnings);
    await page.waitForSelector('#export-box', { state: 'hidden', timeout: 20000 }).catch(() => {});

    // From the startup song also: Ctrl+N (Live's New), a MIDI track and a clip sound at once.
    if (from === 'startup') {
      await ev(() => document.activeElement?.blur());
      await page.keyboard.press('Control+n');
      await page.waitForTimeout(500);
      const fresh = await ev(() => ripple.song.midiClips().length === 0);
      if (!expect(PENDING_W3, fresh, 'Ctrl+N starts a new song', warnings)) {
        await page.keyboard.press('Alt+n');
        await page.waitForFunction(() => ripple.song.midiClips().length === 0);
      }
      await page.waitForTimeout(300);
      await selectTrack(0);
      const n = await ev(() => ripple.song.tracks().length);
      await page.keyboard.press('Control+Shift+T');
      await page.waitForTimeout(300);
      if (!(await ev((n) => ripple.song.tracks().length === n + 1, n))) {
        await page.keyboard.press('Control+Shift+T');
        await ev(() => ripple.commands.run('insert-midi-track'));
      }
      await page.waitForFunction((n) => ripple.song.tracks().length === n + 1 && ripple.ui.lane === 1 && ripple.song.tracks()[1].instrument, n);
      await page.keyboard.press('Control+Shift+M');
      await page.waitForFunction(() => document.body.classList.contains('roll-open') && ripple.roll.id);
      await page.waitForTimeout(250);
      await drawNotes([0, 1, 2, 3], () => 8);
      await page.keyboard.press('Escape');
      heard = await listen('new song: a MIDI track');
      expect(W1, heard.tracks[1] > 0.02, `after a new song, a new MIDI track sounds (${heard.tracks[1].toFixed(3)})`, warnings);
    }

    console.log(`  first song from ${from === 'startup' ? 'the startup song' : 'Empty'} (peaks per step: track: value):`);
    for (const r of table) console.log(`    ${r.step.padEnd(36)} master ${r.master.toFixed(3)} (${db(r.master)})  ${Object.entries(r.tracks).map(([k, v]) => `${k}: ${v.toFixed(3)}`).join(', ')}`);
    return warnings;
  } catch (e) {
    // FIRSTSONG_SHOTS=<folder>: a screenshot of where it went wrong.
    if (process.env.FIRSTSONG_SHOTS) await page.screenshot({ path: `${process.env.FIRSTSONG_SHOTS}/firstsong-${from}-failed.png` }).catch(() => {});
    throw e;
  } finally {
    await ctx.close();
  }
}

async function checkFirstSong(browser, url, errors) {
  const warnings = [];
  for (const from of ['empty', 'startup']) warnings.push(...(await walk(browser, url, errors, from)));
  if (warnings.length) console.log(`  first song: ${warnings.length} pending step(s) warned (PENDING_W1/W2/W3 in check-firstsong.cjs)`);
  return warnings;
}
module.exports = checkFirstSong;

if (require.main === module) {
  const { chromium } = require('playwright');
  const url = process.argv[2] || 'http://localhost:8765/app/web/';
  (async () => {
    const browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
    const errors = [];
    try {
      await checkFirstSong(browser, url, errors);
      assert.deepEqual(errors, []);
      console.log('firstsong: ok');
    } finally {
      await browser.close();
    }
  })().catch((e) => { console.error(e); process.exit(1); });
}
