//! The bits of JavaScript the song rules lean on (`Number(x)`, `String(x)`, truthiness,
//! `Math.round`, `.slice` in UTF-16 units, `\s`), so the rules read as the JS ones do and give
//! the same answers.

use crate::json::{num_to_string, Value};

/// `!!x`.
pub fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Num(x)) => *x != 0.0 && !x.is_nan(),
        Some(Value::Str(s)) => !s.is_empty(),
        Some(Value::Arr(_)) | Some(Value::Obj(_)) => true,
    }
}

/// JavaScript's whitespace and line terminators (`\s`, and what `trim` takes off).
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// `String(x)` (undefined: "undefined").
pub fn to_string(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::Null) => "null".into(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Num(x)) => num_to_string(*x),
        Some(Value::Str(s)) => s.clone(),
        Some(Value::Arr(a)) => a
            .iter()
            .map(|x| match x {
                Value::Null => String::new(),
                x => to_string(Some(x)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Obj(_)) => "[object Object]".into(),
    }
}

/// `Number(s)` for a string.
pub fn str_to_number(s: &str) -> f64 {
    let t = s.trim_matches(is_space);
    if t.is_empty() {
        return 0.0;
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    for (p, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(rest) = t.strip_prefix(p) {
            if rest.is_empty() || !rest.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return rest.chars().fold(0.0, |a, c| {
                a * radix as f64 + c.to_digit(radix).unwrap_or(0) as f64
            });
        }
    }
    // A decimal literal: digits, one point, an exponent; nothing else (Rust would also take "inf").
    let ok = t
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    if !ok {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// `Number(x)` (undefined: NaN).
pub fn to_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Num(x)) => *x,
        Some(Value::Str(s)) => str_to_number(s),
        Some(a @ Value::Arr(_)) => str_to_number(&to_string(Some(a))),
        Some(Value::Obj(_)) => f64::NAN,
    }
}

/// `Number.isFinite(Number(v)) ? Number(v) : d` (model.js finite, lite.js num).
pub fn finite(v: Option<&Value>, d: f64) -> f64 {
    let x = to_number(v);
    if x.is_finite() {
        x
    } else {
        d
    }
}

/// `Math.round`: halves go up.
pub fn round(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// `Math.max(lo, Math.min(hi, v))`.
pub fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, v))
}
/// `Math.max` (NaN wins).
pub fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}
/// `Math.min` (NaN wins).
pub fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

/// `s.slice(0, n)` (n in UTF-16 units). A pair cut in half loses its first half (JavaScript
/// keeps a lone surrogate, which a Rust string can't hold).
pub fn slice16(s: &str, n: usize) -> String {
    let mut used = 0;
    let mut out = String::new();
    for c in s.chars() {
        used += c.len_utf16();
        if used > n {
            break;
        }
        out.push(c);
    }
    out
}

/// model.js `tidy`: `String(text ?? '').replace(/\s+/g, ' ').trim().slice(0, most)`.
pub fn tidy(v: Option<&Value>, most: usize) -> String {
    let s = match v {
        None | Some(Value::Null) => String::new(),
        v => to_string(v),
    };
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if is_space(c) {
            space = true;
        } else {
            if space && !out.is_empty() {
                out.push(' ');
            }
            space = false;
            out.push(c);
        }
    }
    slice16(&out, most)
}

/// `n.toString(36)` for a whole number.
pub fn base36(n: f64) -> String {
    let neg = n < 0.0;
    let mut n = n.abs().trunc();
    if n == 0.0 {
        return "0".into();
    }
    let mut d = Vec::new();
    while n >= 1.0 {
        let r = (n % 36.0) as u32;
        d.push(char::from_digit(r, 36).unwrap_or('0'));
        n = ((n - r as f64) / 36.0).trunc();
    }
    if neg {
        d.push('-');
    }
    d.iter().rev().collect()
}

/// Mulberry32 (core/tests/random-song.js `rng`): numbers in [0, 1), the same for the same seed.
#[derive(Clone, Debug)]
pub struct Rng(u32);

impl Rng {
    pub fn new(seed: u32) -> Self {
        Rng(seed)
    }
    pub fn next_f64(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let mut t = self.0;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        f64::from(t ^ (t >> 14)) / 4_294_967_296.0
    }
}

/// model.js `newId`: `${prefix}-${now in base 36}${counter, 2 digits}${3 random digits}`.
#[derive(Clone, Debug)]
pub struct Ids {
    pub counter: u32,
    pub rng: Rng,
}

impl Ids {
    pub fn new(seed: u32) -> Self {
        Ids {
            counter: 0,
            rng: Rng::new(seed),
        }
    }
    pub fn next(&mut self, prefix: &str, now: f64) -> String {
        self.counter = (self.counter + 1) % 1296;
        let r = (self.rng.next_f64() * 46656.0).floor();
        format!(
            "{prefix}-{}{:0>2}{:0>3}",
            base36(now),
            base36(f64::from(self.counter)),
            base36(r)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn numbers_from_values_as_javascript() {
        let n = |t: &str| to_number(Some(&parse(t).unwrap()));
        assert_eq!(n("null"), 0.0);
        assert_eq!(n("\"12\""), 12.0);
        assert_eq!(n("\" 1e3 \""), 1000.0);
        assert_eq!(n("\"\""), 0.0);
        assert!(n("\"x\"").is_nan());
        assert!(n("\"inf\"").is_nan());
        assert_eq!(n("\"0x1f\""), 31.0);
        assert_eq!(n("[]"), 0.0);
        assert_eq!(n("[5]"), 5.0);
        assert!(n("[1,2]").is_nan());
        assert!(n("{}").is_nan());
        assert_eq!(n("true"), 1.0);
        assert!(to_number(None).is_nan());
    }

    #[test]
    fn rounding_and_text() {
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(0.499_999_999_999_999_94), 0.0);
        assert_eq!(tidy(Some(&Value::from("  a \n\t b  ")), 120), "a b");
        assert_eq!(tidy(Some(&Value::Num(12.5)), 120), "12.5");
        assert_eq!(tidy(None, 120), "");
        assert_eq!(slice16("a😀b", 2), "a");
        assert_eq!(base36(1765000000000.0), "mitvfg1s");
    }

    #[test]
    fn mulberry_matches_the_js_one() {
        // rng(1) in core/tests/random-song.js: 0.6270739405881613, 0.002735721180215478.
        let mut r = Rng::new(1);
        assert_eq!(r.next_f64(), 0.6270739405881613);
        assert_eq!(r.next_f64(), 0.002735721180215478);
    }
}
