// Following MIDI clock. node --test app/web/lite/midiclock.test.mjs
import test from 'node:test';
import assert from 'node:assert/strict';
import { clockBpm, clockMessage, createClockIn, fitLine } from './midiclock.js';

test('the tempo comes from the ticks', () => {
  const at = (bpm, n) => Array.from({ length: n }, (_, i) => (i * 60) / bpm / 24);
  assert.ok(Math.abs(clockBpm(at(128, 25)) - 128) < 1e-9);
  assert.equal(clockBpm(at(128, 5)), null, 'too few');
});

test('start, stop and the song position pointer', () => {
  assert.deepEqual(clockMessage([0xf2, 33, 0]), { kind: 'position', beat: 8.25 });
  assert.deepEqual(clockMessage([0xf2, 0, 2]), { kind: 'position', beat: 64 });
  assert.equal(clockMessage([0x90, 60, 1]), null);
  const seen = [];
  const c = createClockIn({ tempo: (b) => seen.push(['tempo', b]), start: () => seen.push(['start']), stop: () => seen.push(['stop']), position: (b) => seen.push(['pos', b]) });
  assert.equal(c.feed([0x90, 60, 100], 0), false);
  c.feed([0xf2, 16, 0], 0);
  c.feed([0xfa], 0);
  for (let i = 0; i < 48; i++) c.feed([0xf8], (i * 0.5) / 24);
  c.feed([0xfc], 2);
  assert.deepEqual(seen, [['pos', 4], ['start'], ['tempo', 120], ['stop']], 'the tempo told once, steady');
});

test('the tempo line fits through jitter', () => {
  const line = fitLine([0, 1, 2, 3], [1, 1.02, 1.04, 1.06]);
  assert.ok(Math.abs(line.b - 0.02) < 1e-12 && Math.abs(line.a - 1) < 1e-12);
  assert.equal(fitLine([0], [1]), null);
});

// A simulated engine following a jittered clock: the song's tempo through its live path, the
// transport moved by the nudges the loop sends (starting 20 ms later, as the desktop app's do,
// and slewing a frame every 64 as the engine's do). `noise`: the heard beat's estimate is off by
// up to this many seconds either way, as the page's is (null: exact, the desktop app's stamps).
function simulate({ bpm = 125.09, seconds = 300, jitter = 0.001, song = null, react = 0.015, noise = 0 } = {}) {
  let seed = 7;
  const rand = () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
  const eng = { playing: false, ref: 0, beat0: 0, bpm: 120, pending: [] };
  const landed = (p, t) => (p.dur > 0 ? Math.max(0, Math.min(1, (t - p.at) / p.dur)) : t >= p.at ? 1 : 0);
  const beatAt = (t) => {
    if (!eng.playing || t < eng.ref) return eng.playing ? eng.beat0 : null;
    let b = eng.beat0 + ((t - eng.ref) * eng.bpm) / 60;
    for (const p of eng.pending) b += p.beats * landed(p, t);
    return b;
  };
  const rebase = (t) => {
    const b = beatAt(t);
    eng.pending = eng.pending.filter((p) => landed(p, t) < 1).map((p) => {
      const f = landed(p, t);
      return f > 0 ? { at: t, dur: p.dur * (1 - f), beats: p.beats * (1 - f) } : p;
    });
    eng.beat0 = b; eng.ref = t;
  };
  let now = 0;
  const c = createClockIn({
    tempo: (b) => { if (song) song.followTempo(b, 'Tempo (MIDI clock)'); rebase(now); eng.bpm = b; },
    start: () => { eng.playing = true; eng.ref = now + react; eng.beat0 = 0; eng.pending = []; },
    nudge: (frames) => {
      // Each nudge replaces what is left of the last, as the engine's do.
      rebase(now + 0.02);
      eng.pending = [];
      const dur = Math.abs(frames) > 2400 ? 0 : (Math.abs(frames) * 64) / 48000;
      eng.pending.push({ at: now + 0.02, dur, beats: (frames / 48000) * (eng.bpm / 60) });
    },
  });
  const T = 60 / (bpm * 24);
  const t0 = 1;
  now = t0 - 0.01;
  c.feed([0xfa], now);
  let worst = 0;
  const n = Math.round(seconds / T);
  for (let i = 0; i < n; i++) {
    const t = t0 + i * T;
    now = t + (rand() * 2 - 1) * jitter;
    if (t > 20) worst = Math.max(worst, Math.abs(i / 24 - beatAt(t)) * (60 / bpm));
    const heard = beatAt(now);
    c.feed([0xf8], now, heard == null ? null : heard + (rand() * 2 - 1) * noise * (eng.bpm / 60));
  }
  return { worst, clock: c, eng };
}

