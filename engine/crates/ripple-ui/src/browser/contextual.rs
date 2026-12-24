//! Contextual Browsing from the places the page opens it (N7f; contextual.js, Live 13's): a
//! device card's title (a click, no drag), the "+" at the chain's end (right-click or
//! Alt-click) and the empty space after the chain (a double-click), a track's header
//! (right-click: its instrument, or its chain's end), and the mixer's Device Slots (a slot's
//! right-click or Alt-click; an empty strip's "No devices"). The browser then shows what fits
//! that place, the same kind first ([`super::content::context_rows`]); ↑ ↓ pick, ← → jump kind,
//! Enter loads it there, Esc ends (the hot-swap mode the card's ⇄ opens).

use ripple_song::json::Value;

use super::content::{side_of, Context, Side};
use crate::app::Workspace;
use crate::automation::RETURN_LANE;

/// A place to browse for (contextual.js's target).
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// The track (a return `RETURN_LANE + r`, the master `MASTER_LANE`).
    pub lane: usize,
    /// The device to replace (None: an empty place, at the chain's end).
    pub id: Option<String>,
    /// Its kind (a device's, or the instrument's).
    pub kind: Option<String>,
    /// The track's own instrument.
    pub inst: bool,
    /// An empty place's side (where nothing tells).
    pub side: Side,
    /// What the bar calls it.
    pub name: String,
}

impl Place {
    /// The context it stands for (contextual.js contextOf).
    pub fn context(&self) -> Context {
        let side = if self.inst {
            Side::Instrument
        } else if let Some(k) = &self.kind {
            side_of(k)
        } else {
            self.side
        };
        Context {
            lane: self.lane,
            id: self.id.clone(),
            kind: self.kind.clone(),
            side,
            name: self.name.clone(),
            audio_only: self.lane >= RETURN_LANE,
        }
    }

    /// The empty place at the end of a chain (an empty strip's slot too).
    pub fn chain_end(lane: usize) -> Place {
        Place {
            lane,
            id: None,
            kind: None,
            inst: false,
            side: Side::Audio,
            name: "End of the chain".into(),
        }
    }
}

/// The top instrument of a chain (lite.js topInstrument: the first instrument or instrument
/// rack, not a Drum Sampler).
pub fn top_instrument(devices: &[Value]) -> Option<&Value> {
    devices.iter().find(|d| {
        let k = ripple_song::devices::kind_of(d);
        k != "drumSampler"
            && (k == "drums" || matches!(crate::devices::role(k), "instrument" | "instrumentRack"))
    })
}

impl Workspace {
    /// Opens the browser on what fits `p` (browser.js contextual): the row of what is there
    /// (the device, or its first preset) is picked; the bar says where Enter loads.
    pub(crate) fn contextual(&mut self, p: Place) {
        self.browser.similar = None;
        self.browser.hot = None;
        self.browser.hot_swap(Some(p.context()));
        let track = self.place_track_name(p.lane);
        self.status = self
            .browser
            .hot_text(&track)
            .unwrap_or_else(|| "Browsing".into());
    }

    fn place_track_name(&mut self, lane: usize) -> String {
        if lane == crate::automation::MASTER_LANE {
            return "Master".into();
        }
        if lane >= RETURN_LANE {
            return format!("Return {}", (b'A' + (lane - RETURN_LANE) as u8) as char);
        }
        self.mirror
            .tracks()
            .get(lane)
            .map_or(String::new(), |r| r.name.clone())
    }

    /// The owner's devices on `lane` as ripple-song reads them (a track, a return, the master).
    fn owner_devices(&self, lane: usize) -> Option<Vec<Value>> {
        let o = ripple_song::devices::song_owners(&self.song).ok()?;
        let owner = if lane == crate::automation::MASTER_LANE {
            Some(o.master)
        } else if lane >= RETURN_LANE {
            o.returns.into_iter().nth(lane - RETURN_LANE)
        } else {
            o.tracks.into_iter().nth(lane)
        }?;
        Some(owner.devices)
    }

