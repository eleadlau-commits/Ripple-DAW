//! The CLAP face: each plug-in with a stereo port in and out (processed in place when the host
//! pairs them), its fields as parameters in their own units, its settings JSON as its state,
//! and its latency and tail.
//!
//! `process` and `flush` run on the audio thread: they read the block's events into a list
//! made beforehand and run the devices, and never allocate, free, lock or block.

#![allow(clippy::missing_safety_doc)]

use crate::core::{sort_changes, Change, Dsp, Shared, Transport, CHANGES};
use crate::spec::{PluginInfo, Shape, URL, VENDOR};
use clap_sys::events::*;
use clap_sys::ext::audio_ports::*;
use clap_sys::ext::latency::*;
use clap_sys::ext::params::*;
use clap_sys::ext::state::*;
use clap_sys::ext::tail::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::fixedpoint::CLAP_BEATTIME_FACTOR;
use clap_sys::host::clap_host;
use clap_sys::id::clap_id;
use clap_sys::plugin::*;
use clap_sys::process::*;
use clap_sys::stream::*;
use clap_sys::version::CLAP_VERSION;
use std::cell::UnsafeCell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::null;
use std::sync::{Arc, OnceLock};

/// A plug-in's descriptor, with the pointers CLAP wants.
struct Descriptor {
    raw: clap_plugin_descriptor,
    _features: Box<[*const c_char]>,
}

// SAFETY: every pointer in it is to 'static data, never written.
unsafe impl Send for Descriptor {}
unsafe impl Sync for Descriptor {}

struct Library {
    plugins: &'static [&'static PluginInfo],
    descriptors: Vec<Descriptor>,
}

static LIBRARY: OnceLock<Library> = OnceLock::new();

fn library(plugins: &'static [&'static PluginInfo]) -> &'static Library {
    LIBRARY.get_or_init(|| Library {
        plugins,
        descriptors: plugins
            .iter()
            .map(|p| {
                let features: Box<[*const c_char]> = p
                    .clap_features
                    .iter()
                    .map(|f| f.as_ptr())
                    .chain([null()])
                    .collect();
                Descriptor {
                    raw: clap_plugin_descriptor {
                        clap_version: CLAP_VERSION,
                        id: p.clap_id.as_ptr(),
                        name: p.name.as_ptr(),
                        vendor: VENDOR.as_ptr(),
                        url: URL.as_ptr(),
                        manual_url: URL.as_ptr(),
                        support_url: URL.as_ptr(),
                        version: p.version.as_ptr(),
                        description: p.description.as_ptr(),
                        features: features.as_ptr(),
                    },
                    _features: features,
                }
            })
            .collect(),
    })
}

/// The library's `clap_entry.init`.
pub fn init(plugins: &'static [&'static PluginInfo]) -> bool {
    library(plugins);
    true
}

/// The library's `clap_entry.get_factory`.
pub unsafe fn get_factory(
    plugins: &'static [&'static PluginInfo],
    id: *const c_char,
) -> *const c_void {
    library(plugins);
    if !id.is_null() && CStr::from_ptr(id) == CLAP_PLUGIN_FACTORY_ID {
        &FACTORY as *const clap_plugin_factory as *const c_void
    } else {
        null()
    }
}

static FACTORY: clap_plugin_factory = clap_plugin_factory {
    get_plugin_count: Some(factory_count),
    get_plugin_descriptor: Some(factory_descriptor),
    create_plugin: Some(factory_create),
};

unsafe extern "C" fn factory_count(_f: *const clap_plugin_factory) -> u32 {
    LIBRARY.get().map_or(0, |l| l.plugins.len() as u32)
}

unsafe extern "C" fn factory_descriptor(
    _f: *const clap_plugin_factory,
    index: u32,
) -> *const clap_plugin_descriptor {
    LIBRARY
        .get()
        .and_then(|l| l.descriptors.get(index as usize))
        .map_or(null(), |d| &d.raw)
}

