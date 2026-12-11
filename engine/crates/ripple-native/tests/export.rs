//! Exports through the desktop engine: rendered straight into the page's bytes, master passes
//! streamed and measured, the song built a step at a time.

use ripple_native::export::{
    export_path, list_project, project_path, render_export, render_export_stems, write_export,
    write_project, OfflineBuild, Rendered,
};
use ripple_native::{config, Backend, Msg};
use serde_json::json;

fn msg(v: serde_json::Value) -> Msg {
    serde_json::from_value(v).expect("a message the page sends")
}

/// A few seconds of a song: a noisy, loud-ish clip on two tracks, panned.
fn song() -> (Backend, Vec<Msg>) {
    let (mut b, _live) = Backend::new(config(256));
    let mut seed = 3u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * 0.3
    };
    let l: Vec<f32> = (0..96_000)
        .map(|i| noise() + 0.2 * (i as f32 * 0.05).sin())
        .collect();
    let r: Vec<f32> = l.iter().map(|x| x * 0.7).collect();
    let id = b.add_sample(l, r);
    let messages = vec![
        msg(
            json!({ "type": "clip", "track": 0, "clip": 1, "sample": id, "start": 0, "offset": 0, "len": 96000, "gain": 1, "fadeIn": 0, "fadeOut": 0 }),
        ),
        msg(
            json!({ "type": "clip", "track": 1, "clip": 2, "sample": id, "start": 24000, "offset": 0, "len": 72000, "gain": 0.5, "fadeIn": 100, "fadeOut": 100 }),
        ),
        msg(json!({ "type": "pan", "track": 1, "pan": 0.5 })),
    ];
    (b, messages)
}

fn chain(drive: f32) -> Vec<Msg> {
    vec![
        msg(
            json!({ "type": "masterfx", "eq": { "on": true, "mid": 1 }, "comp": { "on": true, "threshold": -12, "ratio": 2, "attack": 10, "release": 200, "knee": 6, "makeup": 0 }, "limiter": { "on": true, "gain": drive, "ceiling": -1, "release": 100 } }),
        ),
        msg(json!({ "type": "master", "gain": 1 })),
    ]
}

#[test]
fn an_export_renders_into_the_pages_bytes_as_the_vectors_had_it() {
    let (mut b, messages) = song();
    let (_s1, mut e1) = b.offline(messages, 0);
    let (l, r) = ripple_native::render(&mut e1, 100_000, |_| {});
    let (_, messages) = song();
    let (_s2, mut e2) = b.offline(messages, 0);
    let mut seen = Vec::new();
    let out = render_export(&mut e2, 100_000, |p| seen.push(p));
    assert_eq!(out.frames(), 100_000);
    let (mut gl, mut gr) = (vec![0.0f32; 100_000], vec![0.0f32; 100_000]);
    out.read(0, 0, &mut gl);
    out.read(1, 0, &mut gr);
    assert_eq!(gl, l);
    assert_eq!(gr, r);
    assert_eq!(seen.last(), Some(&1.0));
    let bytes = out.into_bytes();
    assert_eq!(bytes.len(), 4 + 8 * 100_000);
    assert_eq!(u32::from_le_bytes(bytes[..4].try_into().unwrap()), 100_000);
    assert_eq!(
        f32::from_le_bytes(bytes[4 + 4 * 30_000..4 + 4 * 30_001].try_into().unwrap()),
        l[30_000]
    );
    assert!(Rendered::from_bytes(bytes).is_some());
    assert!(Rendered::from_bytes(vec![1, 0, 0, 0]).is_none());
}

#[test]
fn a_master_pass_streams_and_measures_as_the_whole_render_would() {
    let (mut b, messages) = song();
    let (_s, mut e) = b.offline(messages, 0);
    let mut out = render_export(&mut e, 100_000, |_| {});
    let (mut l, mut r) = (vec![0.0f32; 100_000], vec![0.0f32; 100_000]);
    out.read(0, 0, &mut l);
    out.read(1, 0, &mut r);
    // The browser's way: the whole render through a fresh master, then measured whole.
    let (mut mb, mut me) = Backend::new(ripple_engine::Config {
        max_block: 4096,
        tracks: 1,
        clips_per_track: 1,
        queue: 64,
        record_buffer: 0,
        max_latency: 0,
        returns: 0,
        voices: 16,
        workers: 0,
    });
    for m in chain(6.0) {
        mb.handle(m);
    }
    let (mut wl, mut wr) = (l.clone(), r.clone());
    me.master_offline(&mut wl, &mut wr);
    let (lufs, tp) = ripple_engine::master::analyse(&wl, &wr);
    // Measured only: the render stays as it was.
    let m = out.master_pass(chain(6.0), false);
    assert_eq!((m.lufs, m.true_peak), (lufs, tp));
    let mut again = vec![0.0f32; 100_000];
    out.read(0, 0, &mut again);
    assert_eq!(again, l, "a measuring pass leaves the render alone");
    // A louder drive measures louder.
    assert!(out.master_pass(chain(12.0), false).lufs > m.lufs + 1.0);
    // Kept: the render is now the mastered one, measured the same.
    let kept = out.master_pass(chain(6.0), true);
    assert_eq!(kept, m);
    out.read(0, 0, &mut again);
    assert_eq!(again, wl);
    assert_eq!(out.measure(), m);
}

