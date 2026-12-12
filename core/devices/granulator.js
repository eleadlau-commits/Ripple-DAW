// The Granulator (engine src/kinds/granulator.rs, instrument code 10; its parameters' holder
// 104): grains of a sample of the song, after Mutable Instruments Clouds. Its settings live in
// core/granular.js; its card is app/web/lite/granular-cards.js.
import { registerInstrument, kp } from './registry.js';
import * as G from '../granular.js';

export default registerInstrument({
  key: 'granulator', name: 'Granulator', code: 10, order: 8,
  about: 'Plays a sample of the song as clouds of small grains. Position picks where in the sample they come from, Size and Density how long and how many they are, and Spray how far they wander. Freeze holds the moment; Scan moves through the sample on its own.',
  of: (x) => G.granulatorOf(x),
  floats: (s) => G.granulatorFloats(s),
  media: true,
  deep: ['amp'],
  device: {
    code: 104,
    layout: G.GRANULATOR_LAYOUT,
    params: G.GRANULATOR_PARAMS.map(([f, name, min, max, unit, log]) => kp(f, name, min, max, unit, log)),
  },
  tags: 'instrument granular granulator grains sample cloud texture', presetId: 'fpg', presetTags: 'granulator granular preset',
});
