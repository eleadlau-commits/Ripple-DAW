//! The clip painters' demo board: one lane for each look (fades, gain, warp markers,
//! crossfades, clipping, reversed, frozen, unheard, MIDI by pitch and by pad, dragging, take
//! lanes, a folded-low lane), from recordings made up on the spot. The snapshot tests
//! (`tests/clips.rs`) and `examples/clip_shots.rs` draw it at several zooms for review; the
//! clip bench draws [`bench_clips`] (500 tracks × 24 clips).

use std::sync::Arc;

use egui::{Align2, Color32, Painter, Pos2, Rect, Vec2};

use super::geom::TimeX;
use super::model::{
    crossfades, midi_clip, wave_key, AudioClip, CompRange, MidiClip, NoteView, SongClips,
    TakeGroup, TakeView,
};
use super::paint::{ClipLook, ClipPainter, LaneLook};
use super::peaks::{Peaks, SourceKey};
use super::store::PeaksStore;
use crate::tokens;

const RATE: u32 = 48000;

/// xorshift32, as the bench's.
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// A drum loop: a decaying noise hit every half second, accents on the beat (stereo, the right
/// a little quieter).
pub fn drums(seconds: f32) -> Peaks {
    let n = (seconds * RATE as f32) as usize;
    let mut rng = Rng(0x5eed);
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let beat = (t * 4.0).floor() as i32;
        let since = t - beat as f32 / 4.0;
        let acc = if beat % 4 == 0 {
            0.95
        } else if beat % 2 == 0 {
            0.6
        } else {
            0.3
        };
        let env = acc * (-since * 18.0).exp();
        let v = rng.next() * env;
        l.push(v);
        r.push(v * 0.8);
    }
    Peaks::of_planar(RATE, &[&l, &r], SourceKey::default())
}

/// A pad: a slow sine swell, mono.
pub fn pad(seconds: f32) -> Peaks {
    let n = (seconds * RATE as f32) as usize;
    let l: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            let env = 0.15 + 0.6 * (t * 0.7).sin().abs();
            env * (t * 220.0 * std::f32::consts::TAU).sin()
        })
        .collect();
    Peaks::of_planar(RATE, &[&l], SourceKey::default())
}

/// A voice-like phrase: bursts of tone with gaps (stereo).
pub fn phrase(seconds: f32, seed: u32) -> Peaks {
    let n = (seconds * RATE as f32) as usize;
    let mut rng = Rng(seed);
    let mut l = Vec::with_capacity(n);
    let mut amp = 0.0f32;
    let mut target = 0.5f32;
    for i in 0..n {
        if i % 6000 == 0 {
            target = (rng.next() * 0.5 + 0.5).max(0.0) * 0.8;
            if rng.next() > 0.6 {
                target = 0.02;
            }
        }
        amp += (target - amp) * 0.001;
        l.push(amp * (i as f32 * 0.05).sin() + rng.next() * amp * 0.1);
    }
    let r: Vec<f32> = l.iter().map(|x| x * 0.7).collect();
    Peaks::of_planar(RATE, &[&l, &r], SourceKey::default())
}

fn audio(
    id: &str,
    lane: usize,
    media: &str,
    at: f64,
    len: f64,
    offset: f64,
    raw: f64,
) -> AudioClip {
    let mut c = AudioClip {
        id: id.into(),
        lane,
        at,
        len,
        offset,
        length: raw,
        media: media.into(),
        raw,
        map: vec![[0.0, 0.0], [raw, raw]],
        name: id.into(),
        ..Default::default()
    };
    c.wave_key = wave_key(&c);
    c
}

fn melody() -> Vec<NoteView> {
    let mut out = Vec::new();
    let line = [
        60u8, 64, 67, 72, 71, 67, 64, 62, 60, 65, 69, 72, 74, 72, 69, 65,
    ];
    for (i, &p) in line.iter().enumerate() {
        let t = i as f32 * 0.25;
        out.push(NoteView {
            p,
            t,
            d: 0.22,
            v: 0.4 + 0.6 * ((i % 4) as f32 / 3.0),
        });
        if i % 4 == 0 {
            out.push(NoteView {
                p: p - 12,
                t,
                d: 0.95,
                v: 1.0,
            });
        }
    }
    out
}

