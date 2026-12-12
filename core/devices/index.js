// Every device in a module of its own: one import line each (docs/devices.md). core/lite.js
// imports this, so wherever a song is read (the app, the workers, node tests) they are known.
import './auto-pan.js';
import './clipper.js';
import './transient-shaper.js';
import './tape.js';
import './modal-fx.js';
// Instruments (registerInstrument): one line each too.
import './analog.js';
import './electric.js';
import './drum-synth.js';
import './mallet.js';
import './granulator.js';
import './tension.js';

export { DEVICE_KINDS, DEVICE_MODULES, INSTRUMENTS, registerDevice, registerInstrument, instrumentFloats } from './registry.js';
