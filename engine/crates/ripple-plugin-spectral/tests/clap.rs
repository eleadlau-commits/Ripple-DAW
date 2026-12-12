//! Ripple Spectral as a CLAP plug-in, driven as a host (and clap-validator) drives one: its
//! descriptor, parameters and their text, state (in small pieces, and refusing garbage),
//! audio out of place and in place, parameter events in blocks and flushes, and not one
//! allocator call in `process` or `flush`.

use clap_sys::audio_buffer::clap_audio_buffer;
use clap_sys::events::*;
use clap_sys::ext::audio_ports::*;
use clap_sys::ext::latency::*;
use clap_sys::ext::params::*;
use clap_sys::ext::state::*;
use clap_sys::factory::plugin_factory::*;
use clap_sys::host::clap_host;
use clap_sys::plugin::*;
use clap_sys::process::*;
use clap_sys::stream::*;
use clap_sys::version::CLAP_VERSION;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{null, null_mut};

struct Counting;

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
    static CALLS: Cell<u64> = const { Cell::new(0) };
}

fn note() {
    let _ = WATCHING.try_with(|w| {
        if w.get() {
            let _ = CALLS.try_with(|c| c.set(c.get() + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        note();
        System.dealloc(ptr, layout)
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static A: Counting = Counting;

/// Runs `f` and counts the allocator calls it makes on this thread.
fn allocations<T>(f: impl FnOnce() -> T) -> (T, u64) {
    CALLS.with(|c| c.set(0));
    WATCHING.with(|w| w.set(true));
    let out = f();
    WATCHING.with(|w| w.set(false));
    (out, CALLS.with(|c| c.get()))
}

static HOST: clap_host = clap_host {
    clap_version: CLAP_VERSION,
    host_data: null_mut(),
    name: c"test".as_ptr(),
    vendor: c"test".as_ptr(),
    url: c"".as_ptr(),
    version: c"1".as_ptr(),
    get_extension: Some(host_extension),
    request_restart: Some(host_nothing),
    request_process: Some(host_nothing),
    request_callback: Some(host_nothing),
};

/// How many times the plug-in asked the host to read its parameters' values again.
static RESCANS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

unsafe extern "C" fn host_rescan(_h: *const clap_host, flags: u32) {
    assert_eq!(flags, CLAP_PARAM_RESCAN_VALUES);
    RESCANS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

static HOST_PARAMS: clap_host_params = clap_host_params {
    rescan: Some(host_rescan),
    clear: None,
    request_flush: None,
};

unsafe extern "C" fn host_extension(_h: *const clap_host, id: *const c_char) -> *const c_void {
    if CStr::from_ptr(id) == CLAP_EXT_PARAMS {
        &HOST_PARAMS as *const clap_host_params as *const c_void
    } else {
        null()
    }
}
unsafe extern "C" fn host_nothing(_h: *const clap_host) {}

/// A list of input events, made before the block.
struct Events(Vec<clap_event_param_value>);

unsafe extern "C" fn events_size(list: *const clap_input_events) -> u32 {
    (*((*list).ctx as *const Events)).0.len() as u32
}
unsafe extern "C" fn events_get(
    list: *const clap_input_events,
    i: u32,
) -> *const clap_event_header {
    let e = &*((*list).ctx as *const Events);
    &e.0[i as usize].header
}
unsafe extern "C" fn out_push(_l: *const clap_output_events, _e: *const clap_event_header) -> bool {
    true
}

fn param_event(time: u32, id: u32, value: f64, space: u16) -> clap_event_param_value {
    clap_event_param_value {
        header: clap_event_header {
            size: std::mem::size_of::<clap_event_param_value>() as u32,
            time,
            space_id: space,
            type_: CLAP_EVENT_PARAM_VALUE,
            flags: 0,
        },
        param_id: id,
        cookie: null_mut(),
        note_id: -1,
        port_index: -1,
        channel: -1,
        key: -1,
        value,
    }
}

struct Plugin {
    p: *const clap_plugin,
}

impl Plugin {
    fn new() -> Self {
        unsafe {
            assert!(ripple_plugin::clap::init(ripple_plugin_spectral::PLUGINS));
            let f = ripple_plugin::clap::get_factory(
                ripple_plugin_spectral::PLUGINS,
                CLAP_PLUGIN_FACTORY_ID.as_ptr(),
            ) as *const clap_plugin_factory;
            assert!(!f.is_null());
            assert_eq!(((*f).get_plugin_count.unwrap())(f), 1);
            let d = ((*f).get_plugin_descriptor.unwrap())(f, 0);
            let id = CStr::from_ptr((*d).id);
            assert_eq!(id, c"com.ripple.spectral");
            assert!(
                ((*f).create_plugin.unwrap())(f, &HOST, c"com.ripple.nothing".as_ptr()).is_null()
            );
            let p = ((*f).create_plugin.unwrap())(f, &HOST, id.as_ptr());
            assert!(!p.is_null());
            assert!(((*p).init.unwrap())(p));
            Self { p }
        }
    }
    fn ext<T>(&self, id: &CStr) -> &'static T {
        unsafe {
            let e = ((*self.p).get_extension.unwrap())(self.p, id.as_ptr()) as *const T;
            assert!(!e.is_null(), "{id:?}");
            &*e
        }
    }
    fn params(&self) -> &'static clap_plugin_params {
        self.ext(CLAP_EXT_PARAMS)
    }
    fn infos(&self) -> Vec<clap_param_info> {
        let pa = self.params();
        unsafe {
            (0..(pa.count.unwrap())(self.p))
                .map(|i| {
                    let mut info: clap_param_info = std::mem::zeroed();
                    assert!((pa.get_info.unwrap())(self.p, i, &mut info));
                    info
                })
                .collect()
        }
    }
    fn value(&self, id: u32) -> f64 {
        let mut v = 0.0;
        unsafe { assert!((self.params().get_value.unwrap())(self.p, id, &mut v)) };
        v
    }
    fn text(&self, id: u32, v: f64) -> String {
        let mut buf = [0 as c_char; 256];
        unsafe {
            assert!((self.params().value_to_text.unwrap())(
                self.p,
                id,
                v,
                buf.as_mut_ptr(),
                256
            ));
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        }
    }
    fn value_of_text(&self, id: u32, t: &str) -> Option<f64> {
        let c = std::ffi::CString::new(t).unwrap();
        let mut v = 0.0;
        unsafe {
            (self.params().text_to_value.unwrap())(self.p, id, c.as_ptr(), &mut v).then_some(v)
        }
    }
    fn flush(&self, events: &Events) {
        let input = clap_input_events {
            ctx: events as *const Events as *mut c_void,
            size: Some(events_size),
            get: Some(events_get),
        };
        let out = clap_output_events {
            ctx: null_mut(),
            try_push: Some(out_push),
        };
        unsafe { (self.params().flush.unwrap())(self.p, &input, &out) };
    }
    /// Saves its state, written in pieces of at most `piece` bytes.
    fn save(&self, piece: usize) -> Vec<u8> {
        struct Out(Vec<u8>, usize);
        unsafe extern "C" fn write(s: *const clap_ostream, b: *const c_void, n: u64) -> i64 {
            let o = &mut *((*s).ctx as *mut Out);
            let n = (n as usize).min(o.1);
            o.0.extend_from_slice(std::slice::from_raw_parts(b as *const u8, n));
            n as i64
        }
        let mut o = Out(Vec::new(), piece);
        let s = clap_ostream {
            ctx: &mut o as *mut Out as *mut c_void,
            write: Some(write),
        };
        let st: &clap_plugin_state = self.ext(CLAP_EXT_STATE);
        unsafe { assert!((st.save.unwrap())(self.p, &s)) };
        o.0
    }
    /// Loads a state, read in pieces of at most `piece` bytes.
    fn load(&self, bytes: &[u8], piece: usize) -> bool {
        struct In<'a>(&'a [u8], usize);
        unsafe extern "C" fn read(s: *const clap_istream, b: *mut c_void, n: u64) -> i64 {
            let i = &mut *((*s).ctx as *mut In);
            let n = (n as usize).min(i.1).min(i.0.len());
            std::ptr::copy_nonoverlapping(i.0.as_ptr(), b as *mut u8, n);
            i.0 = &i.0[n..];
            n as i64
        }
        let mut i = In(bytes, piece);
        let s = clap_istream {
            ctx: &mut i as *mut In as *mut c_void,
            read: Some(read),
        };
        let st: &clap_plugin_state = self.ext(CLAP_EXT_STATE);
        unsafe { (st.load.unwrap())(self.p, &s) }
    }
    fn activate(&self, rate: f64, max: u32) {
        unsafe {
            assert!(((*self.p).activate.unwrap())(self.p, rate, 1, max));
            assert!(((*self.p).start_processing.unwrap())(self.p));
        }
    }
    /// Processes a block, out of place (or in place), with these events.
    fn process(
        &self,
        input: &mut [Vec<f32>; 2],
        output: &mut [Vec<f32>; 2],
        events: &Events,
        in_place: bool,
    ) -> clap_process_status {
        let n = input[0].len() as u32;
        let mut ins = [input[0].as_mut_ptr(), input[1].as_mut_ptr()];
        let mut outs = if in_place {
            ins
        } else {
            [output[0].as_mut_ptr(), output[1].as_mut_ptr()]
        };
        let ib = clap_audio_buffer {
            data32: ins.as_mut_ptr(),
            data64: null_mut(),
            channel_count: 2,
            latency: 0,
            constant_mask: 0,
        };
        let mut ob = clap_audio_buffer {
            data32: outs.as_mut_ptr(),
            ..ib
        };
        let input_events = clap_input_events {
            ctx: events as *const Events as *mut c_void,
            size: Some(events_size),
            get: Some(events_get),
        };
        let out_events = clap_output_events {
            ctx: null_mut(),
            try_push: Some(out_push),
        };
        let pr = clap_process {
            steady_time: 0,
            frames_count: n,
            transport: null(),
            audio_inputs: &ib,
            audio_outputs: &mut ob,
            audio_inputs_count: 1,
            audio_outputs_count: 1,
            in_events: &input_events,
            out_events: &out_events,
        };
        unsafe { ((*self.p).process.unwrap())(self.p, &pr) }
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        unsafe {
            ((*self.p).destroy.unwrap())(self.p);
        }
    }
}

fn noise(n: usize, seed: &mut u32) -> Vec<f32> {
    (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
        })
        .collect()
}

#[test]
fn descriptor_ports_and_parameters() {
    let p = Plugin::new();
    unsafe {
        let d = &*(*p.p).desc;
        assert_eq!(CStr::from_ptr(d.name), c"Ripple Spectral");
        let first = CStr::from_ptr(*d.features);
        assert_eq!(first, c"audio-effect");
    }
    let ports: &clap_plugin_audio_ports = p.ext(CLAP_EXT_AUDIO_PORTS);
    unsafe {
        for input in [true, false] {
            assert_eq!((ports.count.unwrap())(p.p, input), 1);
            let mut info: clap_audio_port_info = std::mem::zeroed();
            assert!((ports.get.unwrap())(p.p, 0, input, &mut info));
            assert_eq!(info.channel_count, 2);
            assert_eq!(CStr::from_ptr(info.port_type), CLAP_PORT_STEREO);
            assert!(!(ports.get.unwrap())(p.p, 1, input, &mut info));
        }
    }
    let lat: &clap_plugin_latency = p.ext(CLAP_EXT_LATENCY);
    assert_eq!(
        unsafe { (lat.get.unwrap())(p.p) },
        4096,
        "a frame per device"
    );

    let infos = p.infos();
    assert_eq!(infos.len(), 28);
    let ids: Vec<u32> = infos.iter().map(|i| i.id).collect();
    let mut unique = ids.clone();
    unique.dedup();
    assert_eq!(unique.len(), ids.len());
    for info in &infos {
        let name = unsafe { CStr::from_ptr(info.name.as_ptr()) };
        assert!(!name.is_empty());
        assert!(info.min_value < info.max_value);
        assert!(info.default_value >= info.min_value && info.default_value <= info.max_value);
        assert_eq!(
            p.value(info.id),
            info.default_value,
            "{name:?} starts at its default"
        );
        // value -> text -> value -> the same text, across the range.
        for k in 0..=16 {
            let mut v = info.min_value + (info.max_value - info.min_value) * k as f64 / 16.0;
            if info.flags & CLAP_PARAM_IS_STEPPED != 0 {
                v = v.round();
            }
            let t = p.text(info.id, v);
            let back = p
                .value_of_text(info.id, &t)
                .unwrap_or_else(|| panic!("{name:?} {t}"));
            assert_eq!(p.text(info.id, back), t, "{name:?}");
        }
    }
    assert!(p.value_of_text(1, "lots").is_none());
    let mut v = 0.0;
    assert!(unsafe { !(p.params().get_value.unwrap())(p.p, 999, &mut v) });
}

#[test]
fn state_goes_and_comes_back_in_pieces() {
    let a = Plugin::new();
    let infos = a.infos();
    // Every parameter to a random value (stepped ones to whole numbers) by a flush.
    let mut seed = 7u32;
    let r = noise(infos.len(), &mut seed);
    let ev = Events(
        infos
            .iter()
            .zip(&r)
            .map(|(i, x)| {
                let mut v = i.min_value + (i.max_value - i.min_value) * (*x as f64 * 0.5 + 0.5);
                if i.flags & CLAP_PARAM_IS_STEPPED != 0 {
                    v = v.round();
                }
                param_event(0, i.id, v, CLAP_CORE_EVENT_SPACE_ID)
            })
            .collect(),
    );
    a.flush(&ev);
    for (i, e) in infos.iter().zip(&ev.0) {
        assert_eq!(a.value(i.id), e.value);
    }
    let state = a.save(7);
    assert_eq!(a.save(1 << 20), state);
    let b = Plugin::new();
    let rescans = RESCANS.load(std::sync::atomic::Ordering::Relaxed);
    assert!(b.load(&state, 3));
    assert!(
        RESCANS.load(std::sync::atomic::Ordering::Relaxed) > rescans,
        "a loaded state asks the host to read the values again"
    );
    for i in &infos {
        assert_eq!(b.value(i.id), a.value(i.id));
    }
    assert_eq!(b.save(5), state);
    // Garbage, an empty stream, and another namespace's events change nothing.
    assert!(!b.load(b"", 1));
    assert!(!b.load(b"{\"format\":\"something-else\"}", 64));
    b.flush(&Events(vec![param_event(0, infos[1].id, 30.0, 1)]));
    assert_eq!(b.save(64), state);
}

#[test]
fn process_leaves_its_input_alone_and_never_allocates() {
    let p = Plugin::new();
    let infos = p.infos();
    for (rate, max) in [(48_000.0, 512u32), (44_100.0, 64)] {
        p.activate(rate, max);
        let mut seed = 1u32;
        let mut heard = 0.0f32;
        for block in 0..200u32 {
            let n = (max - block % 3 * (max / 4)) as usize;
            let mut input = [noise(n, &mut seed), noise(n, &mut seed)];
            let keep = input.clone();
            let mut output = [vec![0.0f32; n], vec![0.0f32; n]];
            // A handful of events through the block, all over the parameters' ranges.
            let r = noise(6, &mut seed);
            let ev = Events(
                (0..6)
                    .map(|k| {
                        let info = &infos[(block as usize * 7 + k * 5) % infos.len()];
                        let x = r[k] as f64 * 0.5 + 0.5;
                        let v = info.min_value + (info.max_value - info.min_value) * x;
                        param_event((k * n / 6) as u32, info.id, v, CLAP_CORE_EVENT_SPACE_ID)
                    })
                    .collect(),
            );
            let in_place = block % 4 == 3;
            let (status, calls) = allocations(|| p.process(&mut input, &mut output, &ev, in_place));
            assert_eq!(calls, 0, "process allocates (block {block})");
            assert_eq!(status, CLAP_PROCESS_CONTINUE);
            let out = if in_place { &input } else { &output };
            assert!(out.iter().flatten().all(|x| x.is_finite()), "block {block}");
            heard = heard.max(out.iter().flatten().fold(0.0f32, |m, x| m.max(x.abs())));
            if !in_place {
                assert_eq!(input, keep, "the input is left as it was");
            }
            if block % 50 == 0 {
                let (_, calls) = allocations(|| p.flush(&ev));
                assert_eq!(calls, 0, "flush allocates");
            }
        }
        assert!(heard > 0.01);
        unsafe {
            ((*p.p).stop_processing.unwrap())(p.p);
            ((*p.p).deactivate.unwrap())(p.p);
        }
    }
}
