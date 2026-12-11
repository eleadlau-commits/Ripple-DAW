// Lazy selects (lazyselect.js) and the panel windows' rules (detach.js), with stand-ins for the
// few DOM parts they use. node --test app/web/lite/lazyselect.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fillChoices, LAZY_FROM } from './lazyselect.js';
import { windowFeatures, mirroredClasses, loadPlaces, savePlace, PLACE_STORE } from './detach.js';

globalThis.Option = class { constructor(text, value) { this.text = text; this.value = value; this.selected = false; } };
function select() {
  const on = {};
  return {
    dataset: {}, options: [],
    replaceChildren(...o) { this.options = o; },
    addEventListener(ev, fn) { (on[ev] ||= []).push(fn); },
    fire(ev) { for (const fn of on[ev] || []) fn(); },
    listeners: (ev) => (on[ev] || []).length,
  };
}
const choices = (n, tag = 'T') => Array.from({ length: n }, (_, i) => [i, `${tag}${i}`]);

test('a few choices are all there at once', () => {
  const s = fillChoices(select(), choices(5), (v) => v === 3);
  assert.equal(s.options.length, 5);
  assert.equal(s.options.find((o) => o.selected).text, 'T3');
});

test('many choices: only the chosen one until the select is used, then all', () => {
  const s = fillChoices(select(), choices(LAZY_FROM + 10), (v) => v === 30);
  assert.deepEqual(s.options.map((o) => [o.text, o.value, o.selected]), [['T30', '30', true]]);
  s.fire('pointerdown');
  assert.equal(s.options.length, LAZY_FROM + 10);
  assert.equal(s.options.find((o) => o.selected).value, '30', 'values are the indices');
  s.fire('focus');
  assert.equal(s.options.length, LAZY_FROM + 10, 'filled once');
});

test('a select filled again fills with its latest choices, its listeners not piling up', () => {
  const s = select();
  fillChoices(s, choices(LAZY_FROM + 1, 'Old'), (v) => v === 0);
  fillChoices(s, choices(LAZY_FROM + 2, 'New'), (v) => v === 1);
  assert.equal(s.listeners('keydown'), 1);
  s.fire('keydown');
  assert.equal(s.options.length, LAZY_FROM + 2);
  assert.equal(s.options[0].text, 'New0');
  assert.equal(s.options.find((o) => o.selected).text, 'New1');
});

test('a panel window opens its size, where it was last', () => {
  assert.equal(windowFeatures(null, { width: 1280, height: 640 }), 'popup=yes,width=1280,height=640');
  assert.equal(windowFeatures({ left: 1930.4, top: 20, width: 900, height: 500 }, { width: 1280, height: 640 }), 'popup=yes,width=900,height=500,left=1930,top=20');
  assert.equal(windowFeatures({ width: 10, height: 'x' }, { width: 1280, height: 640 }), 'popup=yes,width=320,height=200', 'never too small to use');
});

test('where each window was is kept on this computer', () => {
  const kept = new Map();
  const storage = { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, v) };
  assert.deepEqual(loadPlaces(storage), {});
  savePlace('mixer', { screenX: 1920, screenY: 0, innerWidth: 1000, innerHeight: 600 }, storage);
  savePlace('browser', { screenX: 10, screenY: 5, innerWidth: 400, innerHeight: 800 }, storage);
  assert.deepEqual(loadPlaces(storage), { mixer: { left: 1920, top: 0, width: 1000, height: 600 }, browser: { left: 10, top: 5, width: 400, height: 800 } });
  kept.set(PLACE_STORE, 'not json');
  assert.deepEqual(loadPlaces(storage), {});
});

test('a panel window looks as the main one does, without its layout', () => {
  assert.deepEqual(mirroredClasses(['draw-mode', 'mixer-open', 'no-devices', 'mixer-detached', 'midimap-on', 'panel-window', 'devices-window', 'auto-arm']), ['draw-mode', 'midimap-on', 'auto-arm']);
});
