//! The clip painters on the arrangement: [`ClipPainter`] as the canvas's
//! [`arrange::ClipPainter`] hook. The canvas says which clips show and where; this draws each
//! as today's timeline does (waveforms from the recordings' overviews, MIDI notes, fades,
//! crossfades, frozen), reading the clips again from the mirror only when it changed.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Painter, Pos2, Rect};
use ripple_song::{Song, Value};

use super::geom::TimeX;
use super::model::ClipIx;
use super::paint::{paint_crossfade, paint_midi, ClipLook, ClipPainter, LaneLook};
use super::peaks::wav_f32;
use super::store::{MediaData, MediaSource, PeaksStore};
use crate::arrange::{self, ClipFrame, ClipView};

impl ClipPainter {
    /// The arrangement's painter for `song`: its recordings read from the song's own files
    /// (a song saved with them: the demo, a dropped song) and, on the desktop, from its folder
    /// (overviews kept in its `Peaks`); audio clips with neither draw as plain bodies.
    pub fn for_song(song: &Song, folder: Option<&std::path::Path>) -> ClipPainter {
        let source = SongMedia {
            files: song_files(song),
            #[cfg(not(target_arch = "wasm32"))]
            folder: folder.map(|d| super::store::SongFolder(d.to_path_buf())),
        };
        #[cfg(target_arch = "wasm32")]
        let _ = folder;
        ClipPainter::new(PeaksStore::new(Arc::new(source)))
    }
}

/// A song's recordings: its own files (base64, as saved), then its folder's.
struct SongMedia {
    /// Media id → (mime, base64 data).
    files: HashMap<String, (String, String)>,
    #[cfg(not(target_arch = "wasm32"))]
    folder: Option<super::store::SongFolder>,
}

fn song_files(song: &Song) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    if let Some(files) = song.files().as_obj() {
        for (id, f) in files.iter() {
            if let Some(Value::Str(data)) = f.get("data") {
                let mime = f.get("mime").and_then(Value::as_str).unwrap_or("");
                out.insert(id.clone(), (mime.to_string(), data.clone()));
            }
        }
    }
    out
}

