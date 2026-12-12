//! The VST3 face: one class per plug-in that is both its audio half and its edit controller (a
//! "single component" effect, as VST3 allows), stereo in and out, its fields as parameters,
//! its settings JSON as its state, and no window of its own (hosts show their own controls).
//!
//! Hosts call `process` on the audio thread: it reads the block's parameter changes into a
//! list made beforehand and runs the devices, and never allocates, frees, locks or blocks.

// The VST3 enum types differ between Windows and other systems, so casts that are no-ops here
// are needed there.
#![allow(non_snake_case, clippy::missing_safety_doc, clippy::unnecessary_cast)]

use crate::core::{sort_changes, Change, Dsp, Shared, Transport, CHANGES};
use crate::spec::{PluginInfo, Shape, URL, VENDOR};
use std::cell::{Cell, UnsafeCell};
use std::ffi::{c_char, c_void, CStr};
use std::sync::Arc;
use vst3::{ComRef, ComWrapper, Steinberg::Vst::*, Steinberg::*};

fn copy_cstr(src: &CStr, dst: &mut [c_char]) {
    let b = src.to_bytes();
    let n = b.len().min(dst.len().saturating_sub(1));
    for (d, s) in dst.iter_mut().zip(&b[..n]) {
        *d = *s as c_char;
    }
    if let Some(z) = dst.get_mut(n) {
        *z = 0;
    }
}

fn copy_wstr(src: &str, dst: &mut [TChar]) {
    let mut n = 0;
    for (d, s) in dst.iter_mut().zip(src.encode_utf16()) {
        *d = s as TChar;
        n += 1;
    }
    let n = n.min(dst.len().saturating_sub(1));
    if let Some(z) = dst.get_mut(n) {
        *z = 0;
    }
}

unsafe fn read_wstr(s: *const TChar) -> String {
    if s.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *s.add(n) != 0 && n < 4096 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(s as *const u16, n))
}

/// Reads a whole stream.
unsafe fn read_all(stream: *mut IBStream) -> Option<Vec<u8>> {
    let s = ComRef::from_raw(stream)?;
    let mut out = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut got = 0;
        let r = s.read(buf.as_mut_ptr() as *mut c_void, buf.len() as i32, &mut got);
        if got > 0 {
            out.extend_from_slice(&buf[..got as usize]);
        }
        if r != kResultOk || got <= 0 {
            break;
        }
        if out.len() > 1 << 24 {
            return None;
        }
    }
    Some(out)
}

/// Writes all of `bytes` to a stream.
unsafe fn write_all(stream: *mut IBStream, bytes: &[u8]) -> bool {
    let Some(s) = ComRef::from_raw(stream) else {
        return false;
    };
    let mut done = 0;
    while done < bytes.len() {
        let mut wrote = 0;
        let r = s.write(
            bytes[done..].as_ptr() as *mut c_void,
            (bytes.len() - done).min(i32::MAX as usize) as i32,
            &mut wrote,
        );
        if r != kResultOk || wrote <= 0 {
            return false;
        }
        done += wrote as usize;
    }
    true
}

/// A plug-in's VST3 class.
pub struct Plugin {
    shared: Arc<Shared>,
    dsp: UnsafeCell<Option<Box<Dsp>>>,
    changes: UnsafeCell<Box<[Change]>>,
    rate: Cell<f64>,
    max_block: Cell<usize>,
}

impl vst3::Class for Plugin {
    type Interfaces = (
        IComponent,
        IAudioProcessor,
        IEditController,
        IProcessContextRequirements,
    );
}

impl Plugin {
    pub fn new(info: &'static PluginInfo) -> Self {
        Self {
            shared: Arc::new(Shared::new(info)),
            dsp: UnsafeCell::new(None),
            changes: UnsafeCell::new(vec![Change::default(); CHANGES].into_boxed_slice()),
            rate: Cell::new(48_000.0),
            max_block: Cell::new(1024),
        }
    }

