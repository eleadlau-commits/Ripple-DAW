// Devices that only work in the desktop app (they reach the audio interface, its DC-coupled
// channels or a hardware synth). The browser build's "+" menu shows them greyed with the
// reason (devices.js); they can still be added, for a song that will be played on the desktop.

import { INSTRUMENTS } from '../../../core/lite.js';

const INTERFACE = 'Needs the desktop app and an audio interface';
const CV = 'Needs the desktop app and a DC-coupled interface';

// Device kind → why it needs the desktop app.
export const DESKTOP_ONLY = {
  externalFx: INTERFACE,
  cvIn: CV,
  cvClockIn: CV,
  cvClockOut: CV,
};

// Why `kind` does nothing here (null when it works here): only in the browser build.
export function desktopReason(kind, native) {
  if (native) return null;
  if (DESKTOP_ONLY[kind]) return DESKTOP_ONLY[kind];
  const inst = INSTRUMENTS[kind];
  if (inst?.desktop) return kind === 'externalInstrument' ? 'Needs the desktop app and a MIDI output' : kind.startsWith('cv') ? CV : INTERFACE;
  return null;
}
