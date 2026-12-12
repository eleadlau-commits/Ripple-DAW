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
// Effects round five.
import './filter-delay.js';
import './looper.js';
import './channel-eq.js';
import './eq-three.js';
import './dynamic-tube.js';
import './auto-shift.js';
import './midi-shaper.js';
// Instruments round five.
import './looplet.js';
import './collision.js';
import './meld.js';
// Classic dynamics and EQ (Live 13's Suite set, of Ripple's own design).
import './console-eq.js';
import './program-eq.js';
import './fet-comp.js';
import './opto-comp.js';
import './bus-comp.js';

export { DEVICE_KINDS, DEVICE_MODULES, INSTRUMENTS, registerDevice, registerInstrument, instrumentFloats } from './registry.js';
// Patch devices (Pure Data patches through libpd: Max for Live's analogue).
import './pd-effect.js';
import './pd-midi.js';
import './pd-instrument.js';
