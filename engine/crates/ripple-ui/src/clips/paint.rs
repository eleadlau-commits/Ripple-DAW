//! The painters: each draws one thing of a clip with an egui [`Painter`], in a lane's row
//! `rect`, through a [`TimeX`], from the clip's data ([`super::model`]). [`ClipPainter`] holds
//! what they keep between frames (the overviews, the waveform meshes) and draws a whole lane.

use std::collections::HashMap;
use std::sync::Arc;

use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};

use super::geom::{
    clip_rects, cover_cols, curve_steps, fade_gain, note_rows, visible_cols, ClipRects, TimeX,
    STEREO_MIN_H, WARP_H,
};
use super::model::{AudioClip, ClipIx, Crossfade, MidiClip, SongClips, TakeGroup};
use super::peaks::Peaks;
use super::store::PeaksStore;
use super::style::{self as st, alpha, darken, lighten};

/// How a lane's clips look (from its track: colour, heard or not, frozen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneLook {
    pub color: Color32,
    /// Heard: not muted, and nothing else soloed. Unheard clips are drawn faint.
    pub audible: bool,
    pub frozen: bool,
    /// Show warp markers on warped clips (the arrangement's warp view).
    pub warp: bool,
}

impl LaneLook {
    pub fn new(color: Color32) -> LaneLook {
        LaneLook {
            color,
            audible: true,
            frozen: false,
            warp: false,
        }
    }
}

/// How one clip looks on top of its lane's look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipLook {
    pub lane: LaneLook,
    pub selected: bool,
    /// Being dragged: drawn where it would land, a little see-through.
    pub ghost: bool,
    /// The warp marker selected (index), if any.
    pub warp_sel: Option<usize>,
}

impl ClipLook {
    pub fn of(lane: LaneLook) -> ClipLook {
        ClipLook {
            lane,
            selected: false,
            ghost: false,
            warp_sel: None,
        }
    }
    /// The alpha the clip's colours are drawn at.
    pub fn alpha(&self) -> f32 {
        (if self.ghost { st::GHOST } else { 1.0 })
            * (if self.lane.audible {
                1.0
            } else {
                st::INAUDIBLE
            })
    }
}

/// The font of clip names (today's `600 11px system-ui`).
pub fn name_font() -> FontId {
    FontId::new(11.0, FontFamily::Proportional)
}

// ---- Meshes ----

#[inline]
fn vtx(pos: Pos2, color: Color32) -> Vertex {
    Vertex {
        pos,
        uv: WHITE_UV,
        color,
    }
}

/// A filled quad into `m`.
#[inline]
fn quad(m: &mut Mesh, r: Rect, c: Color32) {
    let i = m.vertices.len() as u32;
    m.vertices.extend_from_slice(&[
        vtx(r.left_top(), c),
        vtx(r.right_top(), c),
        vtx(r.right_bottom(), c),
        vtx(r.left_bottom(), c),
    ]);
    m.indices
        .extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
}

/// A band between two polylines with the same xs (`top[i]`, `bottom[i]`) into `m`.
fn band(m: &mut Mesh, xs: &[f32], top: &[f32], bottom: &[f32], c: Color32) {
    let base = m.vertices.len() as u32;
    for i in 0..xs.len() {
        m.vertices.push(vtx(Pos2::new(xs[i], top[i]), c));
        m.vertices.push(vtx(Pos2::new(xs[i], bottom[i]), c));
    }
    for i in 0..xs.len().saturating_sub(1) as u32 {
        let a = base + i * 2;
        m.indices
            .extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
    }
}

/// A line along points, `w` px thick, into `m` (a quad a piece: cheap and enough for curves
/// drawn every few pixels).
fn polyline(m: &mut Mesh, pts: &[Pos2], w: f32, c: Color32) {
    for p in pts.windows(2) {
        let d = p[1] - p[0];
        let n = Vec2::new(-d.y, d.x).normalized() * (w / 2.0);
        if !n.x.is_finite() {
            continue;
        }
        let i = m.vertices.len() as u32;
        m.vertices.extend_from_slice(&[
            vtx(p[0] + n, c),
            vtx(p[1] + n, c),
            vtx(p[1] - n, c),
            vtx(p[0] - n, c),
        ]);
        m.indices
            .extend_from_slice(&[i, i + 1, i + 2, i, i + 2, i + 3]);
    }
}

