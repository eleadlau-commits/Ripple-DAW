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
use super::paint::{paint_crossfade, ClipLook, ClipPainter, LaneLook};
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
    fn begin(&mut self, ctx: &egui::Context, song: &Song, version: u64) {
        self.peaks.repaint_on_arrival(ctx);
        self.sync(song, version);
    }

    fn paint(&mut self, painter: &Painter, clip: &ClipView<'_>, frame: &ClipFrame<'_>) {
        let Some(ix) = self.clips().find(clip.lane, clip.at, clip.id) else {
            // Not read yet (the painter began on another song): the canvas's plain block.
            arrange::clips::paint_block(painter, clip, frame);
            return;
        };
        let row = row_of(frame);
        let tx = TimeX::new(frame.rect.left(), clip.at, frame.pps);
        let mut look = ClipLook::of(LaneLook {
            color: clip.color,
            audible: !clip.muted,
            frozen: clip.frozen,
            warp: false,
        });
        // A folded group's row shows its tracks' clips see-through.
        look.ghost = clip.folded;
        self.paint_clip(painter, row, tx, ix, look);
        if let ClipIx::Audio(_) = ix {
            // Its crossfade with the clip before it, over both (drawn after that one).
            for x in self.clips().crossfades_of(clip.lane) {
                if x.id == clip.id {
                    paint_crossfade(painter, row, tx, x);
                }
            }
        }
    }
}