unsafe extern "C" fn factory_create(
    _f: *const clap_plugin_factory,
    host: *const clap_host,
    id: *const c_char,
) -> *const clap_plugin {
    let Some(lib) = LIBRARY.get() else {
        return null();
    };
    if id.is_null() || host.is_null() {
        return null();
    }
    let id = CStr::from_ptr(id);
    let Some(i) = lib.plugins.iter().position(|p| p.clap_id == id) else {
        return null();
    };
    let p = Box::new(Plugin {
        raw: clap_plugin {
            desc: &lib.descriptors[i].raw,
            plugin_data: std::ptr::null_mut(),
            init: Some(plugin_init),
            destroy: Some(plugin_destroy),
            activate: Some(plugin_activate),
            deactivate: Some(plugin_deactivate),
            start_processing: Some(plugin_start),
            stop_processing: Some(plugin_stop),
            reset: Some(plugin_reset),
            process: Some(plugin_process),
            get_extension: Some(plugin_extension),
            on_main_thread: Some(plugin_main_thread),
        },
        host,
        shared: Arc::new(Shared::new(lib.plugins[i])),
        dsp: UnsafeCell::new(None),
        changes: UnsafeCell::new(vec![Change::default(); CHANGES].into_boxed_slice()),
    });
    let p = Box::into_raw(p);
    (*p).raw.plugin_data = p as *mut c_void;
    &(*p).raw
}

/// A plug-in instance: CLAP's struct first, so its pointer is the instance's.
#[repr(C)]
struct Plugin {
    raw: clap_plugin,
    host: *const clap_host,
    shared: Arc<Shared>,
    dsp: UnsafeCell<Option<Box<Dsp>>>,
    changes: UnsafeCell<Box<[Change]>>,
}

unsafe fn this<'a>(p: *const clap_plugin) -> &'a Plugin {
    &*((*p).plugin_data as *const Plugin)
}

