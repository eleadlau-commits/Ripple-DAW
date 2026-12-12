// node --test app/web/lite/pd-patchtext.test.mjs
// The patch view's reading, editing and writing of Pd's text (pd-patchtext.js). Each edit's
// text is kept in fixtures/pd-edits.json, which ripple-pd's tests (src/edit_tests.rs) hold to
// Pd 0.56 itself: Pd makes the same edit with its own editor and writes the same file.
// RIPPLE_BLESS=1 writes the fixture again.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, writeFileSync } from 'node:fs';
import * as T from './pd-patchtext.js';

const dir = new URL('../patches/', import.meta.url);
const library = JSON.parse(readFileSync(new URL('index.json', dir), 'utf8')).map((e) => ({ file: e.file, text: readFileSync(new URL(e.file, dir), 'utf8') }));
const FIXTURE = new URL('./fixtures/pd-edits.json', import.meta.url);

test('%g of a 32-bit float, as C prints it', () => {
  const cases = [[1, '1'], [1.0, '1'], [0.5, '0.5'], [0.1, '0.1'], [440, '440'], [123456, '123456'], [1234567, '1.23457e+06'],
    [0.0001, '0.0001'], [0.00001, '1e-05'], [-3.25, '-3.25'], [6.2831853, '6.28319'], [1e20, '1e+20'], [100000, '100000'], [0.333333333, '0.333333']];
  for (const [v, s] of cases) assert.equal(T.fmtG(v), s, String(v));
});

test('reading: boxes, wires, numbers and escapes as Pd reads them', () => {
  const p = T.parsePatch('#N canvas 0 50 450 300 12;\n#X obj 10 10 r \\$0-x;\n#X msg 10 40 1.50 \\, 2 \\; dsp 1;\n#X text 5 80 a \\, b 1.0, f 20;\n#X floatatom 9 9 5 0 0 0 - - - 0;\n#X connect 0 0 1 0;\n');
  const [r, m, t, n] = p.root.boxes;
  assert.equal(T.boxText(r.atoms), 'r $0-x');
  assert.equal(T.boxText(m.atoms), '1.5, 2;\ndsp 1');
  assert.equal(T.boxText(t.atoms), 'a, b 1');
  assert.equal(t.width, 20);
  assert.equal(n.kind, 'floatatom');
  assert.deepEqual(p.root.wires, [{ a: 0, o: 0, b: 1, i: 0 }]);
  assert.equal(T.writePatch(p), '#N canvas 0 50 450 300 12;\n#X obj 10 10 r \\$0-x;\n#X msg 10 40 1.5 \\, 2 \\; dsp 1;\n#X text 5 80 a \\, b 1, f 20;\n#X floatatom 9 9 5 0 0 0 - - - 0;\n#X connect 0 0 1 0;\n');
});

