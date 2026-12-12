// Hardware in freeze and export (M23 referee bug 2): a render that hears the audio interface (an
// External Audio Effect or Instrument, CV In: core/lite.js rendersHardware) can't be made offline,
// since the hardware's sound exists only while the interface plays. The desktop app plays it
// through the interface in real time (ripple_native::export::render_realtime: a second engine in
// step with the live one, so the hardware is heard at its measured latency, delay compensation
// lining it up), taking as long as the song, with a progress bar and Cancel. The browser refuses
// with a message instead (L.HARDWARE_REFUSAL, L.HARDWARE_EXPORT_REFUSAL).

// How a render of something that may hear hardware is made: 'offline' (nothing hears the
// interface), 'realtime' (the desktop app) or 'refuse' (the browser).
export const renderMode = (hardware, native) => (!hardware ? 'offline' : native ? 'realtime' : 'refuse');

// The desktop engine as render.js toTargetNative's link, every render in real time.
export function realtimeLink(engine) {
  return {
    renderKeep: (messages, start, frames, progress, stems = []) => engine.renderKeep(messages, start, frames, progress, stems, { realtime: true }),
    masterPass: (o) => engine.masterPass(o),
    rendered: () => engine.rendered(),
    stem: (i) => engine.stem(i),
  };
}

// The time a real-time render has left, from how far it is (`p`, 0..1) after `elapsed` seconds,
// as the bar's note says it: "1:05 left" (nothing to go on yet: "starting").
export function timeLeft(p, elapsed) {
  if (!(p > 0.001) || !(elapsed > 0)) return 'starting';
  const s = Math.max(0, Math.ceil((elapsed * (1 - Math.min(1, p))) / p));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')} left`;
}

// A small panel while a real-time render plays (Freeze has no dialog of its own): its title, a
// note, a bar and Cancel. Returns { progress(p), close() }; `onCancel` runs once on Cancel or Escape.
export function realtimePanel({ title, onCancel, now = () => performance.now() }) {
  const t0 = now();
  const box = document.createElement('div');
  box.className = 'dialog hw-render';
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-label', title);
  const h = document.createElement('h2');
  h.textContent = title;
  const note = document.createElement('p');
  note.className = 'hint';
  const bar = document.createElement('div');
  bar.className = 'progress';
  const fill = document.createElement('i');
  bar.append(fill);
  const row = document.createElement('div');
  row.className = 'row';
  const cancel = document.createElement('button');
  cancel.className = 'small';
  cancel.textContent = 'Cancel';
  row.append(cancel);
  box.append(h, note, bar, row);
  document.body.append(box);
  let asked = false;
  const stop = () => {
    if (asked) return;
    asked = true;
    cancel.disabled = true;
    note.textContent = 'Cancelling…';
    onCancel?.();
  };
  cancel.onclick = stop;
  box.addEventListener('keydown', (e) => { e.stopPropagation(); if (e.key === 'Escape') stop(); });
  const progress = (p) => {
    fill.style.width = `${Math.round(Math.min(1, Math.max(0, p)) * 100)}%`;
    if (!asked) note.textContent = `Playing through the audio interface · ${timeLeft(p, (now() - t0) / 1000)}`;
  };
  progress(0);
  cancel.focus();
  return { progress, close: () => box.remove(), box };
}
