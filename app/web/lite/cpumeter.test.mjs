// The CPU meters' page side (cpumeter.js): labels, levels, Performance Impact bars and the row's
// places, as ripple_engine::cpu lays them out.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cpuText, cpuLevel, impactBars, IMPACT_STEPS, CPU_ROW, rowDevice, rowInsert, CPU_SLOTS } from './cpumeter.js';

test('a load reads as a percentage', () => {
  assert.equal(cpuText(0), '0%');
  assert.equal(cpuText(undefined), '0%');
  assert.equal(cpuText(0.004), '<1%');
  assert.equal(cpuText(0.237), '24%');
  assert.equal(cpuText(1.3), '130%');
});

test('busy past half the deadline, hot near its end', () => {
  assert.equal(cpuLevel(0.2), 0);
  assert.equal(cpuLevel(0.6), 1);
  assert.equal(cpuLevel(0.9), 2);
});

test('Performance Impact lights a bar a step', () => {
  assert.equal(impactBars(0), 0);
  assert.equal(impactBars(0.006), 1);
  assert.equal(impactBars(0.06), 3);
  assert.equal(impactBars(5), IMPACT_STEPS.length);
  for (let i = 1; i < IMPACT_STEPS.length; i++) assert.ok(IMPACT_STEPS[i] > IMPACT_STEPS[i - 1]);
});

test('the row: the lane, its instrument, the device slots, the insert slots', () => {
  assert.equal(rowDevice(0), 2);
  assert.equal(rowInsert(0), rowDevice(CPU_SLOTS));
  assert.equal(rowInsert(3), CPU_ROW - 1);
});
