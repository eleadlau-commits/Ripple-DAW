//! A patch's text: what it names as parameters, and the number it is known by.
//!
//! The page reads the same things from the same text (`core/devices/pd-patch.js`), so the two
//! agree on a parameter's place and range without sending them.

/// The most parameters a patch shows (`[r param-*]` receivers past these are left alone).
pub const MAX_PARAMS: usize = 16;

/// One parameter: the name after `param-` in its `[r param-NAME]`, and its range, default and
/// unit from a comment `param NAME MIN MAX [DEFAULT [UNIT]]` (else 0..1, default MIN).
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub unit: String,
}

impl Param {
    /// The patch's value for a position 0..1 along its range.
    pub fn value(&self, share: f32) -> f32 {
        let s = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.min + s * (self.max - self.min)
    }
}

/// A patch's text and the abstractions it carries (`core/devices/pd-patch.js` patchSource):
/// the patch's own text, then for each abstraction a NUL, its file's name (`foo.pd`), a NUL and
/// its text. A patch with none is its text alone. (A Pd file never holds a NUL.)
pub fn split(source: &str) -> (&str, Vec<(&str, &str)>) {
    let mut parts = source.split('\0');
    let main = parts.next().unwrap_or("");
    let mut files = Vec::new();
    while let (Some(name), Some(text)) = (parts.next(), parts.next()) {
        files.push((name, text));
    }
    (main, files)
}

/// The number a patch is known by: FNV-1a (64 bits) of its text's bytes.
pub fn hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A patch's number as four numbers of 16 bits each (each exact as an `f32`), low first.
pub fn hash_floats(h: u64) -> [f32; 4] {
    std::array::from_fn(|i| ((h >> (16 * i)) & 0xffff) as f32)
}

/// The patch's number from [`hash_floats`]' four numbers; `None` when they aren't four whole
/// numbers of 16 bits, or all 0 (no patch).
pub fn floats_hash(v: &[f32]) -> Option<u64> {
    if v.len() < 4 {
        return None;
    }
    let mut h = 0u64;
    for (i, &x) in v[..4].iter().enumerate() {
        if !(0.0..=65535.0).contains(&x) || x.fract() != 0.0 {
            return None;
        }
        h |= (x as u64) << (16 * i);
    }
    (h != 0).then_some(h)
}

/// A Pd file's messages (split at unescaped semicolons), each as its words (split at white
/// space; a comma is a word of its own; `\;`, `\,`, `\$` and `\ ` are read as themselves).
pub fn messages(text: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut words = Vec::new();
    let mut word = String::new();
    let mut chars = text.chars();
    let end_word = |word: &mut String, words: &mut Vec<String>| {
        if !word.is_empty() {
            words.push(std::mem::take(word));
        }
    };
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    word.push(n);
                }
            }
            ';' => {
                end_word(&mut word, &mut words);
                if !words.is_empty() {
                    out.push(std::mem::take(&mut words));
                }
            }
            ',' => {
                end_word(&mut word, &mut words);
                words.push(",".into());
            }
            c if c.is_whitespace() => end_word(&mut word, &mut words),
            c => word.push(c),
        }
    }
    end_word(&mut word, &mut words);
    if !words.is_empty() {
        out.push(words);
    }
    out
}

/// The patch's parameters, in the order their receivers first appear.
pub fn params(text: &str) -> Vec<Param> {
    let msgs = messages(split(text).0);
    let num = |w: Option<&String>| {
        w.and_then(|s| s.parse::<f32>().ok())
            .filter(|x| x.is_finite())
    };
    let mut names: Vec<String> = Vec::new();
    for m in &msgs {
        if m.len() >= 6 && m[0] == "#X" && m[1] == "obj" && (m[4] == "r" || m[4] == "receive") {
            if let Some(name) = m[5].strip_prefix("param-").filter(|n| !n.is_empty()) {
                if !names.iter().any(|n| n == name) && names.len() < MAX_PARAMS {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
        .into_iter()
        .map(|name| {
            let decl = msgs.iter().find(|m| {
                m.len() >= 6 && m[0] == "#X" && m[1] == "text" && m[4] == "param" && m[5] == name
            });
            let (mut min, mut max, mut default, mut unit) = (0.0, 1.0, None, String::new());
            if let Some(d) = decl {
                // A comment's own `, f 40` (its width) or a comma in its text ends it.
                let d = &d[..d.iter().position(|w| w == ",").unwrap_or(d.len())];
                if let (Some(a), Some(b)) = (num(d.get(6)), num(d.get(7))) {
                    if a != b {
                        (min, max) = (a, b);
                    }
                }
                default = num(d.get(8));
                unit = d.get(9).cloned().unwrap_or_default();
            }
            let lo = min.min(max);
            let hi = min.max(max);
            Param {
                name,
                min,
                max,
                default: default.map_or(min, |d: f32| d.clamp(lo, hi)),
                unit,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAIN: &str = "#N canvas 0 50 450 300 12;\n#X obj 30 30 adc~;\n#X obj 30 90 *~;\n\
        #X obj 90 30 r param-gain;\n#X obj 30 150 dac~;\n#X obj 150 30 receive param-tone;\n\
        #X obj 150 60 r param-gain;\n#X text 10 200 param gain 0 2 1 x;\n\
        #X text 10 230 param tone 200 8000, f 30;\n#X connect 0 0 1 0;\n";

    #[test]
    fn params_come_from_receivers_in_order_with_their_declared_ranges() {
        let p = params(GAIN);
        assert_eq!(p.len(), 2);
        assert_eq!(
            p[0],
            Param {
                name: "gain".into(),
                min: 0.0,
                max: 2.0,
                default: 1.0,
                unit: "x".into()
            }
        );
        assert_eq!(
            (p[1].name.as_str(), p[1].min, p[1].max),
            ("tone", 200.0, 8000.0)
        );
        assert_eq!(p[1].default, 200.0);
        assert_eq!(p[1].unit, "");
        assert_eq!(p[0].value(0.25), 0.5);
        assert_eq!(p[0].value(f32::NAN), 0.0);
        assert_eq!(p[1].value(2.0), 8000.0);
    }

    #[test]
    fn at_most_sixteen_params() {
        let text: String = (0..20)
            .map(|i| format!("#X obj 0 0 r param-p{i};\n"))
            .collect();
        let p = params(&text);
        assert_eq!(p.len(), MAX_PARAMS);
        assert_eq!(p[15].name, "p15");
        assert_eq!((p[3].min, p[3].max, p[3].default), (0.0, 1.0, 0.0));
    }

    #[test]
    fn hash_round_trips_through_floats() {
        for text in ["", "a", GAIN] {
            let h = hash(text);
            assert_eq!(floats_hash(&hash_floats(h)), Some(h).filter(|h| *h != 0));
        }
        assert_eq!(hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(floats_hash(&[0.0; 4]), None);
        assert_eq!(floats_hash(&[0.5, 1.0, 1.0, 1.0]), None);
        assert_eq!(floats_hash(&[70000.0, 1.0, 1.0, 1.0]), None);
        assert_eq!(floats_hash(&[1.0, 2.0]), None);
    }

    #[test]
    fn messages_keep_escaped_separators() {
        let m = messages("#X text 0 0 a\\; b \\, c, f;\r\n#X obj 1 2 f;");
        assert_eq!(
            m[0],
            ["#X", "text", "0", "0", "a;", "b", ",", "c", ",", "f"]
        );
        assert_eq!(m[1], ["#X", "obj", "1", "2", "f"]);
    }
}
