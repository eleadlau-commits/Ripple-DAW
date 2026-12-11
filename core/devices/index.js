// Every device in a module of its own: one import line each (docs/devices.md). core/lite.js
// imports this, so wherever a song is read (the app, the workers, node tests) they are known.
import './auto-pan.js';
import './clipper.js';
import './transient-shaper.js';
import './tape.js';
import './modal-fx.js';

export { DEVICE_KINDS, DEVICE_MODULES, registerDevice } from './registry.js';
