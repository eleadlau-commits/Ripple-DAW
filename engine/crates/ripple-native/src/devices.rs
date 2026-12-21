//! The page's free device chains (core/lite.js `devicesMessage`): what each owner's chain last
//! got, so a message sends the engine only what changed (as app/web/lite/mixwasm.js
//! `applyDevices` does for the browser's engine).

use ripple_engine::chain::{DeviceParams, MacroMap, Order, RackLayout, MACRO_MAPS, RACK_CHAINS};
use ripple_engine::racks::ChainLayout;
use ripple_engine::{Command, Controller};
use serde::Deserialize;
use std::collections::HashMap;

/// One device: its slot, kind code, on, and its numbers.
#[derive(Debug, Clone, Deserialize)]
pub struct UnitJson {
    pub slot: usize,
    pub code: u16,
    pub on: bool,
    #[serde(default)]
    pub floats: Vec<f32>,
}

/// A rack's chains (entries each) and macro mappings [macro, slot, index, min, max, log, curve,
/// S-curve] (the last two may be absent).
#[derive(Debug, Clone, Deserialize)]
pub struct RackJson {
    pub slot: usize,
    #[serde(default)]
    pub chains: Vec<Vec<f64>>,
    #[serde(default)]
    pub maps: Vec<Vec<f64>>,
}

/// The chains of an Instrument, Drum or MIDI Effect Rack (core/lite.js `chainLayoutFloats`).
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ChainsJson {
    pub slot: usize,
    #[serde(default)]
    pub chains: usize,
    #[serde(default)]
    pub returns: usize,
    #[serde(default)]
    pub floats: Vec<f32>,
}

/// A rack's layout as last sent: its chains' entries and its macro mappings.
type Layout = (Vec<Vec<f64>>, Vec<Vec<f64>>);

#[derive(Default)]
struct Owner {
    units: HashMap<usize, (u16, bool, Vec<f32>)>,
    racks: HashMap<usize, Layout>,
    chains: HashMap<usize, ChainsJson>,
    order: Option<Vec<f64>>,
}

/// Every owner's chain as last sent.
#[derive(Default)]
pub struct Devices {
    owners: HashMap<usize, Owner>,
}

impl Devices {
    /// The owners renumbered (`Backend::relane`): owner `l` becomes `lane(l)`.
    pub fn relane(&mut self, lane: impl Fn(usize) -> usize) {
        self.owners = self.owners.drain().map(|(l, o)| (lane(l), o)).collect();
    }
}

fn entries(v: &[f64]) -> Order {
    let list: Vec<u16> = v.iter().map(|&x| x.max(0.0) as u16).collect();
    Order::new(&list)
}

/// A rack's layout from the page's numbers.
pub fn layout(chains: &[Vec<f64>], maps: &[Vec<f64>]) -> RackLayout {
    let mut l = RackLayout::default();
    let n = chains.len().min(RACK_CHAINS);
    for (c, e) in chains.iter().take(n).enumerate() {
        l.chains[c] = entries(e);
    }
    l.count = n as u8;
    let m = maps.len().min(MACRO_MAPS);
    for (i, v) in maps.iter().take(m).enumerate() {
        let g = |k: usize| v.get(k).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        l.maps[i] = MacroMap {
            macro_index: g(0).max(0.0) as u8,
            target: g(1).max(0.0) as u16,
            param: g(2).max(0.0) as u32,
            min: g(3) as f32,
            max: g(4) as f32,
            log: g(5) != 0.0,
            curve: g(6).clamp(-1.0, 1.0) as f32,
            s_curve: g(7) != 0.0,
        };
    }
    l.map_count = m as u8;
    l
}

