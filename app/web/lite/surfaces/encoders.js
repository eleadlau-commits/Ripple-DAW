// Controllers with a row of eight knobs, as data (see index.js for the shape): their factory
// settings, so they work without setting anything up. The knobs control the selected device,
// eight parameters a bank; where the controller shows a value (LED rings), it is sent back.
// Channels count from 0 (MIDI channel 1 is 0).

export const ENCODER_SURFACES = [
  {
    // DJ TechTools MIDI Fighter Twister, factory: 16 encoders sending CC 0..15 on channel 1,
    // absolute (their push switches: the same CC on channel 2); the ring follows the same CC
    // sent back. The top two rows (encoders 1..8) are the bank; pushing encoders 15 and 16
    // steps it.
    id: 'midi-fighter-twister',
    name: 'MIDI Fighter Twister',
    kind: 'encoders',
    match: /midi fighter twister|twister/i,
    encoders: { channel: 0, ccs: [0, 1, 2, 3, 4, 5, 6, 7], mode: 'absolute', feedback: true },
    bank: { prev: { type: 'cc', channel: 1, number: 14 }, next: { type: 'cc', channel: 1, number: 15 } },
  },
  {
    // Behringer X-Touch Mini, standard mode, layer A: knobs CC 1..8 on channel 11, absolute;
    // the LED rings follow the same CC sent back. The first two buttons of the lower row
    // (notes 16 and 17 in layer A) step the bank.
    id: 'x-touch-mini',
    name: 'X-Touch Mini',
    kind: 'encoders',
    match: /x-?touch mini/i,
    encoders: { channel: 10, ccs: [1, 2, 3, 4, 5, 6, 7, 8], mode: 'absolute', feedback: true },
    bank: { prev: { type: 'note', channel: 10, number: 16 }, next: { type: 'note', channel: 10, number: 17 } },
  },
  {
    // Novation Launch Control XL, factory template 1: the top row of knobs (Send A) CC 13..20
    // on channel 9; Track Select left and right (CC 106, 107) step the bank. Its knobs have no
    // rings to light.
    id: 'launch-control-xl',
    name: 'Launch Control XL',
    kind: 'encoders',
    match: /launch ?control ?xl/i,
    encoders: { channel: 8, ccs: [13, 14, 15, 16, 17, 18, 19, 20], mode: 'absolute', feedback: false },
    bank: { prev: { type: 'cc', channel: 8, number: 106 }, next: { type: 'cc', channel: 8, number: 107 } },
  },
  {
    // Arturia BeatStep, factory: encoders 1..8 relative (binary offset around 64) on CC 10, 74,
    // 71, 76, 77, 93, 73, 75, channel 1.
    id: 'beatstep',
    name: 'BeatStep',
    kind: 'encoders',
    match: /beatstep(?! ?pro)/i,
    encoders: { channel: 0, ccs: [10, 74, 71, 76, 77, 93, 73, 75], mode: 'relative-offset', feedback: false },
  },
];
