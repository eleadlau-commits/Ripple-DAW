//! The offline render-stems pass, for when no host hands Ripple Stems its clips through ARA:
//! a recording (WAV) in, four stems out, each a 48 kHz 32-bit float WAV beside the others,
//! named as Separate to Stems names them ("Song (Vocals).wav"). `ripple-stems` runs it from a
//! terminal.

use crate::demucs::{separate, Error, Network, Quality, SOURCES};
use crate::{runtime, wav};
use std::path::{Path, PathBuf};

/// The stems' names as the files and tracks show them, by [`SOURCES`] order.
pub fn label(source: &str) -> &'static str {
    match source {
        "drums" => "Drums",
        "bass" => "Bass",
        "other" => "Other",
        _ => "Vocals",
    }
}

/// Separates `input` into four WAV files in `out_dir`, with `net` (or Demucs, downloaded if
/// need be, when None). Returns the files written, in [`SOURCES`] order.
pub fn render_stems(
    input: &Path,
    out_dir: &Path,
    quality: Quality,
    net: Option<&mut dyn Network>,
    progress: &mut dyn FnMut(&str, f32),
) -> Result<Vec<PathBuf>, Error> {
    let fail = |e: String| Error::Failed(e);
    let bytes = std::fs::read(input).map_err(|e| fail(format!("{}: {e}", input.display())))?;
    let audio = wav::read(&bytes).map_err(|e| fail(format!("{}: {e}", input.display())))?;
    let stems = match net {
        Some(n) => separate(
            &audio.left,
            &audio.right,
            n,
            quality,
            &mut |p| progress("run", p),
            &|| false,
        )?,
        None => {
            let path = runtime::ensure_model(&mut |p| progress("download", p), &|| false)?;
            progress("load", 0.0);
            let shared = runtime::shared(&path)?;
            let mut n = shared.lock().unwrap_or_else(|e| e.into_inner());
            separate(
                &audio.left,
                &audio.right,
                &mut *n,
                quality,
                &mut |p| progress("run", p),
                &|| false,
            )?
        }
    };
    std::fs::create_dir_all(out_dir).map_err(|e| fail(format!("{}: {e}", out_dir.display())))?;
    let name = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Recording".into());
    let mut out = Vec::new();
    for (s, stem) in SOURCES.iter().zip(&stems) {
        let p = out_dir.join(format!("{name} ({}).wav", label(s)));
        std::fs::write(&p, wav::write(stem)).map_err(|e| fail(format!("{}: {e}", p.display())))?;
        out.push(p);
    }
    Ok(out)
}
