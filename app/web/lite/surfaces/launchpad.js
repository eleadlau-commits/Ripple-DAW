// Novation's Launchpads with a programmer mode, as data (see index.js for the shape). The
// SysEx comes from Novation's published programmer's reference manuals (Launchpad X, Launchpad
// Mini [MK3], Launchpad Pro [MK3]; see THIRD_PARTY.md): every message starts with the header
// F0h 00h 20h 29h 02h and the model's byte (0Ch X, 0Dh Mini MK3, 0Eh Pro MK3), and the
// Programmer / Live mode switch is command 0Eh with 1 for Programmer, 0 for Live:
//   F0h 00h 20h 29h 02h <model> 0Eh <mode> F7h
// In programmer mode the pads are notes 11..88 (row r from the bottom, column c: 10r + c), the
// right-hand column CCs 19..89 and the top row CCs 91..98, the same on all three (grid.js).

export const NOVATION = [0xf0, 0x00, 0x20, 0x29, 0x02];

// The Programmer / Live mode switch for a model's byte.
export const programmerMode = (model, on = true) => [...NOVATION, model, 0x0e, on ? 1 : 0, 0xf7];

function launchpad(id, name, model, match) {
  return {
    id,
    name,
    kind: 'grid',
    match,
    // The port that takes lights in programmer mode ("LPX MIDI", not "MIDIOUT2 (LPX MIDI)" or
    // "... DAW"/"... DIN"; the mode switch is heard on either, the lights only on this one).
    port: /^(?!.*(midi(in|out)2|\bdaw\b|\bdin\b)).*/i,
    init: [programmerMode(model, true)],
    exit: [programmerMode(model, false)],
    grid: { layout: 'programmer', modes: { session: 95, note: 96, drum: 97 } },
    // Lights in any colour: the LED SysEx's RGB type (03h), 0..127 a channel.
    rgb: { kind: 'mk3', model },
  };
}

// RGB lights, Launchpad X / Mini MK3 / Pro MK3 (programmer's references, "LED lighting SysEx"):
//   F0h 00h 20h 29h 02h <model> 03h (03h <led> <r> <g> <b>)... F7h, r g b 0..127 (given so).
export const rgbSysex = (model, specs) => [...NOVATION, model, 0x03, ...specs.flatMap(([led, r, g, b]) => [0x03, led, r & 127, g & 127, b & 127]), 0xf7];

// The first Launchpad Pro (2015; Launchpad Pro Programmer's Reference Guide 1.01): its own
// header byte 10h; the standalone layout select (2Ch) to Programmer (03h) on its second port
// ("MIDIIN2 (Launchpad Pro)" on Windows, "Launchpad Pro Standalone Port" on a Mac), and back to
// Note (00h). RGB lights: F0h 00h 20h 29h 02h 10h 0Bh (<led> <r> <g> <b>)... F7h, 0..63 a
// channel (proRgbSysex takes 0..255). The pads and buttons are the same programmer layout as the MK3s'.
export const proLayout = (layout) => [...NOVATION, 0x10, 0x2c, layout, 0xf7];
export const proRgbSysex = (specs) => [...NOVATION, 0x10, 0x0b, ...specs.flatMap(([led, r, g, b]) => [led, (r >> 2) & 63, (g >> 2) & 63, (b >> 2) & 63]), 0xf7];
export const LAUNCHPAD_PRO = {
  id: 'launchpad-pro',
  name: 'Launchpad Pro',
  kind: 'grid',
  match: /launchpad pro/i,
  port: /midi(in|out)2|standalone/i,
  init: [proLayout(3)],
  exit: [proLayout(0)],
  grid: { layout: 'programmer', modes: { session: 95, note: 96, drum: 97 } },
  rgb: { kind: 'pro' },
};

export const LAUNCHPADS = [
  launchpad('launchpad-x', 'Launchpad X', 0x0c, /launchpad x|\blpx\b/i),
  launchpad('launchpad-mini-mk3', 'Launchpad Mini MK3', 0x0d, /launchpad mini|lp ?mini ?mk3|lpminimk3/i),
  launchpad('launchpad-pro-mk3', 'Launchpad Pro MK3', 0x0e, /launchpad pro mk3|lp ?pro ?mk3|lppromk3/i),
  LAUNCHPAD_PRO,
];
