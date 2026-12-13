//! The clip painters: the demo board drawn at three zooms and compared with the snapshots in
//! `tests/snapshots/clips_*.png` (review them there; `UPDATE_SNAPSHOTS=1 cargo test --test
//! clips` writes them anew), and the 500 tracks × 24 clips gate: visible-only drawing and
//! waveform meshes reused while the zoom stays.

use std::time::Instant;

use egui_kittest::{Harness, SnapshotOptions};
use ripple_ui::clips::{demo, ClipPainter, TimeX};
use ripple_ui::tokens;

struct Board {
    cp: ClipPainter,
    tx: TimeX,
}

fn board(pps: f64, t0: f64, render: bool) -> Harness<'static, Board> {
    let state = Board {
        cp: demo::board(),
        tx: TimeX::new(demo::LABEL_W, t0, pps),
    };
    let mut b = Harness::builder()
        .with_size(demo::shot_size())
        .with_context_setup(tokens::apply);
    if render {
        b = b.wgpu();
    }
    let mut h = b.build_ui_state(
        |ui, b: &mut Board| {
            demo::paint_board_window(&mut b.cp, ui, b.tx);
        },
        state,
    );
    h.run();
    h
}

/// The snapshots are made on Linux's software rasteriser (llvmpipe), as CI draws them; other
/// systems' rasterisers differ by a pixel here and there, so there the board is only drawn.
#[test]
fn the_board_at_three_zooms_matches_its_snapshots() {
    let mut errors = Vec::new();
    for (name, pps, t0) in demo::ZOOMS {
        let linux = cfg!(target_os = "linux");
        let mut h = board(pps, t0, linux);
        if linux {
            let opts = SnapshotOptions::new().threshold(0.6).max_failed_pixels(200);
            if let Err(e) = h.try_snapshot_options(format!("clips_{name}"), &opts) {
                errors.push(e.to_string());
            }
        } else {
            h.run();
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn the_board_draws_every_look() {
    let mut h = board(140.0, 0.0, false);
    let s = h.state().cp.stats;
    // Every lane's clips were drawn, and their waveforms made once.
    assert!(s.clips >= 20, "{s:?}");
    assert!(s.waves_built >= 10, "{s:?}");
    h.run();
    let s2 = h.state().cp.stats;
    assert_eq!(
        s2.waves_built, s.waves_built,
        "the same view reuses every waveform"
    );
    assert!(s2.waves_reused > s.waves_reused);
}

/// A frame of the bench view: the visible lanes painted and tessellated, as egui does.
fn frame(
    cp: &mut ClipPainter,
    ctx: &egui::Context,
    i: usize,
    tx: TimeX,
    scroll: f32,
    track_h: f32,
) -> f64 {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 900.0),
        )),
        time: Some(i as f64 / 60.0),
        ..Default::default()
    };
    let t = Instant::now();
    let mut out = ctx.run_ui(input, |ui| {
        cp.begin_frame();
        let rect = ui.max_rect();
        demo::paint_bench(cp, ui.painter(), rect, tx, scroll, track_h, 500);
    });
    let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
    std::hint::black_box(prims);
    out.textures_delta.clear();
    t.elapsed().as_secs_f64() * 1e3
}

/// 500 tracks × 24 clips (half audio with fades and crossfades, half MIDI of 32 notes): a
/// scroll down through every track and back, a horizontal scroll, then zooming in and out.
/// Release builds are gated: p95 of a frame's painting and tessellation within 4 ms (the
/// machine it was written on: ~0.5 ms), and while the zoom stays, waveforms are reused.
#[test]
fn five_hundred_tracks_of_clips_draw_within_the_frame_gate() {
    let mut cp = demo::bench_clips(500, 24);
    let ctx = egui::Context::default();
    tokens::apply(&ctx);
    let frames = if cfg!(debug_assertions) { 300 } else { 600 };
    let h = 72.0;
    let max_y = 500.0 * h - 900.0;
    let mut times = Vec::new();
    // Vertical scroll, the zoom kept: after the first frame of a lane's clips, reused.
    let base = TimeX::new(0.0, 100.0, 40.0);
    for i in 0..frames {
        let f = i as f32 / frames as f32;
        let y = (1.0 - (f * std::f32::consts::TAU).cos()) / 2.0 * max_y;
        times.push(frame(&mut cp, &ctx, i, base, y, h));
    }
    let after_scroll = cp.stats;
    let n_scroll = times.len();
    // Horizontal scroll at the same zoom: meshes move, few are made.
    for i in 0..frames / 2 {
        let tx = TimeX::new(0.0, 100.0 + i as f64 * 0.05, 40.0);
        times.push(frame(&mut cp, &ctx, i, tx, max_y / 2.0, h));
    }
    let after_pan = cp.stats;
    let n_pan = times.len();
    // Zooming: every frame a new zoom, so waveforms are made each frame (the worst case).
    for i in 0..frames / 2 {
        let pps = 40.0 * 2f64.powf(2.0 * ((i as f64) / 30.0).sin());
        times.push(frame(
            &mut cp,
            &ctx,
            i,
            TimeX::new(0.0, 100.0, pps),
            max_y / 2.0,
            h,
        ));
    }
    let q = |v: &[f64]| {
        let mut v = v.to_vec();
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v[(v.len() - 1) * 95 / 100])
    };
    println!(
        "scroll p50/p95 {:?}, pan {:?}, zoom {:?}",
        q(&times[..n_scroll]),
        q(&times[n_scroll..n_pan]),
        q(&times[n_pan..])
    );
    times.sort_by(f64::total_cmp);
    let p95 = times[(times.len() - 1) * 95 / 100];
    let p50 = times[times.len() / 2];
    println!(
        "{{\"clips\":{{\"frames\":{},\"p50\":{p50:.3},\"p95\":{p95:.3},\"stats\":\"{:?}\"}}}}",
        times.len(),
        cp.stats
    );
    let built_scroll = after_scroll.waves_built;
    let reused_scroll = after_scroll.waves_reused;
    assert!(
        reused_scroll > built_scroll * 2,
        "scrolling reuses waveforms ({after_scroll:?})"
    );
    let built_pan = after_pan.waves_built - after_scroll.waves_built;
    let reused_pan = after_pan.waves_reused - after_scroll.waves_reused;
    assert!(
        reused_pan > built_pan * 3,
        "panning reuses waveforms ({after_pan:?})"
    );
    if !cfg!(debug_assertions) {
        assert!(p95 <= 4.0, "clip painting p95 {p95:.3} ms > 4 ms");
    }
}
