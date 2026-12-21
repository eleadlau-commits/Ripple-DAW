//! A song given on the command line: Explorer runs `ripple-workspace.exe "<file>.ripple"` when a
//! .ripple file is opened (the installer's file association), and the page opens it at start
//! (`openPath` in `window.__RIPPLE_NATIVE__`; `GET /launch` opens it as the Open window does,
//! through `ripple_native::project::open`, and the text follows from `GET /song`).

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
}
