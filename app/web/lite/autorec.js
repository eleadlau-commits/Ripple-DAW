// Recording automation, as Live's Automation Arm: with the arm on (the A button in the bar)
// and the arrangement recording, moving any automatable control writes its envelope: a knob
// or fader with the mouse, a MIDI-mapped controller, or a plug-in's own window. Writing is
// touch-style: it writes while the control is held, then the envelope goes back to the line it
// had. Each pass is thinned (core/lite.js thinPoints) and is one undo step.
//
// Out of recording, moving an automated control overrides its automation, as in Live: the
// envelope stops playing, the lane greys out, and the bar's Re-enable Automation button lights;
// pressing it plays every envelope again.
//
// Sources tell it of every live move: move(lane, key, value) with the value in the parameter's
// own unit (plug-in parameters 0..1), and end(lane, key) when the control is let go. A source
// with no let-go (a controller, a plug-in's audio half) is let go after a pause. Plain logic over
// a song (song.js) and an engine; the page wires it in (app.js).

import * as L from '../../../core/lite.js';

const HOLD_MS = 400; // a move with no let-go (a controller) ends after this pause (before midimap.js settles its step)
const STALE_MS = 4000; // a held gesture nothing ended (a lost pointer) ends after this
const LOOP_BACK_S = 0.05; // the playhead went back this far: the loop came round

// A pass's points so far, thinned for drawing it as it is written: all but the last stretch
// are thinned once, a piece at a time, and kept in `cache` ({ upto, pts }), so each frame's
// preview of a long pass costs what a short one does (the whole pass is thinned again when it is
// written). Returns points to hand to writeAutomation in place of `pts`.
const PIECE = 512;
export function thinnedSoFar(cache, pts, key) {
  while (pts.length - cache.upto > 2 * PIECE) {
    const th = L.thinPoints(pts.slice(cache.upto, cache.upto + PIECE + 1), key);
    cache.pts.push(...(cache.pts.length ? th.slice(1) : th));
    cache.upto += PIECE;
  }
  return cache.pts.length ? [...cache.pts, ...pts.slice(cache.upto + 1)] : pts;
}

