//! The patch devices' patches as the page hands them to the engine (core/devices/pd-patch.js
//! `patchSource`, `pdHash`, `hashFloats`, `filesOf`, `patchName`; app/web/lite/pd-web.js
//! `patchTexts`): a Patch Effect, Patch MIDI Effect or Patch Instrument names its patch by a
//! number in its numbers, and the patch itself goes to the engine first, once
//! (ripple-native `Msg::Pdpatch`; the desktop only: the browser's Pd is the page's).

use ripple_song::json::{Obj, Value};

/// The kinds that carry a patch (`patch: { name, text, files? }` in their settings).
pub fn is_patch_kind(kind: &str) -> bool {
    matches!(kind, "pdEffect" | "pdMidi" | "pdInstrument")
}

/// pd-patch.js patchSource: what the engine is given for a patch, its text then for each
/// abstraction it carries (in name order) a NUL, the file's name, a NUL and its text; empty
/// for none.
pub fn patch_source(patch: Option<&Value>) -> String {
    let text = match patch {
        Some(Value::Str(s)) => return s.clone(),
        Some(p) => p.get("text").and_then(Value::as_str).unwrap_or(""),
        None => "",
    };
    if text.is_empty() {
        return String::new();
    }
    let mut out = text.to_string();
    if let Some(Value::Obj(files)) = patch.and_then(|p| p.get("files")) {
        let mut names: Vec<&String> = files.keys().collect();
        names.sort();
        for n in names {
            out.push('\0');
            out.push_str(n);
            out.push('\0');
            out.push_str(&ripple_song::js::to_string(files.get(n)));
        }
    }
    out
}

/// pd-patch.js pdHash (ripple-pd's patch::hash): FNV-1a, 64 bits, of the text's UTF-8 bytes.
pub fn pd_hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// pd-patch.js hashFloats: a patch's number as four numbers of 16 bits, low first (all 0: no
/// patch).
pub fn hash_floats(patch: Option<&Value>) -> [f64; 4] {
    let text = patch_source(patch);
    if text.is_empty() {
        return [0.0; 4];
    }
    let h = pd_hash(&text);
    [0, 1, 2, 3].map(|i| ((h >> (16 * i)) & 0xffff) as f64)
}

/// pd-web.js patchTexts: the patches of a chain's devices (racks' chains too), as sent.
pub fn patch_texts(devices: &[Value]) -> Vec<String> {
    crate::devices::flat_devices(devices)
        .into_iter()
        .map(|d| patch_source(d.get("patch")))
        .filter(|s| !s.is_empty())
        .collect()
}

/// pd-patch.js patchName: a file name for the Patches folder (no folders, ends in .pd).
pub fn patch_name(name: &str) -> String {
    let base = name.rsplit(['\\', '/']).next().unwrap_or("");
    // Characters a file name can't have (and controls) as spaces, runs of spaces as one.
    let mut cleaned = String::new();
    let mut bad = false;
    for c in base.chars() {
        if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || (c as u32) < 0x20 {
            if !bad {
                cleaned.push(' ');
            }
            bad = true;
        } else {
            cleaned.push(c);
            bad = false;
        }
    }
    let spaced = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = spaced.chars().take(60).collect();
    let n = cut.len();
    let stem = if n >= 3 && cut.is_char_boundary(n - 3) && cut[n - 3..].eq_ignore_ascii_case(".pd")
    {
        &cut[..n - 3]
    } else {
        &cut[..]
    };
    let stem = stem.trim_end_matches(['.', ' ']);
    format!("{}.pd", if stem.is_empty() { "Patch" } else { stem })
}

/// pd-patch.js filesOf: the abstractions a patch carries, made valid (names as patchName makes
/// them, texts without a NUL, at most 64 files and 4 MB); none for none.
pub fn files_of(x: Option<&Value>) -> Option<Obj> {
    let Some(Value::Obj(x)) = x else {
        return None;
    };
    let mut out = Obj::new();
    let (mut n, mut size) = (0usize, 0usize);
    for (k, v) in x.iter() {
        let Value::Str(text) = v else { continue };
        if text.contains('\0') || n >= 64 {
            continue;
        }
        // (JS counts UTF-16 units: the same for the ASCII a patch is.)
        size += text.encode_utf16().count();
        if size > 4_000_000 {
            continue;
        }
        if patch_name(k) != *k {
            continue;
        }
        out.insert(k.clone(), v.clone());
        n += 1;
    }
    (n > 0).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ripple_song::json::parse;

    #[test]
    fn a_patches_number_is_ripple_pds() {
        // FNV-1a of nothing and of "a" (the published test vectors).
        assert_eq!(pd_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(pd_hash("a"), 0xaf63_dc4c_8601_ec8c);
        let p = parse(r##"{"name":"G.pd","text":"#N canvas;"}"##).unwrap();
        let h = pd_hash("#N canvas;");
        let f = hash_floats(Some(&p));
        assert_eq!(f[0], (h & 0xffff) as f64);
        assert_eq!(f[3], (h >> 48) as f64);
        assert_eq!(hash_floats(None), [0.0; 4]);
        // Abstractions follow in name order, each after a NUL with its name.
        let p = parse(r##"{"text":"main","files":{"b.pd":"B","a.pd":"A"}}"##).unwrap();
        assert_eq!(patch_source(Some(&p)), "main\0a.pd\0A\0b.pd\0B");
    }

    #[test]
    fn patch_files_are_named_as_the_page_names_them() {
        assert_eq!(patch_name("Gain.pd"), "Gain.pd");
        assert_eq!(patch_name("C:\\x\\My: patch?.PD"), "My patch.pd");
        assert_eq!(patch_name(""), "Patch.pd");
        assert_eq!(patch_name("dots.. "), "dots.pd");
        let f = parse(r#"{"ok.pd":"x","bad name?.pd":"y","n.pd":5}"#).unwrap();
        let kept = files_of(Some(&f)).unwrap();
        assert_eq!(kept.keys().collect::<Vec<_>>(), vec!["ok.pd"]);
        assert!(files_of(Some(&parse("{}").unwrap())).is_none());
    }
}
