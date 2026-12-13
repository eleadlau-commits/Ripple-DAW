//! cargo run --release -p ripple-song --example bench: what song edits cost.

use std::time::Instant;

use ripple_song::json::parse;
use ripple_song::Song;

const NOW: f64 = 1_765_000_000_000.0;

fn time(name: &str, n: usize, f: impl FnOnce()) {
    let t = Instant::now();
    f();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{name:<44} {ms:>9.2} ms  {:>8.2} µs each",
        ms * 1000.0 / n as f64
    );
}

fn main() {
    let mut s = Song::new_song("Bench", NOW, 1);
    let clips: Vec<_> = (0..12_000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"addClip","lane":{},"at":{},"media":"m-{}","seconds":2,"now":{}}}"#,
                i % 64,
                (i / 64) * 2,
                i % 32,
                NOW + i as f64
            ))
            .unwrap()
        })
        .collect();
    time("add 12,000 audio clips, one step each", 12_000, || {
        for c in &clips {
            s.apply(c).unwrap();
        }
    });
    let ids: Vec<String> = s
        .items()
        .iter()
        .map(|i| i.get("id").unwrap().as_str().unwrap().to_string())
        .collect();
    let moves: Vec<_> = ids
        .iter()
        .take(12_000)
        .map(|id| {
            parse(&format!(
                r#"{{"cmd":"moveClip","id":"{id}","at":5,"lane":3}}"#
            ))
            .unwrap()
        })
        .collect();
    time("move 12,000 clips, one step each", 12_000, || {
        for c in &moves {
            s.apply(c).unwrap();
        }
    });
    time("undo 200 steps", 200, || {
        for _ in 0..200 {
            s.undo();
        }
    });
    time("redo 200 steps", 200, || {
        for _ in 0..200 {
            s.redo();
        }
    });
    let mut m = Song::new_song("Bench", NOW, 1);
    let midi: Vec<_> = (0..12_000).map(|i| parse(&format!(r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1}},{{"p":64,"t":1,"d":1}}],"now":{}}}"#, i % 64, (i / 64) * 2, NOW + i as f64)).unwrap()).collect();
    time("add 12,000 MIDI clips, one step each", 12_000, || {
        for c in &midi {
            m.apply(c).unwrap();
        }
    });
    // M29 W1: Track Delay on a 500-track song (every track named, as songs have them).
    let mut d = Song::new_song("Bench", NOW, 1);
    let named = (0..500)
        .map(|l| format!(r#"{{"lane":{l},"name":"Track {l}","gain":0.8}}"#))
        .collect::<Vec<_>>()
        .join(",");
    d.apply(
        &parse(&format!(
            r#"{{"cmd":"updateRoom","changes":{{"tracks":[{named}]}}}}"#
        ))
        .unwrap(),
    )
    .unwrap();
    let delays: Vec<_> = (0..5_000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setTrackDelay","lane":{},"ms":{}}}"#,
                (i * 37) % 500,
                (i % 41) as f64 - 20.0
            ))
            .unwrap()
        })
        .collect();
    time(
        "set 5,000 Track Delays (500 tracks), a step each",
        5_000,
        || {
            for c in &delays {
                d.apply(c).unwrap();
            }
        },
    );
    let mut text = String::new();
    time("save the 12,000-clip song", 1, || text = s.save(NOW));
    println!("  ({} bytes)", text.len());
    time("open it", 1, || {
        Song::open(&text, NOW, 1).unwrap();
    });
    tracks();
    devices();
    instruments();
    clip_edits();
    time_family();
    groove_rows();
    returns_family();
    rec_rows();
    place_family();
    last_family();
}