/// What a cached waveform was made for: it is reused while all of these stay.
#[derive(Clone, Copy, Debug, PartialEq)]
struct WaveKey {
    wave: u64,
    peaks: usize,
    pps: u64,
    width: u32,
    height: u32,
    color: Color32,
    cols: (i32, i32),
}

struct CachedWave {
    key: WaveKey,
    /// Where the mesh's local origin (the clip's start, the body's top) was last drawn.
    origin: Pos2,
    mesh: Arc<Mesh>,
    clipping: Arc<Mesh>,
    used: u64,
}

/// A recording's waveform over local columns `cols` of a body `w` × `h`, in local coordinates
/// (x from the clip's start, y from the body's top): min to max of each pixel column, one band
/// per channel (stereo apart when tall enough), scaled by the clip's gain; and the edge marks
/// where gain pushes it past full scale.
pub fn wave_mesh(
    peaks: &Peaks,
    clip: &AudioClip,
    pps: f64,
    h: f32,
    cols: (i32, i32),
    color: Color32,
) -> (Mesh, Mesh) {
    let mut m = Mesh::default();
    let mut over = Mesh::default();
    let n = (cols.1 - cols.0).max(0) as usize + 1;
    if n < 2 || h <= 1.0 {
        return (m, over);
    }
    let rate = peaks.rate as f64;
    let stereo = peaks.channels == 2 && h >= STEREO_MIN_H;
    let lanes = if stereo { 2 } else { 1 };
    let lane_h = h / lanes as f32;
    let gain = clip.gain;
    let mut xs = Vec::with_capacity(n);
    let mut top = vec![0f32; n * lanes];
    let mut bot = vec![0f32; n * lanes];
    // The frames each column reads: the level is the same for every column of the clip
    // (frames per pixel through the warp map's average stretch).
    let fpp = (clip.source(clip.offset + clip.len) - clip.source(clip.offset)).abs() * rate
        / (clip.len * pps).max(1e-9);
    let lv = peaks.level_for(fpp.max(1.0));
    let mut s_prev = clip.source(clip.offset + cols.0 as f64 / pps) * rate;
    for (k, c) in (cols.0..=cols.1).enumerate() {
        xs.push(c as f32);
        let s_next = clip.source(clip.offset + (c + 1) as f64 / pps) * rate;
        for l in 0..lanes {
            let (mut lo, mut hi) = if stereo {
                peaks.span(lv, l, s_prev, s_next)
            } else if peaks.channels == 2 {
                let (a, b) = peaks.span(lv, 0, s_prev, s_next);
                let (c2, d) = peaks.span(lv, 1, s_prev, s_next);
                (a.min(c2), b.max(d))
            } else {
                peaks.span(lv, 0, s_prev, s_next)
            };
            lo *= gain;
            hi *= gain;
            let mid = lane_h * (l as f32 + 0.5);
            let half = lane_h / 2.0 - 0.5;
            // Never thinner than a pixel: silence still reads as a line.
            let (mut y0, mut y1) = (mid - hi.min(1.0) * half, mid - lo.max(-1.0) * half);
            if y1 - y0 < 1.0 {
                let c = (y0 + y1) / 2.0;
                y0 = c - 0.5;
                y1 = c + 0.5;
            }
            top[l * n + k] = y0;
            bot[l * n + k] = y1;
            if hi > 1.0 {
                quad(
                    &mut over,
                    Rect::from_min_max(
                        Pos2::new(c as f32, mid - half - 0.5),
                        Pos2::new(c as f32 + 1.0, mid - half + 1.5),
                    ),
                    st::CLIPPING,
                );
            }
            if lo < -1.0 {
                quad(
                    &mut over,
                    Rect::from_min_max(
                        Pos2::new(c as f32, mid + half - 1.5),
                        Pos2::new(c as f32 + 1.0, mid + half + 0.5),
                    ),
                    st::CLIPPING,
                );
            }
        }
        s_prev = s_next;
    }
    m.reserve_vertices(n * lanes * 2);
    m.reserve_triangles((n - 1) * lanes * 2);
    for l in 0..lanes {
        band(
            &mut m,
            &xs,
            &top[l * n..(l + 1) * n],
            &bot[l * n..(l + 1) * n],
            color,
        );
    }
    (m, over)
}

// ---- The painter ----

