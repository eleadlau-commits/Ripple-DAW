//! The free device chains for the page: devices put in slots, their settings, the order the
//! top runs in and racks' layouts (app/web/lite/mixwasm.js `applyDevices` writes the numbers
//! at `rl_device_ptr` first). Track numbers as everywhere (`RETURN_LANE + r` a return,
//! `0xffff` the master).

use crate::{send, with};
use ripple_engine::chain::{
    DeviceParams, MacroMap, Order, RackLayout, FLOATS, MACRO_MAPS, ORDER, RACK_CHAINS,
};
use ripple_engine::Command;
use std::cell::RefCell;

/// Room for a rack's layout: per chain a count and its entries, then the mappings, eight each.
const STAGE: usize = RACK_CHAINS * (ORDER + 1) + MACRO_MAPS * MAP_FLOATS;
/// A mapping's numbers: macro, target slot, float index or plug-in parameter id, min, max,
/// log, curve (-1..1), S-curve.
const MAP_FLOATS: usize = 8;

thread_local! {
    static STAGED: RefCell<[f32; STAGE]> = const { RefCell::new([0.0; STAGE]) };
}

fn staged<R>(f: impl FnOnce(&[f32; STAGE]) -> R) -> R {
    STAGED.with(|s| f(&s.borrow()))
}

/// Where to write the numbers the next call reads (up to `STAGE` floats).
#[no_mangle]
pub extern "C" fn rl_device_ptr() -> usize {
    STAGED.with(|s| s.borrow_mut().as_mut_ptr() as usize)
}

/// Puts a new device of kind `code` (ripple_engine::chain::KINDS) in slot `slot` of a track's
/// free chain, on or bypassed, with the settings written at `rl_device_ptr`. -2 for a code that
/// is no kind.
#[no_mangle]
pub extern "C" fn rl_device(track: u32, slot: u32, code: u32, on: u32) -> i32 {
    let floats = staged(|s| {
        let mut v = [0.0; FLOATS];
        v.copy_from_slice(&s[..FLOATS]);
        v
    });
    with(|st| {
        let Some(device) = st.ctl.device(code as u16, on != 0, &floats) else {
            return -2;
        };
        send(
            st,
            Command::SetDevice {
                track: track as usize,
                slot: slot as usize,
                device: Some(device),
            },
        )
    })
}

/// Empties a slot.
#[no_mangle]
pub extern "C" fn rl_device_clear(track: u32, slot: u32) -> i32 {
    with(|st| {
        send(
            st,
            Command::SetDevice {
                track: track as usize,
                slot: slot as usize,
                device: None,
            },
        )
    })
}

/// New settings for the device in a slot (on, and the numbers at `rl_device_ptr`).
#[no_mangle]
pub extern "C" fn rl_device_params(track: u32, slot: u32, on: u32) -> i32 {
    let params = staged(|s| Box::new(DeviceParams::new(on != 0, &s[..FLOATS])));
    with(|st| {
        send(
            st,
            Command::SetDeviceParams {
                track: track as usize,
                slot: slot as usize,
                params,
            },
        )
    })
}

/// The order the top of the chain runs in: `count` entries at `rl_device_ptr` (slots, or
/// 0x8000 + a plug-in insert slot). The first order makes the track run its free chain.
#[no_mangle]
pub extern "C" fn rl_device_order(track: u32, count: u32) -> i32 {
    let order = staged(|s| entries(&s[..(count as usize).min(ORDER)]));
    with(|st| {
        send(
            st,
            Command::SetDeviceOrder {
                track: track as usize,
                order,
            },
        )
    })
}

fn entries(v: &[f32]) -> Order {
    let mut list = [0u16; ORDER];
    let n = v.len().min(ORDER);
    for (d, x) in list.iter_mut().zip(v) {
        *d = x.max(0.0) as u16;
    }
    Order::new(&list[..n])
}

/// A rack's layout, from `rl_device_ptr`: for each of `chains` chains its count of entries and
/// the entries, then `maps` mappings of [`MAP_FLOATS`] numbers (macro, target slot, float index
/// or plug-in parameter id, min, max, log, curve, S-curve).
#[no_mangle]
pub extern "C" fn rl_rack_layout(track: u32, slot: u32, chains: u32, maps: u32) -> i32 {
    let layout = staged(|s| {
        let mut l = RackLayout::default();
        let mut at = 0;
        let chains = (chains as usize).min(RACK_CHAINS);
        for chain in l.chains.iter_mut().take(chains) {
            let n = (s[at].max(0.0) as usize).min(ORDER);
            *chain = entries(&s[at + 1..at + 1 + n]);
            at += 1 + n;
        }
        l.count = chains as u8;
        let maps = (maps as usize).min(MACRO_MAPS);
        for m in 0..maps {
            let v = &s[at + MAP_FLOATS * m..at + MAP_FLOATS * (m + 1)];
            l.maps[m] = MacroMap {
                macro_index: v[0].max(0.0) as u8,
                target: v[1].max(0.0) as u16,
                param: v[2].max(0.0) as u32,
                min: v[3],
                max: v[4],
                log: v[5] != 0.0,
                curve: if v[6].is_finite() {
                    v[6].clamp(-1.0, 1.0)
                } else {
                    0.0
                },
                s_curve: v[7] != 0.0,
            };
        }
        l.map_count = maps as u8;
        Box::new(l)
    });
    with(|st| {
        send(
            st,
            Command::SetRackLayout {
                track: track as usize,
                slot: slot as usize,
                layout,
            },
        )
    })
}

thread_local! {
    static CHAIN_STAGED: RefCell<Vec<f32>> =
        RefCell::new(vec![0.0; ripple_engine::racks::LAYOUT_FLOATS]);
}

/// Where to write a rack's chains for `rl_chain_layout` (up to `racks::LAYOUT_FLOATS` floats).
#[no_mangle]
pub extern "C" fn rl_chain_ptr() -> usize {
    CHAIN_STAGED.with(|s| s.borrow_mut().as_mut_ptr() as usize)
}

/// The chains of the Instrument, Drum or MIDI Effect Rack in slot `slot`, from `rl_chain_ptr`
/// (`chains` chains and `returns` return chains, as `racks::ChainLayout::from_floats` reads).
#[no_mangle]
pub extern "C" fn rl_chain_layout(track: u32, slot: u32, chains: u32, returns: u32) -> i32 {
    let layout = CHAIN_STAGED.with(|s| {
        Box::new(ripple_engine::racks::ChainLayout::from_floats(
            &s.borrow(),
            chains as usize,
            returns as usize,
        ))
    });
    with(|st| {
        send(
            st,
            Command::SetChainLayout {
                track: track as usize,
                slot: slot as usize,
                layout,
            },
        )
    })
}
