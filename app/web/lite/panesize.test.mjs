import test from 'node:test';
import assert from 'node:assert/strict';
import { clampWidth, readWidths, DEFAULT_W, MIN_W, KEEP_W } from './panesize.js';
import { readHeights, heightKey } from './splitter.js';

test('the browser width fits the window', () => {
  assert.equal(clampWidth(100, 1920), MIN_W);
  assert.equal(clampWidth(400.4, 1920), 400);
  assert.equal(clampWidth(5000, 1920), 900);
  assert.equal(clampWidth(800, 1280), 1280 - KEEP_W);
  assert.equal(clampWidth(null, 1920), DEFAULT_W);
});

test('widths and heights are kept per layout', () => {
  assert.deepEqual(readWidths('{"":400,":session":300,"x":2}'), { '': 400, ':session': 300 });
  assert.deepEqual(readWidths('nope'), {});
  assert.equal(heightKey('devices', ':session'), 'devices:session');
  assert.deepEqual(readHeights('{"devices":260,"devices:session":320,"roll:session":10}'), { devices: 260, 'devices:session': 320 });
});
