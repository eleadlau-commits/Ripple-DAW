//! The port of smf.js (`src/midifile/smf.rs`) against the page's own: byte for byte on the
//! files smf.js writes and the songs it reads from them (`fixtures/smf_oracle.json`, made by
//! `fixtures/smf_oracle.mjs`), and smf.test.mjs's cases.

use ripple_song::json::{parse, Value};
use ripple_ui::midifile::smf;

fn oracle() -> Value {
    parse(include_str!("fixtures/smf_oracle.json")).expect("the oracle's JSON")
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn n(v: &Value, k: &str) -> f64 {
    v.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}

fn pairs(v: &Value) -> Vec<(String, Vec<(f64, f64)>)> {
    match v {
        Value::Obj(o) => o
            .iter()
            .map(|(k, l)| {
                let pts = l
                    .as_arr()
                    .unwrap()
                    .iter()
                    .map(|p| {
                        let a = p.as_arr().unwrap();
                        (a[0].as_f64().unwrap(), a[1].as_f64().unwrap())
                    })
                    .collect();
                (k.clone(), pts)
            })
            .collect(),
        _ => Vec::new(),
    }
}

#[test]
fn writes_the_same_bytes_as_smf_js() {
    let o = oracle();
    for w in o.get("writes").and_then(Value::as_arr).unwrap() {
        let input = w.get("input").unwrap();
        let tempo = smf::Tempo::of(input.get("tempo"));
        let tracks: Vec<smf::OutTrack> = input
            .get("tracks")
            .and_then(Value::as_arr)
            .unwrap()
            .iter()
            .map(|t| smf::OutTrack {
                name: t.get("name").and_then(Value::as_str).unwrap().into(),
                channel: n(t, "channel") as u8,
                notes: t
                    .get("notes")
                    .and_then(Value::as_arr)
                    .unwrap()
                    .iter()
                    .map(|x| (n(x, "p"), n(x, "t"), n(x, "d"), n(x, "v")))
                    .collect(),
                cc: t.get("cc").map(pairs).unwrap_or_default(),
            })
            .collect();
        let name = input.get("name").and_then(Value::as_str).unwrap();
        let bytes = smf::write_smf(name, &tempo, &tracks);
        assert_eq!(
            hex(&bytes),
            w.get("bytes").and_then(Value::as_str).unwrap(),
            "{name}"
        );
    }
}

/// A part as smf.js's JSON has it.
fn part_json(p: &smf::Part) -> String {
    let mut v = p.to_value();
    if let Value::Obj(o) = &mut v {
        o.insert("channel", Value::Num(p.channel as f64));
    }
    v.to_json()
}

#[test]
fn reads_files_as_smf_js_does() {
    let o = oracle();
    for r in o.get("reads").and_then(Value::as_arr).unwrap() {
        let bytes = unhex(r.get("bytes").and_then(Value::as_str).unwrap());
        let want = r.get("song").unwrap();
        let got = smf::smf_to_song(&smf::parse_smf(&bytes).unwrap(), "file");
        assert_eq!(
            got.tempo.as_ref().map(Value::to_json),
            want.get("tempo").map(Value::to_json)
        );
        assert_eq!(got.notes as f64, n(want, "notes"));
        let wt = want.get("tracks").and_then(Value::as_arr).unwrap();
        assert_eq!(got.tracks.len(), wt.len());
        for (g, w) in got.tracks.iter().zip(wt) {
            // smf.js's key order: name, channel, notes, cc, first, last.
            let mut w = w.clone();
            if let Value::Obj(o) = &mut w {
                let ch = o.remove("channel").map(|x| x.1).unwrap();
                o.insert("channel", ch);
            }
            assert_eq!(part_json(g), w.to_json());
        }
        let ww: Vec<String> = want
            .get("warnings")
            .and_then(Value::as_arr)
            .unwrap()
            .iter()
            .map(|x| x.as_str().unwrap().to_string())
            .collect();
        assert_eq!(got.warnings, ww);
    }
}

#[test]
fn exports_a_clip_a_track_and_the_song_as_smf_js_does() {
    let o = oracle();
    let mut room = o.get("room").cloned().unwrap();
    if let Value::Obj(r) = &mut room {
        r.insert("midi", o.get("clips").cloned().unwrap());
    }
    let clips = smf::Clip::all_of(&room);
    assert_eq!(clips.len(), 3);
    let tracks: Vec<smf::TrackInfo> = o
        .get("tracks")
        .and_then(Value::as_arr)
        .unwrap()
        .iter()
        .map(|t| smf::TrackInfo {
            name: t.get("name").and_then(Value::as_str).unwrap().into(),
            drums: t.get("instrumentKind").and_then(Value::as_str) == Some("drums"),
        })
        .collect();
    for e in o.get("exports").and_then(Value::as_arr).unwrap() {
        let w = e.get("what").unwrap();
        let what = match w.get("kind").and_then(Value::as_str).unwrap() {
            "song" => smf::What::Song,
            "track" => smf::What::Track(n(w, "lane") as usize),
            _ => smf::What::Clip(w.get("id").and_then(Value::as_str).unwrap().into()),
        };
        let out = smf::midi_export(&what, &room, &clips, &tracks).expect("something to write");
        assert_eq!(out.name, e.get("name").and_then(Value::as_str).unwrap());
        let bytes = smf::write_smf(&out.name, &out.tempo, &out.tracks);
        assert_eq!(
            hex(&bytes),
            e.get("bytes").and_then(Value::as_str).unwrap(),
            "{what:?}"
        );
    }
    assert!(smf::midi_export(&smf::What::Track(0), &room, &clips, &tracks).is_none());
}

// ---- smf.test.mjs ----

fn vlq(mut v: u32) -> Vec<u8> {
    let mut o = vec![(v & 0x7f) as u8];
    loop {
        v >>= 7;
        if v == 0 {
            break;
        }
        o.insert(0, ((v & 0x7f) | 0x80) as u8);
    }
    o
}

fn chunk(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut o = id.to_vec();
    o.extend((body.len() as u32).to_be_bytes());
    o.extend(body);
    o
}

fn file(format: u16, division: u16, tracks: &[Vec<u8>]) -> Vec<u8> {
    let mut head = vec![0, format as u8, 0, tracks.len() as u8];
    head.extend(division.to_be_bytes());
    let mut o = chunk(b"MThd", &head);
    for t in tracks {
        o.extend(chunk(b"MTrk", t));
    }
    o
}

fn type0() -> Vec<u8> {
    let mut t = vec![0, 0xff, 0x03, 4, b'R', b'i', b'f', b'f'];
    t.extend([0, 0xff, 0x51, 3, 0x09, 0x27, 0xc0]); // 100 bpm
    t.extend([0, 0xff, 0x58, 4, 3, 2, 24, 8]); // 3/4
    t.extend([0, 0x90, 60, 100, 0, 64, 90, 0, 0x99, 36, 120]);
    t.extend(vlq(48));
    t.extend([0x89, 36, 0]);
    t.extend(vlq(48));
    t.extend([0x90, 60, 0, 0, 64, 0, 0, 0xb0, 1, 64]);
    t.extend(vlq(96));
    t.extend([0xe0, 0, 0x60]);
    t.extend(vlq(192));
    t.extend([0xff, 0x51, 3, 0x07, 0xa1, 0x20, 0, 0xff, 0x2f, 0]);
    file(0, 96, &[t])
}

#[test]
fn a_type_0_files_channels_become_tracks_with_its_tempo_and_meter() {
    let smf = smf::parse_smf(&type0()).unwrap();
    assert_eq!(smf.format, 0);
    assert_eq!(smf.ppq, Some(96));
    let s = smf::smf_to_song(&smf, "riff");
    assert_eq!(
        s.tempo.unwrap().to_json(),
        r#"{"bpm":100,"beats":3,"unit":4,"ramp":false,"points":[{"b":4,"bpm":120}],"sigs":[]}"#
    );
    assert_eq!(s.tracks.len(), 2);
    assert_eq!(s.tracks[0].name, "Riff 1");
    assert_eq!(s.tracks[1].name, "Riff 10");
    assert_eq!(s.tracks[0].notes, [(60, 0.0, 1.0, 100), (64, 0.0, 1.0, 90)]);
    assert_eq!(s.tracks[1].notes, [(36, 0.0, 0.5, 120)]);
    assert_eq!(s.tracks[1].channel, 9);
    assert_eq!(s.tracks[0].cc[0], ("cc1".to_string(), vec![(1.0, 64.0)]));
    assert_eq!(
        s.tracks[0].cc[1],
        ("bend".to_string(), vec![(2.0, ((0x60 << 7) - 8192) as f64)])
    );
    assert_eq!(s.notes, 3);
}

#[test]
fn a_seven_eight_file_lands_on_its_bars_and_odd_bottoms_say_so() {
    let mut t = vec![
        0, 0xff, 0x51, 3, 0x07, 0xa1, 0x20, 0, 0xff, 0x58, 4, 7, 3, 12, 8,
    ];
    for i in 0..4 {
        t.extend(vlq(if i > 0 { 336 - 48 } else { 0 }));
        t.extend([0x90, 60, 100]);
        t.extend(vlq(48));
        t.extend([0x80, 60, 0]);
    }
    t.extend([0, 0xff, 0x2f, 0]);
    let bytes = file(0, 96, &[t]);
    let s = smf::smf_to_song(&smf::parse_smf(&bytes).unwrap(), "odd");
    assert!(s.warnings.is_empty());
    let notes: Vec<f64> = s.tracks[0].notes.iter().map(|n| n.1).collect();
    assert_eq!(notes, [0.0, 3.5, 7.0, 10.5]);
    let mut smf = smf::parse_smf(&bytes).unwrap();
    smf.sigs = vec![smf::SigEvent {
        tick: 0,
        num: 7,
        den: 32.0,
    }];
    assert_eq!(
        smf::smf_to_song(&smf, "odd").warnings,
        ["7/32 is kept as 7/16"]
    );
}

#[test]
fn controller_lines_become_values_every_32nd() {
    assert_eq!(
        smf::controller_steps(&[(0.0, 0.0), (1.0, 0.0)]),
        [(0.0, 0.0)]
    );
    let s = smf::controller_steps(&[(0.0, 0.0), (1.0, 127.0)]);
    assert_eq!(s[0].1, 0.0);
    assert_eq!(s.last().unwrap().1, 127.0);
    assert!(s.len() >= 32 && s.len() <= 34);
}

#[test]
fn a_ramp_comes_back_as_a_ramp() {
    let tempo = smf::Tempo::of(Some(
        &parse(r#"{"bpm":90,"beats":4,"ramp":true,"points":[{"b":64,"bpm":140},{"b":128,"bpm":140,"ramp":true},{"b":256,"bpm":100}]}"#)
            .unwrap(),
    ));
    let bytes = smf::write_smf(
        "x",
        &tempo,
        &[smf::OutTrack {
            name: "x".into(),
            channel: 0,
            notes: vec![(60.0, 0.0, 1.0, 99.0)],
            cc: vec![],
        }],
    );
    let back = smf::smf_to_song(&smf::parse_smf(&bytes).unwrap(), "x");
    let t = back.tempo.unwrap();
    assert_eq!(t.get("ramp"), Some(&Value::Bool(true)));
    assert_eq!(
        t.get("points").unwrap().to_json(),
        r#"[{"b":64,"bpm":140},{"b":128,"bpm":140,"ramp":true},{"b":256,"bpm":100}]"#
    );
}

#[test]
fn what_isnt_a_midi_file_says_so() {
    assert_eq!(smf::parse_smf(&[1, 2, 3]).unwrap_err(), "not a MIDI file");
    assert!(smf::parse_smf(&file(2, 96, &[vec![0, 0xff, 0x2f, 0]]))
        .unwrap_err()
        .contains("type 2"));
    assert!(smf::is_midi_name("Song.MID"));
    assert!(!smf::is_midi_name("song.wav"));
    assert_eq!(smf::base_name("groove.mid"), "groove");
    assert_eq!(smf::file_name("A/B: c"), "A B c.mid");
    assert_eq!(smf::file_name("  "), "MIDI.mid");
}
