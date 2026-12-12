//! ARA in the desktop app: one document controller per ARA plug-in (factory) in the song, its
//! model the clips of the tracks an ARA plug-in renders (the page's `ara` message), its edits
//! archived for the song (`araarchive`) and brought back (`araload`).
//!
//! A track's first ARA plug-in (in an effect slot) plays its arrangement clips: the page leaves
//! them out of the engine and lists them here instead; the plug-in reads their recordings
//! through ARA's audio reader (the song's WAV files, decoded) and plays them at the song's
//! position. Several ARA plug-ins can be in one song, each with its own document controller.
//! The live backend and an export's share the documents ([`Shared`]); only the live one
//! changes their model, an export's plug-ins play what is there.

use ripple_engine::Sample;
use ripple_vst3::{
    AraFactory, Document, Model, Module, RegionModel, SourceModel, TrackModel, Updates,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// A clip an ARA plug-in plays, as the page sends it (seconds).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct AraClip {
    /// The clip's id (persistent: the plug-in's edits are kept by it).
    pub id: String,
    pub name: String,
    /// Its recording: the song's media id, its name, and its audio's id here (POST /sample).
    pub media: String,
    pub media_name: String,
    pub sample: i64,
    pub start: f64,
    pub len: f64,
    pub offset: f64,
    /// How much of the recording it plays (more or less than `len` when warped).
    pub source_len: f64,
}

/// A track whose clips the ARA plug-in in `slot` plays.
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct AraTrack {
    pub track: usize,
    pub slot: i32,
    pub name: String,
    pub color: Option<[f32; 3]>,
    pub clips: Vec<AraClip>,
}

/// The song's ARA document controllers, by factory ID.
#[derive(Default)]
pub struct AraDocs {
    factories: HashMap<PathBuf, Option<Arc<AraFactory>>>,
    docs: HashMap<String, Document>,
    /// Archives waiting for their document's objects: (archive ID, bytes), by factory ID.
    pending: HashMap<String, (String, Vec<u8>)>,
}

pub type Shared = Arc<Mutex<AraDocs>>;

impl AraDocs {
    /// A module's ARA factory, if it has one (looked for once per module).
    pub fn factory(&mut self, module: &Arc<Module>) -> Option<Arc<AraFactory>> {
        self.factories
            .entry(module.path.clone())
            .or_insert_with(|| module.ara())
            .clone()
    }

    /// The document controller of `factory`, made the first time.
    pub fn document(&mut self, factory: &Arc<AraFactory>) -> Result<Document, String> {
        if let Some(d) = self.docs.get(&factory.id) {
            return Ok(d.clone());
        }
        let d = Document::new(factory, "Song").map_err(|e| e.to_string())?;
        self.docs.insert(factory.id.clone(), d.clone());
        Ok(d)
    }

    /// Keeps an archive for factory `factory` until its document has its objects.
    pub fn load(&mut self, factory: String, archive: String, bytes: Vec<u8>) {
        self.pending.insert(factory, (archive, bytes));
    }

    /// Each document's model (none: an empty one); then the archives waiting are restored.
    pub fn apply(&mut self, mut models: HashMap<String, Model>) {
        for (id, doc) in &self.docs {
            doc.apply(&models.remove(id).unwrap_or_default());
            if let Some((archive, bytes)) = self.pending.remove(id) {
                doc.restore(&bytes, &archive);
            }
        }
    }

