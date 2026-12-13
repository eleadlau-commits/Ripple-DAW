//! A VST3 plug-in for testing Ripple's host, built from the `vst3` crate's gain example
//! (MIT or Apache-2.0, coupler-rs/vst3-rs). It multiplies its input by its Gain parameter (ramping
//! through each block's points, sample-accurately, as hosts expect), adds
//! 0.1 for every note-on in a block (so tests can hear notes arrive), adds 1 when it is run
//! offline (so tests can hear the process mode), and keeps the gain as its state. Its controller
//! maps MIDI CC 7 to the Gain (IMidiMapping). A hidden parameter (id 6) makes it a tempo-synced
//! look-ahead: it then really delays its audio by a sixty-fourth note at the tempo it is played
//! at, and reports that as its latency without telling the host (as such plug-ins often don't).
//! Its window is a headless stub (`StubView`), for the host's window plumbing. Two more classes
//! (W1, `buses`): a ducker with a sidechain input and an instrument with extra outputs.
//! Not shipped.

#![allow(non_upper_case_globals)]
// The VST3 enum types differ between Windows and other systems, so casts that are no-ops here
// are needed there; the rest is the example as it was.
#![allow(clippy::unnecessary_cast, clippy::single_match, clippy::all)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]

use std::cell::Cell;
use std::ffi::{c_char, c_void, CString};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{ptr, slice};

use vst3::{uid, Class, ComRef, ComWrapper, Steinberg::Vst::*, Steinberg::*};

mod buses;
use buses::{BusPlug, Kind};

fn copy_cstring(src: &str, dst: &mut [c_char]) {
    let c_string = CString::new(src).unwrap_or_else(|_| CString::default());
    let bytes = c_string.as_bytes_with_nul();

    for (src, dst) in bytes.iter().zip(dst.iter_mut()) {
        *dst = *src as c_char;
    }

    if bytes.len() > dst.len() {
        if let Some(last) = dst.last_mut() {
            *last = 0;
        }
    }
}

fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut len = 0;
    for (src, dst) in src.encode_utf16().zip(dst.iter_mut()) {
        *dst = src as TChar;
        len += 1;
    }

    if len < dst.len() {
        dst[len] = 0;
    } else if let Some(last) = dst.last_mut() {
        *last = 0;
    }
}

unsafe fn len_wstring(string: *const TChar) -> usize {
    let mut len = 0;

    while *string.offset(len) != 0 {
        len += 1;
    }

    len as usize
}

const PLUGIN_NAME: &str = "Ripple Test Gain";

struct GainProcessor {
    gain: AtomicU64,
    /// Blocks processed so far, and the block to crash on (0: none; hidden parameter 6).
    blocks: AtomicU64,
    crash_at: AtomicU64,
    /// The tempo-synced delay's history (left, right) and where the next frame goes; made
    /// before processing starts, so processing never allocates.
    ring: std::sync::Mutex<(Vec<f32>, Vec<f32>, usize)>,
}

/// The tempo-synced delay's longest, frames.
const RING: usize = 1 << 15;

/// The tempo-synced delay at `bpm`: a sixty-fourth note (a sixteenth of a beat) at 48 kHz.
fn tempo_latency(bpm: f64) -> u32 {
    (48_000.0 * 60.0 / bpm.clamp(20.0, 999.0) / 16.0).round() as u32
}

impl Class for GainProcessor {
    type Interfaces = (IComponent, IAudioProcessor, IProcessContextRequirements);
}

impl GainProcessor {
    const CID: TUID = uid(0x6E332252, 0x54224A00, 0xAA69301A, 0xF318797D);

    fn new() -> GainProcessor {
        GainProcessor {
            gain: AtomicU64::new(1.0f64.to_bits()),
            blocks: AtomicU64::new(0),
            crash_at: AtomicU64::new(0),
            ring: std::sync::Mutex::new((vec![0.0; RING], vec![0.0; RING], 0)),
        }
    }
}