/// See the module's words; [`super`] documents the API.
pub struct ClipPainter {
    pub peaks: PeaksStore,
    clips: SongClips,
    synced: Option<(usize, u64)>,
    waves: HashMap<String, CachedWave>,
    frame: u64,
    /// Counts waveform meshes made and reused (the tests and the bench read them).
    pub stats: PaintStats,
}

/// What the last frames cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PaintStats {
    pub clips: u64,
    pub waves_built: u64,
    pub waves_reused: u64,
}

/// Waveforms not drawn for this many frames are let go of.
const KEEP_FRAMES: u64 = 120;

impl ClipPainter {
    pub fn new(peaks: PeaksStore) -> ClipPainter {
        ClipPainter {
            peaks,
            clips: SongClips::default(),
            synced: None,
            waves: HashMap::new(),
            frame: 0,
            stats: PaintStats::default(),
        }
    }

    /// Reads the song's clips again when it changed (`version`: the mirror's, which counts the
    /// changes replayed on it), and takes in overviews that arrived. Call once a frame, before
    /// painting.
    pub fn sync(&mut self, song: &ripple_song::Song, version: u64) {
        let key = (song as *const _ as usize, version);
        if self.synced != Some(key) {
            self.clips = SongClips::of(song);
            self.synced = Some(key);
        }
        self.begin_frame();
    }

    /// Clips given directly (tests, the bench, the demo board) instead of read from a song.
    pub fn set_clips(&mut self, clips: SongClips) {
        self.clips = clips;
        self.synced = None;
    }

    /// Starts a frame: takes in overviews, lets go of waveforms unused for a while.
    pub fn begin_frame(&mut self) {
        self.peaks.poll();
        self.frame += 1;
        if self.frame.is_multiple_of(60) {
            let f = self.frame;
            self.waves.retain(|_, w| f - w.used <= KEEP_FRAMES);
        }
    }

    pub fn clips(&self) -> &SongClips {
        &self.clips
    }

    /// Draws lane `lane`'s clips that `row` (the lane's row: its full height, the canvas's
    /// width) shows, then its crossfades. `selected(id)` says which clips are selected.
    pub fn paint_lane(
        &mut self,
        painter: &Painter,
        lane: usize,
        row: Rect,
        tx: TimeX,
        look: LaneLook,
        selected: &dyn Fn(&str) -> bool,
    ) {
        let view = row.intersect(painter.clip_rect());
        if !view.is_positive() {
            return;
        }
        let (t0, t1) = (tx.t(view.left()), tx.t(view.right()));
        let ixs: Vec<ClipIx> = self.clips.visible(lane, t0, t1).collect();
        for ix in ixs {
            let mut cl = ClipLook::of(look);
            cl.selected = selected(self.clips.id(ix));
            self.paint_clip(painter, row, tx, ix, cl);
        }
        for x in self.clips.crossfades_of(lane) {
            paint_crossfade(painter, row, tx, x);
        }
    }

    /// One clip of the song's (`ix`, from [`SongClips::visible`] or [`SongClips::find`]) in
    /// its lane's `row`.
    pub fn paint_clip(
        &mut self,
        painter: &Painter,
        row: Rect,
        tx: TimeX,
        ix: ClipIx,
        look: ClipLook,
    ) {
        match ix {
            ClipIx::Audio(i) => {
                let c = std::mem::take(&mut self.clips.audio[i]);
                self.paint_audio(painter, row, tx, &c, look);
                self.clips.audio[i] = c;
            }
            ClipIx::Midi(i) => {
                let c = &self.clips.midi[i];
                let drum = self.clips.is_drum_lane(c.lane);
                paint_midi(painter, row, tx, c, look, drum);
            }
        }
        self.stats.clips += 1;
    }

    /// Draws a lane's take lanes: take `k` of each loop recording in `rows[k]`.
    pub fn paint_takes(
        &mut self,
        painter: &Painter,
        lane: usize,
        rows: &[Rect],
        tx: TimeX,
        look: LaneLook,
    ) {
        let groups: Vec<TakeGroup> = self.clips.takes_of(lane).cloned().collect();
        for (k, r) in rows.iter().enumerate() {
            painter.rect_filled(
                *r,
                0.0,
                if k % 2 == 1 {
                    st::TAKE_LANE_ALT
                } else {
                    st::TAKE_LANE
                },
            );
            for g in &groups {
                self.paint_take(painter, *r, tx, g, k, look);
            }
        }
    }