test('subpatches: their own boxes and wires, kept in place', () => {
  const text = '#N canvas 0 50 450 300 12;\n#X obj 10 10 inlet;\n#N canvas 0 50 450 300 inner 0;\n#X obj 10 10 inlet;\n#X obj 10 40 outlet;\n#X connect 0 0 1 0;\n#X restore 10 40 pd inner;\n#X f 12;\n#X connect 0 0 1 0;\n';
  const p = T.parsePatch(text);
  assert.equal(p.root.boxes.length, 2);
  assert.equal(p.root.boxes[1].canvas.boxes.length, 2);
  assert.equal(p.root.boxes[1].width, 12);
  assert.deepEqual(T.boxIO(p.root, 1), [1, 1]);
  assert.equal(T.writePatch(p), text);
  // Renamed in place; retyped as an object it goes to the end.
  const r = T.retext(p, [], 1, 'pd outer');
  assert.equal(r.index, 1);
  assert.match(T.writePatch(r.patch), /#N canvas 0 50 450 300 outer 0;[^]*#X restore 10 40 pd outer;/);
  const inner = T.addBox(p, [1], 'obj', 50, 50, 'print');
  assert.equal(T.canvasAt(inner.patch, [1]).boxes.length, 3);
});

test('retyping an object moves it to the end, its wires made again last', () => {
  const p = T.parsePatch('#N canvas 0 50 450 300 12;\n#X obj 0 0 a;\n#X obj 0 0 b;\n#X obj 0 0 c;\n#X connect 0 0 1 0;\n#X connect 0 0 2 0;\n#X connect 1 0 2 0;\n');
  const r = T.retext(p, [], 1, 'bb 2');
  assert.equal(r.index, 2);
  assert.equal(T.writePatch(r.patch), '#N canvas 0 50 450 300 12;\n#X obj 0 0 a;\n#X obj 0 0 c;\n#X obj 0 0 bb 2;\n#X connect 0 0 1 0;\n#X connect 0 0 2 0;\n#X connect 2 0 1 0;\n');
  // The same text again is no edit.
  assert.equal(T.retext(p, [], 1, 'b').patch, p);
  // Deleting a box takes its wires.
  assert.equal(T.writePatch(T.deleteBoxes(p, [], [1])), '#N canvas 0 50 450 300 12;\n#X obj 0 0 a;\n#X obj 0 0 c;\n#X connect 0 0 1 0;\n');
});

test('number boxes: settings as Pd’s dialog sets them', () => {
  const a = T.addBox(T.parsePatch('#N canvas 0 50 450 300 12;\n'), [], 'floatatom', 20, 30);
  const p = T.setNumberBox(a.patch, [], a.index, { width: 7, min: -1, max: 1.5, label: 'lvl', receive: '', send: 'out' });
  assert.equal(T.writePatch(p), '#N canvas 0 50 450 300 12;\n#X floatatom 20 30 7 -1 1.5 0 lvl - out 0;\n');
  assert.deepEqual(T.numberBox(T.canvasAt(p, []).boxes[0]), { width: 7, min: -1, max: 1.5, label: 'lvl', receive: '', send: 'out' });
  assert.deepEqual(T.boxIO(T.canvasAt(p, []), 0), [1, 0], 'a send name takes the outlet');
});

test('the abstractions a patch may use', () => {
  assert.deepEqual(T.namesUsed('#N canvas 0 50 450 300 12;\n#X obj 0 0 osc~ 3;\n#X obj 0 0 my-voice 3;\n#X obj 0 0 dac~;\n'), ['my-voice']);
});

// The edits the fixture holds for each library patch: [ops for Pd, edit for the view].
function edits(text) {
  const p = T.parsePatch(text);
  const c = p.root;
  const n = c.boxes.length;
  const out = [];
  out.push({ ops: [], run: (q) => q });
  const numbered = c.boxes.findIndex((b, k) => b.kind === 'obj' && k < n - 2 && b.atoms.length > 1 && b.atoms[b.atoms.length - 1].t === 'f' && c.wires.some((w) => w.a === k || w.b === k));
  if (numbered >= 0) {
    const b = c.boxes[numbered];
    const t = T.boxText([...b.atoms.slice(0, -1), { t: 'f', v: b.atoms[b.atoms.length - 1].v * 2 + 0.25 }]);
    out.push({ ops: [`retext ${numbered} ${t}`], run: (q) => T.retext(q, [], numbered, t).patch });
  }
  const msg = c.boxes.findIndex((b) => b.kind === 'msg');
  if (msg >= 0) out.push({ ops: [`retext ${msg} 7 8.50`], run: (q) => T.retext(q, [], msg, '7 8.50').patch });
  const comment = c.boxes.findIndex((b) => b.kind === 'text');
  out.push({ ops: [`retext ${comment} edited \\, with 1.50 and $1`], run: (q) => T.retext(q, [], comment, 'edited, with 1.50 and $1').patch });
  const sink = c.boxes.findIndex((b) => b.kind === 'obj' && ['dac~', 'noteout', '*~'].includes(b.atoms[0].v));
  const note = c.boxes.findLastIndex((b) => b.kind === 'text'); // a comment: it takes no wire
  out.push({ ops: ['obj 40 500 osc~ 220.0', `connect ${n} 0 ${sink} 0`, `connect ${n} 0 ${note} 0`], run: (q) => {
    const a = T.addBox(q, [], 'obj', 40, 500, 'osc~ 220.0');
    const wired = T.connect(a.patch, [], { a: a.index, o: 0, b: sink, i: 0 });
    assert.equal(T.connect(wired, [], { a: a.index, o: 0, b: note, i: 0 }), wired, 'a comment takes no wire');
    return wired;
  } });
  out.push({ ops: ['msg 60 520 1 2 \\, 3', `floatatom 80 540 5 0 0 0 - - - 0`, `param ${n + 1} 7 -1 1.5 lvl 0 - out 0`],
    run: (q) => { const a = T.addBox(q, [], 'msg', 60, 520, '1 2, 3'); const f = T.addBox(a.patch, [], 'floatatom', 80, 540); return T.setNumberBox(f.patch, [], f.index, { width: 7, min: -1, max: 1.5, label: 'lvl', send: 'out' }); } });
  const busy = c.boxes.findIndex((_, k) => c.wires.filter((w) => w.a === k || w.b === k).length >= 2);
  out.push({ ops: [`delete ${busy}`, `move 0 12 -7`], run: (q) => T.moveBoxes(T.deleteBoxes(q, [], [busy]), [], [0], 12, -7) });
  const w = c.wires[0];
  out.push({ ops: [`disconnect ${w.a} ${w.o} ${w.b} ${w.i}`, `connect ${w.a} ${w.o} ${w.b} ${w.i}`], run: (q) => T.connect(T.disconnect(q, [], w), [], w) });
  if (numbered >= 0) out.push({ ops: [`retext ${numbered} pd sub`], run: (q) => T.retext(q, [], numbered, 'pd sub').patch });
  return out.map((e) => ({ ops: e.ops, text: T.writePatch(e.run(p)) }));
}

test('the library patches read and write, and each edit matches the fixture Pd is held to', () => {
  assert.equal(library.length, 15);
  const all = [];
  for (const { file, text } of library) {
    const p = T.parsePatch(text);
    assert.ok(p.root.boxes.length > 5, file);
    // Written again it reads the same.
    const again = T.writePatch(p);
    assert.equal(T.writePatch(T.parsePatch(again)), again, file);
    for (const e of edits(text)) all.push({ file, ...e });
  }
  if (process.env.RIPPLE_BLESS) writeFileSync(FIXTURE, `${JSON.stringify(all, null, 1)}\n`);
  const want = JSON.parse(readFileSync(FIXTURE, 'utf8'));
  assert.deepEqual(all, want, 'the edits changed: RIPPLE_BLESS=1, then cargo test -p ripple-pd');
});