impl Devices {
    /// The commands that bring `track`'s chain to this, sent through `send`.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        ctl: &Controller,
        track: usize,
        units: Vec<UnitJson>,
        order: Vec<f64>,
        racks: Vec<RackJson>,
        chains: Vec<ChainsJson>,
        mut send: impl FnMut(Command),
    ) {
        let st = self.owners.entry(track).or_default();
        let mut seen = Vec::with_capacity(units.len());
        for u in units {
            seen.push(u.slot);
            match st.units.get(&u.slot) {
                Some((code, on, floats)) if *code == u.code => {
                    if *on != u.on || *floats != u.floats {
                        send(Command::SetDeviceParams {
                            track,
                            slot: u.slot,
                            params: Box::new(DeviceParams::new(u.on, &u.floats)),
                        });
                    }
                }
                _ => {
                    if let Some(device) = ctl.device(u.code, u.on, &u.floats) {
                        send(Command::SetDevice {
                            track,
                            slot: u.slot,
                            device: Some(device),
                        });
                    }
                    st.racks.remove(&u.slot);
                    st.chains.remove(&u.slot);
                }
            }
            st.units.insert(u.slot, (u.code, u.on, u.floats));
        }
        for r in racks {
            let key = (r.chains, r.maps);
            if st.racks.get(&r.slot) == Some(&key) {
                continue;
            }
            send(Command::SetRackLayout {
                track,
                slot: r.slot,
                layout: Box::new(layout(&key.0, &key.1)),
            });
            st.racks.insert(r.slot, key);
        }
        for c in chains {
            if st.chains.get(&c.slot) == Some(&c) {
                continue;
            }
            send(Command::SetChainLayout {
                track,
                slot: c.slot,
                layout: Box::new(ChainLayout::from_floats(&c.floats, c.chains, c.returns)),
            });
            st.chains.insert(c.slot, c);
        }
        if st.order.as_ref() != Some(&order) {
            send(Command::SetDeviceOrder {
                track,
                order: entries(&order),
            });
            st.order = Some(order);
        }
        let gone: Vec<usize> = st
            .units
            .keys()
            .copied()
            .filter(|s| !seen.contains(s))
            .collect();
        for slot in gone {
            send(Command::SetDevice {
                track,
                slot,
                device: None,
            });
            st.units.remove(&slot);
            st.racks.remove(&slot);
            st.chains.remove(&slot);
        }
    }
}

