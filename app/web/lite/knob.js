// Number boxes you drag, like Ableton's: volume, pan and every effect setting.

export const dbText = (db) => (db <= -70 ? '-inf dB' : `${db > 0 ? '+' : ''}${db.toFixed(1)} dB`);
export const panText = (p) => (Math.abs(p) < 0.5 ? 'C' : `${p < 0 ? 'L' : 'R'}${Math.round(Math.abs(p))}`);

// Told of every live move of a knob or fader that names a control (its data-map target, as MIDI
// mapping names it): automation recording and overriding (autorec.js). move(target, value) with
// the value in the parameter's unit; end(target) → true when the move was written as
// automation (the knob then doesn't commit its own value).
let hook = null;
export function setKnobHook(h) { hook = h; }
export const knobHook = () => hook;

// A value you drag: up/down (or left/right) changes it live through set(), release commits one
// undo step, Shift drags finer, double-click resets. Like Ableton's number boxes. With `log`,
// `step` is octaves per pixel (for frequencies and times). `toParam` turns the shown value into
// the parameter's own (dB to gain, say) for automation.
export function knob(el, { get, set, commit, min, max, step, reset, show, horizontal = false, log = false, toParam = (v) => v }) {
  const clampV = (v) => Math.max(min, Math.min(max, v));
  el.textContent = show(clampV(get()));
  el.onpointerdown = (e) => {
    e.stopPropagation();
    el.setPointerCapture(e.pointerId);
    const start = clampV(get());
    const x0 = e.clientX, y0 = e.clientY;
    let value = start;
    let moved = false;
    const target = el.dataset.map;
    el.onpointermove = (m) => {
      const px = horizontal ? m.clientX - x0 : y0 - m.clientY;
      const d = px * step * (m.shiftKey ? 0.1 : 1);
      value = clampV(log ? start * 2 ** d : start + d);
      el.textContent = show(value);
      set(value);
      moved = true;
      if (target) hook?.move(target, toParam(value));
    };
    el.onpointerup = () => {
      el.onpointermove = el.onpointerup = null;
      if (moved && target && hook?.end(target)) return;
      if (value !== start || moved) commit(value);
    };
  };
  el.ondblclick = (e) => {
    e.stopPropagation();
    const target = el.dataset.map;
    if (target && hook) { hook.move(target, toParam(reset)); if (hook.end(target)) return; }
    commit(reset);
  };
}
