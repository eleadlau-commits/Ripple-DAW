// The Granulator (engine src/kinds/granulator.rs, instrument code 10; its parameters' holder
// 104): grains of a sample of the song, after Mutable Instruments Clouds. Its settings live in
// core/granular.js; its card is app/web/lite/granular-cards.js.
import { registerInstrument } from './registry.js';
import generated from './generated/granulator.js';
import * as G from '../granular.js';

export default registerInstrument({
  ...generated,
  order: 8,
  of: (x) => G.granulatorOf(x),
  media: true,
  deep: ['amp'],
  presetId: 'fpg',
  presetTags: 'granulator granular preset',
});