    fn info(&self) -> &'static PluginInfo {
        self.shared.info
    }

    /// Makes the devices for the set-up rate and block (control side).
    fn make(&self) {
        let dsp = Dsp::new(self.shared.clone(), self.rate.get(), self.max_block.get());
        // SAFETY: VST3 never calls setupProcessing or setActive while processing.
        unsafe { *self.dsp.get() = Some(Box::new(dsp)) };
    }

    fn field_of(&self, id: ParamID) -> Option<(usize, &'static crate::spec::Field)> {
        let i = self.info().index_of(id)?;
        Some((i, self.info().field(i)?.1))
    }
}

impl IPluginBaseTrait for Plugin {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for Plugin {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        // Its own controller (single component).
        kNotImplemented
    }
    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, media: MediaType, _dir: BusDirection) -> i32 {
        (media as MediaTypes == MediaTypes_::kAudio) as i32
    }
    unsafe fn getBusInfo(
        &self,
        media: MediaType,
        dir: BusDirection,
        index: i32,
        bus: *mut BusInfo,
    ) -> tresult {
        if media as MediaTypes != MediaTypes_::kAudio || index != 0 || bus.is_null() {
            return kInvalidArgument;
        }
        let bus = &mut *bus;
        bus.mediaType = media;
        bus.direction = dir;
        bus.channelCount = 2;
        let input = dir as BusDirections == BusDirections_::kInput;
        copy_wstr(if input { "Input" } else { "Output" }, &mut bus.name);
        bus.busType = BusTypes_::kMain as BusType;
        bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _i: *mut RoutingInfo, _o: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _m: MediaType, _d: BusDirection, _i: i32, _s: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, state: TBool) -> tresult {
        if state != 0 && (*self.dsp.get()).is_none() {
            self.make();
        }
        kResultOk
    }
    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        match read_all(state) {
            Some(b) if self.shared.load(&b) => kResultOk,
            _ => kResultFalse,
        }
    }
    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        if write_all(state, &self.shared.save()) {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

impl IAudioProcessorTrait for Plugin {
    unsafe fn setBusArrangements(
        &self,
        inputs: *mut SpeakerArrangement,
        num_ins: i32,
        outputs: *mut SpeakerArrangement,
        num_outs: i32,
    ) -> tresult {
        if num_ins == 1
            && num_outs == 1
            && *inputs == SpeakerArr::kStereo
            && *outputs == SpeakerArr::kStereo
        {
            kResultTrue
        } else {
            kResultFalse
        }
    }
    unsafe fn getBusArrangement(
        &self,
        _dir: BusDirection,
        index: i32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        if index != 0 || arr.is_null() {
            return kInvalidArgument;
        }
        *arr = SpeakerArr::kStereo;
        kResultOk
    }
    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32 {
            kResultOk
        } else {
            kResultFalse
        }
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        self.shared.latency()
    }
    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        if let Some(s) = setup.as_ref() {
            self.rate.set(s.sampleRate);
            self.max_block.set(s.maxSamplesPerBlock.max(1) as usize);
        }
        self.make();
        kResultOk
    }
    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let Some(data) = data.as_ref() else {
            return kInvalidArgument;
        };
        // The block's parameter changes, into the list made beforehand.
        let changes = &mut *self.changes.get();
        let mut count = 0;
        if let Some(pc) = ComRef::from_raw(data.inputParameterChanges) {
            for q in 0..pc.getParameterCount() {
                let Some(queue) = ComRef::from_raw(pc.getParameterData(q)) else {
                    continue;
                };
                let Some((index, field)) = self.field_of(queue.getParameterId()) else {
                    continue;
                };
                for p in 0..queue.getPointCount() {
                    let (mut at, mut v) = (0, 0.0);
                    if count < changes.len() && queue.getPoint(p, &mut at, &mut v) == kResultOk {
                        changes[count] = Change {
                            at: at.max(0) as u32,
                            index: index as u32,
                            value: field.from_normal(v),
                        };
                        count += 1;
                    }
                }
            }
        }
        let changes = &mut changes[..count];
        sort_changes(changes);
        let mut t = Transport::default();
        if let Some(c) = data.processContext.as_ref() {
            use ProcessContext_::StatesAndFlags_ as F;
            if c.state & F::kTempoValid as u32 != 0 {
                t.bpm = c.tempo;
            }
            if c.state & F::kProjectTimeMusicValid as u32 != 0 {
                t.quarters = c.projectTimeMusic;
            }
            t.playing = c.state & F::kPlaying as u32 != 0;
        }
        let Some(dsp) = (*self.dsp.get()).as_deref_mut() else {
            for c in changes.iter() {
                self.shared.set(c.index as usize, c.value);
            }
            return kResultOk;
        };
        let n = data.numSamples.max(0) as usize;
        if n == 0 || data.numInputs < 1 || data.numOutputs < 1 {
            // A flush of parameters only.
            dsp.process(&mut [], &mut [], &t, changes);
            return kResultOk;
        }
        let (ins, outs) = (&*data.inputs, &*data.outputs);
        if ins.numChannels < 2 || outs.numChannels < 2 {
            return kResultOk;
        }
        let i = std::slice::from_raw_parts(ins.__field0.channelBuffers32, 2);
        let o = std::slice::from_raw_parts(outs.__field0.channelBuffers32, 2);
        if i[0].is_null() || i[1].is_null() || o[0].is_null() || o[1].is_null() {
            return kResultOk;
        }
        for c in 0..2 {
            if i[c] != o[c] {
                std::ptr::copy_nonoverlapping(i[c], o[c], n);
            }
        }
        let l = std::slice::from_raw_parts_mut(o[0], n);
        let r = std::slice::from_raw_parts_mut(o[1], n);
        dsp.process(l, r, &t, changes);
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        self.shared.tail()
    }
}

