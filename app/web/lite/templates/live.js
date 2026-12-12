// The Live set template: four scenes of loops on drums, bass, chords and a lead at 124 bpm, in
// Session View, to launch and play over.

import { DRUM as D, chord } from './notes.js';

const fourFloor = [[0, D.kick, 0.25, 118], [1, D.kick, 0.25, 112], [2, D.kick, 0.25, 116], [3, D.kick, 0.25, 112]];
const offHats = [0.5, 1.5, 2.5, 3.5].map((t) => [t, D.openHat, 0.25, 74]);
const claps = [[1, D.clap, 0.25, 100], [3, D.clap, 0.25, 104]];
const hats = Array.from({ length: 16 }, (_, i) => [i * 0.25, D.hat, 0.125, i % 4 === 2 ? 76 : 50]);
// Dm7 to Bbmaj7, two bars each.
const STABS = [0, 1.5, 3, 4.5, 6].flatMap((t) => chord(t, [62, 65, 69, 72], 0.4, 88))
  .concat([8, 9.5, 11, 12.5, 14].flatMap((t) => chord(t, [58, 62, 65, 69], 0.4, 88)));
const PAD = [...chord(0, [62, 65, 69, 72], 8, 66), ...chord(8, [58, 62, 65, 69], 8, 66)];
const BASS = [0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5, 7.5].map((t) => [t, 38, 0.4, 104])
  .concat([8.5, 9.5, 10.5, 11.5, 12.5, 13.5, 14.5, 15.5].map((t) => [t, 34, 0.4, 104]));
const LEAD = [[0, 74, 0.5], [0.75, 77, 0.5], [1.5, 81, 1], [3, 79, 0.5], [3.5, 77, 0.5], [4, 74, 2], [8, 74, 0.5], [8.75, 77, 0.5], [9.5, 82, 1], [11, 81, 0.5], [11.5, 79, 0.5], [12, 77, 2]]
  .map(([t, p, d]) => [t, p, d, 92]);

export default {
  id: 'live',
  name: 'Live set',
  about: 'Four scenes of loops at 124 bpm, ready to launch in Session View.',
  title: 'New live set',
  session: true,
  // Its clips are all in the Session: the first Space launches the first scene (app.js).
  hint: 'Live set: Space launches the first scene',
  build(k) {
    k.tempo(124);
    k.track(0, 'Drums', 'kit', { db: -4 });
    k.track(1, 'Bass', 'Bass', { db: 0 });
    k.track(2, 'Chords', 'Pluck', { db: -4, sends: [0.2, 0.2] });
    k.track(3, 'Lead', 'Lead', { db: 0, sends: [0.25, 0.2] });
    k.track(4, 'Pad', 'Pad', { db: -10, sends: [0.3, 0] });
    k.track(5, 'Keys', 'Keys', { db: -10, sends: [0.2, 0.1] });
    k.track(6, 'Vocals', null, { db: -4, sends: [0.2, 0.1] });
    k.track(7, 'Samples', null, { db: -6 });
    const [intro, groove, brk, drop] = k.scenes(['Intro', 'Groove', 'Break', 'Drop']);
    k.slot(0, intro, 1, 'Hats', hats);
    k.slot(2, intro, 4, 'Pad', PAD);
    k.slot(0, groove, 1, 'Four on the floor', [...fourFloor, ...offHats, ...claps]);
    k.slot(1, groove, 4, 'Bassline', BASS);
    k.slot(2, groove, 4, 'Stabs', STABS);
    k.slot(2, brk, 4, 'Pad', PAD);
    k.slot(3, brk, 4, 'Lead', LEAD);
    k.slot(0, drop, 1, 'Full beat', [...fourFloor, ...offHats, ...claps, ...hats]);
    k.slot(1, drop, 4, 'Bassline', BASS);
    k.slot(2, drop, 4, 'Stabs', STABS);
    k.slot(3, drop, 4, 'Lead', LEAD);
  },
};
