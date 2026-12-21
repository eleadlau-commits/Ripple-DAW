//! A song given on the command line: Explorer runs `ripple-workspace.exe "<file>.ripple"` when a
//! .ripple file is opened (the installer's file association), and the page opens it at start
//! (`openPath` in `window.__RIPPLE_NATIVE__`, the text from `GET /launch`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The song file among the app's arguments (after the program's name): the first that is not a
/// `--flag` and names a .ripple (or an older .briktion) file, made absolute against `cwd`.
pub fn song_arg(args: impl IntoIterator<Item = OsString>, cwd: &Path) -> Option<PathBuf> {
    args.into_iter()
        .filter(|a| !a.to_string_lossy().starts_with("--"))
        .map(PathBuf::from)
        .find(|p| is_song(p))
        .map(|p| if p.is_absolute() { p } else { cwd.join(p) })
}

/// A song file's name (.ripple, or Flowstate's .briktion), any case.
pub fn is_song(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("ripple") || e.eq_ignore_ascii_case("briktion"))
}

/// The song's text, or why it can't be read (for the page's toast).
pub fn read_song(p: &Path) -> Result<String, String> {
    std::fs::read_to_string(p).map_err(|e| format!("couldn't open {}: {e}", p.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_song_is_the_first_song_file() {
        let cwd = Path::new("/home/me");
        assert_eq!(song_arg(args(&[]), cwd), None);
        assert_eq!(
            song_arg(args(&["/songs/Tune.ripple"]), cwd),
            Some(PathBuf::from("/songs/Tune.ripple"))
        );
        assert_eq!(
            song_arg(args(&["Old.BRIKTION"]), cwd),
            Some(PathBuf::from("/home/me/Old.BRIKTION"))
        );
        // Flags and other files are not songs.
        assert_eq!(
            song_arg(args(&["--flag", "notes.txt", "a.ripple"]), cwd),
            Some(PathBuf::from("/home/me/a.ripple"))
        );
        assert_eq!(song_arg(args(&["--x.ripple", "song"]), cwd), None);
    }

    #[test]
    fn a_song_is_read_whole_or_says_why_not() {
        let dir = std::env::temp_dir().join(format!("ripple-launch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("Song.ripple");
        std::fs::write(&f, "{\"format\":2}").unwrap();
        assert_eq!(read_song(&f).unwrap(), "{\"format\":2}");
        assert!(read_song(&dir.join("gone.ripple"))
            .unwrap_err()
            .contains("gone.ripple"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
