//! Clip painting for the arrangement (N1): standalone painters for audio and MIDI clips and
//! the recordings' overviews (peaks) they draw from. The canvas (the arrangement's timeline,
//! another module) owns the layout; these only draw what they are given.
//!
//! # The API
//!
//! One [`ClipPainter`] per arrangement view, kept across frames:
//!
//! ```ignore
//! use ripple_ui::clips::{ClipPainter, LaneLook, PeaksStore, SongFolder, TimeX};
//!
//! // Once: where recordings are (desktop: the song's own folder; browser: MemorySource).
//! let mut clips = ClipPainter::new(PeaksStore::new(Arc::new(SongFolder(song_dir))));
//! clips.peaks.repaint_on_arrival(ctx);
//!
//! // Each frame, before painting: reads the clips again only when the mirror changed.
//! clips.sync(mirror.song(), mirror.version);
//!
//! // For each lane in view: its row (full height, the canvas's width), the time scale's
//! // mapping, and the lane's look (from the mirror's TrackRow).
//! let tx = TimeX::new(canvas.left(), scroll_seconds, pixels_per_second);
//! let look = LaneLook { color: row.color, audible, frozen: row.frozen, warp: false };
//! clips.paint_lane(&painter, row.lane, lane_rect, tx, look, &|id| selection.contains(id));
//! clips.paint_takes(&painter, row.lane, &take_rows, tx, look); // when its take lanes show
//! ```
//!
//! - [`ClipPainter::paint_lane`] draws the lane's clips that the row and the painter's clip
//!   rect show (a binary search by start: a lane of thousands costs what it shows), then its
//!   crossfades. Clips are drawn in the lane's row as today's timeline draws them: 2 px gap, a
//!   16 px header with the name, the body (waveform or notes), 3 px gap; under 34 px a lane
//!   shows headers only.
//! - The single painters are public for the canvas's own uses (a clip being dragged, drawn
//!   where it would land, with [`ClipLook::ghost`]; the clip view): [`ClipPainter::paint_audio`],
//!   [`paint_midi`], [`paint_crossfade`], [`paint_fades`], [`paint_warp`], [`paint_frozen`],
//!   [`paint_selection`], [`paint_name`], [`ClipPainter::paint_take`].
//! - [`SongClips`] (from [`ClipPainter::clips`]) answers what is where: [`SongClips::visible`],
//!   [`SongClips::at`] (hit testing), the lists themselves (audio, midi, crossfades, takes).
//! - On the arrangement: [`ClipPainter`] is the canvas's [`crate::arrange::ClipPainter`]
//!   (`hook.rs`; the Workspace sets one for each song it opens, its recordings read from the
//!   song's folder on the desktop).
//! - Layout arithmetic is in [`geom`] ([`clip_rects`], [`TimeX`]); colours in [`style`]
//!   (today's `timeline.js`), on the design tokens.
//!
//! # Peaks
//!
//! [`Peaks`]: min and max per block per channel at seven resolutions (32 frames a block,
//! then ×4), made off the UI thread from the project's WAV files ([`PeaksStore`]: two worker
//! threads on the desktop, a frame budget in the browser) and kept in the song's folder
//! (`Peaks/<media>.peaks`, checked against the recording's length and ends, [`SourceKey`]).
//! Until a recording's overview is ready its clips draw as plain bodies, and the store asks
//! for a repaint when it arrives. The format is plain bytes ([`Peaks::to_bytes`]), so the
//! browser build can keep them where the page keeps its files.
//!
//! # Speed
//!
//! A waveform is a mesh (a band per channel, two vertices a pixel column) made for the zoom,
//! the body's size and the clip as they are, over the columns in view and a 256 px tile each
//! side; while those stay it is reused, moved (in place: egui let go of last frame's copy)
//! when the view scrolls. `tests/clips.rs` gates 500 tracks × 24 clips scrolling and zooming.

pub mod demo;
pub mod geom;
pub mod hook;
pub mod model;
pub mod paint;
pub mod peaks;
pub mod store;
pub mod style;

pub use geom::{clip_rects, ClipRects, TimeX};
pub use model::{AudioClip, ClipIx, Crossfade, MidiClip, NoteView, SongClips, TakeGroup};
pub use paint::{
    paint_crossfade, paint_fades, paint_frozen, paint_midi, paint_name, paint_selection,
    paint_warp, ClipLook, ClipPainter, LaneLook, PaintStats,
};
pub use peaks::{Peaks, PeaksBuilder, PeaksJob, SourceKey, WavReader};
#[cfg(not(target_arch = "wasm32"))]
pub use store::SongFolder;
pub use store::{MediaData, MediaSource, MemorySource, PeaksState, PeaksStore};
