//! The browser's labels, as Live 12 has them (the page's tags.js): Collections (seven coloured
//! ones, toggled with the keys 1 to 7 on the selected row, 0 clears) and tags of your own (words
//! like "warm" or "kick", found by searching "#warm"). One record per item, remembered on this
//! computer (`Prefs` "browser.marks").

use std::collections::BTreeMap;

use egui::Color32;
use ripple_song::json::{Obj, Value};

/// The collections: number, name, colour (tags.js COLLECTIONS).
pub const COLLECTIONS: [(u8, &str, Color32); 7] = [
    (1, "Favorites", Color32::from_rgb(0xff, 0x5c, 0x6c)),
    (2, "Orange", Color32::from_rgb(0xff, 0x9f, 0x43)),
    (3, "Yellow", Color32::from_rgb(0xf5, 0xe6, 0x63)),
    (4, "Green", Color32::from_rgb(0x5e, 0xe3, 0xa1)),
    (5, "Blue", Color32::from_rgb(0x5a, 0xa9, 0xff)),
    (6, "Purple", Color32::from_rgb(0xb7, 0x7d, 0xff)),
    (7, "Gray", Color32::from_rgb(0x9a, 0xa0, 0xad)),
];

/// Tags per item.
pub const MAX_TAGS: usize = 16;

/// An item's collections and tags (both sorted, no repeats).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub colors: Vec<u8>,
    pub tags: Vec<String>,
}

impl Mark {
    pub fn is_blank(&self) -> bool {
        self.colors.is_empty() && self.tags.is_empty()
    }
    fn tidy(mut self) -> Mark {
        self.colors.retain(|c| (1..=7).contains(c));
        self.colors.sort_unstable();
        self.colors.dedup();
        self.tags = self
            .tags
            .iter()
            .map(|t| norm_tag(t))
            .filter(|t| !t.is_empty())
            .collect();
        self.tags.sort();
        self.tags.dedup();
        self.tags.truncate(MAX_TAGS);
        self
    }
}

/// A tag as kept: lower case, words joined by a dash, at most 32 characters; "" if nothing's
/// left.
pub fn norm_tag(s: &str) -> String {
    let s = s.trim_start_matches('#').trim().to_lowercase();
    let mut out = String::new();
    let mut dash = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out.chars()
        .take(32)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

/// Collection `n` on or off (0: every collection off).
pub fn toggle_color(m: &Mark, n: u8) -> Mark {
    let mut r = m.clone();
    if n == 0 {
        r.colors.clear();
    } else if let Some(i) = r.colors.iter().position(|c| *c == n) {
        r.colors.remove(i);
    } else {
        r.colors.push(n);
    }
    r.tidy()
}

pub fn add_tag(m: &Mark, tag: &str) -> Mark {
    let mut r = m.clone();
    r.tags.push(tag.to_string());
    r.tidy()
}

pub fn remove_tag(m: &Mark, tag: &str) -> Mark {
    let t = norm_tag(tag);
    let mut r = m.clone();
    r.tags.retain(|x| *x != t);
    r.tidy()
}

/// A search split into its words and its #tags.
pub fn parse_query(q: &str) -> (String, Vec<String>) {
    let (mut words, mut tags) = (Vec::new(), Vec::new());
    for w in q.split_whitespace() {
        if w.starts_with('#') && !norm_tag(w).is_empty() {
            tags.push(norm_tag(w));
        } else {
            words.push(w);
        }
    }
    (words.join(" "), tags)
}

/// Whether a mark has every one of `tags` and, if given, collection `color`.
pub fn matches(m: Option<&Mark>, tags: &[String], color: Option<u8>) -> bool {
    if let Some(c) = color {
        if !m.is_some_and(|m| m.colors.contains(&c)) {
            return false;
        }
    }
    tags.iter().all(|t| m.is_some_and(|m| m.tags.contains(t)))
}

/// Every tag in use, most used first (then by name).
pub fn all_tags(marks: &BTreeMap<String, Mark>) -> Vec<(String, usize)> {
    let mut n: BTreeMap<&str, usize> = BTreeMap::new();
    for m in marks.values() {
        for t in &m.tags {
            *n.entry(t).or_default() += 1;
        }
    }
    let mut v: Vec<(String, usize)> = n.into_iter().map(|(t, c)| (t.to_string(), c)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    v
}

/// The marks as kept (an object of item key → { colors, tags }).
pub fn to_value(marks: &BTreeMap<String, Mark>) -> Value {
    let mut o = Obj::new();
    for (k, m) in marks {
        let mut r = Obj::new();
        r.insert(
            "colors",
            Value::Arr(m.colors.iter().map(|c| Value::Num(*c as f64)).collect()),
        );
        r.insert(
            "tags",
            Value::Arr(m.tags.iter().map(|t| Value::Str(t.clone())).collect()),
        );
        o.insert(k.as_str(), Value::Obj(r));
    }
    Value::Obj(o)
}

/// The marks read back (what can't be read is left out).
pub fn from_value(v: Option<&Value>) -> BTreeMap<String, Mark> {
    let mut out = BTreeMap::new();
    let Some(o) = v.and_then(Value::as_obj) else {
        return out;
    };
    for (k, r) in o.iter() {
        let colors = r
            .get("colors")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_f64)
                    .map(|c| c as u8)
                    .collect()
            })
            .unwrap_or_default();
        let tags = r
            .get("tags")
            .and_then(Value::as_arr)
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let m = Mark { colors, tags }.tidy();
        if !m.is_blank() {
            out.insert(k.to_string(), m);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_kept_tidy() {
        assert_eq!(norm_tag("#Warm Pad!"), "warm-pad");
        assert_eq!(norm_tag("  ##  "), "");
        let m = add_tag(&Mark::default(), "Kick");
        let m = add_tag(&m, "kick");
        assert_eq!(m.tags, ["kick"]);
        assert_eq!(remove_tag(&m, "#KICK").tags, Vec::<String>::new());
    }

    #[test]
    fn collections_toggle_and_zero_clears() {
        let m = toggle_color(&Mark::default(), 3);
        let m = toggle_color(&m, 1);
        assert_eq!(m.colors, [1, 3]);
        assert_eq!(toggle_color(&m, 3).colors, [1]);
        assert!(toggle_color(&m, 0).colors.is_empty());
    }

    #[test]
    fn a_query_splits_into_words_and_tags() {
        let (text, tags) = parse_query("deep #Warm bass #");
        assert_eq!(text, "deep bass #");
        assert_eq!(tags, ["warm"]);
        let m = Mark {
            colors: vec![2],
            tags: vec!["warm".into()],
        };
        assert!(matches(Some(&m), &tags, None));
        assert!(matches(Some(&m), &[], Some(2)));
        assert!(!matches(Some(&m), &[], Some(1)));
        assert!(!matches(None, &tags, None));
    }

    #[test]
    fn marks_are_kept_and_read_back() {
        let mut marks = BTreeMap::new();
        marks.insert(
            "smp-kick".to_string(),
            add_tag(&toggle_color(&Mark::default(), 1), "punchy"),
        );
        let back = from_value(Some(&to_value(&marks)));
        assert_eq!(back, marks);
        assert_eq!(all_tags(&back), [("punchy".to_string(), 1)]);
    }
}