impl IProcessContextRequirementsTrait for Plugin {
    unsafe fn getProcessContextRequirements(&self) -> u32 {
        use IProcessContextRequirements_::Flags_ as F;
        (F::kNeedTempo | F::kNeedTransportState | F::kNeedProjectTimeMusic) as u32
    }
}

impl IEditControllerTrait for Plugin {
    unsafe fn setComponentState(&self, _state: *mut IBStream) -> tresult {
        // The component's state is already this object's.
        kResultOk
    }
    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getParameterCount(&self) -> i32 {
        self.info().param_count() as i32
    }
    unsafe fn getParameterInfo(&self, index: i32, out: *mut ParameterInfo) -> tresult {
        let info = self.info();
        let Some((id, d, f)) = info.params().nth(index.max(0) as usize) else {
            return kInvalidArgument;
        };
        if index < 0 || out.is_null() {
            return kInvalidArgument;
        }
        let p = &mut *out;
        p.id = id;
        copy_wstr(&info.param_name(d, f), &mut p.title);
        copy_wstr(f.name, &mut p.shortTitle);
        copy_wstr(if f.unit == "%" { "%" } else { f.unit }, &mut p.units);
        p.stepCount = f.steps();
        p.defaultNormalizedValue = f.to_normal(f.default);
        p.unitId = kRootUnitId;
        let mut flags = ParameterInfo_::ParameterFlags_::kCanAutomate;
        if matches!(f.shape, Shape::Choice(_)) {
            flags |= ParameterInfo_::ParameterFlags_::kIsList;
        }
        p.flags = flags as i32;
        kResultOk
    }
    unsafe fn getParamStringByValue(
        &self,
        id: ParamID,
        norm: ParamValue,
        string: *mut String128,
    ) -> tresult {
        let Some((_, f)) = self.field_of(id) else {
            return kInvalidArgument;
        };
        if string.is_null() {
            return kInvalidArgument;
        }
        copy_wstr(&f.text(f.from_normal(norm)), &mut *string);
        kResultOk
    }
    unsafe fn getParamValueByString(
        &self,
        id: ParamID,
        string: *mut TChar,
        norm: *mut ParamValue,
    ) -> tresult {
        let Some((_, f)) = self.field_of(id) else {
            return kInvalidArgument;
        };
        match f.parse(&read_wstr(string)) {
            Some(v) if !norm.is_null() => {
                *norm = f.to_normal(v);
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn normalizedParamToPlain(&self, id: ParamID, norm: ParamValue) -> ParamValue {
        self.field_of(id).map_or(0.0, |(_, f)| f.from_normal(norm))
    }
    unsafe fn plainParamToNormalized(&self, id: ParamID, plain: ParamValue) -> ParamValue {
        self.field_of(id).map_or(0.0, |(_, f)| f.to_normal(plain))
    }
    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        self.field_of(id)
            .map_or(0.0, |(i, f)| f.to_normal(self.shared.get(i)))
    }
    unsafe fn setParamNormalized(&self, id: ParamID, norm: ParamValue) -> tresult {
        // The controller's copy: the audio half hears changes through `process`, as VST3 has it.
        match self.field_of(id) {
            Some((i, f)) => {
                self.shared.set(i, f.from_normal(norm));
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
    unsafe fn setComponentHandler(&self, _handler: *mut IComponentHandler) -> tresult {
        kResultOk
    }
    unsafe fn createView(&self, _name: FIDString) -> *mut IPlugView {
        std::ptr::null_mut()
    }
}

/// The factory of a library's plug-ins.
pub struct Factory {
    plugins: &'static [&'static PluginInfo],
}

impl vst3::Class for Factory {
    type Interfaces = (IPluginFactory2,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let Some(info) = info.as_mut() else {
            return kInvalidArgument;
        };
        copy_cstr(VENDOR, &mut info.vendor);
        copy_cstr(URL, &mut info.url);
        copy_cstr(c"", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }
    unsafe fn countClasses(&self) -> i32 {
        self.plugins.len() as i32
    }
    unsafe fn getClassInfo(&self, index: i32, out: *mut PClassInfo) -> tresult {
        let (Some(p), Some(out)) = (self.plugins.get(index.max(0) as usize), out.as_mut()) else {
            return kInvalidArgument;
        };
        out.cid = std::mem::transmute::<[u8; 16], TUID>(p.vst3_cid);
        out.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstr(c"Audio Module Class", &mut out.category);
        copy_cstr(p.name, &mut out.name);
        kResultOk
    }
    unsafe fn createInstance(
        &self,
        cid: FIDString,
        iid: FIDString,
        obj: *mut *mut c_void,
    ) -> tresult {
        if cid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        let want = *(cid as *const [u8; 16]);
        let Some(p) = self.plugins.iter().find(|p| p.vst3_cid == want) else {
            return kInvalidArgument;
        };
        let Some(instance) = ComWrapper::new(Plugin::new(p)).to_com_ptr::<FUnknown>() else {
            return kNoInterface;
        };
        let ptr = instance.as_ptr();
        ((*(*ptr).vtbl).queryInterface)(ptr, iid as *mut TUID, obj)
    }
}

impl IPluginFactory2Trait for Factory {
    unsafe fn getClassInfo2(&self, index: i32, out: *mut PClassInfo2) -> tresult {
        let (Some(p), Some(out)) = (self.plugins.get(index.max(0) as usize), out.as_mut()) else {
            return kInvalidArgument;
        };
        out.cid = std::mem::transmute::<[u8; 16], TUID>(p.vst3_cid);
        out.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstr(c"Audio Module Class", &mut out.category);
        copy_cstr(p.name, &mut out.name);
        out.classFlags = 0;
        copy_cstr(p.vst3_categories, &mut out.subCategories);
        copy_cstr(VENDOR, &mut out.vendor);
        copy_cstr(p.version, &mut out.version);
        copy_cstr(c"VST 3.7.0", &mut out.sdkVersion);
        kResultOk
    }
}

/// The library's factory (its `GetPluginFactory`).
pub fn factory(plugins: &'static [&'static PluginInfo]) -> *mut IPluginFactory {
    ComWrapper::new(Factory { plugins })
        .to_com_ptr::<IPluginFactory>()
        .map_or(std::ptr::null_mut(), |p| p.into_raw())
}
