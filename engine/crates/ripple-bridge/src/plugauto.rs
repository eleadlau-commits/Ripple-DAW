//! Plug-in parameters' automation keys (`plug:<slot>:<id>`, lite.js plugOfKey). The envelopes
//! themselves are sent by [`crate::SongSync`] (song.js syncRest's `pluginAutomation`: the
//! track's own, a MIDI clip's in place of it while the clip plays, taken off while overridden
//! by hand or being written over).

/// `plug:<slot -1..9>:<id>` (lite.js plugOfKey): (slot, id).
pub fn plug_of(key: &str) -> Option<(i32, u32)> {
    let rest = key.strip_prefix("plug:")?;
    let (slot, id) = rest.split_once(':')?;
    let slot: i32 = match slot {
        "-1" => -1,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_digit() => s.parse().ok()?,
        _ => return None,
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((slot, id.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_name_a_slot_and_a_parameter() {
        assert_eq!(plug_of("plug:0:12"), Some((0, 12)));
        assert_eq!(plug_of("plug:-1:3"), Some((-1, 3)));
        assert_eq!(plug_of("plug:10:3"), None);
        assert_eq!(plug_of("plug:0:"), None);
        assert_eq!(plug_of("plug:0:x"), None);
        assert_eq!(plug_of("dev:eq-1:gain"), None);
    }
}
