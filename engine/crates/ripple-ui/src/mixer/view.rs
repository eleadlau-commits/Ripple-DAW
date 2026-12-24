//! How the mixer looks on this computer (the page's mixview.js, kept in [`Prefs`] as the page
//! keeps it in localStorage, never in the song): the sections Configure Mixer hides, sends as
//! dials or sliders, the strips' width, Track Delay in ms or samples. And the small rules the
//! strips use: Track Delay typed in (mixer.js parseDelay), Unsolo all as one `batch`.

use ripple_song::cmd::trackdelay::MAX_MS;
use ripple_song::json::Value;

use super::model::Model;
use crate::prefs::Prefs;

/// The sections Configure Mixer toggles, in the page's order (mixview.js MIX_SECTIONS).
/// Volume, pan and the track buttons always show.
pub const SECTIONS: [(&str, &str); 6] = [
    ("slots", "Device Slots"),
    ("impact", "Performance Impact"),
    ("io", "In/Out"),
    ("sends", "Sends"),
    ("returns", "Returns"),
    ("xfade", "Crossfader"),
];

/// A strip's width (the page's 88 px), and how narrow or wide it can be dragged.
pub const STRIP_W: f32 = 88.0;
pub const STRIP_W_MIN: f32 = 64.0;
pub const STRIP_W_MAX: f32 = 180.0;

/// The prefs' keys.
const HIDDEN: &str = "mixer.hidden";
const SLIDERS: &str = "mixer.sendsSliders";
const WIDTH: &str = "mixer.stripW";
const SAMPLES: &str = "mixer.delaySamples";
/// N7f: Cue Out (the page keeps it in localStorage `ripple.cueOut`).
const CUE: &str = "mixer.cueOut";
/// The farthest pair Cue Out reaches (lite.js EXT_PAIRS).
pub const CUE_MAX: u8 = super::model::EXT_PAIRS as u8;

/// The mixer's look.
#[derive(Clone, Debug, PartialEq)]
pub struct MixView {
    /// Hidden sections' ids, in [`SECTIONS`]'s order.
    pub hidden: Vec<&'static str>,
    pub sliders: bool,
    pub width: f32,
    /// Track Delay shown in samples (else ms).
    pub samples: bool,
    /// N7f: Cue Out: where previews and the metronome play, the interface's pair past 1/2
    /// (0: 1/2). This computer's setting.
    pub cue: u8,
}

impl Default for MixView {
    fn default() -> Self {
        MixView {
            hidden: Vec::new(),
            sliders: false,
            width: STRIP_W,
            samples: false,
            cue: 0,
        }
    }
}

impl MixView {
    /// As remembered (unknown sections dropped).
    pub fn from_prefs(p: &Prefs) -> MixView {
        let hidden = p.strings(HIDDEN);
        MixView {
            hidden: SECTIONS
                .iter()
                .map(|s| s.0)
                .filter(|id| hidden.iter().any(|h| h == id))
                .collect(),
            sliders: p.flag(SLIDERS).unwrap_or(false),
            width: p
                .num(WIDTH)
                .map_or(STRIP_W, |w| w as f32)
                .clamp(STRIP_W_MIN, STRIP_W_MAX),
            samples: p.flag(SAMPLES).unwrap_or(false),
            cue: p.num(CUE).map_or(0, |k| k.clamp(0.0, CUE_MAX as f64) as u8),
        }
    }

    /// Remembers it.
    pub fn keep(&self, p: &mut Prefs) {
        p.set(
            HIDDEN,
            (!self.hidden.is_empty())
                .then(|| Value::Arr(self.hidden.iter().map(|h| Value::from(*h)).collect())),
        );
        p.set(SLIDERS, self.sliders.then_some(Value::Bool(true)));
        p.set(
            WIDTH,
            (self.width != STRIP_W).then_some(Value::Num(self.width.round() as f64)),
        );
        p.set(SAMPLES, self.samples.then_some(Value::Bool(true)));
        p.set(CUE, (self.cue > 0).then_some(Value::Num(self.cue as f64)));
    }

