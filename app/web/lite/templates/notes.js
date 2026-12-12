// Small helpers the templates write their notes with (a leaf module: the templates and
// index.js both import it).

// The Ripple Kit's pads as notes (pad 0 is C1, MIDI 36), by sound.
export const DRUM = { kick: 36, rim: 37, snare: 38, clap: 39, hat: 42, openHat: 46, crash: 49 };

// A chord's notes at `t` for `d` beats: [beat, pitch, length, velocity] each.
export const chord = (t, pitches, d, v = 84) => pitches.map((p) => [t, p, d, v]);

// Notes [[beat, pitch, length, velocity?]] as the song keeps them ({ t, p, d, v }), repeated
// every `every` beats (0: once) up to `len` beats; a note is cut at `len`.
export function fill(list, len, every = 0) {
  const out = [];
  const reps = every > 0 ? Math.ceil(len / every) : 1;
  for (let r = 0; r < reps; r++) {
    for (const [t, p, d, v = 100] of list) {
      const at = t + r * every;
      if (at < len) out.push({ t: at, p, d: Math.min(d, len - at), v });
    }
  }
  return out;
}
