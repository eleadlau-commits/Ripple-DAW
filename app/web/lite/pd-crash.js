// An isolated patch that crashed (desktop, "Isolate patches"): its card says so and offers
// Restart, which starts the patch again in a fresh process (every device playing it). Until
// then the device is bypassed: an effect's sound passes through, a patch instrument is silent.

// The crash card for the patch numbered `hash` (16 hex digits), or null while it plays.
export function crashCard(kit, hash, name) {
  const { h, song } = kit;
  if (!hash || !song?.pdCrashed?.has(hash)) return null;
  const card = h('div', 'pd-crash');
  card.append(h('span', null, `${name} crashed. It is bypassed; the song plays on.`));
  const re = h('button', 'dev-btn pd-restart', 'Restart');
  re.title = `Start ${name} again in a fresh process`;
  re.onclick = (e) => { e.stopPropagation(); song.restartPatch(hash); };
  card.append(re);
  return card;
}
