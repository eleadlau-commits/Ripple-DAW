// The native UI's automation parameter names (ripple-ui src/automation/params.rs) say what
// core/lite.js says: run `node scripts/gen-ui-params.mjs` after changing a device's parameters.
import test from 'node:test';
import assert from 'node:assert/strict';
import { current } from '../../../scripts/gen-ui-params.mjs';

test('ripple-ui automation params are generated from core/lite.js', () => {
  assert.ok(current(), 'engine/crates/ripple-ui/src/automation/params.rs is stale: node scripts/gen-ui-params.mjs');
});
