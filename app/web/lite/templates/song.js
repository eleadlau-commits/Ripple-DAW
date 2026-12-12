// The Song template: intro, verse and chorus at 100 bpm, with drums, bass, a pad, a lead
// melody in the chorus and an empty Vocals track to record into.

import { DRUM as D, chord } from './notes.js';

const groove = (fill = false) => [
  [0, D.kick, 0.25, 116], [2.5, D.kick, 0.25, 100], [1, D.snare, 0.25, 108], [3, D.snare, 0.25, 110],
  ...Array.from({ length: 8 }, (_, i) => [i * 0.5, D.hat, 0.25, i % 2 ? 58 : 80]),
  ...(fill ? [[3.5, D.snare, 0.25, 80], [3.75, D.snare, 0.25, 92]] : []),
];
// One bar of the groove repeated, with a fill on every fourth bar.
const drums = (bars, crash = false) => {
  const out = crash ? [[0, D.crash, 2, 96]] : [];
  for (let b = 0; b < bars; b++) for (const [t, p, d, v] of groove(b % 4 === 3)) out.push([b * 4 + t, p, d, v]);
  return out;
};
// C, Am, F, G: a bar each.
const PROGRESSION = [[48, 52, 55], [45, 48, 52], [41, 45, 48], [43, 47, 50]];
const pads = (bars) => Array.from({ length: bars }, (_, b) => chord(b * 4, PROGRESSION[b % 4].map((p) => p + 12), 4, 70)).flat();
const bass = (bars) => Array.from({ length: bars }, (_, b) => {
  const root = PROGRESSION[b % 4][0] - 12;
  return [[b * 4, root, 1.75, 108], [b * 4 + 2, root, 0.75, 92], [b * 4 + 3, root + 7, 0.75, 88]];
}).flat();
const MELODY = [
  [0, 72, 1], [1, 74, 0.5], [1.5, 76, 1.5], [4, 72, 1], [5, 69, 1], [6, 72, 2],
  [8, 69, 1], [9, 72, 0.5], [9.5, 74, 1.5], [12, 71, 1], [13, 74, 1], [14, 72, 2],
].map(([t, p, d]) => [t, p, d, 96]);

export default {
  id: 'song',
  name: 'Song',
  about: 'Intro, verse and chorus at 100 bpm, and a track for vocals.',
  title: 'New song',
  hint: 'Song: press Space to play',
  build(k) {
    k.tempo(100);
    k.track(0, 'Drums', 'kit', { db: -3 });
    k.track(1, 'Bass', 'Bass', { db: 0 });
    k.track(2, 'Pad', 'Pad', { db: -2, sends: [0.3, 0] });
    k.track(3, 'Lead', 'Lead', { db: -2, sends: [0.2, 0.15] });
    k.track(4, 'Vocals', null, { db: -4, sends: [0.2, 0] });
    k.track(5, 'Keys', 'Keys', { db: -10, sends: [0.2, 0] });
    k.track(6, 'Guitar', null, { db: -6, sends: [0.15, 0] });
    k.track(7, 'Harmonies', null, { db: -8, sends: [0.3, 0] });
    k.section(1, 'Intro');
    k.section(3, 'Verse');
    k.section(7, 'Chorus');
    k.clip(2, 1, 10, 'Chords', pads(10));
    k.clip(0, 3, 4, 'Verse beat', drums(4));
    k.clip(1, 3, 8, 'Bassline', bass(8));
    k.clip(0, 7, 4, 'Chorus beat', drums(4, true));
    k.clip(3, 7, 4, 'Melody', MELODY);
  },
};