/// The track family (M29 songtracks) in a 500-track song: each a step of its own.
fn tracks() {
    let mut t = Song::new_song("Tracks", NOW, 1);
    let named: Vec<String> = (0..500)
        .map(|l| format!(r#"{{"cmd":"setTrack","lane":{l},"changes":{{"name":"T{l}"}}}}"#))
        .collect();
    time("500 tracks named, one step each", 500, || {
        for c in &named {
            t.apply_json(c).unwrap();
        }
    });
    let run = |t: &mut Song, name: &str, cmd: &str, n: usize| {
        let c = parse(cmd).unwrap();
        time(name, n, || {
            for _ in 0..n {
                t.apply(&c).unwrap();
                t.undo();
            }
        });
    };
    run(
        &mut t,
        "500 tracks: Volume (setTrack), and undo",
        r#"{"cmd":"setTrack","lane":40,"changes":{"gain":0.5}}"#,
        100,
    );
    run(
        &mut t,
        "500 tracks: Audio To a group, and undo",
        r#"{"cmd":"setTrack","lane":40,"changes":{"output":20}}"#,
        100,
    );
    run(
        &mut t,
        "500 tracks: insert a track, and undo",
        r#"{"cmd":"insertTrack","lane":10}"#,
        20,
    );
    run(
        &mut t,
        "500 tracks: move a track, and undo",
        r#"{"cmd":"moveTracks","lanes":[3],"to":400}"#,
        20,
    );
    run(
        &mut t,
        "500 tracks: group 10, and undo",
        r#"{"cmd":"groupTracks","lanes":[20,21,22,23,24,25,26,27,28,29]}"#,
        20,
    );
    run(
        &mut t,
        "500 tracks: delete a track, and undo",
        r#"{"cmd":"deleteTracks","lanes":[100]}"#,
        20,
    );
    // check-lite's big set (every other track an instrument with a MIDI clip), as the page
    // makes these edits: the command, the ops its copy replays (as JSON), and undo with its ops.
    let mut b = Song::new_song("Big", NOW, 1);
    let synth = r#"{"osc":"saw","cutoff":0.7,"res":0.2,"env":{"a":0.01,"d":0.3,"s":0.6,"r":0.4},"lfo":{"rate":2,"depth":0},"voices":8,"glide":0,"unison":{"n":1,"detune":0.1}}"#;
    let list: Vec<String> = (0..500)
        .map(|l| {
            if l % 2 == 1 {
                format!(r#"{{"lane":{l},"name":"T{l}","instrument":"synth","synth":{synth}}}"#)
            } else {
                format!(r#"{{"lane":{l},"name":"T{l}"}}"#)
            }
        })
        .collect();
    b.apply_json(&format!(
        r#"{{"cmd":"updateRoom","changes":{{"tracks":[{}]}}}}"#,
        list.join(",")
    ))
    .unwrap();
    for l in (1..500).step_by(2) {
        b.apply_json(&format!(
            r#"{{"cmd":"addMidiClip","lane":{l},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1,"v":100}}]}}"#,
            l % 8
        ))
        .unwrap();
    }
    b.set_logging(true);
    for (name, cmd) in [
        (
            "big set: insert a track + the page's ops, undo",
            r#"{"cmd":"insertTrack","lane":3}"#,
        ),
        (
            "big set: group 10 + the page's ops, undo",
            r#"{"cmd":"groupTracks","lanes":[10,11,12,13,14,15,16,17,18,19]}"#,
        ),
    ] {
        let c = parse(cmd).unwrap();
        let mut bytes = 0;
        time(name, 20, || {
            for _ in 0..20 {
                b.apply(&c).unwrap();
                bytes = ripple_song::song::ops_json(&b.take_log()).len();
                b.undo();
                ripple_song::song::ops_json(&b.take_log());
            }
        });
        println!("  ({bytes} bytes of ops)");
    }
}

// Device chains (src/devices, M29), with the small registry (the page's asks the page's
// normalisers, so its own costs more): 64 tracks of 8 devices, a rack on each.
fn devices() {
    ripple_song::devices::set_registry(std::rc::Rc::new(
        ripple_song::devices::simple::Simple::default(),
    ));
    let mut d = Song::new_song("Bench", NOW, 1);
    let cmds = |f: &dyn Fn(usize) -> String, n: usize| -> Vec<_> {
        (0..n).map(|i| parse(&f(i)).unwrap()).collect()
    };
    const KINDS: [&str; 4] = ["saturator", "reverb", "eq", "comp"];
    let inserts = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"insertDevice","lane":{},"kind":"{}"}}"#,
                i % 64,
                KINDS[(i / 64) % 4]
            )
        },
        64 * 6,
    );
    time(
        "insert 384 devices on 64 tracks, one step each",
        inserts.len(),
        || {
            for c in &inserts {
                d.apply(c).unwrap();
            }
        },
    );
    let racks = cmds(
        &|i| format!(r#"{{"cmd":"insertDevice","lane":{i},"kind":"rack"}}"#),
        64,
    );
    let fill = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"insertDevice","lane":{i},"kind":"reverb","into":{{"rack":"rack","chain":0}}}}"#
            )
        },
        64,
    );
    for c in racks.iter().chain(&fill) {
        d.apply(c).unwrap();
    }
    let sets = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"setDevice","lane":{},"id":"saturator","changes":{{"drive":{}}}}}"#,
                i % 64,
                i % 30
            )
        },
        2_000,
    );
    time(
        "set a device 2,000 times (knob drags' ends)",
        sets.len(),
        || {
            for c in &sets {
                d.apply(c).unwrap();
            }
        },
    );
    let maps = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"mapMacro","lane":{},"rack":"rack","macro":{},"device":"reverb-2","field":"size"}}"#,
                i % 64,
                i / 64
            )
        },
        512,
    );
    time("map 512 macros", maps.len(), || {
        for c in &maps {
            d.apply(c).unwrap();
        }
    });
    let moves = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"placeDevice","lane":{},"id":"eq","index":{}}}"#,
                i % 64,
                i % 7
            )
        },
        1_000,
    );
    time("move a device 1,000 times", moves.len(), || {
        for c in &moves {
            d.apply(c).unwrap();
        }
    });
    let deletes = cmds(
        &|i| format!(r#"{{"cmd":"deleteDevice","lane":{i},"id":"rack"}}"#),
        64,
    );
    time("delete 64 racks", deletes.len(), || {
        for c in &deletes {
            d.apply(c).unwrap();
        }
    });
    time("undo 200 device steps", 200, || {
        for _ in 0..200 {
            d.undo();
        }
    });
}

