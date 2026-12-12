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
// Instruments and controllers (M22).
import './poli.js';
import './bass.js';
// Classic dynamics and EQ (Live 13's Suite set, of Ripple's own design).
import './console-eq.js';
import './program-eq.js';
import './fet-comp.js';
import './opto-comp.js';
import './bus-comp.js';
// Effects round six (M22).
import './overdrive.js';
import './align-delay.js';
import './spectral-blur.js';
import './re-enveloper.js';
import './pitch-hack.js';
import './gated-delay.js';
import './color-limiter.js';
import './pitch-loop.js';
import './cc-control.js';
import './midi-pitch.js';
import './note-echo.js';
import './mpe-control.js';
import './expression-control.js';
import './envelope-midi.js';

export { DEVICE_KINDS, DEVICE_MODULES, INSTRUMENTS, registerDevice, registerInstrument, instrumentFloats } from './registry.js';
// Patch devices (Pure Data patches through libpd: Max for Live's analogue).
import './pd-effect.js';
import './pd-midi.js';
import './pd-instrument.js';
import './external-fx.js';
import './external-instrument.js';
// The CV set (Max for Live's CV Tools' analogue) and MIDI Monitor (M23).
import './cv-utility.js';
import './cv-lfo.js';
import './cv-shaper.js';
import './cv-follower.js';
import './cv-in.js';
import './cv-clock.js';
import './cv-instrument.js';
import './cv-triggers.js';
import './midi-monitor.js';