#[test]
fn normalizing_puts_the_peak_at_minus_a_third_of_a_db() {
    let (mut b, messages) = song();
    let (_s, mut e) = b.offline(messages, 0);
    let mut out = render_export(&mut e, 50_000, |_| {});
    let m = out.measure();
    let n = out.normalize(m);
    assert!((20.0 * n.peak.log10() + 0.3).abs() < 1e-3, "{}", n.peak);
    assert!((n.lufs - m.lufs - 20.0 * (n.peak / m.peak).log10()).abs() < 0.01);
}

#[test]
fn an_offline_song_built_in_steps_is_the_same_song() {
    let (mut b, messages) = song();
    let (_s1, mut e1) = b.offline(messages, 500);
    let whole = render_export(&mut e1, 20_000, |_| {}).into_bytes();
    let (_, messages) = song();
    let mut build = OfflineBuild::new(b.offline_parts(), messages, 500);
    let mut steps = 1;
    while !build.step(std::time::Duration::ZERO) {
        steps += 1;
    }
    assert_eq!(steps, 3, "one message a step with no time to spare");
    let (_s2, mut e2) = build.finish();
    assert_eq!(render_export(&mut e2, 20_000, |_| {}).into_bytes(), whole);
}

#[test]
fn stems_render_in_one_pass_and_add_up_to_the_master() {
    let (b, messages) = song();
    let mut build = OfflineBuild::new(b.offline_parts(), messages, 0).with_stems(vec![0, 1]);
    while !build.step(std::time::Duration::from_secs(1)) {}
    let (_s, mut e) = build.finish();
    let (master, stems) = render_export_stems(&mut e, 50_000, |_| {});
    assert_eq!(stems.len(), 2);
    let read = |x: &Rendered, ch| {
        let mut v = vec![0.0f32; 50_000];
        x.read(ch, 0, &mut v);
        v
    };
    for ch in 0..2 {
        let (m, a, c) = (read(&master, ch), read(&stems[0], ch), read(&stems[1], ch));
        let worst = (0..50_000)
            .map(|i| (m[i] - a[i] - c[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-5, "channel {ch}: {worst}");
        // Track 1 starts at 24000: its stem is silent before.
        assert!(c[..24_000].iter().all(|&x| x == 0.0));
        assert!(c[30_000..].iter().any(|&x| x != 0.0));
    }
}

#[test]
fn exports_go_into_the_songs_folder_without_replacing_a_file() {
    let base = std::env::temp_dir().join(format!("ripple-export-{}", std::process::id()));
    let p = export_path(&base, "My: Song?", "Bass/Gtr.wav").unwrap();
    assert_eq!(
        p,
        base.join("My  Song").join("Exports").join("Bass Gtr.wav")
    );
    assert!(export_path(&base, "", "..").is_none());
    assert_eq!(
        export_path(&base, "", "a.wav").unwrap(),
        base.join("Untitled").join("Exports").join("a.wav")
    );
    let first = write_export(&p, b"one").unwrap();
    let second = write_export(&p, b"two").unwrap();
    assert_eq!(first, p);
    assert_eq!(second, p.with_file_name("Bass Gtr 2.wav"));
    assert_eq!(std::fs::read(&first).unwrap(), b"one");
    // Frozen tracks' recordings go into the song's Frozen folder; no other folder is written.
    assert_eq!(
        project_path(&base, "My Song", "Frozen", "Bass.wav").unwrap(),
        base.join("My Song").join("Frozen").join("Bass.wav")
    );
    // Separated stems into its Stems folder.
    assert_eq!(
        project_path(&base, "My Song", "Stems", "Song (Vocals).wav").unwrap(),
        base.join("My Song").join("Stems").join("Song (Vocals).wav")
    );
    assert!(project_path(&base, "My Song", "..", "x.wav").is_none());
    assert!(project_path(&base, "My Song", "Samples", "x.wav").is_none());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn versions_live_in_the_song_folder_and_travel_with_it() {
    let base = std::env::temp_dir().join(format!("ripple-versions-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    assert!(list_project(&base, "Night Bus", "Versions").is_empty());
    let v = project_path(&base, "Night Bus", "Versions", "1 Before.version.json").unwrap();
    assert_eq!(
        v,
        base.join("Night Bus")
            .join("Versions")
            .join("1 Before.version.json")
    );
    write_project(&v, b"{}").unwrap();
    write_project(&v, b"{\"name\":\"Before\"}").unwrap(); // replaced, not " 2"
    let m = project_path(&base, "Night Bus", "Versions", "m-1.media").unwrap();
    write_project(&m, b"RIFF").unwrap();
    assert_eq!(
        list_project(&base, "Night Bus", "Versions"),
        vec!["1 Before.version.json".to_string(), "m-1.media".to_string()]
    );
    assert!(list_project(&base, "Night Bus", "Samples").is_empty());
    // Copy the song's folder somewhere else: its versions are there.
    let other = base.join("elsewhere");
    let from = base.join("Night Bus").join("Versions");
    let to = other.join("Night Bus").join("Versions");
    std::fs::create_dir_all(&to).unwrap();
    for e in std::fs::read_dir(&from).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
    }
    assert_eq!(list_project(&other, "Night Bus", "Versions").len(), 2);
    let back = project_path(&other, "Night Bus", "Versions", "1 Before.version.json").unwrap();
    assert_eq!(std::fs::read(back).unwrap(), b"{\"name\":\"Before\"}");
    let _ = std::fs::remove_dir_all(&base);
}