/// The clip and time edits (src/cmd/clips.rs, time.rs; M29 songclips) in a 12,000-clip song.
fn clip_edits() {
    let mut s = Song::new_song("Bench", NOW, 1);
    for i in 0..12_000 {
        s.apply(
            &parse(&format!(
                r#"{{"cmd":"addClip","lane":{},"at":{},"media":"m-{}","seconds":2,"now":{}}}"#,
                i % 64,
                (i / 64) * 2,
                i % 32,
                NOW + i as f64
            ))
            .unwrap(),
        )
        .unwrap();
    }
    for i in 0..2_000 {
        s.apply(&parse(&format!(r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1}}]}}"#, 64 + i % 32, (i / 32) * 2)).unwrap()).unwrap();
    }
    let ids: Vec<(String, f64)> = s
        .items()
        .iter()
        .map(|i| {
            (
                i.get("id").unwrap().as_str().unwrap().to_string(),
                i.get("at").unwrap().as_f64().unwrap(),
            )
        })
        .collect();
    let cmds = |f: &dyn Fn(&str, f64) -> String| -> Vec<_> {
        ids.iter()
            .step_by(6)
            .take(2_000)
            .map(|(id, at)| parse(&f(id, *at)).unwrap())
            .collect()
    };
    let run = |s: &mut Song, name: &str, list: &[ripple_song::Value]| {
        time(name, list.len(), || {
            for c in list {
                s.apply(c).unwrap();
            }
        });
    };
    run(
        &mut s,
        "split 2,000 audio clips (12,000), one step each",
        &cmds(&|id, at| format!(r#"{{"cmd":"splitClip","id":"{id}","t":{}}}"#, at + 1.0)),
    );
    run(
        &mut s,
        "copy 2,000 audio clips",
        &cmds(&|id, at| format!(r#"{{"cmd":"copyClip","id":"{id}","at":{}}}"#, at + 7.0)),
    );
    run(
        &mut s,
        "resize 2,000 audio clips",
        &cmds(&|id, at| {
            format!(
                r#"{{"cmd":"resizeClip","id":"{id}","edge":"start","t":{}}}"#,
                at + 0.25
            )
        }),
    );
    run(
        &mut s,
        "2,000 warp markers",
        &cmds(&|id, _| format!(r#"{{"cmd":"addWarpMarker","id":"{id}","s":0.5}}"#)),
    );
    let msplit: Vec<_> = s
        .room()
        .get("midi")
        .unwrap()
        .as_arr()
        .unwrap()
        .iter()
        .map(|c| {
            parse(&format!(
                r#"{{"cmd":"splitClip","id":"{}","t":{}}}"#,
                c.get("id").unwrap().as_str().unwrap(),
                c.get("at").unwrap().as_f64().unwrap() + 1.0
            ))
            .unwrap()
        })
        .collect();
    run(&mut s, "split 2,000 MIDI clips", &msplit);
    let one = |c: &str| vec![parse(c).unwrap()];
    run(
        &mut s,
        "Insert Time across all (16,000 clips)",
        &one(r#"{"cmd":"editTime","kind":"insert","a":10,"b":12}"#),
    );
    run(
        &mut s,
        "Duplicate Time across all",
        &one(r#"{"cmd":"editTime","kind":"duplicate","a":20,"b":24}"#),
    );
    run(
        &mut s,
        "Delete Time across all",
        &one(r#"{"cmd":"editTime","kind":"delete","a":30,"b":34}"#),
    );
    time("undo 200 of them", 200, || {
        for _ in 0..200 {
            s.undo();
        }
    });
}

/// M29 songtime: the song's time, Session View and automation (time.rs, session.rs,
/// automation.rs) in a 500-track song with 2,000 MIDI clips.
fn time_family() {
    let mut s = Song::new_song("Bench", NOW, 1);
    let mut setup =
        vec![r#"{"cmd":"set","target":"room","path":["tracks"],"value":[]}"#.to_string()];
    for l in 0..500 {
        setup.push(format!(
            r#"{{"cmd":"insert","target":"room","path":["tracks"],"index":{l},"value":{{"lane":{l},"name":"T{l}","devices":[{{"id":"eq","kind":"eq","on":false}},{{"id":"comp","kind":"comp","on":false}}]}}}}"#
        ));
    }
    for i in 0..2000 {
        setup.push(format!(
            r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1}}]}}"#,
            i % 500,
            (i / 500) * 2
        ));
    }
    for c in &setup {
        s.apply(&parse(c).unwrap()).unwrap();
    }
    let auto: Vec<_> = (0..2000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setAutomation","lane":{},"key":"gain","points":[[0,1],[{},0.5,0.3]]}}"#,
                (i * 7) % 500,
                1 + i % 9
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 2,000 automation edits", 2000, || {
        for c in &auto {
            s.apply(c).unwrap();
        }
    });
    let tempo: Vec<_> = (0..200)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setTempo","changes":{{"bpm":{}}}}}"#,
                100 + i % 40
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 200 tempo changes (keep beats)", 200, || {
        for c in &tempo {
            s.apply(c).unwrap();
        }
    });
    let loops: Vec<_> = (0..2000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setLoop","changes":{{"start":{},"end":{},"on":true}}}}"#,
                i % 8,
                8 + i % 8
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 2,000 loop edits", 2000, || {
        for c in &loops {
            s.apply(c).unwrap();
        }
    });
    let sc: Vec<_> = (0..1000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"newSlot","lane":{},"scene":"scene-{}","kind":"midi"}}"#,
                i % 500,
                1 + i % 8
            ))
            .unwrap()
        })
        .collect();
    time("500 tracks: 1,000 new MIDI slots", 1000, || {
        for c in &sc {
            s.apply(c).unwrap();
        }
    });
}