unsafe extern "C" fn plugin_init(_p: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn plugin_destroy(p: *const clap_plugin) {
    drop(Box::from_raw((*p).plugin_data as *mut Plugin));
}

unsafe extern "C" fn plugin_activate(
    p: *const clap_plugin,
    rate: f64,
    _min: u32,
    max: u32,
) -> bool {
    let me = this(p);
    // Main thread, not processing: the devices are made here.
    *me.dsp.get() = Some(Box::new(Dsp::new(me.shared.clone(), rate, max as usize)));
    true
}

unsafe extern "C" fn plugin_deactivate(p: *const clap_plugin) {
    *this(p).dsp.get() = None;
}

unsafe extern "C" fn plugin_start(_p: *const clap_plugin) -> bool {
    true
}

unsafe extern "C" fn plugin_stop(_p: *const clap_plugin) {}

unsafe extern "C" fn plugin_reset(p: *const clap_plugin) {
    if let Some(d) = (*this(p).dsp.get()).as_deref_mut() {
        d.reset();
    }
}

unsafe extern "C" fn plugin_main_thread(_p: *const clap_plugin) {}

/// The block's parameter changes, into `out`; how many.
unsafe fn read_events(
    info: &PluginInfo,
    events: *const clap_input_events,
    out: &mut [Change],
) -> usize {
    let Some(ev) = events.as_ref() else {
        return 0;
    };
    let (Some(size), Some(get)) = (ev.size, ev.get) else {
        return 0;
    };
    let mut count = 0;
    for k in 0..size(ev) {
        let h = get(ev, k);
        if h.is_null() || (*h).space_id != CLAP_CORE_EVENT_SPACE_ID {
            continue;
        }
        if (*h).type_ != CLAP_EVENT_PARAM_VALUE || count >= out.len() {
            continue;
        }
        let e = &*(h as *const clap_event_param_value);
        let Some(i) = info.index_of(e.param_id) else {
            continue;
        };
        let Some((_, f)) = info.field(i) else {
            continue;
        };
        out[count] = Change {
            at: (*h).time,
            index: i as u32,
            value: f.from_clap(e.value),
        };
        count += 1;
    }
    count
}

unsafe extern "C" fn plugin_process(
    p: *const clap_plugin,
    pr: *const clap_process,
) -> clap_process_status {
    let me = this(p);
    let Some(pr) = pr.as_ref() else {
        return CLAP_PROCESS_ERROR;
    };
    let Some(dsp) = (*me.dsp.get()).as_deref_mut() else {
        return CLAP_PROCESS_ERROR;
    };
    let changes = &mut *me.changes.get();
    let count = read_events(me.shared.info, pr.in_events, changes);
    let changes = &mut changes[..count];
    sort_changes(changes);
    let mut t = Transport::default();
    if let Some(tr) = pr.transport.as_ref() {
        if tr.flags & CLAP_TRANSPORT_HAS_TEMPO != 0 {
            t.bpm = tr.tempo;
        }
        if tr.flags & CLAP_TRANSPORT_HAS_BEATS_TIMELINE != 0 {
            t.quarters = tr.song_pos_beats as f64 / CLAP_BEATTIME_FACTOR as f64;
        }
        t.playing = tr.flags & CLAP_TRANSPORT_IS_PLAYING != 0;
    }
    let n = pr.frames_count as usize;
    if n == 0 || pr.audio_inputs_count < 1 || pr.audio_outputs_count < 1 {
        dsp.process(&mut [], &mut [], &t, changes);
        return CLAP_PROCESS_CONTINUE;
    }
    let (ins, outs) = (&*pr.audio_inputs, &*pr.audio_outputs);
    if ins.channel_count < 2
        || outs.channel_count < 2
        || ins.data32.is_null()
        || outs.data32.is_null()
    {
        return CLAP_PROCESS_ERROR;
    }
    let i = std::slice::from_raw_parts(ins.data32 as *const *mut f32, 2);
    let o = std::slice::from_raw_parts(outs.data32 as *const *mut f32, 2);
    if i.iter().chain(o).any(|c| c.is_null()) {
        return CLAP_PROCESS_ERROR;
    }
    for c in 0..2 {
        if i[c] != o[c] {
            std::ptr::copy_nonoverlapping(i[c], o[c], n);
        }
    }
    let l = std::slice::from_raw_parts_mut(o[0], n);
    let r = std::slice::from_raw_parts_mut(o[1], n);
    dsp.process(l, r, &t, changes);
    (*pr.audio_outputs).constant_mask = 0;
    CLAP_PROCESS_CONTINUE
}

unsafe extern "C" fn plugin_extension(_p: *const clap_plugin, id: *const c_char) -> *const c_void {
    if id.is_null() {
        return null();
    }
    let id = CStr::from_ptr(id);
    if id == CLAP_EXT_PARAMS {
        &PARAMS as *const _ as *const c_void
    } else if id == CLAP_EXT_STATE {
        &STATE as *const _ as *const c_void
    } else if id == CLAP_EXT_AUDIO_PORTS {
        &PORTS as *const _ as *const c_void
    } else if id == CLAP_EXT_LATENCY {
        &LATENCY as *const _ as *const c_void
    } else if id == CLAP_EXT_TAIL {
        &TAIL as *const _ as *const c_void
    } else {
        null()
    }
}

// Parameters.

static PARAMS: clap_plugin_params = clap_plugin_params {
    count: Some(params_count),
    get_info: Some(params_info),
    get_value: Some(params_value),
    value_to_text: Some(params_to_text),
    text_to_value: Some(params_from_text),
    flush: Some(params_flush),
};

fn copy_str(src: &str, dst: &mut [c_char]) {
    let b = src.as_bytes();
    let mut n = b.len().min(dst.len().saturating_sub(1));
    while n > 0 && !src.is_char_boundary(n) {
        n -= 1;
    }
    for (d, s) in dst.iter_mut().zip(&b[..n]) {
        *d = *s as c_char;
    }
    if let Some(z) = dst.get_mut(n) {
        *z = 0;
    }
}

unsafe extern "C" fn params_count(p: *const clap_plugin) -> u32 {
    this(p).shared.info.param_count() as u32
}

unsafe extern "C" fn params_info(
    p: *const clap_plugin,
    index: u32,
    out: *mut clap_param_info,
) -> bool {
    let info = this(p).shared.info;
    let (Some((id, d, f)), Some(out)) = (info.params().nth(index as usize), out.as_mut()) else {
        return false;
    };
    out.id = id;
    out.flags = CLAP_PARAM_IS_AUTOMATABLE;
    if f.stepped() {
        out.flags |= CLAP_PARAM_IS_STEPPED;
    }
    if matches!(f.shape, Shape::Choice(_)) {
        out.flags |= CLAP_PARAM_IS_ENUM;
    }
    out.cookie = std::ptr::null_mut();
    copy_str(&info.param_name(d, f), &mut out.name);
    copy_str(
        if info.devices.len() > 1 {
            info.devices[d].title
        } else {
            ""
        },
        &mut out.module,
    );
    (out.min_value, out.max_value, out.default_value) = f.clap_range();
    true
}

unsafe fn field(
    p: *const clap_plugin,
    id: clap_id,
) -> Option<(usize, &'static crate::spec::Field)> {
    let info = this(p).shared.info;
    let i = info.index_of(id)?;
    Some((i, info.field(i)?.1))
}

unsafe extern "C" fn params_value(p: *const clap_plugin, id: clap_id, out: *mut f64) -> bool {
    match (field(p, id), out.is_null()) {
        (Some((i, f)), false) => {
            *out = f.to_clap(this(p).shared.get(i));
            true
        }
        _ => false,
    }
}

unsafe extern "C" fn params_to_text(
    p: *const clap_plugin,
    id: clap_id,
    value: f64,
    out: *mut c_char,
    capacity: u32,
) -> bool {
    let Some((_, f)) = field(p, id) else {
        return false;
    };
    if out.is_null() || capacity == 0 {
        return false;
    }
    copy_str(
        &f.text(f.from_clap(value)),
        std::slice::from_raw_parts_mut(out, capacity as usize),
    );
    true
}

unsafe extern "C" fn params_from_text(
    p: *const clap_plugin,
    id: clap_id,
    text: *const c_char,
    out: *mut f64,
) -> bool {
    let Some((_, f)) = field(p, id) else {
        return false;
    };
    if text.is_null() || out.is_null() {
        return false;
    }
    match f.parse(&CStr::from_ptr(text).to_string_lossy()) {
        Some(v) => {
            *out = f.to_clap(v);
            true
        }
        None => false,
    }
}

unsafe extern "C" fn params_flush(
    p: *const clap_plugin,
    events: *const clap_input_events,
    _out: *const clap_output_events,
) {
    let me = this(p);
    let changes = &mut *me.changes.get();
    let count = read_events(me.shared.info, events, changes);
    if let Some(dsp) = (*me.dsp.get()).as_deref_mut() {
        // Active: the audio thread (or no thread processing): the devices hear them now.
        let changes = &mut changes[..count];
        sort_changes(changes);
        dsp.process(&mut [], &mut [], &Transport::default(), changes);
    } else {
        for c in &changes[..count] {
            me.shared.set_outside(c.index as usize, c.value);
        }
    }
}

// State.

static STATE: clap_plugin_state = clap_plugin_state {
    save: Some(state_save),
    load: Some(state_load),
};

unsafe extern "C" fn state_save(p: *const clap_plugin, s: *const clap_ostream) -> bool {
    let Some(s) = s.as_ref() else {
        return false;
    };
    let Some(write) = s.write else {
        return false;
    };
    let bytes = this(p).shared.save();
    let mut done = 0;
    while done < bytes.len() {
        let n = write(
            s,
            bytes[done..].as_ptr() as *const c_void,
            (bytes.len() - done) as u64,
        );
        if n <= 0 {
            return false;
        }
        done += n as usize;
    }
    true
}

unsafe extern "C" fn state_load(p: *const clap_plugin, s: *const clap_istream) -> bool {
    let Some(s) = s.as_ref() else {
        return false;
    };
    let Some(read) = s.read else {
        return false;
    };
    let mut bytes = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = read(s, buf.as_mut_ptr() as *mut c_void, buf.len() as u64);
        if n < 0 {
            return false;
        }
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n as usize]);
        if bytes.len() > 1 << 24 {
            return false;
        }
    }
    let me = this(p);
    if !me.shared.load(&bytes) {
        return false;
    }
    // The values changed: the host reads them again (main thread, as state loads are).
    let host = &*me.host;
    if let Some(get) = host.get_extension {
        let ext = get(host, CLAP_EXT_PARAMS.as_ptr()) as *const clap_host_params;
        if let Some(rescan) = ext.as_ref().and_then(|e| e.rescan) {
            rescan(host, CLAP_PARAM_RESCAN_VALUES);
        }
    }
    true
}

