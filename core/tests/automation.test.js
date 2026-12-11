// Automation curves, written automation and its thinning, and controller takeover (core/lite.js).
import { test, assert } from './testing.js';
import * as M from '../model.js';
import * as L from '../lite.js';

const near = (a, b, eps = 1e-9) => Math.abs(a - b) <= eps;

function room() {
  const w = M.emptyWorld();
  const r = M.makeRoom(w, { title: 'Curves' }, 1000);
  return { w, r };
}

test('a curve bends a segment as the engine does, and keeps its ends', () => {
  for (const c of [-1, -0.3, 0, 0.5, 1]) {
    assert.equal(L.curveShape(0, c), 0);
    assert.ok(near(L.curveShape(1, c), 1));
  }
  assert.equal(L.curveShape(0.25, 0), 0.25);
  // k = 3 at the middle: the engine's formula (dsp::curve_shape).
  assert.ok(near(L.curveShape(0.5, 0.5), (1 - Math.exp(-1.5)) / (1 - Math.exp(-3))));
  assert.ok(L.curveShape(0.5, 0.5) > 0.5 && L.curveShape(0.5, -0.5) < 0.5);
  // valueAt follows the curve of the segment's first point.
  const pts = [[0, 0, 0.5], [1, 1], [2, 0]];
  assert.ok(near(L.valueAt(pts, 0.5), L.curveShape(0.5, 0.5)));
  assert.equal(L.valueAt(pts, 1.5), 0.5, 'the second segment is straight');
});

test('curves are saved per point, held to -1..1, and survive a tempo change', () => {
  const { w, r } = room();
  L.setAutomation(w, r.id, 0, 'pan', [[0, -1, 0.4], [2, 1, 9], [3, 0, 0], [4, 0, 'x']]);
  let t = L.tracksOf(w, r.id)[0];
  assert.deepEqual(t.automation.pan, [[0, -1, 0.4], [2, 1, 1], [3, 0], [4, 0]], 'curve kept only when it bends');
  L.setTempo(w, r.id, { bpm: 60 });
  t = L.tracksOf(w, r.id)[0];
  assert.equal(t.automation.pan[0][2], 0.4, 'the curve stays with its point');
  assert.equal(t.automation.pan[1][0], 4, 'the point keeps its beat');
});

test('Alt-drag: the curve that moves a segment\'s middle by the drag', () => {
  const rise = [[0, 0], [1, 1]];
  const c = L.curveFor(rise, 0, 'pan', 0.1); // pan: -1..1 drawn linearly, so 0.1 of the lane is 0.2
  assert.ok(c > 0);
  assert.ok(near(L.valueAt(L.bendSegment(rise, 0, c), 0.5), 0.7, 1e-3), 'the middle is up 0.2');
  assert.ok(L.curveFor(rise, 0, 'pan', -0.1) < 0);
  // A falling segment dragged up bends with a negative curve.
  assert.ok(L.curveFor([[0, 1], [1, 0]], 0, 'pan', 0.1) < 0);
  // Flat: nothing to bend. Too far: held to the fullest curve.
  assert.equal(L.curveFor([[0, 0.5], [1, 0.5]], 0, 'pan', 0.3), 0);
  assert.equal(L.curveFor(rise, 0, 'pan', 0.9), 1);
  // Bending again starts from the curve it has.
  const bent = L.bendSegment(rise, 0, 0.5);
  assert.ok(near(L.curveFor(bent, 0, 'pan', 0), 0.5, 2e-3));
  assert.deepEqual(L.bendSegment(bent, 0, 0), rise, 'straight again');
});

test('thinning (Ramer-Douglas-Peucker) keeps the shape with few points', () => {
  // A ramp written at 100 points a second, then held: three points draw it.
  const ramp = [];
  for (let i = 0; i <= 100; i++) ramp.push([i / 100, i <= 50 ? -1 + (i / 50) * 2 : 1]);
  const thin = L.thinPoints(ramp, 'pan');
  assert.deepEqual(thin, [[0, -1], [0.5, 1], [1, 1]]);
  // A sine keeps enough points to stay within the tolerance everywhere.
  const sine = Array.from({ length: 401 }, (_, i) => [i / 100, Math.sin(i / 20)]);
  const s = L.thinPoints(sine, 'pan', 0.004);
  assert.ok(s.length < 120 && s.length > 8, `${s.length} points of 401`);
  for (const [t, v] of sine) assert.ok(Math.abs(L.autoY('pan', L.valueAt(s, t)) - L.autoY('pan', v)) <= 0.0041, `at ${t}`);
  // A curved segment's points stay.
  const curved = [[0, 0, 0.5], [1, 0.5], [2, 1]];
  assert.equal(L.thinPoints(curved, 'pan').length, 3);
  assert.equal(L.simplifyPoints([[0, 0], [1, 0.5], [2, 1]], 'pan').length, 2);
});