impl Devices {
    /// Stop all sound: every audio effect made afresh with its settings, so what its delay
    /// lines, reverbs and filters held (a feedback delay running away) is gone. The same
    /// commands as adding them; the old ones come back through the engine's garbage. Racks,
    /// instruments and MIDI effects stay (the engine releases their notes); so do plug-ins.
    /// Returns how many were renewed.
    pub fn renew_effects(&self, ctl: &Controller, mut send: impl FnMut(Command)) -> usize {
        let mut n = 0;
        let mut owners: Vec<_> = self.owners.iter().collect();
        owners.sort_by_key(|(t, _)| **t);
        for (&track, st) in owners {
            let mut units: Vec<_> = st.units.iter().collect();
            units.sort_by_key(|(s, _)| **s);
            for (&slot, (code, on, floats)) in units {
                let audio = ripple_engine::chain::kind(*code)
                    .is_some_and(|k| k.role == ripple_engine::chain::Role::Audio);
                if !audio {
                    continue;
                }
                if let Some(device) = ctl.device(*code, *on, floats) {
                    send(Command::SetDevice {
                        track,
                        slot,
                        device: Some(device),
                    });
                    n += 1;
                }
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_all_sound_renews_audio_effects_only() {
        let (_e, ctl) = ripple_engine::new(ripple_engine::Config {
            tracks: 2,
            ..Default::default()
        });
        let audio = ripple_engine::chain::kinds()
            .find(|k| k.role == ripple_engine::chain::Role::Audio)
            .expect("an audio effect")
            .code;
        let other = ripple_engine::chain::kinds()
            .find(|k| k.role != ripple_engine::chain::Role::Audio)
            .expect("another kind")
            .code;
        let mut d = Devices::default();
        let unit = |slot, code| UnitJson {
            slot,
            code,
            on: true,
            floats: vec![],
        };
        d.apply(
            &ctl,
            1,
            vec![unit(0, other), unit(1, audio)],
            vec![0.0, 1.0],
            vec![],
            vec![],
            |_| {},
        );
        let mut sent = Vec::new();
        let n = d.renew_effects(&ctl, |c| sent.push(c));
        assert_eq!(n, 1);
        assert!(matches!(
            sent[..],
            [Command::SetDevice {
                track: 1,
                slot: 1,
                device: Some(_)
            }]
        ));
        // Nothing the page sends next differs, so nothing more is sent for it.
        let mut again = 0;
        d.apply(
            &ctl,
            1,
            vec![unit(0, other), unit(1, audio)],
            vec![0.0, 1.0],
            vec![],
            vec![],
            |_| again += 1,
        );
        assert_eq!(again, 0);
    }

    #[test]
    fn only_what_changed_is_sent() {
        let (_e, ctl) = ripple_engine::new(ripple_engine::Config {
            tracks: 2,
            ..Default::default()
        });
        let mut d = Devices::default();
        let unit = |slot, code, on, f: f32| UnitJson {
            slot,
            code,
            on,
            floats: vec![1.0, f],
        };
        let mut sent = Vec::new();
        d.apply(
            &ctl,
            0,
            vec![unit(0, 1, true, 2.0), unit(1, 2, true, -10.0)],
            vec![0.0, 1.0],
            vec![],
            vec![],
            |c| sent.push(format!("{c:?}")),
        );
        assert_eq!(sent.len(), 3, "{sent:?}"); // two devices, the order
        sent.clear();
        d.apply(
            &ctl,
            0,
            vec![unit(0, 1, true, 3.0), unit(1, 2, true, -10.0)],
            vec![0.0, 1.0],
            vec![],
            vec![],
            |c| sent.push(format!("{c:?}")),
        );
        assert_eq!(sent.len(), 1);
        assert!(sent[0].starts_with("SetDeviceParams"));
        sent.clear();
        d.apply(
            &ctl,
            0,
            vec![unit(1, 2, true, -10.0)],
            vec![1.0],
            vec![],
            vec![],
            |c| sent.push(format!("{c:?}")),
        );
        assert!(
            sent[0].starts_with("SetDeviceOrder") && sent[1].starts_with("SetDevice {"),
            "{sent:?}"
        );
        let l = layout(
            &[vec![1.0, 2.0], vec![32768.0]],
            &[
                vec![0.0, 1.0, 5.0, -6.0, 6.0, 0.0],
                vec![1.0, 1.0, 6.0, 0.0, 1.0, 0.0, -0.5, 1.0],
            ],
        );
        assert_eq!(l.chains().len(), 2);
        assert_eq!(l.chains[1].entries(), &[0x8000]);
        assert_eq!(l.maps()[0].min, -6.0);
        assert_eq!((l.maps()[0].curve, l.maps()[0].s_curve), (0.0, false));
        assert_eq!((l.maps()[1].curve, l.maps()[1].s_curve), (-0.5, true));
        // A rack's chains go once, and again only when they change.
        sent.clear();
        let rack = |vol: f32| ChainsJson {
            slot: 1,
            chains: 1,
            returns: 0,
            floats: vec![
                0.0, 127.0, 0.0, 0.0, 0.0, 127.0, 0.0, 0.0, 0.0, 127.0, 0.0, 0.0, vol,
            ],
        };
        for v in [1.0, 1.0, 0.5] {
            d.apply(
                &ctl,
                0,
                vec![unit(1, 2, true, -10.0)],
                vec![1.0],
                vec![],
                vec![rack(v)],
                |c| sent.push(format!("{c:?}")),
            );
        }
        assert_eq!(
            sent.iter()
                .filter(|c| c.starts_with("SetChainLayout"))
                .count(),
            2
        );
    }
}
