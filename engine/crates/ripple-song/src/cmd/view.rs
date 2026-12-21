//! How the song's own view is set up, saved with it (21 Dec fixes):
//!
//! - `setReturnsHidden {hidden}`: the return tracks hidden from the arrangement and the mixer
//!   (they still play). Written as `apps.workspace.returnsHidden: true` (docs/song.md,
//!   namespaces); shown again, the key goes, so a song that never hid them is unchanged.
//!
//! [`returns_hidden`] reads it, for any UI (the page reads the same field).

use crate::js::truthy;
use crate::json::{Obj, Value};
use crate::song::{err, Error, Tx};

/// The commands this module runs.
pub const NAMES: &[&str] = &["setReturnsHidden"];

/// The undo step's name a command gets when it names none.
pub fn label(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "setReturnsHidden" => "Hide or show return tracks",
        _ => return None,
    })
}

/// Whether the room (`Song::room()`) hides its return tracks (`apps.workspace.returnsHidden`).
pub fn returns_hidden(room: &Value) -> bool {
    room.as_obj().is_some_and(hidden_in)
}

fn hidden_in(room: &Obj) -> bool {
    truthy(
        room.get("apps")
            .and_then(|a| a.get("workspace"))
            .and_then(|w| w.get("returnsHidden")),
    )
}

pub fn exec(tx: &mut Tx, name: &str, c: &Obj, now: f64) -> Result<Value, Error> {
    match name {
        "setReturnsHidden" => {
            let hidden = truthy(c.get("hidden"));
            if hidden == hidden_in(tx.room()) {
                return Ok(Value::Bool(hidden));
            }
            let mut a = Obj::new();
            a.insert("app", "workspace");
            a.insert("target", "room");
            a.insert("key", "returnsHidden");
            crate::command::set_app(tx, &a, hidden.then_some(Value::Bool(true)))?;
            tx.touch(now)?;
            Ok(Value::Bool(hidden))
        }
        _ => err(format!("unknown command {name:?}")),
    }
}

#[cfg(test)]
mod tests {
    use crate::json::parse;
    use crate::{Song, Value};

    #[test]
    fn returns_are_hidden_shown_and_undone() {
        let mut s = Song::new_song("Returns", 1_765_000_000_000.0, 1);
        let before = s.room().get("apps").cloned();
        let run = |s: &mut Song, c: &str| s.apply(&parse(c).unwrap()).unwrap();
        assert!(!super::returns_hidden(s.room()));
        assert_eq!(
            run(&mut s, r#"{"cmd":"setReturnsHidden","hidden":true}"#),
            Value::Bool(true)
        );
        assert!(super::returns_hidden(s.room()));
        assert_eq!(
            s.room()
                .get("apps")
                .unwrap()
                .get("workspace")
                .unwrap()
                .to_json(),
            r#"{"returnsHidden":true}"#
        );
        // Shown again: the key goes.
        run(&mut s, r#"{"cmd":"setReturnsHidden","hidden":false}"#);
        assert!(!super::returns_hidden(s.room()));
        assert!(s
            .room()
            .get("apps")
            .unwrap()
            .get("workspace")
            .unwrap()
            .get("returnsHidden")
            .is_none());
        assert_eq!(s.undo().as_deref(), Some("Hide or show return tracks"));
        assert!(super::returns_hidden(s.room()));
        s.undo();
        assert_eq!(s.room().get("apps").cloned(), before, "as the new song was");
        // Saved and opened again: still hidden.
        run(&mut s, r#"{"cmd":"setReturnsHidden","hidden":true}"#);
        let text = s.save(1_765_000_000_001.0);
        let o = Song::open(&text, 1_765_000_000_002.0, 2).unwrap();
        assert!(super::returns_hidden(o.room()));
    }
}
