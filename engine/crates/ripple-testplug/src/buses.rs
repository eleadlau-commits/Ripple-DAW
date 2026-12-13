//! W1's test plug-ins: Ripple Test Ducker, an effect with a sidechain input (its main input
//! times one less its key's left channel, by magnitude), and Ripple Test Multi, an instrument
//! with four outputs and one more: 0.25 on its main pair (plus 0.1 a note-on in the block),
//! 0.5 and -0.5 on outs 3-4 and 0.75 on its mono out 5. Each has no controller.

use super::copy_wstring;
use std::slice;
use vst3::{uid, Class, Steinberg::Vst::*, Steinberg::*};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Ducker,
    Multi,
}

pub struct BusPlug {
    pub kind: Kind,
}

impl BusPlug {
    pub const DUCKER: TUID = uid(0x52495050, 0x4C450001, 0x8000DC4B, 0x45590001);
    pub const MULTI: TUID = uid(0x52495050, 0x4C450002, 0x80004D55, 0x4C540002);

    /// Its audio buses in a direction: (name, channels, type) each.
    fn buses(&self, dir: BusDirection) -> &'static [(&'static str, i32, BusTypes)] {
        let input = dir as BusDirections == BusDirections_::kInput;
        match (self.kind, input) {
            (Kind::Ducker, true) => &[
                ("Input", 2, BusTypes_::kMain as BusTypes),
                ("Sidechain", 2, BusTypes_::kAux as BusTypes),
            ],
            (Kind::Ducker, false) => &[("Output", 2, BusTypes_::kMain as BusTypes)],
            (Kind::Multi, true) => &[],
            (Kind::Multi, false) => &[
                ("Main", 2, BusTypes_::kMain as BusTypes),
                ("Drums", 2, BusTypes_::kAux as BusTypes),
                ("Click", 1, BusTypes_::kAux as BusTypes),
            ],
        }
    }
}

impl Class for BusPlug {
    type Interfaces = (IComponent, IAudioProcessor);
}

impl IPluginBaseTrait for BusPlug {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for BusPlug {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
        kNotImplemented
    }
    unsafe fn setIoMode(&self, _mode: IoMode) -> tresult {
        kResultOk
    }
    unsafe fn getBusCount(&self, media: MediaType, dir: BusDirection) -> i32 {
        match media as MediaTypes {
            MediaTypes_::kAudio => self.buses(dir).len() as i32,
            MediaTypes_::kEvent => {
                (self.kind == Kind::Multi && dir as BusDirections == BusDirections_::kInput) as i32
            }
            _ => 0,
        }
    }
    unsafe fn getBusInfo(
        &self,
        media: MediaType,
        dir: BusDirection,
        index: i32,
        bus: *mut BusInfo,
    ) -> tresult {
        let bus = &mut *bus;
        if media as MediaTypes == MediaTypes_::kEvent {
            if self.kind != Kind::Multi || index != 0 {
                return kInvalidArgument;
            }
            bus.mediaType = media;
            bus.direction = dir;
            bus.channelCount = 1;
            copy_wstring("Notes", &mut bus.name);
            bus.busType = BusTypes_::kMain as BusType;
            bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
            return kResultOk;
        }
        let Some(&(name, channels, kind)) = self.buses(dir).get(index as usize) else {
            return kInvalidArgument;
        };
        bus.mediaType = media;
        bus.direction = dir;
        bus.channelCount = channels;
        copy_wstring(name, &mut bus.name);
        bus.busType = kind as BusType;
        bus.flags = if index == 0 {
            BusInfo_::BusFlags_::kDefaultActive as u32
        } else {
            0
        };
        kResultOk
    }
    unsafe fn getRoutingInfo(&self, _i: *mut RoutingInfo, _o: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }
    unsafe fn activateBus(&self, _m: MediaType, _d: BusDirection, _i: i32, _s: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setActive(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
}

impl IAudioProcessorTrait for BusPlug {
    unsafe fn setBusArrangements(
        &self,
        _inputs: *mut SpeakerArrangement,
        _num_ins: i32,
        _outputs: *mut SpeakerArrangement,
        _num_outs: i32,
    ) -> tresult {
        // Keeps its own (the mono out stays mono).
        kResultFalse
    }
    unsafe fn getBusArrangement(
        &self,
        dir: BusDirection,
        index: i32,
        arr: *mut SpeakerArrangement,
    ) -> tresult {
        match self.buses(dir).get(index as usize) {
            Some(&(_, 1, _)) => *arr = SpeakerArr::kMono,
            Some(_) => *arr = SpeakerArr::kStereo,
            None => return kInvalidArgument,
        }
        kResultOk
    }
    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size == SymbolicSampleSizes_::kSample32 as i32 {
            kResultOk
        } else {
            kNotImplemented
        }
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        0
    }
    unsafe fn setupProcessing(&self, _setup: *mut ProcessSetup) -> tresult {
        kResultOk
    }
    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let d = &*data;
        let n = d.numSamples.max(0) as usize;
        let bus = |b: *mut AudioBusBuffers, count: i32, i: usize| -> Option<Vec<*mut f32>> {
            if b.is_null() || i >= count.max(0) as usize {
                return None;
            }
            let b = &*b.add(i);
            Some(
                slice::from_raw_parts(b.__field0.channelBuffers32, b.numChannels.max(0) as usize)
                    .to_vec(),
            )
        };
        match self.kind {
            Kind::Ducker => {
                let (Some(inp), Some(out)) = (
                    bus(d.inputs, d.numInputs, 0),
                    bus(d.outputs, d.numOutputs, 0),
                ) else {
                    return kResultOk;
                };
                let key = bus(d.inputs, d.numInputs, 1);
                for c in 0..out.len().min(inp.len()) {
                    let i = slice::from_raw_parts(inp[c], n);
                    let o = slice::from_raw_parts_mut(out[c], n);
                    for f in 0..n {
                        let k = key
                            .as_ref()
                            .and_then(|k| k.first())
                            .map_or(0.0, |&p| (*p.add(f)).abs().min(1.0));
                        o[f] = i[f] * (1.0 - k);
                    }
                }
            }
            Kind::Multi => {
                let mut dc = 0.0;
                if let Some(events) = vst3::ComRef::from_raw(d.inputEvents) {
                    for i in 0..events.getEventCount() {
                        let mut e: Event = std::mem::zeroed();
                        if events.getEvent(i, &mut e) == kResultOk
                            && e.r#type as u32 == Event_::EventTypes_::kNoteOnEvent as u32
                        {
                            dc += 0.1;
                        }
                    }
                }
                let values: [&[f32]; 3] = [&[0.25, 0.25], &[0.5, -0.5], &[0.75]];
                for (b, v) in values.iter().enumerate() {
                    let Some(chans) = bus(d.outputs, d.numOutputs, b) else {
                        continue;
                    };
                    for (c, &p) in chans.iter().enumerate() {
                        let x = v.get(c).copied().unwrap_or(0.0) + if b == 0 { dc } else { 0.0 };
                        slice::from_raw_parts_mut(p, n).fill(x);
                    }
                }
            }
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}