impl IPluginBaseTrait for GainProcessor {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for GainProcessor {
    unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> tresult {
        *class_id = GainController::CID;
        kResultOk
    }

    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, mediaType: MediaType, dir: BusDirection) -> i32 {
        match mediaType as BusDirections {
            MediaTypes_::kAudio => match dir as BusDirections {
                BusDirections_::kInput => 1,
                BusDirections_::kOutput => 1,
                _ => 0,
            },
            MediaTypes_::kEvent => match dir as BusDirections {
                BusDirections_::kInput => 1,
                _ => 0,
            },
            _ => 0,
        }
    }

    unsafe fn getBusInfo(
        &self,
        mediaType: MediaType,
        dir: BusDirection,
        index: i32,
        bus: *mut BusInfo,
    ) -> tresult {
        match mediaType as MediaTypes {
            MediaTypes_::kAudio => match dir as BusDirections {
                BusDirections_::kInput => match index {
                    0 => {
                        let bus = &mut *bus;

                        bus.mediaType = MediaTypes_::kAudio as MediaType;
                        bus.direction = BusDirections_::kInput as BusDirection;
                        bus.channelCount = 2;
                        copy_wstring("Input", &mut bus.name);
                        bus.busType = BusTypes_::kMain as BusType;
                        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;

                        kResultOk
                    }
                    _ => kInvalidArgument,
                },
                BusDirections_::kOutput => match index {
                    0 => {
                        let bus = &mut *bus;

                        bus.mediaType = MediaTypes_::kAudio as MediaType;
                        bus.direction = BusDirections_::kOutput as BusDirection;
                        bus.channelCount = 2;
                        copy_wstring("Output", &mut bus.name);
                        bus.busType = BusTypes_::kMain as BusType;
                        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32 as uint32;

                        kResultOk
                    }
                    _ => kInvalidArgument,
                },
                _ => kInvalidArgument,
            },
            MediaTypes_::kEvent if dir as BusDirections == BusDirections_::kInput && index == 0 => {
                let bus = &mut *bus;
                bus.mediaType = MediaTypes_::kEvent as MediaType;
                bus.direction = BusDirections_::kInput as BusDirection;
                bus.channelCount = 1;
                copy_wstring("Notes", &mut bus.name);
                bus.busType = BusTypes_::kMain as BusType;
                bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn getRoutingInfo(
        &self,
        _in_info: *mut RoutingInfo,
        _out_info: *mut RoutingInfo,
    ) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(
        &self,
        _media_type: MediaType,
        _dir: BusDirection,
        _index: i32,
        _state: TBool,
    ) -> tresult {
        kResultOk
    }

    unsafe fn setActive(&self, _state: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        let Some(state) = ComRef::from_raw(state) else {
            return kInvalidArgument;
        };
        let mut bytes = [0u8; 8];
        let mut read = 0;
        if state.read(bytes.as_mut_ptr() as *mut c_void, 8, &mut read) != kResultOk || read != 8 {
            return kResultFalse;
        }
        self.gain
            .store(u64::from_le_bytes(bytes), Ordering::Relaxed);
        kResultOk
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        let Some(state) = ComRef::from_raw(state) else {
            return kInvalidArgument;
        };
        let mut bytes = self.gain.load(Ordering::Relaxed).to_le_bytes();
        let mut written = 0;
        state.write(bytes.as_mut_ptr() as *mut c_void, 8, &mut written);
        if written == 8 {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

impl IAudioProcessorTrait for GainProcessor {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        num_ins: i32,
        outputs: *mut SpeakerArrangement,
        num_outs: i32,
    ) -> tresult {
        if num_ins != 1 || num_outs != 1 {
            return kResultFalse;
        }

        if *inputs != SpeakerArr::kStereo || *outputs != SpeakerArr::kStereo {
            return kResultFalse;
        }

        kResultTrue
    }

    unsafe fn getBusArrangement(
        &self,
        dir: BusDirection,
        index: i32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        match dir as BusDirections {
            BusDirections_::kInput => {
                if index == 0 {
                    *arr = SpeakerArr::kStereo;
                    kResultOk
                } else {
                    kInvalidArgument
                }
            }
            BusDirections_::kOutput => {
                if index == 0 {
                    *arr = SpeakerArr::kStereo;
                    kResultOk
                } else {
                    kInvalidArgument
                }
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn canProcessSampleSize(&self, symbolic_sample_size: i32) -> tresult {
        match symbolic_sample_size as SymbolicSampleSizes {
            SymbolicSampleSizes_::kSample32 => kResultOk as i32,
            SymbolicSampleSizes_::kSample64 => kNotImplemented as i32,
            _ => kInvalidArgument,
        }
    }

    unsafe fn getLatencySamples(&self) -> u32 {
        // Says it adds a delay (it doesn't), so hosts' delay compensation can be tested; a
        // hidden parameter (id 1) changes it, as a look-ahead switch would. In its tempo-synced
        // mode (id 6), the delay it really adds at the last tempo it played at.
        if TEMPO_SYNC.load(Ordering::Relaxed) {
            return TEMPO_LATENCY.load(Ordering::Relaxed);
        }
        LATENCY.load(Ordering::Relaxed)
    }

    unsafe fn setupProcessing(&self, _setup: *mut ProcessSetup) -> tresult {
        kResultOk
    }

    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let process_data = &*data;

        // The gain's points this block (offset, value): it ramps from where it was through
        // them and holds after the last, as VST3 plug-ins do (sample-accurate automation).
        let mut points = [(0i32, 0.0f64); 16];
        let mut count = 0;
        // Hidden parameter 3: the audio half moves the Gain itself to its value and says so
        // (outputParameterChanges), as a plug-in's own sequencer or randomiser would.
        let mut echo = None;
        // Hidden parameter 5: crash on demand (a value of 0.5 or more aborts the process), for
        // the host's plug-in sandbox tests. Hidden parameter 6: crash on the block numbered its
        // value times 1000, counted from the plug-in's first (0.1: its 100th). Hidden parameter
        // 7: a stall (below).
        let block = self.blocks.fetch_add(1, Ordering::Relaxed) + 1;
        if block == self.crash_at.load(Ordering::Relaxed) {
            std::process::abort();
        }
        if let Some(param_changes) = ComRef::from_raw(process_data.inputParameterChanges) {
            let param_count = param_changes.getParameterCount();
            for param_index in 0..param_count {
                if let Some(param_queue) =
                    ComRef::from_raw(param_changes.getParameterData(param_index))
                {
                    let param_id = param_queue.getParameterId();
                    let point_count = param_queue.getPointCount();

                    match param_id {
                        3 if point_count > 0 => {
                            let mut sample_offset = 0;
                            let mut value = 0.0;
                            if param_queue.getPoint(point_count - 1, &mut sample_offset, &mut value)
                                == kResultTrue
                            {
                                echo = Some(value);
                            }
                        }
                        5 if point_count > 0 => {
                            let mut sample_offset = 0;
                            let mut value = 0.0;
                            if param_queue.getPoint(point_count - 1, &mut sample_offset, &mut value)
                                == kResultTrue
                                && value >= 0.5
                            {
                                std::process::abort();
                            }
                        }
                        6 if point_count > 0 => {
                            let mut sample_offset = 0;
                            let mut value = 0.0;
                            if param_queue.getPoint(point_count - 1, &mut sample_offset, &mut value)
                                == kResultTrue
                            {
                                let at = (value * 1000.0).round() as u64;
                                self.crash_at.store(at, Ordering::Relaxed);
                                if at > 0 && at <= block {
                                    std::process::abort();
                                }
                            }
                        }
                        // Hidden parameter 7: this block takes its value times 10 ms (a
                        // plug-in that stalls once), for the sandbox's late-answer tests.
                        7 if point_count > 0 => {
                            let mut sample_offset = 0;
                            let mut value = 0.0;
                            if param_queue.getPoint(point_count - 1, &mut sample_offset, &mut value)
                                == kResultTrue
                                && value > 0.0
                            {
                                std::thread::sleep(std::time::Duration::from_secs_f64(
                                    value * 0.01,
                                ));
                            }
                        }
                        0 => {
                            for i in 0..point_count.min(16) {
                                let mut sample_offset = 0;
                                let mut value = 0.0;
                                if param_queue.getPoint(i, &mut sample_offset, &mut value)
                                    == kResultTrue
                                {
                                    points[count] = (sample_offset, value);
                                    count += 1;
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if let (Some(v), Some(out)) = (echo, ComRef::from_raw(process_data.outputParameterChanges))
        {
            let id: ParamID = 0;
            let mut index = 0;
            if let Some(q) = ComRef::from_raw(out.addParameterData(&id, &mut index)) {
                let mut at = 0;
                q.addPoint(0, v, &mut at);
            }
            if count < 16 {
                points[count] = (0, v);
                count += 1;
            }
        }
        let start = f64::from_bits(self.gain.load(Ordering::Relaxed));
        if count > 0 {
            self.gain
                .store(points[count - 1].1.to_bits(), Ordering::Relaxed);
        }
        // The gain at frame i: a line from (-1, start) through the points.
        let gain_at = |i: usize| -> f32 {
            let mut prev = (-1i32, start);
            for &(o, v) in &points[..count] {
                if (i as i32) <= o {
                    let span = (o - prev.0).max(1) as f64;
                    return (prev.1 + (v - prev.1) * (i as i32 - prev.0) as f64 / span) as f32;
                }
                prev = (o, v);
            }
            prev.1 as f32
        };

        let mut dc = 0.0f32;
        if let Some(events) = ComRef::from_raw(process_data.inputEvents) {
            for i in 0..events.getEventCount() {
                let mut e: Event = std::mem::zeroed();
                if events.getEvent(i, &mut e) == kResultOk
                    && e.r#type as u32 == Event_::EventTypes_::kNoteOnEvent as u32
                {
                    dc += 0.1;
                }
            }
        }

        if process_data.processMode == ProcessModes_::kOffline as i32 {
            dc += 1.0;
        }
        let num_samples = process_data.numSamples as usize;

        if process_data.numInputs != 1 || process_data.numOutputs != 1 {
            return kResultOk;
        }

        let input_buses =
            slice::from_raw_parts(process_data.inputs, process_data.numInputs as usize);
        let output_buses =
            slice::from_raw_parts(process_data.outputs, process_data.numOutputs as usize);

        if input_buses[0].numChannels != 2 || output_buses[0].numChannels != 2 {
            return kResultOk;
        }

        let input_channels = slice::from_raw_parts(
            input_buses[0].__field0.channelBuffers32,
            input_buses[0].numChannels as usize,
        );
        let output_channels = slice::from_raw_parts(
            output_buses[0].__field0.channelBuffers32,
            output_buses[0].numChannels as usize,
        );

        let input_l = slice::from_raw_parts(input_channels[0], num_samples);
        let input_r = slice::from_raw_parts(input_channels[1], num_samples);
        let output_l = slice::from_raw_parts_mut(output_channels[0], num_samples);
        let output_r = slice::from_raw_parts_mut(output_channels[1], num_samples);

        if TEMPO_SYNC.load(Ordering::Relaxed) {
            // The delay follows the tempo the host says (ProcessContext), from this block on.
            let ctx = process_data.processContext;
            if !ctx.is_null()
                && (*ctx).state & ProcessContext_::StatesAndFlags_::kTempoValid as u32 != 0
            {
                TEMPO_LATENCY.store(tempo_latency((*ctx).tempo), Ordering::Relaxed);
            }
            let late = (TEMPO_LATENCY.load(Ordering::Relaxed) as usize).min(RING - 1);
            let mut ring = self.ring.lock().unwrap();
            let (rl, rr, pos) = &mut *ring;
            for i in 0..num_samples {
                rl[*pos] = input_l[i];
                rr[*pos] = input_r[i];
                let from = (*pos + RING - late) % RING;
                let gain = gain_at(i);
                output_l[i] = gain * rl[from] + dc;
                output_r[i] = gain * rr[from] + dc;
                *pos = (*pos + 1) % RING;
            }
            return kResultOk;
        }
        for i in 0..num_samples {
            let gain = gain_at(i);
            output_l[i] = gain * input_l[i] + dc;
            output_r[i] = gain * input_r[i] + dc;
        }

        kResultOk
    }

    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

impl IProcessContextRequirementsTrait for GainProcessor {
    unsafe fn getProcessContextRequirements(&self) -> u32 {
        0
    }
}

/// The delay it says it adds, frames.
static LATENCY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(32);
/// Its tempo-synced mode (hidden parameter 6), and the delay that mode adds now (120 bpm's
/// until it has played).
static TEMPO_SYNC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TEMPO_LATENCY: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1500);

struct GainController {
    gain: Cell<f64>,
    handler: Cell<*mut IComponentHandler>,
    /// Its window, while one is made.
    view: std::cell::RefCell<Option<std::rc::Rc<ViewShared>>>,
}

/// Its window: a headless stub (it draws nothing and takes any parent, of any platform type),
/// so a host's window plumbing can be tested anywhere. It tells the host when it is attached
/// and removed (an edit of hidden parameter 9: 1, then 0), asks for a new size when hidden
/// parameter 8 is set (its value times 1000 pixels wide, half as tall), is 320 × 200 at
/// first, and is never smaller than 200 × 100.
struct ViewShared {
    frame: Cell<*mut IPlugFrame>,
    me: Cell<*mut IPlugView>,
    size: Cell<(i32, i32)>,
    handler: Cell<*mut IComponentHandler>,
}

impl ViewShared {
    unsafe fn say(&self, value: f64) {
        if let Some(h) = ComRef::from_raw(self.handler.get()) {
            h.performEdit(9, value);
        }
    }

    unsafe fn ask_size(&self, w: i32, h: i32) {
        let mut r = ViewRect {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        if let Some(f) = ComRef::from_raw(self.frame.get()) {
            f.resizeView(self.me.get(), &mut r);
        }
    }
}

struct StubView {
    s: std::rc::Rc<ViewShared>,
}

impl Class for StubView {
    type Interfaces = (IPlugView,);
}

impl IPlugViewTrait for StubView {
    unsafe fn isPlatformTypeSupported(&self, _type: FIDString) -> tresult {
        kResultTrue
    }
    unsafe fn attached(&self, _parent: *mut c_void, _type: FIDString) -> tresult {
        self.s.say(1.0);
        kResultOk
    }
    unsafe fn removed(&self) -> tresult {
        self.s.say(0.0);
        kResultOk
    }
    unsafe fn onWheel(&self, _distance: f32) -> tresult {
        kResultFalse
    }
    unsafe fn onKeyDown(&self, _key: char16, _code: int16, _mods: int16) -> tresult {
        kResultFalse
    }
    unsafe fn onKeyUp(&self, _key: char16, _code: int16, _mods: int16) -> tresult {
        kResultFalse
    }
    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        if size.is_null() {
            return kInvalidArgument;
        }
        let (w, h) = self.s.size.get();
        *size = ViewRect {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        kResultOk
    }
    unsafe fn onSize(&self, size: *mut ViewRect) -> tresult {
        if size.is_null() {
            return kInvalidArgument;
        }
        let r = *size;
        self.s.size.set((r.right - r.left, r.bottom - r.top));
        kResultOk
    }
    unsafe fn onFocus(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setFrame(&self, frame: *mut IPlugFrame) -> tresult {
        self.s.frame.set(frame);
        kResultOk
    }
    unsafe fn canResize(&self) -> tresult {
        kResultTrue
    }
    unsafe fn checkSizeConstraint(&self, rect: *mut ViewRect) -> tresult {
        if rect.is_null() {
            return kInvalidArgument;
        }
        let r = &mut *rect;
        r.right = r.left + (r.right - r.left).max(200);
        r.bottom = r.top + (r.bottom - r.top).max(100);
        kResultOk
    }
}

impl Class for GainController {
    type Interfaces = (IEditController, IMidiMapping);
}

// CC 7 (channel volume) moves the Gain on any channel, and CC 11 on channel 2 only, so tests can
// hear a host map controllers and ask every channel.
impl IMidiMappingTrait for GainController {
    unsafe fn getMidiControllerAssignment(
        &self,
        bus_index: i32,
        channel: i16,
        midi_controller_number: CtrlNumber,
        id: *mut ParamID,
    ) -> tresult {
        let mapped = midi_controller_number == 7 || (midi_controller_number == 11 && channel == 1);
        if bus_index == 0 && mapped && !id.is_null() {
            *id = 0;
            return kResultOk;
        }
        kResultFalse
    }
}

impl GainController {
    const CID: TUID = uid(0x1BA8A477, 0xEE0A4A2D, 0x80F50D14, 0x13D2EAA0);

    fn new() -> GainController {
        GainController {
            gain: Cell::new(1.0),
            handler: Cell::new(ptr::null_mut()),
            view: std::cell::RefCell::new(None),
        }
    }
}

impl IPluginBaseTrait for GainController {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IEditControllerTrait for GainController {
    unsafe fn setComponentState(&self, _state: *mut IBStream) -> tresult {
        kNotImplemented
    }

    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }

    unsafe fn getParameterCount(&self) -> i32 {
        1
    }

    unsafe fn getParameterInfo(&self, param_index: i32, info: *mut ParameterInfo) -> tresult {
        match param_index {
            0 => {
                let info = &mut *info;

                info.id = 0;
                copy_wstring("Gain", &mut info.title);
                copy_wstring("Gain", &mut info.shortTitle);
                copy_wstring("", &mut info.units);
                info.stepCount = 0;
                info.defaultNormalizedValue = 1.0;
                info.unitId = 0;
                info.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as i32;

                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn getParamStringByValue(
        &self,
        id: u32,
        value_normalized: f64,
        string: *mut String128,
    ) -> tresult {
        let slice = unsafe { &mut *string };

        match id {
            0 => {
                let display = value_normalized.to_string();
                copy_wstring(&display, slice);
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn getParamValueByString(
        &self,
        id: u32,
        string: *mut TChar,
        value_normalized: *mut f64,
    ) -> tresult {
        match id {
            0 => {
                let len = len_wstring(string as *const TChar);
                if let Ok(string) =
                    String::from_utf16(slice::from_raw_parts(string as *const u16, len))
                {
                    if let Ok(value) = f64::from_str(&string) {
                        *value_normalized = value;
                        return kResultOk;
                    }
                }
                kInvalidArgument
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn normalizedParamToPlain(&self, id: u32, value_normalized: f64) -> f64 {
        match id {
            0 => value_normalized,
            _ => 0.0,
        }
    }

    unsafe fn plainParamToNormalized(&self, id: u32, plain_value: f64) -> f64 {
        match id {
            0 => plain_value,
            _ => 0.0,
        }
    }

    unsafe fn getParamNormalized(&self, id: u32) -> f64 {
        match id {
            0 => self.gain.get(),
            _ => 0.0,
        }
    }

    unsafe fn setParamNormalized(&self, id: u32, value: f64) -> tresult {
        match id {
            0 => {
                self.gain.set(value);
                kResultOk
            }
            // Hidden: its "window" turns the Gain to this value, as a person dragging its knob
            // would (beginEdit, performEdit, endEdit to the host).
            4 => {
                self.gain.set(value);
                if let Some(h) = ComRef::from_raw(self.handler.get()) {
                    h.beginEdit(0);
                    h.performEdit(0, value);
                    h.endEdit(0);
                }
                kResultOk
            }
            // Hidden: its window asks the host for a new size (value * 1000 wide, half as tall).
            8 => {
                let w = (value * 1000.0).round() as i32;
                let view = self.view.borrow().clone();
                if let Some(v) = view {
                    v.ask_size(w, w / 2);
                }
                kResultOk
            }
            // Hidden: the tempo-synced look-ahead on (0.5 and up) or off. Says nothing to the host.
            6 => {
                TEMPO_SYNC.store(value >= 0.5, Ordering::Relaxed);
                kResultOk
            }
            // Hidden: its latency, value * 1000 frames; it tells the host to read it again.
            1 => {
                LATENCY.store((value * 1000.0).round() as u32, Ordering::Relaxed);
                if let Some(h) = ComRef::from_raw(self.handler.get()) {
                    h.restartComponent(RestartFlags_::kLatencyChanged as i32);
                }
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        self.handler.set(handler);
        kResultOk
    }

    unsafe fn createView(&self, _name: *const c_char) -> *mut IPlugView {
        let s = std::rc::Rc::new(ViewShared {
            frame: Cell::new(ptr::null_mut()),
            me: Cell::new(ptr::null_mut()),
            size: Cell::new((320, 200)),
            handler: Cell::new(self.handler.get()),
        });
        *self.view.borrow_mut() = Some(s.clone());
        let Some(view) = ComWrapper::new(StubView { s: s.clone() }).to_com_ptr::<IPlugView>()
        else {
            return ptr::null_mut();
        };
        s.me.set(view.as_ptr());
        view.into_raw()
    }
}

struct Factory {}

impl Class for Factory {
    type Interfaces = (IPluginFactory2,);
}

/// The audio classes past the gain (W1): index 2 the ducker, 3 the multi-output instrument.
fn bus_class(index: i32) -> Option<(TUID, &'static str, &'static str)> {
    match index {
        2 => Some((BusPlug::DUCKER, "Ripple Test Ducker", "Fx|Dynamics")),
        3 => Some((BusPlug::MULTI, "Ripple Test Multi", "Instrument|Synth")),
        _ => None,
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: i32, info: *mut PClassInfo2) -> tresult {
        let mut base: PClassInfo = std::mem::zeroed();
        if self.getClassInfo(index, &mut base) != kResultOk {
            return kInvalidArgument;
        }
        let info = &mut *info;
        info.cid = base.cid;
        info.cardinality = base.cardinality;
        info.category = base.category;
        info.name = base.name;
        info.classFlags = 0;
        let sub = bus_class(index).map_or("Fx", |c| c.2);
        copy_cstring(sub, &mut info.subCategories);
        copy_cstring("Vendor", &mut info.vendor);
        copy_cstring("1.0.0", &mut info.version);
        copy_cstring("VST 3.7", &mut info.sdkVersion);
        kResultOk
    }
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let info = &mut *info;

        copy_cstring("Vendor", &mut info.vendor);
        copy_cstring("https://example.com", &mut info.url);
        copy_cstring("someone@example.com", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;

        kResultOk
    }

    unsafe fn countClasses(&self) -> i32 {
        4
    }

    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        match index {
            0 => {
                let info = &mut *info;
                info.cid = GainProcessor::CID;
                info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
                copy_cstring("Audio Module Class", &mut info.category);
                copy_cstring(PLUGIN_NAME, &mut info.name);

                kResultOk
            }
            1 => {
                let info = &mut *info;
                info.cid = GainController::CID;
                info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
                copy_cstring("Component Controller Class", &mut info.category);
                copy_cstring(PLUGIN_NAME, &mut info.name);

                kResultOk
            }
            i => match bus_class(i) {
                Some((cid, name, _)) => {
                    let info = &mut *info;
                    info.cid = cid;
                    info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
                    copy_cstring("Audio Module Class", &mut info.category);
                    copy_cstring(name, &mut info.name);
                    kResultOk
                }
                None => kInvalidArgument,
            },
        }
    }

    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        let instance = match *(cid as *const TUID) {
            GainProcessor::CID => Some(
                ComWrapper::new(GainProcessor::new())
                    .to_com_ptr::<FUnknown>()
                    .unwrap(),
            ),
            GainController::CID => Some(
                ComWrapper::new(GainController::new())
                    .to_com_ptr::<FUnknown>()
                    .unwrap(),
            ),
            BusPlug::DUCKER | BusPlug::MULTI => Some(
                ComWrapper::new(BusPlug {
                    kind: if *(cid as *const TUID) == BusPlug::MULTI {
                        Kind::Multi
                    } else {
                        Kind::Ducker
                    },
                })
                .to_com_ptr::<FUnknown>()
                .unwrap(),
            ),
            _ => None,
        };

        if let Some(instance) = instance {
            let ptr = instance.as_ptr();
            ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj)
        } else {
            kInvalidArgument
        }
    }
}

#[cfg(target_os = "windows")]
#[no_mangle]
extern "system" fn InitDll() -> bool {
    true
}

#[cfg(target_os = "windows")]
#[no_mangle]
extern "system" fn ExitDll() -> bool {
    true
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleEntry(_bundle_ref: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleExit() -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleEntry(_library_handle: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "linux")]
#[no_mangle]
extern "system" fn ModuleExit() -> bool {
    true
}

#[no_mangle]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory {})
        .to_com_ptr::<IPluginFactory>()
        .unwrap()
        .into_raw()
}