    /// One take (`k`) of a loop recording in its take lane `row`: dim, what the comp plays from
    /// it bright.
    pub fn paint_take(
        &mut self,
        painter: &Painter,
        row: Rect,
        tx: TimeX,
        g: &TakeGroup,
        k: usize,
        look: LaneLook,
    ) {
        let Some(take) = g.takes.get(k) else { return };
        let (x0, x1) = (tx.x(g.origin), tx.x(g.origin + g.length));
        let view = row.intersect(painter.clip_rect());
        if x1 < view.left() || x0 > view.right() {
            return;
        }
        let r = Rect::from_min_max(
            Pos2::new(x0, row.top() + 2.0),
            Pos2::new(x1.max(x0 + 1.0), row.bottom() - 2.0),
        );
        let dim = if look.audible {
            st::TAKE_DIM
        } else {
            st::TAKE_DIM_OFF
        };
        // The take as a clip over the whole recording.
        let clip = AudioClip {
            id: format!("{}#{}", g.id, take.id),
            lane: g.lane,
            at: g.origin,
            len: g.length,
            offset: 0.0,
            length: g.length,
            media: take.media.clone(),
            raw: g.length,
            map: g.map.clone(),
            gain: 1.0,
            name: take.name.clone(),
            ..Default::default()
        };
        let mut clip = clip;
        clip.wave_key = super::model::wave_key(&clip);
        let col = alpha(look.color, dim);
        painter.rect_filled(r, 0.0, darken(col, st::WAVE_GROUND));
        self.paint_wave(painter, r, tx, &clip, lighten(col, st::WAVE_LIGHTEN));
        // The comp's parts: a mesh of their own colour (kept apart from the dim one's).
        let mut lit_clip = clip.clone();
        lit_clip.id.push('*');
        for c in g.ranges.iter().filter(|c| c.take == take.id) {
            let cr = Rect::from_min_max(
                Pos2::new(tx.x(c.from), r.top()),
                Pos2::new(tx.x(c.to), r.bottom()),
            );
            let lit = alpha(look.color, if look.audible { 1.0 } else { 0.4 });
            let p = painter.with_clip_rect(cr.intersect(painter.clip_rect()));
            p.rect_filled(cr, 0.0, darken(lit, st::WAVE_GROUND));
            self.paint_wave(&p, r, tx, &lit_clip, lighten(lit, st::WAVE_LIGHTEN));
        }
    }

    /// An audio clip: header with its name, body with its waveform (or plain while its
    /// overview is being made), fades, warp markers, the frozen hatch and the selection.
    pub fn paint_audio(
        &mut self,
        painter: &Painter,
        row: Rect,
        tx: TimeX,
        c: &AudioClip,
        look: ClipLook,
    ) {
        let (x0, x1) = (tx.x(c.at), tx.x(c.end()));
        let r = clip_rects(row, x0, x1);
        if !r.whole.intersects(painter.clip_rect()) {
            return;
        }
        let a = look.alpha();
        let col = alpha(look.lane.color, a);
        painter.rect_filled(r.head, 0.0, col);
        if let Some(body) = r.body {
            let peaks = self.peaks.get(&c.media);
            if peaks.is_some() {
                painter.rect_filled(body, 0.0, darken(col, st::WAVE_GROUND));
                self.paint_wave(painter, body, tx, c, lighten(col, st::WAVE_LIGHTEN));
            } else {
                painter.rect_filled(body, 0.0, alpha(look.lane.color, a * st::PLAIN_AUDIO));
            }
            if look.lane.warp && c.warp_on {
                paint_warp(painter, body, tx, c, look.warp_sel);
            }
            paint_fades(painter, body, tx, c);
        }
        paint_name(painter, r.head, &c.name, c.reversed);
        if look.lane.frozen {
            paint_frozen(painter, r.whole);
        }
        if look.selected {
            paint_selection(painter, &r, tx, c.at, c.fade_in, c.fade_out, c.end());
        }
    }

