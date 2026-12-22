//! The template songs (the first-run flow and New from Template), the page's own
//! (`app/web/lite/templates/`): `scripts/gen-ui-templates.mjs` writes each as a .ripple file
//! without its files (`templates/<id>.ripple`), the Ripple Kit's one-shots they share once
//! (`templates/kit.json`) and what the flow shows of each (`templates/list.json`);
//! `app/web/lite/uitemplates.test.mjs` fails when they are stale. Empty is the app's own new
//! song.

use ripple_song::json::{parse, Value};
use ripple_song::Song;

const LIST: &str = include_str!("templates/list.json");
const KIT: &str = include_str!("templates/kit.json");
const BEAT: &str = include_str!("templates/beat.ripple");
const SONG: &str = include_str!("templates/song.ripple");
const LIVE: &str = include_str!("templates/live.ripple");

/// The room id the generated files hold in place of a real one.
pub const ROOM: &str = "@ROOM@";

/// A template as the flow shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub about: String,
    pub title: String,
    /// What the status line says once it opens.
    pub hint: String,
    /// All Session (the Live set).
    pub session: bool,
    /// Built (Empty isn't: it is a new song).
    pub build: bool,
    /// Plays the Ripple Kit's sounds.
    pub kit: bool,
}

/// The templates, in the order the flow shows them.
pub fn list() -> Vec<Template> {
    let v = parse(LIST).expect("templates/list.json reads");
    v.as_arr()
        .map(|a| {
            a.iter()
                .map(|t| {
                    let s = |k: &str| t.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                    let b = |k: &str| matches!(t.get(k), Some(Value::Bool(true)));
                    Template {
                        id: s("id"),
                        name: s("name"),
                        about: s("about"),
                        title: s("title"),
                        hint: s("hint"),
                        session: b("session"),
                        build: b("build"),
                        kit: b("kit"),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn get(id: &str) -> Option<Template> {
    list().into_iter().find(|t| t.id == id)
}

/// A fresh room id, as core/model.js newId makes them (`r-<time><counter><random>`).
fn room_id(now: f64, seed: u32) -> String {
    let b36 = |mut n: u64| {
        const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        let mut s = Vec::new();
        loop {
            s.push(D[(n % 36) as usize]);
            n /= 36;
            if n == 0 {
                break;
            }
        }
        s.reverse();
        String::from_utf8(s).unwrap_or_default()
    };
    format!(
        "r-{}{:0>2}{:0>3}",
        b36(now as u64),
        b36((seed % 1296) as u64),
        b36((seed / 7 % 46656) as u64)
    )
}

/// The template's song file text: its room a new one, the kit's sounds in it when it plays
/// them. None for Empty (and an unknown id).
pub fn text(id: &str, now: f64, seed: u32) -> Option<String> {
    let t = get(id)?;
    let body = match id {
        "beat" => BEAT,
        "song" => SONG,
        "live" => LIVE,
        _ => return None,
    };
    let room = room_id(now, seed);
    let text = body.replace(&format!("\"{ROOM}\""), &format!("\"{room}\""));
    if !t.kit {
        return Some(text);
    }
    // The kit's files go in its `files` (left empty by the generator).
    let mut v = parse(&text).ok()?;
    let kit = parse(KIT).ok()?;
    if let Value::Obj(o) = &mut v {
        o.insert("files", kit);
    }
    Some(v.to_json())
}

/// The template as a song, its history empty (Empty: a new song).
pub fn song(id: &str) -> Result<Song, String> {
    let t = get(id).ok_or_else(|| format!("There is no template {id}"))?;
    if !t.build {
        return Ok(crate::open::new_song());
    }
    let now = crate::open::now_ms();
    let seed = (now as u64 ^ 0x9e37_79b9) as u32 | 1;
    let text = text(id, now, seed).ok_or("The template couldn't be read")?;
    crate::open::open_text(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_pages_templates() {
        let ids: Vec<String> = list().into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["beat", "song", "live", "empty"]);
        assert!(get("live").unwrap().session);
        assert!(!get("empty").unwrap().build);
    }

    #[test]
    fn each_opens_as_a_song_with_its_sounds_and_a_room_of_its_own() {
        for t in list() {
            let s = song(&t.id).unwrap();
            assert!(!s.can_undo());
            if t.build {
                assert_eq!(
                    s.room().get("title").and_then(Value::as_str),
                    Some(t.title.as_str())
                );
                let id = s.room().get("id").and_then(Value::as_str).unwrap();
                assert!(id.starts_with("r-") && id != ROOM, "{id}");
                let files = s.files().as_obj().map_or(0, |o| o.len());
                assert_eq!(files > 0, t.kit, "{}", t.id);
            }
        }
        let a = text("beat", 1.0, 3).unwrap();
        let b = text("beat", 1.0, 5).unwrap();
        assert_ne!(a, b, "two songs from one template are two rooms");
    }
}