test('writing over an envelope: touch, then back to the line it had', () => {
  const base = [[0, 0], [10, 1]]; // pan from 0 to 1 over 10 s
  const written = [[4, -1], [4.5, -1], [5, -0.5]];
  const out = L.writeAutomation(base, written, 'pan', 4, 6, 0);
  // Before: the old line, up to just before the pass.
  assert.ok(near(L.valueAt(out, 2), 0.2));
  assert.ok(near(L.valueAt(out, 3.999), 0.3999, 1e-9));
  // The pass, its last value held to where it was let go...
  assert.equal(L.valueAt(out, 4), -1);
  assert.equal(L.valueAt(out, 5.5), -0.5);
  // ...then back to the old line.
  assert.ok(near(L.valueAt(out, 6.001), 0.6001, 1e-6));
  assert.ok(near(L.valueAt(out, 8), 0.8));
  // Fewer points than were written: the flat stretch is thinned.
  assert.ok(out.length <= 8, JSON.stringify(out));
  // No envelope before: from the value the control had, and the last value stays.
  const fresh = L.writeAutomation([], [[2, 0.5], [3, 1]], 'pan', 2, 4, -0.25);
  assert.equal(L.valueAt(fresh, 0), -0.25);
  assert.equal(L.valueAt(fresh, 3.5), 1);
  assert.equal(L.valueAt(fresh, 99), 1);
});

test('mappings keep their device, channel, takeover and encoder', () => {
  const { w, r } = room();
  const m = L.addMapping(w, r.id, { type: 'cc', channel: 0, number: 1, target: 'track:0:gain', device: 'Knobs' });
  assert.equal(m.device, 'Knobs');
  assert.ok(L.mapHears(m, 'cc', 0, 1, 'Knobs'));
  assert.ok(!L.mapHears(m, 'cc', 0, 1, 'Keys'), 'another device');
  assert.ok(!L.mapHears(m, 'cc', 1, 1, 'Knobs'), 'another channel');
  assert.ok(L.mapHears(m, 'cc', 0, 1), 'a message with no device known');
  // The same CC from another device maps something else without taking this one away.
  L.addMapping(w, r.id, { type: 'cc', channel: 0, number: 1, target: 'track:1:gain', device: 'Keys' });
  assert.equal(L.midiMapOf(M.roomOf(w, r.id)).length, 2);
  L.updateMapping(w, r.id, 0, { takeover: 'pickup' });
  assert.equal(L.midiMapOf(M.roomOf(w, r.id))[0].takeover, 'pickup');
  L.updateMapping(w, r.id, 0, { takeover: 'none' });
  assert.equal(L.midiMapOf(M.roomOf(w, r.id))[0].takeover, undefined, 'None is the default, not saved');
  L.updateMapping(w, r.id, 0, { encoder: 'twos' });
  assert.equal(L.midiMapOf(M.roomOf(w, r.id))[0].encoder, 'twos');
  // Pitch bend is learnt like a CC.
  const b = L.addMapping(w, r.id, { type: 'bend', channel: 2, number: 99, target: 'track:0:pan' });
  assert.equal(b.number, 0);
  assert.ok(L.mapHears(b, 'bend', 2, 0) && !L.mapHears(b, 'bend', 3, 0));
  assert.equal(L.messageName(b), 'Pitch bend · Ch 3');
  // Saved songs from before read as they were.
  assert.deepEqual(L.mappingOf({ type: 'cc', channel: -1, number: 7, target: 'track:0:gain' }), { type: 'cc', channel: -1, number: 7, target: 'track:0:gain', min: 0, max: 1 });
});

test('takeover: none jumps, pick-up waits, value scaling closes in', () => {
  const m = { min: 0, max: 1 };
  // The control sits at 0.8; the knob is at 0.2.
  assert.equal(L.takeoverPosition(m, 0.2, null, 0.8), 0.2, 'none: a jump');
  const pick = { ...m, takeover: 'pickup' };
  assert.equal(L.takeoverPosition(pick, 0.2, null, 0.8), null, 'pick-up: not yet');
  assert.equal(L.takeoverPosition(pick, 0.5, 0.2, 0.8), null, 'still below it');
  assert.equal(L.takeoverPosition(pick, 0.85, 0.5, 0.8), 0.85, 'passed it: picked up');
  assert.equal(L.takeoverPosition(pick, 0.9, 0.85, 0.85), 0.9, 'and follows');
  assert.equal(L.takeoverPosition(pick, 0.805, null, 0.8), 0.805, 'already there');
  const scale = { ...m, takeover: 'scale' };
  assert.equal(L.takeoverPosition(scale, 0.2, null, 0.8), null, 'nothing to scale from yet');
  // Up from 0.2 to 0.6: half the knob's way to the top, so half the control's.
  assert.ok(near(L.takeoverPosition(scale, 0.6, 0.2, 0.8), 0.9));
  // Down from 0.2 to 0.1: half its way to the bottom, so half the control's.
  assert.ok(near(L.takeoverPosition(scale, 0.1, 0.2, 0.8), 0.4));
  // They meet at the ends.
  assert.ok(near(L.takeoverPosition(scale, 1, 0.2, 0.8), 1));
  assert.ok(near(L.takeoverPosition(scale, 0, 0.2, 0.8), 0));
});

