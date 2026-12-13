//! MIDI Note Length (code 35, a MIDI effect): gives every note its length in beats, whatever
//! its key's. It is the track's MIDI effects stage
//! ([`crate::midifx`]) with this effect alone ([`MidiFxUnit`]); every time it keeps is in beats,
//! so it runs at any sample rate as it is.

use ripple_device_sdk::{Field, Manifest};
use crate::chain::{KindInfo, Role};
use crate::instrument::InstrumentInfo;
use crate::midifx::MidiFxUnit;

/// Its code: saved by the page in songs. Never change it.
pub const CODE: u16 = 35;
/// How many numbers its settings take.
pub const FLOATS: usize = 2;

/// Its data, written once (docs/device-sdk.md): the page's module
/// (`core/devices/generated/midiLength.js`) and a plug-in's fields come from it.
pub const MANIFEST: Manifest = Manifest {
    code: 35,
    key: "midiLength",
    name: "Note Length",
    role: Role::Midi,
    about: "Sets every note to the same length, in beats, whatever you played.",
    fields: &[
        Field::flag("on", "On", true),
        Field::log("beats", "Note Length", 0.015625, 16.0, 0.25, "beats")
            .param("Note Length"),
    ],
    ..Manifest::NONE
};

pub const KINDS: &[KindInfo] = &[KindInfo::new(CODE, "midiLength", FLOATS, Role::Midi, |_| {
    Box::new(MidiFxUnit::new(3))
})
.manifest(&MANIFEST)];
/// No instruments here.
pub const INSTRUMENTS: &[InstrumentInfo] = &[];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::Unit;
    use crate::kinds::rate_check::RATES;
    use crate::midifx::FxClock;
    use crate::NoteEvent;

    #[test]
    fn its_length_holds_in_beats_at_every_rate() {
        // On, half a beat: at 120 BPM a note ends 250 ms after it starts, at any rate.
        for fs in RATES {
            let mut u = MidiFxUnit::new(3);
            u.set(&[1.0, 0.5]);
            let (mut ev, mut spare) = (Vec::with_capacity(64), Vec::with_capacity(64));
            let mut scratch = vec![NoteEvent::note(0, false, 0, 0.0); 64];
            let n = 256;
            let mut off = None;
            for b in 0..(fs as usize / n) {
                ev.clear();
                if b == 0 {
                    ev.push(NoteEvent::note(0, true, 60, 1.0));
                }
                let clock = FxClock {
                    clock: (b * n) as u64,
                    quarters: (b * n) as f64 / (fs as f64 / 2.0),
                    beat: fs as f64 / 2.0,
                    rolling: true,
                    frames: n,
                };
                u.midi(&mut ev, &mut spare, &mut scratch, &clock);
                if let Some(e) = ev.iter().find(|e| e.is_note() && !e.on) {
                    off = off.or(Some(b * n + e.at as usize));
                }
            }
            let ms = off.unwrap() as f32 * 1000.0 / fs;
            assert!((ms - 250.0).abs() < 0.1, "{fs}: {ms} ms");
        }
    }
}