    /// The empty place at the end of `lane`'s chain (contextual.js chainEndTarget): a MIDI
    /// track without an instrument takes one there; otherwise audio effects, after the rest.
    /// None for a group track (no chain of its own).
    pub(crate) fn chain_end_place(&mut self, lane: usize) -> Option<Place> {
        if lane < RETURN_LANE {
            let row = self.mirror.tracks().get(lane)?.clone();
            if row.group {
                return None;
            }
            if row.instrument {
                let devs = self.owner_devices(lane).unwrap_or_default();
                if top_instrument(&devs).is_none() {
                    return Some(Place {
                        lane,
                        id: None,
                        kind: None,
                        inst: true,
                        side: Side::Instrument,
                        name: "Instrument".into(),
                    });
                }
            }
        }
        Some(Place::chain_end(lane))
    }

    /// A track header's place (contextual.js trackTarget): a MIDI track browses for its
    /// instrument (in its place), an audio track or a return into its chain's end.
    pub(crate) fn track_place(&mut self, lane: usize) -> Option<Place> {
        if lane < RETURN_LANE {
            let row = self.mirror.tracks().get(lane)?.clone();
            if row.group {
                return None;
            }
            if row.instrument {
                let devs = self.owner_devices(lane).unwrap_or_default();
                let top = top_instrument(&devs);
                let kind = top
                    .map(|d| ripple_song::devices::kind_of(d).to_string())
                    .unwrap_or_else(|| "synth".into());
                let name = top
                    .map(crate::automation::device_name)
                    .unwrap_or_else(|| crate::devices::spec::kind_name(&kind));
                return Some(Place {
                    lane,
                    id: None,
                    kind: Some(kind),
                    inst: true,
                    side: Side::Instrument,
                    name,
                });
            }
        }
        self.chain_end_place(lane)
    }

    /// N7f: what the heads and the device panel asked this frame (a header's right-click, the
    /// "+"'s right-click or Alt-click, a double-click after the chain).
    pub(crate) fn contextual_frame(&mut self) {
        self.slot_frame();
        self.kit_frame();
        self.swap_frame();
        if let Some(lane) = self.view.arrange.contextual.take() {
            match self.track_place(lane) {
                Some(p) => self.contextual(p),
                None => self.status = "A group track has no devices of its own".into(),
            }
        }
        if let Some(lane) = self.devices.chain_end.take() {
            if let Some(p) = self.chain_end_place(lane) {
                self.contextual(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_stands_for_its_side() {
        ripple_bridge::registry::install();
        let mut p = Place::chain_end(2);
        assert_eq!(p.context().side, Side::Audio);
        assert!(!p.context().audio_only);
        p.kind = Some("midiArp".into());
        assert_eq!(p.context().side, Side::Midi);
        p.inst = true;
        assert_eq!(p.context().side, Side::Instrument);
        let r = Place::chain_end(RETURN_LANE + 1);
        assert!(r.context().audio_only);
    }

    #[test]
    fn the_top_instrument_skips_midi_effects_and_drum_samplers() {
        ripple_bridge::registry::install();
        let d = |id: &str, kind: &str| {
            let mut o = ripple_song::Obj::new();
            o.insert("id", id);
            o.insert("kind", kind);
            Value::Obj(o)
        };
        let devs = vec![
            d("a", "midiArp"),
            d("s", "drumSampler"),
            d("x", "analog"),
            d("e", "eq"),
        ];
        assert_eq!(
            top_instrument(&devs)
                .and_then(|v| v.get("id"))
                .and_then(Value::as_str),
            Some("x")
        );
        assert!(top_instrument(&[d("e", "eq")]).is_none());
        assert!(top_instrument(&[d("r", "drumRack")]).is_some());
    }
}