test('relative encoders: two\'s complement, sign-magnitude and offset', () => {
  assert.equal(L.encoderSteps('twos', 1), 1);
  assert.equal(L.encoderSteps('twos', 127), -1);
  assert.equal(L.encoderSteps('twos', 120), -8);
  assert.equal(L.encoderSteps('sign', 3), 3);
  assert.equal(L.encoderSteps('sign', 65), -1);
  assert.equal(L.encoderSteps('sign', 70), -6);
  assert.equal(L.encoderSteps('offset', 65), 1);
  assert.equal(L.encoderSteps('offset', 60), -4);
  const enc = { min: 0, max: 1, encoder: 'twos' };
  assert.ok(near(L.takeoverPosition(enc, 2 / 127, null, 0.5), 0.5 + 2 * L.ENCODER_STEP));
  assert.ok(near(L.takeoverPosition(enc, 126 / 127, 0.3, 0.5), 0.5 - 2 * L.ENCODER_STEP));
  assert.equal(L.takeoverPosition(enc, 127 / 127, null, 0), 0, 'held to its range');
});

test('return tracks and the master keep their automation (A1)', () => {
  const w = { rooms: [{ id: 'r', returns: [{}, {}] }], items: [] };
  L.setAutomation(w, 'r', L.RETURN_LANE, 'gain', [[0, 0.5], [1, 1]]);
  assert.deepEqual(L.returnsOf(w.rooms[0])[0].automation.gain, [[0, 0.5], [1, 1]]);
  assert.deepEqual(w.rooms[0].returns[0].automation, { gain: [[0, 0.5], [1, 1]] }, 'saved');
  assert.equal(w.rooms[0].returns[1].automation, undefined, 'none saved where there is none');
  // The master: its fader and its devices by instance (an old key lands on the first EQ), not pan.
  L.setAutomation(w, 'r', L.MASTER_LANE, 'gain', [[0, 0.25]]);
  L.setAutomation(w, 'r', L.MASTER_LANE, 'eqLow', [[0, 3]]);
  L.setAutomation(w, 'r', L.MASTER_LANE, 'dev:comp:threshold', [[0, -20]]);
  L.setAutomation(w, 'r', L.MASTER_LANE, 'pan', [[0, 1]]);
  assert.deepEqual(Object.keys(L.masterOf(w.rooms[0]).automation).sort(), ['dev:comp:threshold', 'dev:eq:low', 'gain']);
  assert.equal(L.staticValue(L.masterTrack(w.rooms[0]), 'gain'), 1);
  assert.equal(L.masterTrack(w.rooms[0]).lane, L.MASTER_LANE);
  L.setAutomation(w, 'r', L.MASTER_LANE, 'gain', []);
  L.setAutomation(w, 'r', L.MASTER_LANE, 'dev:eq:low', []);
  L.setAutomation(w, 'r', L.MASTER_LANE, 'dev:comp:threshold', []);
  assert.equal(w.rooms[0].master.automation, undefined);
});

test('the master\'s and returns\' automation saved before device chains moves to device keys', () => {
  const room = {
    id: 'r',
    // A song from PR 49 before chains: the fixed master's EQ and glue compressor by kind.
    master: { automation: { gain: [[0, 0.5]], eqMid: [[0, 6]], compThreshold: [[0, -18]] } },
    returns: [{ chain: ['eq', 'reverb'], automation: { eqHigh: [[0, -3]], sendB: [[0, 0.2]] } }, {}],
  };
  const m = L.masterOf(room);
  assert.deepEqual(m.automation, { gain: [[0, 0.5]], 'dev:eq:mid': [[0, 6]], 'dev:comp:threshold': [[0, -18]] });
  const r = L.returnsOf(room)[0];
  assert.deepEqual(r.automation['dev:eq:high'], [[0, -3]]);
  assert.deepEqual(r.automation.sendB, [[0, 0.2]]);
  assert.equal(r.automation.eqHigh, undefined);
  // A master whose devices were moved about: the key follows the first device of its kind.
  const moved = L.masterOf({ master: { devices: [{ id: 'comp-2', kind: 'comp' }, { id: 'eq', kind: 'eq' }], automation: { compRatio: [[0, 4]] } } });
  assert.deepEqual(Object.keys(moved.automation), ['dev:comp-2:ratio']);
});
