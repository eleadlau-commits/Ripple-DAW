// The native UI's template songs (ripple-ui src/firstrun/templates/) are the page's own
// (templates/): run `node scripts/gen-ui-templates.mjs` after changing a template.
import test from 'node:test';
import assert from 'node:assert/strict';
import { current } from '../../../scripts/gen-ui-templates.mjs';

test('ripple-ui template songs are generated from app/web/lite/templates', async () => {
  assert.ok(await current(), 'engine/crates/ripple-ui/src/firstrun/templates is stale: node scripts/gen-ui-templates.mjs');
});