fn beat() -> Vec<NoteView> {
    let mut out = Vec::new();
    for i in 0..16 {
        let t = i as f32 * 0.25;
        if i % 4 == 0 {
            out.push(NoteView {
                p: 36,
                t,
                d: 0.1,
                v: 1.0,
            });
        }
        if i % 8 == 4 {
            out.push(NoteView {
                p: 38,
                t,
                d: 0.1,
                v: 1.0,
            });
        }
        out.push(NoteView {
            p: 42,
            t,
            d: 0.05,
            v: 0.6,
        });
        if i == 14 {
            out.push(NoteView {
                p: 46,
                t,
                d: 0.2,
                v: 0.8,
            });
        }
    }
    out
}

/// What each lane of the board shows (the labels drawn at its left).
pub const LANES: [&str; 12] = [
    "fades, selected",
    "gain 0.5, warped",
    "crossfade",
    "gain 2 (clips), reversed",
    "frozen",
    "muted (unheard)",
    "MIDI by pitch, selected",
    "MIDI drum pads",
    "dragging",
    "loop recording: comp",
    "take lanes",
    "low lane",
];

/// The board's lanes' heights (the take lanes are three of 30 px).
pub const LANE_H: f32 = tokens::TRACK_H;
pub const TAKE_H: f32 = 30.0;

/// The board's clips and recordings.
pub fn board() -> ClipPainter {
    let mut store = PeaksStore::empty();
    store.insert("demo:drums", Arc::new(drums(8.0)));
    store.insert("demo:pad", Arc::new(pad(8.0)));
    for (i, m) in ["demo:take1", "demo:take2", "demo:take3"]
        .iter()
        .enumerate()
    {
        store.insert(m, Arc::new(phrase(8.0, 0x1234 + i as u32 * 77)));
    }
    store.insert("demo:voice", Arc::new(phrase(8.0, 0xbeef)));
    let mut a = Vec::new();
    let mut c = audio("Drums", 0, "demo:drums", 0.5, 6.0, 0.0, 8.0);
    c.fade_in = 0.6;
    c.fade_out = 1.2;
    a.push(c);
    let mut c = audio("Pad", 1, "demo:pad", 0.0, 8.0, 0.0, 8.0);
    c.gain = 0.5;
    c.warp_on = true;
    // Warped: the recording's second half stretched (its map bends at 4 s).
    c.map = vec![[0.0, 0.0], [3.0, 4.0], [8.0, 8.0]];
    c.markers = vec![3.0, 5.5];
    c.wave_key = wave_key(&c);
    a.push(c);
    let x1 = audio("Voice A", 2, "demo:voice", 0.0, 4.0, 0.0, 8.0);
    let mut x2 = audio("Voice B", 2, "demo:voice", 4.0, 4.0, 4.0, 8.0);
    x2.xfade = 0.8;
    a.push(x1);
    a.push(x2);
    let mut c = audio("Hot", 3, "demo:drums", 0.0, 3.5, 0.0, 8.0);
    c.gain = 2.0;
    c.wave_key = wave_key(&c);
    a.push(c);
    let mut c = audio("Reversed", 3, "demo:voice", 4.0, 4.0, 0.0, 8.0);
    c.reversed = true;
    a.push(c);
    a.push(audio("Frozen drums", 4, "demo:drums", 0.0, 4.0, 0.0, 8.0));
    a.push(audio("Muted drums", 5, "demo:drums", 0.0, 4.0, 0.0, 8.0));
    a.push(audio("Moving", 8, "demo:pad", 1.0, 5.0, 0.0, 8.0));
    // A loop recording: three takes; the comp plays take 2, then 1, then 3.
    let mut segs = Vec::new();
    for (k, (from, to)) in [(0.0, 3.0), (3.0, 5.5), (5.5, 8.0)].iter().enumerate() {
        let mut s = audio(
            &format!("Take {}", [2, 1, 3][k]),
            9,
            ["demo:take2", "demo:take1", "demo:take3"][k],
            *from,
            to - from,
            *from,
            8.0,
        );
        s.take_group = Some("loop".into());
        segs.push(s);
    }
    a.extend(segs);
    a.push(audio("Low", 11, "demo:drums", 0.0, 4.0, 0.0, 8.0));
    let takes = vec![TakeGroup {
        id: "loop".into(),
        lane: 9,
        origin: 0.0,
        length: 8.0,
        map: vec![[0.0, 0.0], [8.0, 8.0]],
        takes: (1..=3)
            .map(|k| TakeView {
                id: format!("t{k}"),
                media: format!("demo:take{k}"),
                name: format!("Take {k}"),
            })
            .collect(),
        ranges: vec![
            CompRange {
                from: 0.0,
                to: 3.0,
                take: "t2".into(),
            },
            CompRange {
                from: 3.0,
                to: 5.5,
                take: "t1".into(),
            },
            CompRange {
                from: 5.5,
                to: 8.0,
                take: "t3".into(),
            },
        ],
    }];
    let midi: Vec<MidiClip> = vec![
        midi_clip(
            "Frozen keys".into(),
            4,
            4.5,
            3.5,
            "Frozen keys".into(),
            melody(),
        ),
        midi_clip(
            "Muted keys".into(),
            5,
            4.5,
            3.5,
            "Muted keys".into(),
            melody(),
        ),
        midi_clip("Keys".into(), 6, 0.0, 4.0, "Keys".into(), melody()),
        midi_clip("Keys 2".into(), 6, 4.0, 4.0, "Keys 2".into(), melody()),
        midi_clip("Beat".into(), 7, 0.0, 4.0, "Beat".into(), beat()),
        midi_clip("Beat 2".into(), 7, 4.0, 4.0, "Beat 2".into(), beat()),
        midi_clip("Low keys".into(), 11, 4.5, 3.0, "Low keys".into(), melody()),
    ];
    let xf = crossfades(&a);
    let mut p = ClipPainter::new(store);
    p.set_clips(SongClips::from_parts(a, midi, xf, takes, vec![7]));
    p
}