// Ports, latency, tail.

static PORTS: clap_plugin_audio_ports = clap_plugin_audio_ports {
    count: Some(ports_count),
    get: Some(ports_get),
};

unsafe extern "C" fn ports_count(_p: *const clap_plugin, _input: bool) -> u32 {
    1
}

unsafe extern "C" fn ports_get(
    _p: *const clap_plugin,
    index: u32,
    input: bool,
    out: *mut clap_audio_port_info,
) -> bool {
    let Some(out) = out.as_mut() else {
        return false;
    };
    if index != 0 {
        return false;
    }
    out.id = 0;
    copy_str(if input { "Input" } else { "Output" }, &mut out.name);
    out.flags = CLAP_AUDIO_PORT_IS_MAIN;
    out.channel_count = 2;
    out.port_type = CLAP_PORT_STEREO.as_ptr();
    out.in_place_pair = 0;
    true
}

static LATENCY: clap_plugin_latency = clap_plugin_latency {
    get: Some(latency_get),
};

unsafe extern "C" fn latency_get(p: *const clap_plugin) -> u32 {
    this(p).shared.latency()
}

static TAIL: clap_plugin_tail = clap_plugin_tail {
    get: Some(tail_get),
};

unsafe extern "C" fn tail_get(p: *const clap_plugin) -> u32 {
    this(p).shared.tail()
}