/// The groove pool (cmd/groove.rs): a 64-note clip played under an extracted groove (what the
/// page asks for each grooved clip it shows), 1,000 times; extract and commit as steps.
fn groove_rows() {
    use ripple_song::cmd::groove::query;
    let mut s = Song::new_song("Grooves", NOW, 1);
    let notes: Vec<String> = (0..64)
        .map(|i| {
            format!(
                r#"{{"p":{},"t":{},"d":0.2,"v":{}}}"#,
                36 + i % 12,
                f64::from(i) * 0.25 + 0.01 * f64::from(i % 3),
                60 + i % 60
            )
        })
        .collect();
    let clip = s
        .apply(
            &parse(&format!(
                r#"{{"cmd":"addMidiClip","lane":0,"at":0,"len":8,"notes":[{}]}}"#,
                notes.join(",")
            ))
            .unwrap(),
        )
        .unwrap();
    let id = clip.get("id").unwrap().as_str().unwrap().to_string();
    let mut gid = String::new();
    time("extract a groove from a 64-note clip", 1, || {
        let g = s
            .apply(&parse(&format!(r#"{{"cmd":"extractGroove","id":"{id}"}}"#)).unwrap())
            .unwrap();
        gid = g.get("id").unwrap().as_str().unwrap().to_string();
    });
    let pool = s.room().get("groove").unwrap().to_json();
    let q = parse(&format!(
        r#"{{"q":"notes","groove":"{gid}","pool":{pool},"b0":0,"notes":[{}]}}"#,
        notes.join(",")
    ))
    .unwrap();
    time("play 64 notes under it, 1,000 clips", 1_000, || {
        for _ in 0..1_000 {
            query(&q).unwrap();
        }
    });
    s.apply(
        &parse(&format!(
            r#"{{"cmd":"setClipGroove","id":"{id}","groove":"{gid}"}}"#
        ))
        .unwrap(),
    )
    .unwrap();
    time("commit it", 1, || {
        s.apply(&parse(&format!(r#"{{"cmd":"commitGroove","id":"{id}"}}"#)).unwrap())
            .unwrap();
    });
}

// A track's own instrument (src/devices/inst.rs, M30 songinst), with the small registry: 64
// instrument tracks inserted (Insert MIDI track), their instruments switched, pads loaded,
// presets and modulator maps, each its own step.
fn instruments() {
    ripple_song::devices::set_registry(std::rc::Rc::new(
        ripple_song::devices::simple::Simple::default(),
    ));
    let mut d = Song::new_song("Bench", NOW, 1);
    let cmds = |f: &dyn Fn(usize) -> String, n: usize| -> Vec<_> {
        (0..n).map(|i| parse(&f(i)).unwrap()).collect()
    };
    let run = |d: &mut Song, label: &str, list: &[ripple_song::Value]| {
        time(label, list.len(), || {
            for c in list {
                d.apply(c).unwrap();
            }
        });
    };
    let inserts = cmds(
        &|i| format!(r#"{{"cmd":"insertTrack","lane":{i},"midi":true}}"#),
        64,
    );
    run(
        &mut d,
        "Insert MIDI track 64 times (the synth with it), a step each",
        &inserts,
    );
    const KINDS: [&str; 4] = ["drums", "instrumentRack", "synth", "drumRack"];
    let switch = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"setInstrument","lane":{},"kind":"{}"}}"#,
                i % 64,
                KINDS[(i / 64) % 4]
            )
        },
        256,
    );
    run(
        &mut d,
        "switch 256 tracks' instruments (synth, racks, pads)",
        &switch,
    );
    let drums = cmds(
        &|i| format!(r#"{{"cmd":"setInstrument","lane":{i},"kind":"drums"}}"#),
        64,
    );
    for c in &drums {
        d.apply(c).unwrap();
    }
    let pads = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"setPad","lane":{},"pad":{},"changes":{{"media":"m-{i}","name":"P{i}"}}}}"#,
                i % 64,
                (i / 64) % 16
            )
        },
        1_024,
    );
    run(&mut d, "load 1,024 pads (Drum Racks' chains follow)", &pads);
    let presets = cmds(
        &|i| {
            format!(
                r#"{{"cmd":"applyPreset","lane":{},"preset":{{"kind":"synth","settings":{{"cutoff":{}}}}}}}"#,
                i % 64,
                200 + i
            )
        },
        256,
    );
    run(&mut d, "load 256 instrument presets", &presets);
    let lfos = cmds(
        &|i| format!(r#"{{"cmd":"insertDevice","lane":{i},"kind":"lfo"}}"#),
        64,
    );
    for c in &lfos {
        d.apply(c).unwrap();
    }
    let maps = cmds(
        &|i| format!(r#"{{"cmd":"addModMap","lane":{},"id":"lfo"}}"#, i % 64),
        512,
    );
    run(&mut d, "map modulators 512 times", &maps);
}

/// Returns, the master, freeze and flatten (M30, cmd/returns.rs and cmd/freeze.rs) in a
/// 500-track song whose tracks all send to the returns: mixer edits, envelopes, a return added
/// and taken away (every track's sends renumbered), a track frozen, unfrozen and flattened.
fn returns_family() {
    ripple_song::devices::set_registry(std::rc::Rc::new(
        ripple_song::devices::simple::Simple::default(),
    ));
    let mut s = Song::new_song("Returns", NOW, 1);
    for l in 0..500 {
        s.apply_json(&format!(
            r#"{{"cmd":"setTrack","lane":{l},"changes":{{"sends":[0.2,0.3,0.4]}}}}"#
        ))
        .unwrap();
    }
    s.apply_json(r#"{"cmd":"addReturn","kind":"delay"}"#)
        .unwrap();
    let run = |s: &mut Song, name: &str, n: usize, f: &dyn Fn(usize) -> String| {
        let cmds: Vec<_> = (0..n).map(|i| parse(&f(i)).unwrap()).collect();
        time(name, n, || {
            for c in &cmds {
                s.apply(c).unwrap();
            }
        });
    };
    run(&mut s, "500 tracks: 1,000 return fader edits", 1000, &|i| {
        format!(
            r#"{{"cmd":"setReturn","index":{},"changes":{{"gain":{}}}}}"#,
            i % 3,
            0.5 + (i % 10) as f64 / 20.0
        )
    });
    run(&mut s, "500 tracks: 1,000 master fader edits", 1000, &|i| {
        format!(
            r#"{{"cmd":"setMaster","changes":{{"gain":{}}}}}"#,
            0.5 + (i % 10) as f64 / 20.0
        )
    });
    run(&mut s, "500 tracks: 1,000 return envelopes", 1000, &|i| {
        format!(
            r#"{{"cmd":"setAutomation","lane":{},"key":"gain","points":[[0,1],[{},0.5]]}}"#,
            4096 + i % 3,
            1 + i % 9
        )
    });
    run(
        &mut s,
        "500 tracks: add and remove a return x20",
        40,
        &|i| {
            if i % 2 == 0 {
                r#"{"cmd":"addReturn"}"#.into()
            } else {
                r#"{"cmd":"removeReturn","index":0}"#.into()
            }
        },
    );
    run(&mut s, "500 tracks: freeze and unfreeze x100", 200, &|i| {
        if i % 2 == 0 {
            format!(
                r#"{{"cmd":"setFrozen","lane":{},"frozen":{{"media":"m-f","at":0,"len":8}}}}"#,
                i % 500
            )
        } else {
            format!(
                r#"{{"cmd":"setFrozen","lane":{},"frozen":null}}"#,
                (i - 1) % 500
            )
        }
    });
    for l in 0..100 {
        s.apply_json(&format!(
            r#"{{"cmd":"setFrozen","lane":{l},"frozen":{{"media":"m-f","at":0,"len":8}}}}"#
        ))
        .unwrap();
    }
    run(&mut s, "500 tracks: flatten 100 tracks", 100, &|l| {
        format!(r#"{{"cmd":"flattenTrack","lane":{l}}}"#)
    });
    // Bounce in Place (M30 integration): frozen and flattened, its effects kept, switched off.
    for l in 100..200 {
        s.apply_json(&format!(
            r#"{{"cmd":"insertDevice","lane":{l},"kind":"reverb"}}"#
        ))
        .unwrap();
    }
    run(
        &mut s,
        "500 tracks: Bounce in Place 100 tracks",
        100,
        &|i| {
            let l = 100 + i;
            format!(
                r#"{{"cmd":"batch","cmds":[{{"cmd":"setFrozen","lane":{l},"frozen":{{"media":"m-f","at":0,"len":8}}}},{{"cmd":"flattenTrack","lane":{l},"bypass":true}}]}}"#
            )
        },
    );
}

/// Recording and capture (M30 songrec) in a 500-track song with 2,000 MIDI clips: a take
/// (32 notes, overdub into the clip under it every other take), a capture into a slot, a
/// MIDI slot recording of four passes, each a step of its own.
fn rec_rows() {
    let mut s = Song::new_song("Bench", NOW, 1);
    let tracks = (0..500)
        .map(|l| {
            if l % 2 == 1 {
                format!(r#"{{"lane":{l},"name":"Keys {l}","instrument":{{}}}}"#)
            } else {
                format!(r#"{{"lane":{l},"name":"Track {l}"}}"#)
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    s.apply(
        &parse(&format!(
            r#"{{"cmd":"updateRoom","changes":{{"tracks":[{tracks}]}}}}"#
        ))
        .unwrap(),
    )
    .unwrap();
    for i in 0..2_000 {
        let c = format!(
            r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":4,"notes":[{{"p":60,"t":0,"d":1}}]}}"#,
            1 + 2 * (i % 250),
            (i / 250) * 8
        );
        s.apply(&parse(&c).unwrap()).unwrap();
    }
    let notes = |at: f64| {
        (0..32)
            .map(|k| {
                format!(
                    r#"{{"p":{},"t":{},"d":0.1,"v":90}}"#,
                    48 + k % 24,
                    at + f64::from(k) * 0.12
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    };
    let takes: Vec<_> = (0..500)
        .map(|i| {
            let at = f64::from(i % 60);
            parse(&format!(
                r#"{{"cmd":"recordMidi","lanes":[{}],"from":{at},"to":{},"notes":[{}],"grid":0.25,"merge":{},"cc":{{"cc1":[[0,1],[2,100]]}}}}"#,
                1 + 2 * (i % 250),
                at + 4.0,
                notes(at),
                i % 2 == 0
            ))
            .unwrap()
        })
        .collect();
    time(
        "record 500 MIDI takes (32 notes; 500 tracks, 2,000 clips), a step each",
        500,
        || {
            for c in &takes {
                s.apply(c).unwrap();
            }
        },
    );
    let caps: Vec<_> = (0..500)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"captureSlots","lanes":[{}],"notes":[{}],"at":0,"to":4,"grid":0.25}}"#,
                1 + 2 * (i % 250),
                notes(0.0)
            ))
            .unwrap()
        })
        .collect();
    time("capture into 500 slots, a step each", 500, || {
        for c in &caps {
            s.apply(c).unwrap();
        }
    });
    let passes = r#"[{"from":0,"to":96000},{"from":96000,"to":192000},{"from":192000,"to":288000},{"from":288000,"to":384000}]"#;
    let slots: Vec<_> = (0..200)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"recordSlot","lane":{},"scene":"scene-1","at":0,"end":384000,"rate":48000,"notes":[{}],"passes":{passes},"pass":96000,"take":3}}"#,
                1 + 2 * (i % 250),
                notes(0.0)
            ))
            .unwrap()
        })
        .collect();
    time(
        "land 200 loop-recorded MIDI slots (4 takes), a step each",
        200,
        || {
            for c in &slots {
                s.apply(c).unwrap();
            }
        },
    );
}

