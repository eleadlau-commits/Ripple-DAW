//! The AudioWorklet's status (engine-worklet.js postStatus; engine.js readStatus): one
//! Float64Array the page hands back after reading. Its layout: [position, master L, master R,
//! counting, seq, tempo changes landed, CPU load, glue reduction, limiter reduction, momentary,
//! short-term, integrated, the returns' peaks…, peaks…, reductions…, pads…, each track's
//! session…, the CPU meters…, each return's session…].

use crate::Meters;

/// Return tracks the engine has (engine RETURNS).
pub const RETURNS: usize = 8;
/// The fixed head before the tracks' numbers.
pub const HEAD: usize = 12 + RETURNS;
/// Numbers a session view takes (mixwasm.js SESSION_FIELDS).
pub const SESSION_FIELDS: usize = 9;
/// The watched lane's CPU row (ripple_engine::cpu::ROW, cpumeter.js CPU_ROW).
pub const CPU_ROW: usize = 70;

/// A status's length for `tracks` tracks (engine-worklet.js statusSize).
pub fn status_size(tracks: usize) -> usize {
    HEAD + (5 + SESSION_FIELDS) * tracks + RETURNS + 2 + CPU_ROW + RETURNS * SESSION_FIELDS
}

/// The tracks a status of `len` numbers is for (none if it isn't one).
pub fn tracks_of(len: usize) -> Option<usize> {
    let fixed = HEAD + RETURNS + 2 + CPU_ROW + RETURNS * SESSION_FIELDS;
    let t = len.checked_sub(fixed)?;
    (t % (5 + SESSION_FIELDS) == 0).then_some(t / (5 + SESSION_FIELDS))
}

/// What the bridge reads of a status.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkletStatus {
    pub position: f64,
    pub counting: f64,
    pub seq: u64,
    pub meters: Meters,
    /// Each track's session, then each return's (mixwasm.js sessionView).
    pub session: Vec<crate::SlotState>,
    pub returns_session: Vec<crate::SlotState>,
}

/// Reads a status (engine.js readStatus's parts the bridge uses). None if it isn't one.
pub fn read(s: &[f64]) -> Option<WorkletStatus> {
    let t = tracks_of(s.len())?;
    let f = |i: usize| s[i] as f32;
    Some(WorkletStatus {
        position: s[0],
        counting: s[3],
        seq: s[4] as u64,
        meters: Meters {
            tracks: s[HEAD..HEAD + t].iter().map(|&x| x as f32).collect(),
            reductions: s[HEAD + t..HEAD + 2 * t]
                .iter()
                .map(|&x| x as f32)
                .collect(),
            returns: s[12..HEAD].iter().map(|&x| x as f32).collect(),
            master: [f(1), f(2)],
            master_reductions: [f(7), f(8)],
            loudness: [f(9), f(10), f(11)],
            power: None,
        },
        session: (0..t)
            .map(|i| {
                let at = HEAD + 3 * t + i * SESSION_FIELDS;
                crate::SlotState::of_numbers(&s[at..at + SESSION_FIELDS])
            })
            .collect(),
        returns_session: (0..RETURNS)
            .map(|r| {
                let at = s.len() - RETURNS * SESSION_FIELDS + r * SESSION_FIELDS;
                crate::SlotState::of_numbers(&s[at..at + SESSION_FIELDS])
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_is_read_where_the_worklet_writes_it() {
        let t = 64;
        let mut s = vec![0.0; status_size(t)];
        s[0] = 4800.0;
        s[1] = 0.5;
        s[4] = 3.0;
        s[12 + 2] = 0.25; // return C
        s[HEAD + 5] = 0.75; // track 6's peak
        s[HEAD + t + 5] = -3.0; // its reduction

        // Track 3 plays row 2 from frame 9600 and waits to stop at 19200 (flags: active,
        // playing, next, stop).
        let ses = HEAD + 3 * t + 3 * SESSION_FIELDS;
        s[ses..ses + SESSION_FIELDS].copy_from_slice(&[
            15.0, 2.0, 2.0, 9600.0, 9600.0, 9600.0, 96000.0, -1.0, 19200.0,
        ]);
        let r = read(&s).unwrap();
        let v = r.session[3];
        assert!(v.active);
        assert_eq!(v.launches, 2);
        assert_eq!(v.playing.unwrap().scene, Some(2));
        assert_eq!(v.playing.unwrap().loop_len, 96000);
        let n = v.next.unwrap();
        assert!(n.stop && n.scene.is_none() && n.at == 19200);
        assert_eq!(r.session[4], crate::SlotState::default());
        assert_eq!(r.returns_session.len(), RETURNS);
        assert_eq!(tracks_of(s.len()), Some(t));
        assert_eq!(r.position, 4800.0);
        assert_eq!(r.seq, 3);
        assert_eq!(r.meters.master[0], 0.5);
        assert_eq!(r.meters.returns[2], 0.25);
        assert_eq!(r.meters.tracks[5], 0.75);
        assert_eq!(r.meters.reductions[5], -3.0);
        assert!(read(&s[1..]).is_none());
    }
}
