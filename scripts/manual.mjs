// Writes docs/manual/device-reference.md from the device registry (core/devices/about.js), the
// same text the Help panel shows. Run it after adding or changing a device:
//   node scripts/manual.mjs          writes the file
//   node scripts/manual.mjs --check  fails if the file is out of date (help.test.mjs does too)
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as L from '../core/lite.js';
import { referenceMarkdown } from '../core/devices/about.js';

const file = fileURLToPath(new URL('../docs/manual/device-reference.md', import.meta.url));
const text = referenceMarkdown((k) => L.kindParams(k));
if (process.argv.includes('--check')) {
  const now = fs.existsSync(file) ? fs.readFileSync(file, 'utf8') : '';
  if (now !== text) {
    console.error('docs/manual/device-reference.md is out of date: run node scripts/manual.mjs');
    process.exit(1);
  }
  console.log('docs/manual/device-reference.md is up to date');
} else {
  fs.writeFileSync(file, text);
  console.log(`Wrote docs/manual/device-reference.md (${text.length} bytes)`);
}
