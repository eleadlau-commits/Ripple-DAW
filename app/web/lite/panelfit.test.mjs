// A device panel that fits (M26): its height from the tallest device, a new device scrolled into
// view (panelfit.js), the Patch editor placed inside the window (pd-view.js), and the piano
// roll's tool bar giving way into its "⋯" (rollbar.js).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fitHeight, scrollToShow, added } from './panelfit.js';
import { placePanel } from './pd-view.js';
import { ROLL_GIVE_WAY, ROLL_LABELS } from './rollbar.js';
import { DEFAULTS, clampHeight } from './splitter.js';

test('the panel grows to its tallest device, never below the default', () => {
  assert.equal(fitHeight(254, 21, DEFAULTS.devices), 275, 'a Drum Rack 254 px tall, with padding and border');
  assert.equal(fitHeight(120, 21, DEFAULTS.devices), DEFAULTS.devices, 'a short chain keeps the default');
  assert.equal(fitHeight(0, 21, DEFAULTS.devices), DEFAULTS.devices, 'nothing measured');
  assert.equal(fitHeight(200.2, 21, 190), 222, 'rounded up, so nothing is cut by a pixel');
  // And the splitter's clamp still holds: the timeline keeps its room.
  assert.equal(clampHeight(fitHeight(900, 21, 190), 768), 768 - 52 - 140);
});

test('a device is scrolled into view only as far as it needs', () => {
  assert.equal(scrollToShow(0, 1000, 100, 400), 0, 'already in view');
  assert.equal(scrollToShow(0, 1000, 900, 1200), 208, 'off the right: its right edge comes in, 8 px spare');
  assert.equal(scrollToShow(500, 1500, 300, 600), -208, 'off the left');
  assert.equal(scrollToShow(0, 1000, 600, 1700), 592, 'wider than the view: its start shows');
  assert.equal(scrollToShow(0, 100, 50, 99, 2), 1);
});

test('new devices are the ones that were not there before', () => {
  assert.deepEqual(added(['a', 'b'], ['a', 'c', 'b', 'd']), ['c', 'd']);
  assert.deepEqual(added(['a', 'b'], ['a']), []);
  assert.deepEqual(added([], ['x']), ['x']);
});

test('the Patch editor is placed inside the window', () => {
  assert.deepEqual(placePanel(1100, 720, 1366, 768), { x: 133, y: 24 }, 'centred');
  assert.deepEqual(placePanel(800, 400, 1366, 768, { x: 900, y: 600 }), { x: 558, y: 360 }, 'moved past the corner: kept 8 px inside');
  assert.deepEqual(placePanel(800, 400, 1366, 768, { x: -50, y: -10 }), { x: 8, y: 8 });
  assert.deepEqual(placePanel(1400, 900, 1366, 768, { x: 300, y: 300 }), { x: 0, y: 0 }, 'larger than the window: from its top left');
  for (const [W, H] of [[1280, 720], [1366, 768], [1600, 900], [1920, 1080], [1024, 640]]) {
    const w = Math.min(1100, W - 24), h = Math.min(720, H - 24);
    const p = placePanel(w, h, W, H, { x: W, y: H });
    assert.ok(p.x >= 0 && p.y >= 0 && p.x + w <= W && p.y + h <= H, `${W}×${H}`);
  }
});

test('the roll tool bar gives way in a fixed order, each with a name in the menu', () => {
  assert.equal(new Set(ROLL_GIVE_WAY).size, ROLL_GIVE_WAY.length);
  for (const id of ROLL_GIVE_WAY) assert.ok(id in ROLL_LABELS, `${id} has a label (or none)`);
  assert.equal(ROLL_GIVE_WAY[0], 'hint', 'the key hint goes first');
  assert.ok(ROLL_GIVE_WAY.indexOf('lane') > ROLL_GIVE_WAY.indexOf('tools'), 'the controller lane stays longer than the MIDI tools');
});
