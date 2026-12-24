// Writes the Drum Rack card's kits for the native UI (engine/crates/ripple-ui/src/devices/kits.json)
// from the page's own (presets.js FACTORY_DRUM_SYNTH_KIT: a Drum Rack whose pads each play a
// Drum Synth voice, core/drumsynth.js DRUM_SYNTH_KIT and FACTORY_DRUM_SYNTH), so an empty rack's
// "Drum Synth Kit" button loads the same kit in both apps (the Ripple Kit's pads are built in
// Rust, tools/mod.rs preset_of). Run again when a kit changes:
//   node scripts/gen-ui-kits.mjs
import { writeFileSync } from 'node:fs';
import * as DS from '../core/drumsynth.js';

export function drumSynthKit() {
  return {
    kind: 'drumRack',
    name: 'Drum Synth Kit',
    settings: {
      name: 'Drum Synth Kit',
      chains: DS.DRUM_SYNTH_KIT.map(([note, name], i) => {
        const x = DS.FACTORY_DRUM_SYNTH.find(([n]) => n === name)[1];
        return { id: `pad-${i}`, name, note, choke: name.endsWith('Hat') ? 1 : 0, devices: [{ id: `drumSynth-${i}`, kind: 'drumSynth', on: true, ...DS.drumSynthOf(x) }] };
      }),
    },
  };
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const out = new URL('../engine/crates/ripple-ui/src/devices/kits.json', import.meta.url);
  writeFileSync(out, `${JSON.stringify({ drumSynthKit: drumSynthKit() }, null, 1)}\n`);
  console.log('wrote', out.pathname);
}