    /// The waveform of `c` in `body` (its full rect, clipped to the painter's), from the
    /// cached mesh when the zoom, the body's size and the clip are as they were.
    pub fn paint_wave(
        &mut self,
        painter: &Painter,
        body: Rect,
        tx: TimeX,
        c: &AudioClip,
        color: Color32,
    ) {
        let Some(peaks) = self.peaks.get(&c.media) else {
            return;
        };
        let x0 = tx.x(c.at);
        let width = (c.len * tx.pps) as f32;
        let view = body.intersect(painter.clip_rect());
        let Some(vis) = visible_cols(width, view.left() - x0, view.right() - x0) else {
            return;
        };
        let origin = Pos2::new(x0, body.top());
        let key_of = |cols| WaveKey {
            wave: c.wave_key,
            peaks: Arc::as_ptr(&peaks) as usize,
            pps: tx.pps.to_bits(),
            width: width.to_bits(),
            height: body.height().to_bits(),
            color,
            cols,
        };
        let frame = self.frame;
        let hit = self.waves.get_mut(&c.id).filter(|w| {
            let k = key_of(w.key.cols);
            k == w.key && w.key.cols.0 <= vis.0 && w.key.cols.1 >= vis.1
        });
        let w = match hit {
            Some(w) => {
                self.stats.waves_reused += 1;
                w
            }
            None => {
                self.stats.waves_built += 1;
                let cols = cover_cols(width, vis);
                let (mesh, clipping) = wave_mesh(&peaks, c, tx.pps, body.height(), cols, color);
                self.waves.insert(
                    c.id.clone(),
                    CachedWave {
                        key: key_of(cols),
                        origin: Pos2::ZERO,
                        mesh: Arc::new(mesh),
                        clipping: Arc::new(clipping),
                        used: frame,
                    },
                );
                self.waves.get_mut(&c.id).expect("just put")
            }
        };
        w.used = frame;
        let d = origin - w.origin;
        if d != Vec2::ZERO {
            // egui let go of last frame's copy: moving it costs no allocation.
            Arc::make_mut(&mut w.mesh).translate(d);
            if !w.clipping.is_empty() {
                Arc::make_mut(&mut w.clipping).translate(d);
            }
            w.origin = origin;
        }
        let p = painter.with_clip_rect(view);
        p.add(Shape::Mesh(w.mesh.clone()));
        if !w.clipping.is_empty() {
            p.add(Shape::Mesh(w.clipping.clone()));
        }
    }
}

impl Default for AudioClip {
    fn default() -> Self {
        AudioClip {
            id: String::new(),
            lane: 0,
            at: 0.0,
            len: 0.0,
            offset: 0.0,
            length: 0.0,
            media: String::new(),
            raw: 0.0,
            map: Vec::new(),
            gain: 1.0,
            fade_in: 0.0,
            fade_out: 0.0,
            name: String::new(),
            reversed: false,
            warp_on: false,
            markers: Vec::new(),
            xfade: 0.0,
            take_group: None,
            wave_key: 0,
        }
    }
}

/// A clip's name in its header, from where it is in view (a clip begun off to the left keeps
/// its name readable), and a reversed clip's mark at the header's right.
pub fn paint_name(painter: &Painter, head: Rect, name: &str, reversed: bool) {
    let view = head.intersect(painter.clip_rect());
    if view.width() < 24.0 || head.height() < 10.0 {
        return;
    }
    let mut right = view.right() - 4.0;
    if reversed && view.width() > 40.0 {
        // A small left-pointing arrow: the recording plays backwards.
        let cy = head.center().y;
        let x = right - 8.0;
        painter.add(Shape::convex_polygon(
            vec![
                Pos2::new(x, cy),
                Pos2::new(x + 7.0, cy - 4.0),
                Pos2::new(x + 7.0, cy + 4.0),
            ],
            st::NAME,
            Stroke::NONE,
        ));
        right = x - 4.0;
    }
    let clip = Rect::from_min_max(view.min, Pos2::new(right, view.bottom()));
    painter.with_clip_rect(clip).text(
        Pos2::new(view.left() + 6.0, head.center().y),
        Align2::LEFT_CENTER,
        name,
        name_font(),
        st::NAME,
    );
}

/// A clip's fades: what each quiets shaded, its curve over it.
pub fn paint_fades(painter: &Painter, body: Rect, tx: TimeX, c: &AudioClip) {
    let mut m = Mesh::default();
    let mut lines = Mesh::default();
    if c.fade_in > 0.0 {
        fade_shape(
            &mut m,
            &mut lines,
            body,
            tx.x(c.at),
            tx.x(c.at + c.fade_in),
            true,
            false,
        );
    }
    if c.fade_out > 0.0 {
        fade_shape(
            &mut m,
            &mut lines,
            body,
            tx.x(c.end() - c.fade_out),
            tx.x(c.end()),
            false,
            false,
        );
    }
    if !m.is_empty() {
        let p = painter.with_clip_rect(body.intersect(painter.clip_rect()));
        p.add(Shape::mesh(m));
        p.add(Shape::mesh(lines));
    }
}

