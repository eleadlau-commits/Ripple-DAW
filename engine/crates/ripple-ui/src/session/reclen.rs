//! The record length and the Takes switch of slot recording (N7f; session.js `.ses-len`,
//! `.ses-takes`, recordLength; Live's Fixed Length): Free ends a slot recording when it is
//! pressed again (on the global quantisation); a number of bars ends it there by itself, or,
//! with Takes on, goes on round them until it is stopped, each pass a take of the slot (comped
//! in its properties: `session/takes.rs`). This computer's own (`session-rec-bars`,
//! `session-rec-takes`), shown in the Session View's top bar.

use egui::{vec2, Id, Sense, Ui};
use ripple_song::json::Value;

use crate::arrange::grid::Meter;
use crate::arrange::menus::Item;
use crate::bridge::RATE;
use crate::prefs::Prefs;
use crate::tokens as t;
use crate::widgets;

/// The lengths offered (0: Free).
pub const BARS: [u32; 6] = [0, 1, 2, 4, 8, 16];
/// Their menu ids.
pub const IDS: [&str; 6] = ["0", "1", "2", "4", "8", "16"];

const PREF_BARS: &str = "session-rec-bars";
const PREF_TAKES: &str = "session-rec-takes";

/// The record length as this computer keeps it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecLen {
    pub bars: u32,
    pub takes: bool,
    loaded: bool,
    dirty: bool,
}

impl Default for RecLen {
    fn default() -> Self {
        RecLen {
            bars: 0,
            takes: true,
            loaded: false,
            dirty: false,
        }
    }
}

impl RecLen {
    /// Read from this computer's settings, once.
    pub fn load(&mut self, prefs: &Prefs) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let b = prefs.num(PREF_BARS).unwrap_or(0.0);
        self.bars = BARS.iter().copied().find(|x| *x as f64 == b).unwrap_or(0);
        self.takes = prefs.flag(PREF_TAKES).unwrap_or(true);
    }

    /// Written back when changed.
    pub fn keep(&mut self, prefs: &mut Prefs) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        prefs.set(PREF_BARS, Some(Value::Num(self.bars as f64)));
        prefs.set(PREF_TAKES, Some(Value::Bool(self.takes)));
    }

    /// Sets them (the menu, the switch, tests: session.js setRecLength).
    pub fn set(&mut self, bars: u32, takes: bool) {
        self.loaded = true;
        self.bars = if BARS.contains(&bars) { bars } else { 0 };
        self.takes = takes;
        self.dirty = true;
    }

    /// The menu's name for a length.
    pub fn name(bars: u32) -> String {
        match bars {
            0 => "Free".into(),
            1 => "1 bar".into(),
            n => format!("{n} bars"),
        }
    }

    /// The menu's items.
    pub fn items(&self) -> Vec<Item> {
        BARS.iter()
            .zip(IDS)
            .map(|(b, id)| Item::toggle(id, Self::name(*b), *b == self.bars))
            .collect()
    }

    /// A menu pick.
    pub fn picked(&mut self, id: &str) {
        if let Some(b) = id.parse::<u32>().ok().filter(|b| BARS.contains(b)) {
            self.set(b, self.takes);
        }
    }

    /// The chip and the switch in the top bar: true when the chip was clicked (its menu).
    pub fn ui(&mut self, ui: &mut Ui) -> Option<egui::Pos2> {
        let (r, _) = ui.allocate_exact_size(vec2(78.0, 18.0), Sense::hover());
        let chip = widgets::menu_chip(
            ui,
            r,
            Id::unique("ses-rec-len"),
            "Record length",
            &format!("Rec {}", Self::name(self.bars)),
            true,
        )
        .on_hover_text("Record length: Free ends a slot recording when you press it again; a number of bars ends it there (Fixed Length), or with Takes on records round them, each pass a take");
        let open = chip.clicked().then(|| chip.rect.left_bottom());
        if widgets::toggle(ui, "Record takes", "Takes", self.takes, t::ACCENT)
            .on_hover_text("Takes: with a record length, a slot recording goes round it until stopped, and each pass is a take you can comp from in the clip properties")
            .clicked()
        {
            self.set(self.bars, !self.takes);
        }
        open
    }
}

/// session.js recordLength: a record length of `bars` bars from frame `start`, in frames
/// (under a tempo map, its beats from there), or None for Free.
pub fn record_length(start: u64, bars: u32, m: &Meter) -> Option<u64> {
    if bars == 0 {
        return None;
    }
    let bar = super::clock::bar_beats(m);
    let b0 = m.map.beat_at(start as f64 / RATE);
    let end = (m.map.time_at(b0 + bars as f64 * bar) * RATE).round() as u64;
    Some(end.saturating_sub(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_length_is_its_bars_from_where_it_starts() {
        let m = Meter::of_room(&Value::Null);
        // 120 bpm in 4/4: a bar is 2 s.
        assert_eq!(record_length(0, 2, &m), Some(192_000));
        assert_eq!(record_length(48_000, 1, &m), Some(96_000));
        assert_eq!(record_length(0, 0, &m), None);
    }

    #[test]
    fn the_choice_is_kept_on_this_computer() {
        let mut p = Prefs::memory();
        let mut r = RecLen::default();
        r.load(&p);
        assert_eq!((r.bars, r.takes), (0, true));
        r.picked("4");
        r.set(r.bars, false);
        r.keep(&mut p);
        let mut q = RecLen::default();
        q.load(&p);
        assert_eq!((q.bars, q.takes), (4, false));
        q.picked("3");
        assert_eq!(q.bars, 4);
    }
}
