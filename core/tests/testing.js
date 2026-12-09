// The small test API Flowstate's tests use (Folio's `folio/testing`), on Node's runner, so the
// same test files run in both repos.
import { test as nodeTest } from 'node:test';
import nodeAssert from 'node:assert/strict';

export const test = (name, fn) => nodeTest(name, fn);
export const assert = {
  ok: (v, m) => nodeAssert.ok(v, m),
  equal: (a, b, m) => nodeAssert.equal(a, b, m),
  deepEqual: (a, b, m) => nodeAssert.deepEqual(a, b, m),
  match: (s, re, m) => nodeAssert.match(s, re, m),
  throws: (fn, m) => nodeAssert.throws(fn, m),
};
