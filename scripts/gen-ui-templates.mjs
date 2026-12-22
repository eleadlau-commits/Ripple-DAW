// Writes the native UI's template songs (engine/crates/ripple-ui/src/firstrun/templates/) from
// the page's own (app/web/lite/templates/): each template as a .ripple file without its files,
// and the Ripple Kit's one-shots they share once (kit.json), so the first-run flow and New from
// Template open the same songs in both apps. The clock and the random ids are fixed while they
// are built, so the output only changes when a template does; the room's id is a placeholder the
// native UI replaces with a fresh one each time (two songs from one template are two songs).
// app/web/lite/uitemplates.test.mjs fails when they are stale:
//   node scripts/gen-ui-templates.mjs
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';

const DIR = new URL('../engine/crates/ripple-ui/src/firstrun/templates/', import.meta.url);
export const ROOM = '@ROOM@';
const NOW = 1766361600000; // 2025-12-22, any fixed time

// Builds every template with Date.now and Math.random fixed: { name: text }.
export async function generate() {
  const realNow = Date.now, realRandom = Math.random;
  let seed = 1;
  Date.now = () => NOW;
  Math.random = () => {
    seed = (seed * 1103515245 + 12345) % 2147483648;
    return seed / 2147483648;
  };
  try {
    const { TEMPLATES, buildTemplate } = await import('../app/web/lite/templates/index.js');
    const out = {};
    const kit = {};
    const usesKit = new Set();
    for (const t of TEMPLATES) {
      if (!t.build) continue;
      const song = JSON.parse(buildTemplate(t.id, NOW));
      if (Object.keys(song.files || {}).length) usesKit.add(t.id);
      Object.assign(kit, song.files || {});
      song.files = {};
      song.saved = NOW;
      const text = JSON.stringify(song).split(JSON.stringify(song.room.id)).join(JSON.stringify(ROOM));
      out[`${t.id}.ripple`] = `${text}\n`;
    }
    out['kit.json'] = `${JSON.stringify(Object.fromEntries(Object.keys(kit).sort().map((k) => [k, kit[k]])))}\n`;
    // What the flow shows of each (the Empty one included).
    out['list.json'] = `${JSON.stringify(TEMPLATES.map((t) => ({ id: t.id, name: t.name, about: t.about, title: t.title, hint: t.hint || t.name, session: !!t.session, build: !!t.build, kit: usesKit.has(t.id) })), null, 1)}\n`;
    return out;
  } finally {
    Date.now = realNow;
    Math.random = realRandom;
  }
}

// Whether the files on disk are what generate() makes.
export async function current() {
  const files = await generate();
  return Object.entries(files).every(([name, text]) => {
    try { return readFileSync(new URL(name, DIR), 'utf8') === text; } catch { return false; }
  });
}

if (import.meta.url === `file://${process.argv[1]}`) {
  mkdirSync(DIR, { recursive: true });
  const files = await generate();
  for (const [name, text] of Object.entries(files)) writeFileSync(new URL(name, DIR), text);
  console.log(`Wrote ${Object.keys(files).length} files to ${DIR.pathname}`);
}