/// One fade from `xa` to `xb` (rising: a fade-in) in `body`: shade above the curve, the curve.
fn fade_shape(
    m: &mut Mesh,
    lines: &mut Mesh,
    body: Rect,
    xa: f32,
    xb: f32,
    rising: bool,
    power: bool,
) {
    let n = curve_steps(xb - xa, power);
    let h = body.height();
    let mut xs = Vec::with_capacity(n + 1);
    let mut top = Vec::with_capacity(n + 1);
    let mut curve = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let f = i as f32 / n as f32;
        let g = fade_gain(if rising { f } else { 1.0 - f }, power);
        let x = xa + (xb - xa) * f;
        xs.push(x);
        top.push(body.top());
        curve.push(body.bottom() - h * g);
    }
    band(m, &xs, &top, &curve, st::FADE_SHADE);
    let pts: Vec<Pos2> = xs
        .iter()
        .zip(&curve)
        .map(|(&x, &y)| Pos2::new(x, y))
        .collect();
    polyline(lines, &pts, 1.0, st::FADE_LINE);
}

/// A crossfade: shaded, with both clips' equal-power fades crossing over it and its handle at
/// the top where it ends (timeline.js drawCrossfade).
pub fn paint_crossfade(painter: &Painter, row: Rect, tx: TimeX, x: &Crossfade) {
    let r = clip_rects(row, tx.x(x.from), tx.x(x.to));
    let Some(body) = r.body else { return };
    if !body.intersects(painter.clip_rect()) {
        return;
    }
    let p = painter.with_clip_rect(row.intersect(painter.clip_rect()));
    p.rect_filled(body, 0.0, st::XFADE_BG);
    let n = curve_steps(body.width(), true).max(2);
    let mut m = Mesh::default();
    for rising in [true, false] {
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let f = i as f32 / n as f32;
                let g = fade_gain(if rising { f } else { 1.0 - f }, true);
                Pos2::new(
                    body.left() + body.width() * f,
                    body.bottom() - body.height() * g,
                )
            })
            .collect();
        polyline(&mut m, &pts, 2.0, st::XFADE);
    }
    p.add(Shape::mesh(m));
    let hx = body.right();
    p.rect_filled(
        Rect::from_min_max(
            Pos2::new(hx - 4.0, r.whole.top()),
            Pos2::new(hx + 4.0, r.whole.top() + 8.0),
        ),
        0.0,
        st::HANDLE,
    );
}

/// A warped clip's warp markers: a handle in the strip at the top of its waveform and a line
/// down it (timeline.js drawWarp); the selected one white.
pub fn paint_warp(painter: &Painter, body: Rect, tx: TimeX, c: &AudioClip, sel: Option<usize>) {
    let view = body.intersect(painter.clip_rect());
    let mut m = Mesh::default();
    for (i, &o) in c.markers.iter().enumerate() {
        let x = tx.x(c.at + o - c.offset).round();
        if x < body.left() - 0.5
            || x > body.right() + 0.5
            || x < view.left() - 6.0
            || x > view.right() + 6.0
        {
            continue;
        }
        let on = sel == Some(i);
        quad(
            &mut m,
            Rect::from_min_max(Pos2::new(x, body.top()), Pos2::new(x + 1.0, body.bottom())),
            if on { st::WARP_HOT } else { st::WARP_LINE },
        );
        let k = if on { 5.0 } else { 4.0 };
        quad(
            &mut m,
            Rect::from_min_max(
                Pos2::new(x - k, body.top()),
                Pos2::new(x + k, body.top() + WARP_H - 2.0),
            ),
            if on { st::WARP_HOT } else { st::WARP },
        );
    }
    if !m.is_empty() {
        painter.with_clip_rect(view).add(Shape::mesh(m));
    }
}