    pub fn shows(&self, id: &str) -> bool {
        !self.hidden.contains(&id)
    }

    /// Shows (`on`) or hides section `id`.
    pub fn set_section(&mut self, id: &str, on: bool) {
        let Some(&(id, _)) = SECTIONS.iter().find(|s| s.0 == id) else {
            return;
        };
        self.hidden.retain(|h| *h != id);
        if !on {
            self.hidden.push(id);
        }
        self.hidden
            .sort_by_key(|h| SECTIONS.iter().position(|s| s.0 == *h));
    }
}

/// What is typed in the Track Delay field (in ms, or samples at 48 kHz) as ms, within the
/// engine's reach; None when it isn't a number (mixer.js parseDelay).
pub fn parse_delay(text: &str, samples: bool) -> Option<f64> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    let t = ["samples", "sample", "smp", "ms"]
        .iter()
        .find_map(|u| lower.strip_suffix(u))
        .unwrap_or(&lower)
        .trim()
        .replace(',', ".");
    let v: f64 = t.parse().ok().filter(|v: &f64| v.is_finite())?;
    let ms = if samples { v.round() / 48.0 } else { v };
    Some(ms.clamp(-MAX_MS, MAX_MS))
}

/// The Track Delay as the field shows it.
pub fn delay_text(ms: f64, samples: bool) -> String {
    if samples {
        format!("{}", (ms * 48.0).round())
    } else {
        format!("{:.2}", (ms * 100.0).round() / 100.0)
    }
}

/// Unsolo all (Live 13's button on the master): every soloed track's and return's solo off,
/// as one `batch` (one undo step). None when nothing is soloed.
pub fn unsolo(m: &Model) -> Option<Value> {
    let mut cmds = Vec::new();
    let off = || {
        let mut c = ripple_song::Obj::new();
        c.insert("solo", false);
        Value::Obj(c)
    };
    for t in m.tracks.iter().filter(|t| t.solo) {
        let mut c = ripple_song::Obj::new();
        c.insert("cmd", "setTrack");
        c.insert("lane", Value::Num(t.lane as f64));
        c.insert("changes", off());
        cmds.push(Value::Obj(c));
    }
    for (i, _) in m.returns.iter().enumerate().filter(|(_, r)| r.solo) {
        let mut c = ripple_song::Obj::new();
        c.insert("cmd", "setReturn");
        c.insert("index", Value::Num(i as f64));
        c.insert("changes", off());
        cmds.push(Value::Obj(c));
    }
    if cmds.is_empty() {
        return None;
    }
    let mut b = ripple_song::Obj::new();
    b.insert("cmd", "batch");
    b.insert("cmds", Value::Arr(cmds));
    b.insert("label", "Unsolo all");
    Some(Value::Obj(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_is_remembered_whole() {
        let mut p = Prefs::memory();
        let mut v = MixView::from_prefs(&p);
        assert_eq!(v, MixView::default());
        v.set_section("sends", false);
        v.set_section("io", false);
        v.set_section("nope", false);
        assert_eq!(v.hidden, ["io", "sends"]);
        v.sliders = true;
        v.width = 120.0;
        v.keep(&mut p);
        let back = MixView::from_prefs(&p);
        assert_eq!(back, v);
        v.set_section("io", true);
        assert!(v.shows("io") && !v.shows("sends"));
        let mut q = Prefs::memory();
        q.set(WIDTH, Some(Value::Num(9999.0)));
        assert_eq!(MixView::from_prefs(&q).width, STRIP_W_MAX);
    }

    #[test]
    fn track_delay_reads_what_is_typed() {
        assert_eq!(parse_delay("12.5", false), Some(12.5));
        assert_eq!(parse_delay(" 3,5 ms", false), Some(3.5));
        assert_eq!(parse_delay("480 smp", true), Some(10.0));
        assert_eq!(parse_delay("-48", true), Some(-1.0));
        assert_eq!(parse_delay("5000", false), Some(MAX_MS));
        assert_eq!(parse_delay("abc", false), None);
        assert_eq!(delay_text(10.0, true), "480");
        assert_eq!(delay_text(1.234, false), "1.23");
    }
}
