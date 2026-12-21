// The timeline, drawn on the GPU: every rectangle (lanes, grid, clips, waveforms, playhead) is one
// instance of one quad, drawn in a single WebGL2 call per frame; waveforms are read from a texture
// of peak levels in the fragment shader. Text (bar numbers, clip names) goes on a 2D canvas laid
// over it, which is cheap at the counts a song has.

import { RULER_H, TRACK_H, TAKE_H, LOOP_H, SECTION_Y, BARS_H, TEMPO_H, WARP_H, gridLines, tempoRange, tempoY } from './view.js';
import { pointY } from './automation.js';
import * as L from '../../../core/lite.js';

const VERT = `#version 300 es
layout(location = 0) in vec2 corner;
layout(location = 1) in vec4 rect;
layout(location = 2) in vec4 color;
layout(location = 3) in vec4 wave;
uniform vec2 view;
out vec2 uv;
out vec4 tint;
flat out vec4 w;
void main() {
  vec2 p = mix(rect.xy, rect.zw, corner);
  uv = corner;
  tint = color;
  w = wave;
  gl_Position = vec4(p.x / view.x * 2.0 - 1.0, 1.0 - p.y / view.y * 2.0, 0.0, 1.0);
}`;

const FRAG = `#version 300 es
precision highp float;
in vec2 uv;
in vec4 tint;
flat in vec4 w; // peak row (-1: plain), from, to (0..1 of the take), peak count
uniform highp sampler2D peaks;
out vec4 outColor;
void main() {
  if (w.x < 0.0) { outColor = tint; return; }
  float u = mix(w.y, w.z, uv.x);
  int i = int(clamp(floor(u * w.w), 0.0, w.w - 1.0));
  float p = texelFetch(peaks, ivec2(i, int(w.x)), 0).r;
  float d = abs(uv.y - 0.5) * 2.0;
  vec3 body = tint.rgb * 0.28;
  vec3 line = mix(tint.rgb, vec3(1.0), 0.15);
  outColor = vec4(d < max(p * 0.9, 0.012) ? line : body, tint.a);
}`;

const FLOATS = 12; // per instance: rect 4, colour 4, wave 4
const PEAK_W = 4096;

function rgb(hex, a = 1) {
  const n = parseInt(hex.slice(1), 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255, a];
}

const C = {
  lane: rgb('#101218'), laneAlt: rgb('#0d0f14'), laneGroup: rgb('#141822'), laneSel: rgb('#161a22'), sep: rgb('#1d212b'),
  beat: rgb('#ffffff', 0.04), bar: rgb('#ffffff', 0.1), ruler: rgb('#0b0c10'), rulerLine: rgb('#262a33'),
  playhead: rgb('#46d1e0'), select: rgb('#ffffff', 0.9), loopBg: rgb('#46d1e0', 0.06),
  rec: rgb('#ff4d5e', 0.28), recHead: rgb('#ff4d5e', 0.9), armed: rgb('#ff4d5e', 0.05),
  loop: rgb('#46d1e0', 0.55), loopOff: rgb('#8a90a0', 0.35), loopLane: rgb('#46d1e0', 0.035),
  section: rgb('#ffffff', 0.05), sectionAlt: rgb('#ffffff', 0.025), sectionMark: rgb('#f5e663', 0.9),
  takeLane: rgb('#0a0b0f'), takeLaneAlt: rgb('#0c0d12'), takeSel: rgb('#ffffff', 0.16), takeSelLine: rgb('#ffffff', 0.85),
  tempoBg: rgb('#0e1016'), warp: rgb('#f5c542', 0.95), warpLine: rgb('#f5c542', 0.55), warpHot: rgb('#ffffff', 0.95), hit: rgb('#ffffff', 0.45),
  fade: rgb('#000000', 0.35), autoShade: rgb('#000000', 0.4), handle: rgb('#ffffff', 0.95), box: rgb('#46d1e0', 0.12), boxLine: rgb('#46d1e0', 0.8),
  range: rgb('#ffffff', 0.09), rangeRuler: rgb('#ffffff', 0.28), xfade: rgb('#ffcf5a', 0.85), xfadeBg: rgb('#000000', 0.3),
};