/// The board's colours: today's track colours in turn.
fn color_of(lane: usize) -> Color32 {
    let c = ripple_song::lite::TRACK_COLORS[lane % 8];
    tokens::parse_hex(c).unwrap_or(tokens::ACCENT)
}

/// Draws the board in `rect` (a label column, then the lanes) through `tx` (`tx.x0` should be
/// the lanes' left edge).
pub fn paint_board(cp: &mut ClipPainter, painter: &Painter, rect: Rect, tx: TimeX) {
    painter.rect_filled(rect, 0.0, tokens::BG);
    let label_w = tx.x0 - rect.left();
    let lanes_rect = Rect::from_min_max(Pos2::new(tx.x0, rect.top()), rect.max);
    let p = painter.with_clip_rect(lanes_rect.intersect(painter.clip_rect()));
    let mut y = rect.top();
    for (lane, label) in LANES.iter().enumerate() {
        let h = match lane {
            10 => TAKE_H * 3.0,
            11 => tokens::TRACK_H_MIN,
            _ => LANE_H,
        };
        let row = Rect::from_min_max(Pos2::new(tx.x0, y), Pos2::new(rect.right(), y + h));
        let bg = if lane % 2 == 1 {
            Color32::from_rgb(0x0d, 0x0f, 0x14)
        } else {
            Color32::from_rgb(0x10, 0x12, 0x18)
        };
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(rect.left(), y), row.max),
            0.0,
            bg,
        );
        painter.text(
            Pos2::new(rect.left() + 8.0, y + 10.0),
            Align2::LEFT_CENTER,
            *label,
            tokens::small(),
            tokens::MUTED,
        );
        let _ = label_w;
        // Bar lines every two seconds (120 bpm, 4/4), under the clips.
        let mut t = (tx.t(row.left()) / 2.0).floor() * 2.0;
        while tx.x(t) < row.right() {
            let x = tx.x(t).round();
            if x >= row.left() {
                p.rect_filled(
                    Rect::from_min_max(Pos2::new(x, y), Pos2::new(x + 1.0, y + h)),
                    0.0,
                    Color32::from_white_alpha(25),
                );
            }
            t += 2.0;
        }
        let mut look = LaneLook::new(color_of(lane));
        match lane {
            1 => look.warp = true,
            4 => look.frozen = true,
            5 => look.audible = false,
            _ => {}
        }
        if lane == 10 {
            let rows: Vec<Rect> = (0..3)
                .map(|k| {
                    Rect::from_min_size(
                        Pos2::new(row.left(), y + k as f32 * TAKE_H),
                        Vec2::new(row.width(), TAKE_H),
                    )
                })
                .collect();
            cp.paint_takes(&p, 9, &rows, tx, LaneLook::new(color_of(9)));
        } else if lane == 8 {
            let ix: Vec<_> = cp.clips().visible(8, f64::MIN, f64::MAX).collect();
            for i in ix {
                if let super::model::ClipIx::Audio(i) = i {
                    let c = cp.clips().audio[i].clone();
                    let mut cl = ClipLook::of(look);
                    cl.ghost = true;
                    cl.selected = true;
                    cp.paint_audio(&p, row, tx, &c, cl);
                }
            }
        } else {
            let sel = |id: &str| matches!(id, "Drums" | "Keys");
            cp.paint_lane(&p, lane, row, tx, look, &sel);
        }
        y += h;
    }
}