test('5 minutes of jittered clock: under 2 ms off the beat and no undo steps', async () => {
  const { Song } = await import('./song.js');
  const nothing = () => undefined;
  const engine = new Proxy({ position: () => 0, timing: nothing }, { get: (o, k) => (k in o ? o[k] : k === 'then' ? undefined : nothing) });
  const song = new Song(engine);
  song.newSong();
  song.syncSoon = nothing; // the engine here is pretend: only the timing matters
  const was = song.tempo().bpm;
  const { worst, clock, eng } = simulate({ song });
  assert.ok(worst < 0.002, `${(worst * 1000).toFixed(3)} ms at worst`);
  assert.equal(song.undos.length, 0, 'following leaves no undo steps');
  assert.ok(Math.abs(song.tempo().bpm - 125.09) < 0.015, `${song.tempo().bpm}`);
  assert.ok(Math.abs(eng.bpm - 125.09) < 0.015);
  assert.ok(clock.state.nudges < 60, `the loop settles (${clock.state.nudges} nudges)`);
  // Following ends: one step back to the tempo the song had.
  assert.equal(song.endFollow(), true);
  assert.equal(song.undos.length, 1);
  assert.equal(song.undos[0].label, 'Tempo (MIDI clock)');
  await song.undo();
  assert.equal(song.tempo().bpm, was);
});

test('5 minutes of jittered clock heard through a noisy estimate: under 2 ms off, under one nudge per 8 beats', () => {
  // The page's heard beat (engine.position() extrapolated from status, less the latency) is off
  // by a few milliseconds either way. M18's loop chased that noise about once a beat.
  for (const noise of [0, 0.002, 0.003]) {
    const { worst, clock } = simulate({ noise });
    const beats = (300 * 125.09) / 60;
    assert.ok(worst < 0.002, `noise ${noise}: ${(worst * 1000).toFixed(3)} ms at worst`);
    assert.ok(clock.state.nudges < beats / 8, `noise ${noise}: ${clock.state.nudges} nudges in ${beats.toFixed(0)} beats`);
    if (noise) assert.ok(clock.state.deadband > 0.00025, `the deadband rose with the noise (${clock.state.deadband})`);
  }
});

test('the deadband follows the measured noise within its bounds', async () => {
  const { deadband, meanAndError, DEADBAND, MAX_DEADBAND } = await import('./midiclock.js');
  assert.equal(deadband(0), DEADBAND);
  assert.equal(deadband(NaN), DEADBAND);
  assert.ok(Math.abs(deadband(0.0002) - 0.0006) < 1e-12);
  assert.equal(deadband(0.01), MAX_DEADBAND);
  const { mean, se } = meanAndError([1, 2, 3, 4]);
  assert.equal(mean, 2.5);
  assert.ok(Math.abs(se - Math.sqrt(5 / 3 / 4)) < 1e-12);
});

test('a steady clock tells one tempo and then stays quiet', () => {
  const told = [];
  const c = createClockIn({ tempo: (b) => told.push(b) });
  const T = 60 / (128 * 24);
  c.feed([0xfa], 0);
  for (let i = 0; i < 24 * 64; i++) c.feed([0xf8], i * T + (i % 3 - 1) * 0.0008);
  assert.equal(told.length, 1, `${told}`);
  assert.ok(Math.abs(told[0] - 128) < 0.005);
});