impl MediaSource for SongMedia {
    fn open(&self, media: &str) -> Option<MediaData> {
        if let Some((mime, data)) = self.files.get(media) {
            let bytes = ripple_bridge::media::base64(data)?;
            if bytes.starts_with(b"RIFF") {
                return Some(MediaData::Bytes(bytes.into()));
            }
            // Another format (as the engine decodes it), as a WAV for the overview's reader.
            let a = ripple_bridge::media::decode(&bytes, mime).ok()?;
            return Some(MediaData::Bytes(
                wav_f32(ripple_bridge::RATE as u32, &[&a.left, &a.right]).into(),
            ));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(f) = &self.folder {
            return f.open(media);
        }
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn cache_dir(&self) -> Option<std::path::PathBuf> {
        self.folder.as_ref().and_then(|f| f.cache_dir())
    }
}

/// The lane's row a clip is drawn in, from the canvas's frame (its rect is the row's height,
/// less the line under it).
pub fn row_of(frame: &ClipFrame<'_>) -> Rect {
    Rect::from_min_max(
        frame.rect.min,
        Pos2::new(frame.rect.max.x, frame.rect.max.y + 1.0),
    )
}

impl arrange::ClipPainter for ClipPainter {
    fn paint_takes(
        &mut self,
        painter: &Painter,
        groups: &[ripple_song::takes::TakeGroup],
        rows: &[egui::Rect],
        f: arrange::clips::TakeFrame,
    ) {
        let Some(lane) = groups.first().map(|g| g.lane) else {
            return;
        };
        if self.clips().takes_of(lane).next().is_none() {
            // Not read yet: the plain blocks.
            arrange::clips::paint_plain_takes(painter, groups, rows, f);
            return;
        }
        let tx = TimeX::new(f.left, f.scroll_x, f.pps);
        let look = LaneLook {
            color: f.color,
            audible: f.audible,
            frozen: false,
            warp: false,
        };
        self.paint_takes(painter, lane, rows, tx, look);
    }

    fn begin(&mut self, ctx: &egui::Context, song: &Song, version: u64) {
        self.peaks.repaint_on_arrival(ctx);
        self.sync(song, version);
    }

    fn add_recording(&mut self, media: &str, left: &[f32], right: &[f32]) {
        let key = super::peaks::SourceKey::of_bytes(media.as_bytes());
        let p = super::peaks::Peaks::of_planar(ripple_bridge::RATE as u32, &[left, right], key);
        self.peaks.insert(media, Arc::new(p));
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn settle(&mut self, timeout: std::time::Duration) -> bool {
        self.peaks.wait(timeout)
    }

    fn paint(&mut self, painter: &Painter, clip: &ClipView<'_>, frame: &ClipFrame<'_>) {
        // Found where it starts, else (moved or trimmed while dragged) along its lane.
        let found = self
            .clips()
            .find(clip.lane, clip.at, clip.id)
            .or_else(|| self.clips().find_on_lane(clip.lane, clip.id));
        let Some(ix) = found else {
            // Not read yet (the painter began on another song): the canvas's plain block.
            arrange::clips::paint_block(painter, clip, frame);
            return;
        };
        let row = row_of(frame);
        let mut look = ClipLook::of(LaneLook {
            color: clip.color,
            audible: !clip.muted,
            frozen: clip.frozen,
            warp: false,
        });
        // A folded group's row shows its tracks' clips see-through.
        look.ghost = clip.folded;
        look.selected = clip.selected;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        match ix {
            ClipIx::Audio(i) => {
                let c = &self.clips().audio[i];
                // Shaped while dragged (an edge, a fade): drawn as it would be.
                let shaped = !(close(c.len, clip.len)
                    && close(c.offset, clip.offset)
                    && close(c.fade_in, clip.fade_in)
                    && close(c.fade_out, clip.fade_out));
                if shaped {
                    let mut c = c.clone();
                    c.at = clip.at;
                    c.len = clip.len;
                    c.offset = clip.offset;
                    c.fade_in = clip.fade_in;
                    c.fade_out = clip.fade_out;
                    let tx = TimeX::new(frame.rect.left(), clip.at, frame.pps);
                    self.paint_audio(painter, row, tx, &c, look);
                    return;
                }
                // Where the canvas puts it (moved, or where it is): its own start at the
                // rect's left.
                let c_at = c.at;
                let tx = TimeX::new(frame.rect.left(), c_at, frame.pps);
                self.paint_clip(painter, row, tx, ix, look);
                if close(c_at, clip.at) {
                    // Its crossfade with the clip before it, over both (drawn after that one).
                    for x in self.clips().crossfades_of(clip.lane) {
                        if x.id == clip.id {
                            paint_crossfade(painter, row, tx, x);
                        }
                    }
                }
            }
            ClipIx::Midi(i) => {
                let c = &self.clips().midi[i];
                if close(c.len, clip.len) {
                    // Where it is, or moved: the same clip at the rect.
                    let tx = TimeX::new(frame.rect.left(), c.at, frame.pps);
                    self.paint_clip(painter, row, tx, ix, look);
                } else {
                    // An edge dragged: its notes where they'd show.
                    let mut m = c.clone();
                    let shift = (clip.at - c.at) as f32;
                    m.notes.retain_mut(|n| {
                        n.t -= shift;
                        n.t >= -1e-6 && (n.t as f64) < clip.len
                    });
                    for n in &mut m.notes {
                        n.d = n.d.min(clip.len as f32 - n.t);
                    }
                    m.at = clip.at;
                    m.len = clip.len;
                    let drum = self.clips().is_drum_lane(clip.lane);
                    let tx = TimeX::new(frame.rect.left(), clip.at, frame.pps);
                    paint_midi(painter, row, tx, &m, look, drum);
                }
            }
        }
    }
}