export function createAutoRec({ song, engine, writing, now, onChange = () => {} }) {
  const touches = new Map(); // `${lane}|${key}` → { lane, key, base, before, t0, pts, timer, held }
  const overrides = new Set(); // `${lane}|${key}`
  const holding = new Set(); // `${lane}|${key}` held by a gesture that will say when it ends
  let armed = false;

  const id = (lane, key) => `${lane}|${key}`;
  const ownerOf = (lane) => (L.isReturnLane(lane) ? L.returnsOf(song.room)[lane - L.RETURN_LANE] : song.tracks()[lane]);
  const envelopeOf = (lane, key) => ownerOf(lane)?.automation?.[key] || [];

  // The engine stops playing an envelope at once (and the next sync knows to send it again).
  song.autoMuted = (lane, key) => touches.has(id(lane, key)) || overrides.has(id(lane, key));
  function silence(lane, key) {
    const a = L.AUTOMATABLE.find((x) => x.key === key);
    if (a) {
      song.autoPlaced.delete(`${lane}:${a.param}`);
      engine.automation(lane, a.param, []);
      return;
    }
    const p = L.plugOfKey(key);
    if (p && engine.pluginAutomation) {
      song.plugAutoPlaced.delete(`${lane}|${key}`);
      engine.pluginAutomation(lane, p.slot, p.id, []);
    }
  }

  // A live move of a control.
  function move(lane, key, value, { held = false } = {}) {
    if (!Number.isFinite(value) || !ownerOf(lane)) return;
    const k = id(lane, key);
    held ||= holding.has(k);
    if (armed && writing()) {
      const t = now();
      let tc = touches.get(k);
      if (tc && t < tc.last - LOOP_BACK_S) { finish(tc); tc = null; } // the loop came round
      if (!tc) {
        tc = { lane, key, base: envelopeOf(lane, key).map((p) => [...p]), before: L.staticValue(ownerOf(lane), key), t0: t, last: t, pts: [], timer: 0, held };
        touches.set(k, tc);
        if (overrides.delete(k)) onChange();
        silence(lane, key);
      }
      tc.held ||= held;
      tc.last = t;
      const lastPt = tc.pts[tc.pts.length - 1];
      if (lastPt && Math.abs(lastPt[0] - t) < 1e-4) lastPt[1] = value;
      else tc.pts.push([t, value]);
      clearTimeout(tc.timer);
      tc.timer = setTimeout(() => finish(tc), tc.held ? STALE_MS : HOLD_MS);
      onChange();
      return;
    }
    // Not writing: a hand on an automated control overrides its automation.
    if (!overrides.has(k) && envelopeOf(lane, key).length) {
      overrides.add(k);
      silence(lane, key);
      onChange();
    }
  }

  // The control was let go. Returns true if the move was written as automation (the source
  // then leaves the control's own value as it was).
  function end(lane, key) {
    holding.delete(id(lane, key));
    const tc = touches.get(id(lane, key));
    if (!tc) return false;
    finish(tc);
    return true;
  }

  // A gesture that holds the control until end() (a plug-in window's beginEdit).
  function begin(lane, key) {
    holding.add(id(lane, key));
    const tc = touches.get(id(lane, key));
    if (tc) tc.held = true;
  }

  // Merges a pass into the envelope as one undo step.
  function finish(tc) {
    clearTimeout(tc.timer);
    if (touches.get(id(tc.lane, tc.key)) !== tc) return;
    touches.delete(id(tc.lane, tc.key));
    const t1 = Math.max(tc.last, writing() ? now() : tc.last);
    const points = L.writeAutomation(tc.base, tc.pts, tc.key, tc.t0, t1, tc.before);
    const write = (w, r) => L.setAutomation(w, r, tc.lane, tc.key, points);
    // A controller's glide may have an undo step under way (its own value moving): one step.
    if (song.liveStep) { song.liveStep.label = 'Record automation'; song.live('Record automation', write); song.settle(); }
    else song.change('Record automation', write);
    onChange({ wrote: tc });
  }

  // Recording or playback stopped: every pass is written.
  function stopAll() {
    for (const tc of [...touches.values()]) finish(tc);
  }

  // Plays every overridden envelope again (Live's Re-enable Automation).
  function reenable() {
    if (!overrides.size) return false;
    overrides.clear();
    song.sync();
    onChange();
    return true;
  }

  // The envelope a lane shows while it is being written: the pass so far merged in.
  function preview(lane, key) {
    const tc = touches.get(id(lane, key));
    if (!tc || !tc.pts.length) return null;
    tc.thin ||= { upto: 0, pts: [] };
    return L.writeAutomation(tc.base, thinnedSoFar(tc.thin, tc.pts, key), key, tc.t0, Math.max(tc.last, now()), tc.before);
  }

  // A control named by its MIDI-mapping target ('track:<lane>:<key>'), for knobs (knob.js).
  const parts = (target) => {
    const p = L.targetParts(target);
    return p?.kind === 'continuous' && p.lane != null && p.key ? p : null;
  };

  return {
    move,
    end,
    begin,
    stopAll,
    reenable,
    preview,
    overridden: (lane, key) => overrides.has(id(lane, key)),
    touching: (lane, key) => touches.has(id(lane, key)),
    get overrides() { return overrides.size; },
    get armed() { return armed; },
    set armed(v) { armed = !!v; if (!armed) stopAll(); onChange(); },
    // A song opened or changed under it: overrides of envelopes that are gone go.
    tidy() {
      let changed = false;
      for (const k of [...overrides]) {
        const [lane, key] = [Number(k.slice(0, k.indexOf('|'))), k.slice(k.indexOf('|') + 1)];
        if (!envelopeOf(lane, key).length) { overrides.delete(k); changed = true; }
      }
      if (changed) onChange();
    },
    // knob.js's hook: a knob or fader with a data-map target.
    knobHook: {
      move(target, value) { const p = parts(target); if (p) move(p.lane, p.key, value, { held: true }); },
      end(target) { const p = parts(target); return p ? end(p.lane, p.key) : false; },
    },
  };
}
