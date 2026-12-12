// The Beat template: drums, a sub bass and chords over four bars at 92 bpm, looped.

import { DRUM as D, chord } from './notes.js';

// Two bars of drums (16ths: a beat is 1).
const DRUMS = [
  [0, D.kick, 0.25, 118], [1.5, D.kick, 0.25, 96], [2.75, D.kick, 0.25, 90], [4, D.kick, 0.25, 118], [6.5, D.kick, 0.25, 100],
  [1, D.snare, 0.25, 110], [3, D.snare, 0.25, 112], [5, D.snare, 0.25, 110], [7, D.snare, 0.25, 112], [7.75, D.snare, 0.25, 60],
  ...Array.from({ length: 16 }, (_, i) => [i * 0.5, D.hat, 0.25, i % 2 ? 62 : 84]).filter(([t]) => t !== 7.5),
  [7.5, D.openHat, 0.5, 80],
];
// Am7, Fmaj7, Cmaj7, G6: a bar each.
const CHORDS = [
  ...chord(0, [57, 60, 64, 67], 3.5), ...chord(4, [53, 57, 60, 64], 3.5),
  ...chord(8, [48, 52, 55, 59], 3.5), ...chord(12, [55, 59, 62, 64], 3.5),
];
const BASS = [
  [0, 33, 1.5, 110], [1.75, 33, 0.5, 90], [2.75, 45, 0.75, 96], [4, 29, 1.5, 110], [5.75, 29, 0.5, 90], [6.75, 41, 0.75, 96],
  [8, 36, 1.5, 110], [9.75, 36, 0.5, 90], [10.75, 48, 0.75, 96], [12, 31, 1.5, 110], [13.75, 31, 0.5, 90], [14.75, 43, 0.75, 96],
];

export default {
  id: 'beat',
  name: 'Beat',
  about: 'Drums, bass and chords. A four-bar loop at 92 bpm.',
  title: 'New beat',
  hint: 'Beat: press Space to play',
  build(k) {
    k.tempo(92);
    k.track(0, 'Drums', 'kit', { db: -4 });
    k.track(1, 'Bass', 'Sub Bass', { db: -3 });
    k.track(2, 'Chords', 'Keys', { db: -10, sends: [0.25, 0] });
    // Room to add to: named, ready, and quieter than the loop until they play something.
    k.track(3, 'Lead', 'Lead', { db: -8, sends: [0.2, 0.15] });
    k.track(4, 'Pad', 'Pad', { db: -10, sends: [0.3, 0] });
    k.track(5, 'Keys', 'Keys', { db: -10, sends: [0.2, 0] });
    k.track(6, 'Vocals', null, { db: -4, sends: [0.2, 0] });
    k.track(7, 'Samples', null, { db: -6 });
    k.clip(0, 1, 4, 'Beat', DRUMS, 8);
    k.clip(1, 1, 4, 'Bassline', BASS);
    k.clip(2, 1, 4, 'Chords', CHORDS);
    k.loop(1, 4);
  },
};