// Stems, bounces, MIDI files, Convert to MIDI and the surface's steps (M30 songimport) in a
// 500-track song with 4,000 audio and 1,000 MIDI clips: each a step, then undone.
fn place_family() {
    let mut s = Song::new_song("Bench", NOW, 1);
    s.apply(&parse(r#"{"cmd":"insertTracks","lane":0,"count":1}"#).unwrap())
        .ok();
    s.apply(&parse(r#"{"cmd":"setTempo","changes":{"bpm":97,"points":[{"b":16,"bpm":131,"ramp":true},{"b":64,"bpm":88}]}}"#).unwrap()).unwrap();
    for l in 0..500 {
        s.apply(
            &parse(&format!(
                r#"{{"cmd":"setTrack","lane":{l},"changes":{{"name":"T{l}","gain":0.8}}}}"#
            ))
            .unwrap(),
        )
        .unwrap();
    }
    for i in 0..4000 {
        s.apply(&parse(&format!(r#"{{"cmd":"addClip","lane":{},"at":{},"media":"m-{}","seconds":4,"warp":{{"on":true,"bpm":120}}}}"#, i % 400, (i / 400) * 4, i % 32)).unwrap()).unwrap();
    }
    for i in 0..1000 {
        s.apply(&parse(&format!(r#"{{"cmd":"addMidiClip","lane":{},"at":{},"len":2,"notes":[{{"p":60,"t":0,"d":1}}]}}"#, 400 + i % 90, (i / 90) * 2)).unwrap()).unwrap();
    }
    let ids: Vec<String> = s
        .items()
        .iter()
        .take(4)
        .map(|i| i.get("id").unwrap().as_str().unwrap().to_string())
        .collect();
    let midi = s.room().get("midi").unwrap().as_arr().unwrap()[0]
        .get("id")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let parts: Vec<String> = ids.iter().map(|id| format!(r#"{{"id":"{id}","stems":[{{"media":"a","seconds":3}},{{"media":"b","seconds":3}},{{"media":"c","seconds":3}},{{"media":"d","seconds":3}}]}}"#)).collect();
    let notes: Vec<String> = (0..64)
        .map(|k| {
            format!(
                r#"{{"p":{},"t":{},"d":0.25,"v":100}}"#,
                36 + k % 12,
                k as f64 * 0.25
            )
        })
        .collect();
    let rows = [
        ("separate 4 clips to 4 stems (16 tracks), undo", format!(r#"{{"cmd":"separateStems","rows":["Vocals","Drums","Bass","Other"],"parts":[{}]}}"#, parts.join(","))),
        ("stems for a time selection, undo", format!(r#"{{"cmd":"separateStems","rows":["Drums"],"range":{{"start":1,"end":3}},"parts":[{}]}}"#, parts.join(","))),
        ("bounce 2 tracks to new tracks, undo", r#"{"cmd":"bounceToNewTrack","sources":[{"lane":3,"media":"b","seconds":20,"start":0,"segments":[{"at":0,"end":4,"name":"A"},{"at":8,"end":12,"name":"B"}]},{"lane":40,"media":"c","seconds":20,"start":0,"segments":[{"at":0,"end":20,"name":"C"}]}]}"#.to_string()),
        ("paste a bounce, undo", r#"{"cmd":"placeBounce","lane":7,"media":"b","seconds":20,"start":0,"segments":[{"at":0,"end":4,"name":"A"},{"at":8,"end":12,"name":"B"}],"shift":3}"#.to_string()),
        ("import a 4-part MIDI file with its tempo, undo", format!(r#"{{"cmd":"importMidi","lane":0,"tempo":{{"bpm":110,"points":[{{"b":8,"bpm":90}}]}},"parts":[{p},{p},{p},{p}]}}"#, p = format!(r#"{{"name":"P","first":0,"last":16,"notes":[{}],"cc":{{"cc1":[[0,1],[4,90]]}}}}"#, notes.join(",")))),
        ("convert 64 notes to MIDI, undo", format!(r#"{{"cmd":"convertToMidi","id":"{}","kind":"Melody","notes":[{}]}}"#, ids[0], notes.join(","))),
        ("a step pressed, undo", r#"{"cmd":"stepPress","lane":420,"t":1,"pitch":38,"step":3,"v":100}"#.to_string()),
        ("quantize a clip, undo", format!(r#"{{"cmd":"quantizeNotes","id":"{midi}","grid":0.3,"amount":60}}"#)),
    ];
    for (name, cmd) in rows {
        let c = parse(&cmd).unwrap();
        time(name, 10, || {
            for _ in 0..10 {
                s.apply(&c).unwrap();
                s.undo();
            }
        });
    }
}

/// The last of the song logic (M31 songlast) in a 500-track song with an EQ and a compressor
/// on every track and 64 MIDI mappings: each a step of its own, and a live gesture of 1,000
/// edits that is one step.
fn last_family() {
    ripple_song::devices::set_registry(std::rc::Rc::new(
        ripple_song::devices::simple::Simple::default(),
    ));
    let mut s = Song::new_song("Last", NOW, 1);
    for l in 0..500 {
        s.apply_json(&format!(
            r#"{{"cmd":"setTrack","lane":{l},"changes":{{"name":"T{l}","sends":[0.2,0.3]}}}}"#
        ))
        .unwrap();
        s.apply_json(&format!(
            r#"{{"cmd":"insertDevice","lane":{l},"kind":"eq"}}"#
        ))
        .unwrap();
        s.apply_json(&format!(
            r#"{{"cmd":"insertDevice","lane":{l},"kind":"comp"}}"#
        ))
        .unwrap();
    }
    s.apply_json(r#"{"cmd":"addReturn","kind":"delay"}"#)
        .unwrap();
    for i in 0..64 {
        s.apply_json(&format!(
            r#"{{"cmd":"addMapping","mapping":{{"type":"cc","channel":0,"number":{i},"target":"track:{i}:gain"}}}}"#
        ))
        .unwrap();
    }
    let run = |s: &mut Song, name: &str, n: usize, f: &dyn Fn(usize) -> String| {
        let cmds: Vec<_> = (0..n).map(|i| parse(&f(i)).unwrap()).collect();
        time(name, n, || {
            for c in &cmds {
                s.apply(c).unwrap();
            }
        });
    };
    run(&mut s, "500 tracks: 1,000 MIDI-mapped faders", 1000, &|i| {
        format!(
            r#"{{"cmd":"setStaticValue","lane":{},"key":"gain","value":{}}}"#,
            (i * 7) % 500,
            0.5 + (i % 10) as f64 / 20.0
        )
    });
    run(
        &mut s,
        "500 tracks: 1,000 MIDI-mapped EQ gains",
        1000,
        &|i| {
            format!(
                r#"{{"cmd":"setStaticValue","lane":{},"key":"eqLow","value":{}}}"#,
                (i * 7) % 500,
                (i % 13) as f64 - 6.0
            )
        },
    );
    run(&mut s, "500 tracks: 1,000 compressor edits", 1000, &|i| {
        format!(
            r#"{{"cmd":"setTrackPart","lane":{},"changes":{{"comp":{{"threshold":{}}}}}}}"#,
            (i * 11) % 500,
            -((i % 40) as f64)
        )
    });
    run(&mut s, "500 tracks: 200 MIDI mappings added", 200, &|i| {
        format!(
            r#"{{"cmd":"addMapping","mapping":{{"type":"cc","channel":1,"number":{},"target":"track:{}:pan"}}}}"#,
            i % 128,
            100 + i
        )
    });
    run(&mut s, "500 tracks: 200 Custom Layout edits", 200, &|i| {
        if i == 0 {
            r#"{"cmd":"updateRoom","changes":{"surfaceLayouts":[{"id":"sl-b","name":"B"}]}}"#.into()
        } else {
            format!(
                r#"{{"cmd":"updateSurfaceLayout","id":"sl-b","changes":{{"pad":{},"note":{}}}}}"#,
                i % 64,
                36 + i % 40
            )
        }
    });
    let glide: Vec<_> = (0..1000)
        .map(|i| {
            parse(&format!(
                r#"{{"cmd":"setMaster","changes":{{"crossfader":{}}}}}"#,
                (i as f64 / 500.0) - 1.0
            ))
            .unwrap()
        })
        .collect();
    time(
        "500 tracks: a 1,000-edit crossfader glide, one step",
        1000,
        || {
            s.begin_step("MIDI");
            for c in &glide {
                s.apply(c).unwrap();
            }
            s.end_step();
        },
    );
    time("500 tracks: undo and redo the glide", 2, || {
        s.undo();
        s.redo();
    });
}