    /// Every document's archive: (factory ID, plug-in name, archive ID, bytes).
    pub fn archives(&self) -> Vec<(String, String, String, Vec<u8>)> {
        let mut out: Vec<_> = self
            .docs
            .iter()
            .filter_map(|(id, d)| {
                let f = d.factory();
                d.store()
                    .map(|b| (id.clone(), f.name.clone(), f.archive_id.clone(), b))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// What the plug-ins told since the start, all documents together.
    pub fn poll(&self) -> Updates {
        self.docs
            .values()
            .map(Document::poll)
            .fold(Updates::default(), |a, u| Updates {
                edits: a.edits + u.edits,
                analysed: a.analysed + u.analysed,
            })
    }

    /// Lets go of every document (another song): each goes when its plug-ins have.
    pub fn clear(&mut self) {
        self.docs.clear();
        self.pending.clear();
    }

    pub fn document_of(&self, factory: &str) -> Option<Document> {
        self.docs.get(factory).cloned()
    }
}

/// The page's ARA tracks as one model per factory: `factory_of(track, slot)` says which
/// factory's plug-in renders a track (none: no ARA plug-in loaded there), `sample_of` finds a
/// clip's audio.
pub fn models(
    tracks: &[AraTrack],
    bpm: f64,
    (beats, unit): (u32, u32),
    factory_of: impl Fn(usize, i32) -> Option<String>,
    sample_of: impl Fn(i64) -> Option<Arc<Sample>>,
) -> HashMap<String, Model> {
    let mut out: HashMap<String, Model> = HashMap::new();
    for t in tracks {
        let Some(f) = factory_of(t.track, t.slot) else {
            continue;
        };
        let m = out.entry(f).or_insert_with(|| Model {
            bpm,
            beats,
            unit,
            ..Model::default()
        });
        m.tracks.push(TrackModel {
            track: t.track as i64,
            name: t.name.clone(),
            color: t.color,
        });
        for c in &t.clips {
            let Some(sample) = sample_of(c.sample) else {
                continue;
            };
            if !m.sources.iter().any(|s| s.id == c.media) {
                m.sources.push(SourceModel {
                    id: c.media.clone(),
                    name: c.media_name.clone(),
                    sample,
                });
            }
            m.regions.push(RegionModel {
                id: c.id.clone(),
                name: c.name.clone(),
                track: t.track as i64,
                source: c.media.clone(),
                start: c.start.max(0.0),
                len: c.len.max(0.0),
                offset: c.offset.max(0.0),
                source_len: if c.source_len > 0.0 {
                    c.source_len
                } else {
                    c.len.max(0.0)
                },
            });
        }
    }
    out
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding (the page's toBase64).
pub fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() {
                out.push(B64[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Reads base64 (the page's fromBase64); none if it isn't.
pub fn unbase64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for ch in s.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if ch == b'=' {
            break;
        }
        let v = B64.iter().position(|&b| b == ch)? as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_goes_there_and_back() {
        for b in [
            &b""[..],
            b"a",
            b"ab",
            b"abc",
            b"RTARA1\nclip\t0.5\n",
            &[0, 255, 128, 7],
        ] {
            assert_eq!(unbase64(&base64(b)).unwrap(), b);
        }
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(unbase64("YWJj").unwrap(), b"abc");
        assert!(unbase64("a$").is_none());
    }

    #[test]
    fn each_factory_gets_its_tracks_and_their_recordings_once() {
        let clip = |id: &str, media: &str, sample| AraClip {
            id: id.into(),
            media: media.into(),
            sample,
            len: 1.0,
            ..Default::default()
        };
        let tracks = vec![
            AraTrack {
                track: 0,
                slot: 0,
                clips: vec![clip("a", "m1", 1), clip("b", "m1", 1)],
                ..Default::default()
            },
            AraTrack {
                track: 1,
                slot: 1,
                clips: vec![clip("c", "m2", 2), clip("d", "m3", 9)],
                ..Default::default()
            },
            AraTrack {
                track: 2,
                slot: 0,
                clips: vec![clip("e", "m1", 1)],
                ..Default::default()
            },
        ];
        let s = Arc::new(Sample::new(vec![0.0; 4], vec![0.0; 4]));
        let m = models(
            &tracks,
            100.0,
            (3, 4),
            |t, _| match t {
                0 | 1 => Some(format!("f{t}")),
                _ => None, // no ARA plug-in loaded there
            },
            |id| (id != 9).then(|| s.clone()),
        );
        assert_eq!(m.len(), 2);
        let f0 = &m["f0"];
        assert_eq!((f0.bpm, f0.beats), (100.0, 3));
        assert_eq!(f0.sources.len(), 1, "one recording, two clips");
        assert_eq!(f0.regions.len(), 2);
        assert_eq!(
            f0.regions[0].source_len, 1.0,
            "unwarped: as long as it plays"
        );
        let f1 = &m["f1"];
        assert_eq!(
            f1.regions.len(),
            1,
            "a clip whose audio isn't here is left out"
        );
        assert_eq!(f1.tracks[0].track, 1);
    }
}