export class Timeline {
  constructor(canvas, overlay) {
    this.canvas = canvas;
    this.overlay = overlay;
    this.text = overlay.getContext('2d');
    const gl = canvas.getContext('webgl2', { antialias: false, alpha: false, powerPreference: 'high-performance' });
    if (!gl) throw new Error('This browser has no WebGL2: Ripple Workspace needs a GPU with DirectX 12 support.');
    this.gl = gl;
    this.program = this.link(VERT, FRAG);
    this.uView = gl.getUniformLocation(this.program, 'view');
    this.uPeaks = gl.getUniformLocation(this.program, 'peaks');

    this.vao = gl.createVertexArray();
    gl.bindVertexArray(this.vao);
    const quad = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, quad);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    this.instances = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    for (let a = 1; a <= 3; a++) {
      gl.enableVertexAttribArray(a);
      gl.vertexAttribPointer(a, 4, gl.FLOAT, false, FLOATS * 4, (a - 1) * 16);
      gl.vertexAttribDivisor(a, 1);
    }
    this.data = new Float32Array(FLOATS * 1024);
    this.count = 0;

    this.peakTex = gl.createTexture();
    this.rows = new Map(); // media id → { row, count }
    this.rowData = [];
    this.uploadPeaks();
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    this.dpr = 1;
  }

  link(vs, fs) {
    const gl = this.gl;
    const shader = (type, src) => {
      const s = gl.createShader(type);
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
      return s;
    };
    const p = gl.createProgram();
    gl.attachShader(p, shader(gl.VERTEX_SHADER, vs));
    gl.attachShader(p, shader(gl.FRAGMENT_SHADER, fs));
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
    return p;
  }

  // Gives a take's waveform a row in the peak texture.
  setPeaks(media, peaks) {
    this.dirty = true; // draw again even if nothing else changed
    if (this.rows.has(media)) return;
    const row = this.rowData.length;
    const data = peaks.subarray(0, PEAK_W);
    this.rowData.push(data);
    this.rows.set(media, { row, count: data.length });
    this.uploadPeaks();
  }

  uploadPeaks() {
    const gl = this.gl;
    const h = Math.max(1, 2 ** Math.ceil(Math.log2(Math.max(1, this.rowData.length))));
    const all = new Float32Array(PEAK_W * h);
    this.rowData.forEach((d, r) => all.set(d, r * PEAK_W));
    gl.bindTexture(gl.TEXTURE_2D, this.peakTex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.R32F, PEAK_W, h, 0, gl.RED, gl.FLOAT, all);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  }

  resize(width, height) {
    this.dpr = window.devicePixelRatio || 1;
    for (const c of [this.canvas, this.overlay]) {
      c.width = Math.round(width * this.dpr);
      c.height = Math.round(height * this.dpr);
      c.style.width = `${width}px`;
      c.style.height = `${height}px`;
    }
  }

  rect(x0, y0, x1, y1, color, wave) {
    if (this.count * FLOATS >= this.data.length) {
      const bigger = new Float32Array(this.data.length * 2);
      bigger.set(this.data);
      this.data = bigger;
    }
    const o = this.count++ * FLOATS;
    const d = this.data;
    d[o] = x0; d[o + 1] = y0; d[o + 2] = x1; d[o + 3] = y1;
    d[o + 4] = color[0]; d[o + 5] = color[1]; d[o + 6] = color[2]; d[o + 7] = color[3];
    if (wave) { d[o + 8] = wave[0]; d[o + 9] = wave[1]; d[o + 10] = wave[2]; d[o + 11] = wave[3]; }
    else { d[o + 8] = -1; d[o + 9] = 0; d[o + 10] = 0; d[o + 11] = 0; }
  }

  clipRects(c, x0, y0, x1, color, alpha, v) {
    const head = 16;
    const top = y0 + 2, bottom = y0 + TRACK_H - 3;
    const col = rgb(color, alpha);
    this.rect(x0, top, x1, top + head, col);
    const r = this.rows.get(c.media);
    if (r && c.map && c.map.length > 2 && c.raw > 0) {
      // A warped clip's waveform, piece by piece through its time map.
      const a = c.offset, b = c.offset + c.len;
      for (let i = 0; i + 1 < c.map.length; i++) {
        const [o0, s0] = c.map[i], [o1, s1] = c.map[i + 1];
        const lo = Math.max(a, o0), hi = Math.min(b, o1);
        if (hi <= lo) continue;
        const xa = v.x(c.at + lo - a), xb = v.x(c.at + hi - a);
        if (xb < 0 || xa > v.width) continue;
        const u = (o) => (s0 + ((o - o0) * (s1 - s0)) / (o1 - o0)) / c.raw;
        this.rect(xa, top + head, Math.max(xa + 0.5, xb), bottom, col, [r.row, u(lo), u(hi), r.count]);
      }
      return;
    }
    const wave = r && c.length > 0 ? [r.row, c.offset / c.length, (c.offset + c.len) / c.length, r.count] : null;
    this.rect(x0, top + head, x1, bottom, wave ? col : rgb(color, alpha * (c.midi ? 0.55 : 0.3)), wave);
  }

  // A warped clip's warp markers (handles in the strip at the top of its waveform, a line
  // down it) and, zoomed in, its transients (ticks in that strip).
  drawWarp(s, c, x0, x1, y) {
    const v = s.view, w = s.warp;
    const top = y + 18, bottom = y + TRACK_H - 3;
    const xOf = (src) => v.x(c.at + L.clipOffset(c, src) - c.offset);
    const inside = (x) => x >= x0 - 0.5 && x <= x1 + 0.5;
    const hits = w.hits(c);
    if (hits && v.pps >= w.hitPps) {
      for (const h of hits) {
        const x = xOf(h);
        if (inside(x) && x >= 0 && x <= v.width) this.rect(x, top, x + 1, top + 6, C.hit);
      }
    }
    if (!c.warp.on) return;
    (c.warp.markers || []).forEach((m, i) => {
      const x = Math.round(xOf(m.s));
      if (!inside(x) || x < -6 || x > v.width + 6) return;
      const sel = w.sel && w.sel.clip === c.id && w.sel.i === i;
      const hot = w.hot && w.hot.clip === c.id && w.hot.i === i;
      this.rect(x, top, x + 1, bottom, sel ? C.warpHot : C.warpLine);
      const k = sel || hot ? 5 : 4;
      this.rect(x - k, top, x + k, top + WARP_H - 2, sel ? C.warpHot : C.warp);
    });
  }

  // The tempo lane's band (its curve and labels are drawn on the text layer).
  drawTempoBand(s, bars) {
    const v = s.view, W = v.width;
    this.rect(0, RULER_H, W, RULER_H + TEMPO_H, C.tempoBg);
    for (const g of bars) { const x = Math.round(v.x(g.t)); this.rect(x, RULER_H, x + 1, RULER_H + TEMPO_H, C.bar); }
    this.rect(0, RULER_H + TEMPO_H - 1, W, RULER_H + TEMPO_H, C.rulerLine);
  }

  // The tempo curve through its points (steps, and ramps as slopes), the bpm at each change and
  // the time signatures where they change.
  drawTempo(s) {
    const g = this.text, v = s.view, tl = s.tempoLane;
    const pts = tl.points;
    const r = tempoRange(pts);
    const Y = (bpm) => tempoY(bpm, r);
    const map = L.tempoMap(s.tempo);
    g.save();
    g.beginPath();
    g.rect(0, RULER_H, v.width, TEMPO_H);
    g.clip();
    g.lineWidth = 1.5;
    g.strokeStyle = '#46d1e0';
    g.beginPath();
    g.moveTo(0, Y(L.bpmAt(map, v.time(0))));
    pts.forEach((p, i) => {
      const x = v.x(p.t);
      if (i > 0 && !pts[i - 1].ramp) g.lineTo(x, Y(pts[i - 1].bpm));
      g.lineTo(x, Y(p.bpm));
      if (p.ramp && pts[i + 1]) {
        // A ramp is straight in beats: follow it in small steps on the time scale.
        const n = Math.min(64, Math.max(2, Math.ceil(Math.abs(v.x(pts[i + 1].t) - x) / 6)));
        for (let k = 1; k <= n; k++) { const b = p.b + ((pts[i + 1].b - p.b) * k) / n; const t = L.timeAt(map, b); g.lineTo(v.x(t), Y(L.bpmAt(map, t - 1e-9))); }
      }
    });
    const last = pts[pts.length - 1];
    g.lineTo(v.width, Y(last.bpm));
    g.stroke();
    g.font = '600 10px system-ui, sans-serif';
    g.textBaseline = 'alphabetic';
    pts.forEach((p, i) => {
      const x = v.x(p.t);
      if (x < -40 || x > v.width + 6) return;
      const sel = tl.sel === i, hot = tl.hot === i;
      g.fillStyle = sel ? '#ffffff' : '#46d1e0';
      g.beginPath();
      g.arc(x, Y(p.bpm), sel || hot ? 4.5 : 3.5, 0, Math.PI * 2);
      g.fill();
      g.fillStyle = sel ? '#ffffff' : '#9fb4c0';
      g.fillText(`${Math.round(p.bpm * 100) / 100}${p.ramp ? ' ↗' : ''}`, x + 6, Y(p.bpm) - 5);
    });
    // Time signatures: the song's at the left, then each change at its bar.
    g.fillStyle = '#f5e663';
    g.textBaseline = 'top';
    for (const m of map.sigs) {
      const x = m.bar === 0 ? Math.max(4, v.x(L.timeAt(map, 0)) + 4) : v.x(L.timeAt(map, m.b)) + 4;
      if (x > v.width) continue;
      g.fillText(`${m.num}/${m.unit}`, x, RULER_H + TEMPO_H - 14);
    }
    g.restore();
  }

  // Draws one frame. scene: { view, tracks, clips (as they should look now, drags applied),
  // selected (Set of ids), moving (Set of ids being dragged), selectedLane, playhead, tempo,
  // gridPx, audible(lane), armed (Set of lanes), recording ({ from } seconds, while recording),
  // loop ({ start, end, on }), box ({ x0, y0, x1, y1 } while dragging a selection box) }
  draw(s) {
    const { view: v, tracks, clips, tempo } = s;
    const W = v.width, H = v.height;
    this.count = 0;

    // Lanes
    for (const t of tracks) {
      const y = v.y(t.lane);
      if (y > H || y + TRACK_H < RULER_H || v.hidden(t.lane)) continue;
      this.rect(0, y, W, y + TRACK_H, t.lane === s.selectedLane ? C.laneSel : t.group ? C.laneGroup : t.lane % 2 ? C.laneAlt : C.lane);
      if (s.armed?.has(t.lane)) this.rect(0, y, W, y + TRACK_H, C.armed);
      this.rect(0, y + TRACK_H - 1, W, y + TRACK_H, C.sep);
      for (let k = 0, n = v.takesOf(t.lane); k < n; k++) {
        const ty = y + TRACK_H + k * TAKE_H;
        this.rect(0, ty, W, ty + TAKE_H, k % 2 ? C.takeLaneAlt : C.takeLane);
        this.rect(0, ty + TAKE_H - 1, W, ty + TAKE_H, C.sep);
      }
    }

    // Grid: the tempo map's beats and bars (time signatures included).
    const lines = gridLines(tempo, v.time(0), v.time(W), v.pps, s.gridPx || 14);
    const bars = [];
    for (const g of lines) {
      const x = Math.round(v.x(g.t));
      this.rect(x, RULER_H, x + 1, H, g.bar ? C.bar : C.beat);
      if (g.bar) bars.push(g);
    }

    // The loop's span, faintly, behind the clips
    const lp = s.loop;
    if (lp && lp.end > lp.start && lp.on) this.rect(v.x(lp.start), RULER_H, v.x(lp.end), H, C.loopLane);

    // Take lanes: every take of each loop recording, the parts the comp plays lit.
    for (const tl of s.takes || []) this.drawTakes(s, tl);

    // Clips (the ones being dragged on top)
    for (const c of clips) if (!s.moving?.has(c.id) && !v.hidden(c.lane)) this.drawClip(s, c, 1);
    for (const c of clips) if (s.moving?.has(c.id)) this.drawClip(s, c, 0.75);

    // Crossfades: an X over the edit, both clips' equal-power fades.
    for (const x of s.crossfades || []) this.drawCrossfade(s, x);

    // The time selection, over the tracks it covers (and in the ruler).
    if (s.range) {
      const x0 = v.x(s.range.start), x1 = v.x(s.range.end);
      for (const lane of s.range.lanes || []) {
        const y = v.y(lane);
        if (y > H || y + TRACK_H < RULER_H || v.hidden(lane)) continue;
        this.rect(x0, Math.max(RULER_H, y), x1, y + TRACK_H - 1, C.range);
      }
    }

    // Automation mode: the clips step back so the envelopes read.
    if (s.auto) {
      for (const t of tracks) {
        const y = v.y(t.lane);
        if (y > H || y + TRACK_H < RULER_H || v.hidden(t.lane)) continue;
        this.rect(0, y + 18, W, y + TRACK_H - 1, C.autoShade);
      }
    }

    // The take being recorded, growing behind the playhead on each armed track
    if (s.recording && s.playhead > s.recording.from) {
      const x0 = v.x(s.recording.from), x1 = v.x(s.playhead);
      for (const lane of s.armed || []) {
        const y = v.y(lane);
        if (y > H || y + TRACK_H < RULER_H || v.hidden(lane)) continue;
        this.rect(x0, y + 2, x1, y + 18, C.recHead);
        this.rect(x0, y + 18, x1, y + TRACK_H - 3, C.rec);
      }
    }

    // A selection box
    if (s.box) {
      const b = s.box, x0 = Math.min(b.x0, b.x1), x1 = Math.max(b.x0, b.x1), y0 = Math.min(b.y0, b.y1), y1 = Math.max(b.y0, b.y1);
      this.rect(x0, y0, x1, y1, C.box);
      this.rect(x0, y0, x1, y0 + 1, C.boxLine); this.rect(x0, y1 - 1, x1, y1, C.boxLine);
      this.rect(x0, y0, x0 + 1, y1, C.boxLine); this.rect(x1 - 1, y0, x1, y1, C.boxLine);
    }

    // Ruler (the loop brace sits in its top strip) and playhead
    this.rect(0, 0, W, RULER_H, C.ruler);
    this.rect(0, RULER_H - 1, W, RULER_H, C.rulerLine);
    // Off and unused (no punch locator on), the brace is gone: the strip is the ruler's.
    if (lp && lp.end > lp.start && (lp.on || lp.punchIn || lp.punchOut)) this.rect(v.x(lp.start), 2, v.x(lp.end), LOOP_H - 2, lp.on ? C.loop : C.loopOff);
    for (const g of bars) { const x = Math.round(v.x(g.t)); this.rect(x, BARS_H - 10, x + 1, BARS_H, C.rulerLine); }
    if (s.range) this.rect(v.x(s.range.start), LOOP_H, v.x(s.range.end), BARS_H, C.rangeRuler);
    if (s.tempoLane) this.drawTempoBand(s, bars);
    // Sections (Flowstate's markers): a band each, from its mark to the next.
    this.rect(0, SECTION_Y, W, SECTION_Y + 1, C.rulerLine);
    const secs = s.sections || [];
    secs.forEach((m, i) => {
      const x0 = v.x(m.t), x1 = i + 1 < secs.length ? v.x(secs[i + 1].t) : W;
      if (x1 < 0 || x0 > W) return;
      this.rect(x0, SECTION_Y + 1, x1, RULER_H - 1, i % 2 ? C.sectionAlt : C.section);
      this.rect(x0, SECTION_Y + 1, x0 + 2, RULER_H - 1, C.sectionMark);
    });
    // The playhead itself is a layer of its own (#playhead), so playback doesn't redraw this.

    this.flush(W, H);
    this.drawText(s, bars);
  }

  drawClip(s, c, alpha) {
    const v = s.view;
    const x0 = v.x(c.at), x1 = v.x(c.at + c.len), y = v.y(c.lane);
    if (x1 < 0 || x0 > v.width || y > v.height || y + TRACK_H < RULER_H) return;
    const track = s.tracks[c.lane];
    const on = s.audible(c.lane);
    this.clipRects(c, x0, y, Math.max(x0 + 2, x1), track?.color || '#46d1e0', alpha * (on ? 1 : 0.35), v);
    const top = y + 18, bottom = y + TRACK_H - 3;
    // Fades: the part the fade quiets is shaded, a stepped wedge (cheap, and reads as a ramp).
    const wedge = (xa, xb, rising) => {
      const steps = Math.min(24, Math.max(1, Math.floor(Math.abs(xb - xa) / 3)));
      for (let i = 0; i < steps; i++) {
        const f = (i + 0.5) / steps;
        const h = (bottom - top) * (rising ? 1 - f : f);
        this.rect(xa + (xb - xa) * i / steps, top, xa + (xb - xa) * (i + 1) / steps, top + h, C.fade);
      }
    };
    if (c.midi) this.drawNotes(c, x0, x1, top, bottom, alpha * (on ? 1 : 0.35));
    else if (s.warp && c.map && (c.warp?.on || s.selected?.has(c.id))) this.drawWarp(s, c, x0, x1, y);
    if (c.fadeIn > 0) wedge(x0, v.x(c.at + c.fadeIn), true);
    if (c.fadeOut > 0) wedge(v.x(c.at + c.len - c.fadeOut), x1, false);
    if (s.selected?.has(c.id)) {
      const t = y + 2, b = bottom, k = 2, col = C.select;
      this.rect(x0, t, x1, t + k, col); this.rect(x0, b - k, x1, b, col);
      this.rect(x0, t, x0 + k, b, col); this.rect(x1 - k, t, x1, b, col);
      // Fade handles at the top corners (or where the fades end).
      if (x1 - x0 > 32) {
        const hi = Math.max(x0 + 4, v.x(c.at + c.fadeIn)), ho = Math.min(x1 - 4, v.x(c.at + c.len - c.fadeOut));
        this.rect(hi - 4, t, hi + 4, t + 8, C.handle);
        this.rect(ho - 4, t, ho + 4, t + 8, C.handle);
      }
    }
  }

  // A crossfade { lane, from, to }: shaded, with the two clips' fades crossing over it.
  drawCrossfade(s, x) {
    const v = s.view;
    const y = v.y(x.lane);
    if (y > v.height || y + TRACK_H < RULER_H || v.hidden(x.lane)) return;
    const x0 = v.x(x.from), x1 = v.x(x.to), top = y + 18, bottom = y + TRACK_H - 3;
    if (x1 < 0 || x0 > v.width) return;
    this.rect(x0, top, Math.max(x0 + 1, x1), bottom, C.xfadeBg);
    const steps = Math.min(32, Math.max(2, Math.floor((x1 - x0) / 2)));
    for (let i = 0; i < steps; i++) {
      const f = (i + 0.5) / steps;
      const xa = x0 + ((x1 - x0) * i) / steps, xb = x0 + ((x1 - x0) * (i + 1)) / steps;
      const up = Math.sin((f * Math.PI) / 2), down = Math.sin(((1 - f) * Math.PI) / 2);
      for (const g of [up, down]) {
        const yy = bottom - (bottom - top) * g;
        this.rect(xa, yy - 1, xb, yy + 1, C.xfade);
      }
    }
    // Its handle, at the top, where the crossfade ends.
    this.rect(x1 - 4, y + 2, x1 + 4, y + 10, C.handle);
  }

  // One track's take lanes. tl: { lane, groups: takeGroupsOf for the lane }; s.takeSel: the
  // range selected on a take lane, { lane, group, take, from, to }.
  drawTakes(s, tl) {
    const v = s.view, W = v.width, H = v.height;
    const y0 = v.y(tl.lane) + TRACK_H, n = v.takesOf(tl.lane);
    if (y0 > H || y0 + n * TAKE_H < RULER_H) return;
    const color = s.tracks[tl.lane]?.color || '#46d1e0';
    const on = s.audible(tl.lane);
    for (const g of tl.groups) {
      const x0 = v.x(g.origin), x1 = v.x(g.origin + g.length);
      if (x1 < 0 || x0 > W) continue;
      g.takes.forEach((take, k) => {
        if (k >= n) return;
        const top = y0 + k * TAKE_H + 2, bottom = y0 + (k + 1) * TAKE_H - 2;
        const r = this.rows.get(take.media);
        const part = (a, b) => (r ? [r.row, (a - g.origin) / g.length, (b - g.origin) / g.length, r.count] : null);
        // The whole take, dim; then what the comp plays from it, bright.
        this.rect(x0, top, x1, bottom, rgb(color, (on ? 0.32 : 0.15)), part(g.origin, g.origin + g.length));
        for (const c of g.ranges) {
          if (c.take !== take.id) continue;
          this.rect(v.x(c.from), top, v.x(c.to), bottom, rgb(color, on ? 1 : 0.4), part(c.from, c.to));
        }
      });
    }
    const sel = s.takeSel;
    if (sel && sel.lane === tl.lane && sel.take < n && sel.to > sel.from) {
      const top = y0 + sel.take * TAKE_H + 1, bottom = y0 + (sel.take + 1) * TAKE_H - 1;
      const xa = v.x(sel.from), xb = Math.max(xa + 1, v.x(sel.to));
      this.rect(xa, top, xb, bottom, C.takeSel);
      this.rect(xa, top, xb, top + 1, C.takeSelLine); this.rect(xa, bottom - 1, xb, bottom, C.takeSelLine);
      this.rect(xa, top, xa + 1, bottom, C.takeSelLine); this.rect(xb - 1, top, xb, bottom, C.takeSelLine);
    }
  }

  // A MIDI clip's notes as small bars, its own pitch range filling the body.
  drawNotes(c, x0, x1, top, bottom, alpha) {
    if (!c.notes.length) return;
    let lo = 127, hi = 0;
    for (const n of c.notes) { lo = Math.min(lo, n.p); hi = Math.max(hi, n.p); }
    const pad = Math.max(0, 12 - (hi - lo)) / 2;
    lo -= pad; hi += pad;
    const rows = hi - lo + 1;
    const h = (bottom - top - 4) / rows;
    const col = [0.02, 0.03, 0.05, 0.8 * alpha];
    const px = (x1 - x0) / c.len;
    for (const n of c.notes) {
      const xa = x0 + n.t * px, xb = Math.max(xa + 2, x0 + (n.t + n.d) * px - 1);
      if (xb < 0) continue;
      const y = bottom - 2 - (n.p - lo + 1) * h;
      this.rect(xa, y, Math.min(xb, x1), y + Math.max(2, h - 1), col);
    }
  }

  flush(W, H) {
    const gl = this.gl;
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(0.043, 0.047, 0.063, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.useProgram(this.program);
    gl.uniform2f(this.uView, W, H);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.peakTex);
    gl.uniform1i(this.uPeaks, 0);
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.instances);
    gl.bufferData(gl.ARRAY_BUFFER, this.data.subarray(0, this.count * FLOATS), gl.STREAM_DRAW);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, this.count);
  }

  // Each track's envelope for the parameter its lane shows: a line through its points, or a
  // dashed line at the set value when it has none. scene.auto: { key(lane), points(track), hot,
  // focus: the lane the keys edit, { lane, at, sel } }.
  drawAutomation(s) {
    const g = this.text, v = s.view, a = s.auto;
    g.font = '600 10px system-ui, sans-serif';
    for (const t of s.tracks) {
      const y = v.y(t.lane);
      if (y + TRACK_H < RULER_H || y > v.height || v.hidden(t.lane)) continue;
      const key = a.key(t.lane), pts = a.points(t);
      const Y = (val) => pointY(v, t.lane, key, val);
      g.save();
      g.beginPath();
      g.rect(0, Math.max(v.tracksTop, y), v.width, Math.max(0, Math.min(TRACK_H, y + TRACK_H - v.tracksTop)));
      g.clip();
      g.lineWidth = 1.5;
      // Overridden by hand: grey, as Live shows it, until Re-enable Automation.
      const colour = a.overridden?.(t.lane) ? '#6b707c' : '#ff5c6c';
      g.strokeStyle = colour;
      g.beginPath();
      if (!pts.length) {
        g.setLineDash([4, 4]);
        g.globalAlpha = 0.55;
        const yy = Y(L.staticValue(t, key));
        g.moveTo(0, yy);
        g.lineTo(v.width, yy);
        g.stroke();
      } else {
        g.moveTo(0, Y(pts[0][1]));
        pts.forEach(([pt, pv, c], i) => {
          const x = v.x(pt);
          g.lineTo(x, Y(pv));
          // A curved segment: drawn every few pixels along its shape (L.curveShape).
          const nx = pts[i + 1];
          if (!c || !nx) return;
          const x1 = v.x(nx[0]);
          if (x1 < 0 || x > v.width) return;
          const steps = Math.min(200, Math.max(2, Math.ceil((x1 - x) / 3)));
          for (let k = 1; k < steps; k++) {
            const u = k / steps;
            g.lineTo(x + (x1 - x) * u, Y(pv + (nx[1] - pv) * L.curveShape(u, c)));
          }
        });
        g.lineTo(v.width, Y(pts[pts.length - 1][1]));
        g.stroke();
        g.fillStyle = colour;
        pts.forEach(([pt, pv], i) => {
          const x = v.x(pt);
          if (x < -6 || x > v.width + 6) return;
          const hot = a.hot && a.hot.lane === t.lane && a.hot.point === i;
          g.beginPath();
          g.arc(x, Y(pv), hot ? 4.5 : 3, 0, Math.PI * 2);
          g.fill();
          // The breakpoint selected from the keyboard (autokeys.js): ringed.
          if (a.focus?.lane === t.lane && a.focus.sel === i) {
            g.save();
            g.strokeStyle = '#ffffff';
            g.lineWidth = 2;
            g.beginPath();
            g.arc(x, Y(pv), 6.5, 0, Math.PI * 2);
            g.stroke();
            g.restore();
          }
        });
      }
      // The focused lane's insert marker (autokeys.js): a line across the lane.
      if (a.focus?.lane === t.lane) {
        const x = Math.round(v.x(a.focus.at)) + 0.5;
        g.save();
        g.strokeStyle = '#ffffff';
        g.globalAlpha = 0.85;
        g.lineWidth = 1;
        g.setLineDash([3, 2]);
        g.beginPath();
        g.moveTo(x, y + 2);
        g.lineTo(x, y + TRACK_H - 2);
        g.stroke();
        g.restore();
      }
      g.restore();
      g.fillStyle = 'rgba(255,140,150,0.8)';
      g.fillText(L.autoName(t, key), 6, y + TRACK_H - 10);
    }
  }

  drawText(s, bars) {
    const g = this.text, v = s.view, d = this.dpr;
    g.setTransform(d, 0, 0, d, 0, 0);
    g.clearRect(0, 0, v.width, v.height);
    g.font = '600 11px system-ui, sans-serif';
    g.textBaseline = 'middle';
    // Bar numbers, thinned out so they never crowd.
    let lastX = -1e9;
    g.fillStyle = '#8a90a0';
    for (const b of bars) {
      const x = v.x(b.t);
      if (x - lastX < 36) continue;
      g.fillText(String(b.n), x + 4, 22);
      lastX = x;
    }
    // Section names in their bands.
    const secs = s.sections || [];
    g.font = '600 10px system-ui, sans-serif';
    secs.forEach((m, i) => {
      const x0 = v.x(m.t), x1 = i + 1 < secs.length ? v.x(secs[i + 1].t) : v.width;
      if (x1 < 0 || x0 > v.width || x1 - x0 < 16) return;
      g.save();
      g.beginPath();
      g.rect(Math.max(0, x0), SECTION_Y, x1 - Math.max(0, x0) - 2, RULER_H - SECTION_Y);
      g.clip();
      g.fillStyle = '#d8dbe4';
      g.fillText(m.name, Math.max(0, x0) + 6, SECTION_Y + (RULER_H - SECTION_Y) / 2 + 0.5);
      g.restore();
    });
    // Clip names in their header bands.
    g.font = '600 11px system-ui, sans-serif';
    for (const c of s.clips) {
      const at = c.at, lane = c.lane;
      const x0 = Math.max(0, v.x(at)), x1 = v.x(at + c.len), y = v.y(lane);
      if (x1 - x0 < 24 || y + TRACK_H < RULER_H || y > v.height || v.hidden(lane)) continue;
      g.save();
      g.beginPath();
      g.rect(x0, Math.max(v.tracksTop, y), x1 - x0 - 4, Math.max(0, Math.min(20, y + 20 - v.tracksTop)));
      g.clip();
      g.fillStyle = 'rgba(0,0,0,0.85)';
      g.fillText(c.name, x0 + 6, y + 10);
      // A warped clip whose render for the tempo now is being made: it plays its last one
      // (keeping its beat) until the new one swaps in on a bar line.
      if (s.rendering?.has(c.id)) {
        const w = g.measureText('rendering').width + 10;
        const rx = Math.max(x0 + 6, x1 - 4 - w - 4);
        g.fillStyle = 'rgba(0,0,0,0.55)';
        g.fillRect(rx, y + 3, w, 14);
        g.fillStyle = 'rgba(255,255,255,0.9)';
        g.fillText('rendering', rx + 5, y + 10);
      }
      g.restore();
    }
    if (s.auto) this.drawAutomation(s);
    if (s.tempoLane) this.drawTempo(s);
    // An empty arrangement's words are the page's (empty.js).
  }
}