/// The board's height.
pub fn board_height() -> f32 {
    LANE_H * 10.0 + TAKE_H * 3.0 + tokens::TRACK_H_MIN
}

/// The bench's clips: `tracks` lanes of `per` clips each, every other lane audio (four
/// recordings among them, with fades and every third crossfaded) and MIDI (32 notes each).
pub fn bench_clips(tracks: usize, per: usize) -> ClipPainter {
    let mut store = PeaksStore::empty();
    let media = ["bench:a", "bench:b", "bench:c", "bench:d"];
    for (i, m) in media.iter().enumerate() {
        store.insert(m, Arc::new(phrase(40.0, 99 + i as u32)));
    }
    let mut a = Vec::new();
    let mut midi = Vec::new();
    for lane in 0..tracks {
        for k in 0..per {
            let at = k as f64 * 40.0 + (lane % 8) as f64;
            if lane % 2 == 0 {
                let mut c = audio(
                    &format!("a{lane}-{k}"),
                    lane,
                    media[(lane / 2 + k) % 4],
                    at,
                    32.0,
                    2.0,
                    40.0,
                );
                c.fade_in = 0.05;
                c.fade_out = 0.5;
                c.xfade = if k % 3 == 0 { 0.2 } else { 0.0 };
                a.push(c);
            } else {
                let notes = (0..32)
                    .map(|n| NoteView {
                        p: 48 + ((n * 7 + lane) % 24) as u8,
                        t: n as f32,
                        d: 0.5,
                        v: 0.8,
                    })
                    .collect();
                midi.push(midi_clip(
                    format!("m{lane}-{k}"),
                    lane,
                    at,
                    32.0,
                    format!("Clip {}", k + 1),
                    notes,
                ));
            }
        }
    }
    let xf = crossfades(&a);
    let mut p = ClipPainter::new(store);
    p.set_clips(SongClips::from_parts(a, midi, xf, vec![], vec![]));
    p
}

/// Draws the bench's view: lanes `first..` from `top`, `track_h` each, until `rect` is full.
pub fn paint_bench(
    cp: &mut ClipPainter,
    painter: &Painter,
    rect: Rect,
    tx: TimeX,
    scroll_y: f32,
    track_h: f32,
    tracks: usize,
) {
    let first = (scroll_y / track_h).floor().max(0.0) as usize;
    let mut lane = first;
    loop {
        let y = rect.top() + lane as f32 * track_h - scroll_y;
        if y > rect.bottom() || lane >= tracks {
            break;
        }
        let row = Rect::from_min_max(
            Pos2::new(rect.left(), y),
            Pos2::new(rect.right(), y + track_h),
        );
        let look = LaneLook {
            audible: lane % 7 != 3,
            ..LaneLook::new(color_of(lane))
        };
        cp.paint_lane(painter, lane, row, tx, look, &|_| false);
        lane += 1;
    }
}

/// The zooms the board is shown at for review: (name, pixels a second, the second at the
/// lanes' left edge). Out: the whole 8 s in 320 px; bars: as a song is worked on; in: the
/// crossfade and a warp marker up close (900 px a second, ~1.3 s in view).
pub const ZOOMS: [(&str, f64, f64); 3] =
    [("out", 40.0, 0.0), ("bars", 140.0, 0.0), ("in", 900.0, 3.2)];
/// The board's label column and its picture's width.
pub const LABEL_W: f32 = 150.0;
pub const SHOT_W: f32 = 1400.0;

/// The board's picture's size.
pub fn shot_size() -> Vec2 {
    Vec2::new(SHOT_W, board_height())
}

/// Draws the board over the whole window (the harnesses' entry: past any panel's margin).
pub fn paint_board_window(cp: &mut ClipPainter, ui: &egui::Ui, tx: TimeX) {
    cp.begin_frame();
    let rect = ui.ctx().content_rect();
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("clip board"),
    ));
    paint_board(cp, &painter, rect, tx);
}
