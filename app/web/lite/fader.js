// A mixer fader's travel: position 0..1 (bottom to top) to decibels and back. The fourth root of
// the gain spreads the useful range over the travel, as hardware faders do: 0 dB sits about
// 84% up, -12 dB near 60%, -48 dB near 20%, and the bottom is silence.

export const FADER_MAX_DB = 6;
const MAX_ROOT = 10 ** (FADER_MAX_DB / 80); // (gain at the top)^(1/4)

export function faderPos(db) {
  if (!(db > -70)) return 0;
  const g = 10 ** (Math.min(db, FADER_MAX_DB) / 20);
  return Math.min(1, g ** 0.25 / MAX_ROOT);
}

export function faderDb(pos) {
  if (pos <= 0.002) return -70;
  const g = (Math.min(1, pos) * MAX_ROOT) ** 4;
  return Math.max(-70, Math.min(FADER_MAX_DB, 20 * Math.log10(g)));
}

// A meter's height for a peak (linear gain): the same law as the fader, so a sound at the
// fader's mark shows at the mark's height.
export const meterPos = (peak) => (peak > 0 ? faderPos(20 * Math.log10(peak)) : 0);