/// A frozen track's clip: an icy tint and diagonal hatch over it.
pub fn paint_frozen(painter: &Painter, r: Rect) {
    let view = r.intersect(painter.clip_rect());
    if !view.is_positive() {
        return;
    }
    let mut m = Mesh::default();
    quad(&mut m, view, st::FROZEN_TINT);
    let step = 6.0;
    let h = view.height();
    // Lines at 45°, every `step` px, on a grid fixed to the clip (so scrolling doesn't crawl).
    let start = view.left() - h - ((view.left() - h - r.left()).rem_euclid(step));
    let mut x = start;
    while x < view.right() {
        polyline(
            &mut m,
            &[Pos2::new(x, view.bottom()), Pos2::new(x + h, view.top())],
            1.0,
            st::FROZEN_HATCH,
        );
        x += step;
    }
    painter.with_clip_rect(view).add(Shape::mesh(m));
}

/// The selection: a white outline and, on a clip wide enough, fade handles at the top
/// corners (or where the fades end).
pub fn paint_selection(
    painter: &Painter,
    r: &ClipRects,
    tx: TimeX,
    at: f64,
    fade_in: f64,
    fade_out: f64,
    end: f64,
) {
    let w = r.whole;
    let mut m = Mesh::default();
    let k = 2.0;
    for e in [
        Rect::from_min_max(w.min, Pos2::new(w.right(), w.top() + k)),
        Rect::from_min_max(Pos2::new(w.left(), w.bottom() - k), w.max),
        Rect::from_min_max(w.min, Pos2::new(w.left() + k, w.bottom())),
        Rect::from_min_max(Pos2::new(w.right() - k, w.top()), w.max),
    ] {
        quad(&mut m, e, st::SELECT);
    }
    if w.width() > 32.0 && fade_in >= 0.0 {
        let hi = (w.left() + 4.0).max(tx.x(at + fade_in));
        let ho = (w.right() - 4.0).min(tx.x(end - fade_out));
        for x in [hi, ho] {
            quad(
                &mut m,
                Rect::from_min_max(
                    Pos2::new(x - 4.0, w.top()),
                    Pos2::new(x + 4.0, w.top() + 8.0),
                ),
                st::HANDLE,
            );
        }
    }
    painter.add(Shape::mesh(m));
}

/// A MIDI clip: header with its name, body with its notes as small bars over its own pitch
/// range (drum mode: a row per pad it uses).
pub fn paint_midi(
    painter: &Painter,
    row: Rect,
    tx: TimeX,
    c: &MidiClip,
    look: ClipLook,
    drum: bool,
) {
    let (x0, x1) = (tx.x(c.at), tx.x(c.end()));
    let r = clip_rects(row, x0, x1);
    let view = r.whole.intersect(painter.clip_rect());
    if !view.is_positive() {
        return;
    }
    let a = look.alpha();
    let col = alpha(look.lane.color, a);
    painter.rect_filled(r.head, 0.0, col);
    if let Some(body) = r.body {
        painter.rect_filled(body, 0.0, alpha(look.lane.color, a * st::PLAIN_MIDI));
        if !c.notes.is_empty() {
            let (rows, row_of) = note_rows(c.lo, c.hi, &c.pitches, drum);
            let inner = body.height() - 4.0;
            let h = inner / rows as f32;
            let note = alpha(st::NOTE, 0.8 * a);
            let mut m = Mesh::default();
            let bottom = body.bottom() - 2.0;
            let (vl, vr) = (view.left(), view.right());
            for n in &c.notes {
                let xa = tx.x(c.at + n.t as f64);
                if xa > vr {
                    break; // notes are in time order
                }
                let xb = (tx.x(c.at + (n.t + n.d) as f64) - 1.0)
                    .max(xa + 2.0)
                    .min(x1);
                if xb < vl {
                    continue;
                }
                let y = bottom - (row_of[n.p as usize] as f32 + 1.0) * h;
                // Velocity: a soft note is drawn lighter.
                let c = if drum || n.v >= 0.99 {
                    note
                } else {
                    alpha(st::NOTE, (0.35 + 0.45 * n.v) * a)
                };
                quad(
                    &mut m,
                    Rect::from_min_max(Pos2::new(xa, y), Pos2::new(xb, y + (h - 1.0).max(2.0))),
                    c,
                );
            }
            painter
                .with_clip_rect(body.intersect(painter.clip_rect()))
                .add(Shape::mesh(m));
        }
    }
    paint_name(painter, r.head, &c.name, false);
    if look.lane.frozen {
        paint_frozen(painter, r.whole);
    }
    if look.selected {
        paint_selection(painter, &r, tx, c.at, -1.0, 0.0, c.end());
    }
}
