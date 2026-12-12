//! The page's patch view (app/web/lite/pd-view.js) held to Pd's own editor and file writer
//! (csrc/ripple_pd_edit.c), and abstractions carried with a patch.

use super::*;
use std::ffi::{c_char, c_void, CString};

extern "C" {
    fn rpd_test_edit(x: *mut ffi::Instance, canvas: *mut c_void, op: *const c_char) -> c_int;
    fn rpd_test_save(
        x: *mut ffi::Instance,
        canvas: *mut c_void,
        out: *mut c_char,
        max: usize,
    ) -> usize;
}

/// `text` loaded in Pd, edited by Pd's editor (`ops`, as rpd_test_edit takes them), and
/// written as Pd writes its files.
pub fn pd_edited(text: &str, ops: &[&str]) -> String {
    let p = Loaded::load_here(text).expect("loads");
    let (inst, canvas) = match &*p.run {
        Run::Local(l) => (l.inst, l.canvas),
        Run::Remote(_) => unreachable!("load_here keeps the patch in this process"),
    };
    let g = pool::control();
    for op in ops {
        let c = CString::new(*op).unwrap();
        // SAFETY: the patch's own instance and canvas, under the control lock.
        let ok = unsafe { rpd_test_edit(inst, canvas, c.as_ptr()) };
        assert_eq!(ok, 1, "{op}");
    }
    let mut out = vec![0u8; 1 << 20];
    // SAFETY: as above; `out` holds `out.len()` bytes.
    let n = unsafe { rpd_test_save(inst, canvas, out.as_mut_ptr() as *mut c_char, out.len()) };
    out.truncate(n.min(out.len()));
    drop(g);
    // A second for what the editor left on the instance's clock (rpd_test_edit), so the next
    // patch given this instance doesn't run it.
    let mut p = p;
    let (input, mut sound) = ([0.0; 2 * BLOCK], [0.0; 2 * BLOCK]);
    for _ in 0..800 {
        p.tick(&input, &mut sound);
    }
    String::from_utf8(out).unwrap()
}

/// Each edit the page's view made to a library patch (app/web/lite/fixtures/pd-edits.json,
/// written by pd-patchtext.test.mjs) is the text Pd writes after making that edit itself.
#[test]
fn the_views_edits_write_what_pd_writes() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../app/web/lite/fixtures/pd-edits.json"
    );
    let cases: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lib = super::tests::library();
    let mut checked = 0;
    let mut wrong = Vec::new();
    for case in cases.as_array().unwrap() {
        let file = case["file"].as_str().unwrap();
        let ops: Vec<&str> = case["ops"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o.as_str().unwrap())
            .collect();
        let want = case["text"].as_str().unwrap();
        let (_, _, text) = lib.iter().find(|(f, _, _)| f == file).unwrap();
        let got = pd_edited(text, &ops);
        if got != want {
            let at = got
                .lines()
                .zip(want.lines())
                .find(|(a, b)| a != b)
                .map(|(a, b)| format!("pd:   {a}\nview: {b}"))
                .unwrap_or_else(|| {
                    format!(
                        "(lengths differ)\npd:\n{}\nview:\n{}",
                        got.lines().rev().take(4).collect::<Vec<_>>().join("\n"),
                        want.lines().rev().take(4).collect::<Vec<_>>().join("\n")
                    )
                });
            wrong.push(format!("{file} {ops:?}\n{at}"));
        }
        checked += 1;
    }
    assert!(checked >= 15 * 6, "{checked}");
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

/// A patch whose sound goes through `[scale~ 2]` and `[scale~ 3]`: an abstraction it carries.
fn with_scale(scale: &str) -> String {
    let main = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 adc~ 1 2;\n\
#X obj 30 90 scale~ 2;\n\
#X obj 120 90 scale~ 3;\n\
#X obj 30 150 dac~ 1 2;\n\
#X connect 0 0 1 0;\n\
#X connect 0 1 2 0;\n\
#X connect 1 0 3 0;\n\
#X connect 2 0 3 1;\n";
    format!("{main}\0scale~.pd\0{scale}")
}

/// Times its argument, through a send of its own ($0) so two copies don't hear each other.
const SCALE: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 inlet~;\n\
#X obj 30 90 *~ \\$1;\n\
#X obj 30 150 outlet~;\n\
#X obj 120 30 loadbang;\n\
#X obj 120 60 f \\$1;\n\
#X obj 120 90 s \\$0-k;\n\
#X obj 200 90 r \\$0-k;\n\
#X connect 0 0 1 0;\n\
#X connect 1 0 2 0;\n\
#X connect 3 0 4 0;\n\
#X connect 4 0 5 0;\n\
#X connect 6 0 1 1;\n";

/// Plus its argument instead.
const OFFSET: &str = "#N canvas 0 50 450 300 12;\n\
#X obj 30 30 inlet~;\n\
#X obj 30 90 +~ \\$1;\n\
#X obj 30 150 outlet~;\n\
#X connect 0 0 1 0;\n\
#X connect 1 0 2 0;\n";

#[test]
fn a_patch_plays_the_abstractions_it_carries_each_its_own() {
    let source = with_scale(SCALE);
    let (main, files) = patch::split(&source);
    assert!(main.ends_with("#X connect 2 0 3 1;\n"));
    assert_eq!(files, vec![("scale~.pd", SCALE)]);
    let input: [f32; 2 * BLOCK] = std::array::from_fn(|i| if i < BLOCK { 0.25 } else { 0.5 });
    let mut out = [0.0; 2 * BLOCK];
    let mut a = Loaded::load_text(&with_scale(SCALE)).expect("loads");
    assert_eq!(a.errors(), "", "{}", a.errors());
    a.tick(&input, &mut out);
    assert!(
        (out[0] - 0.5).abs() < 1e-6 && (out[BLOCK] - 1.5).abs() < 1e-6,
        "{} {}",
        out[0],
        out[BLOCK]
    );
    // Another patch's scale~.pd is its own, though Pd's class for it is shared.
    let mut b = Loaded::load_text(&with_scale(OFFSET)).expect("loads");
    assert_eq!(b.errors(), "", "{}", b.errors());
    b.tick(&input, &mut out);
    assert!(
        (out[0] - 2.25).abs() < 1e-6 && (out[BLOCK] - 3.5).abs() < 1e-6,
        "{} {}",
        out[0],
        out[BLOCK]
    );
    a.tick(&input, &mut out);
    assert!(
        (out[0] - 0.5).abs() < 1e-6,
        "the first still scales: {}",
        out[0]
    );
    // Without it, [scale~ 2] can't be made, and Pd says so.
    let bare = main;
    let c = Loaded::load_text(bare).expect("loads");
    assert!(c.errors().contains("scale~"), "{}", c.errors());
    assert_ne!(
        patch::hash(bare),
        a.hash(),
        "the abstractions are part of its number"
    );
}
