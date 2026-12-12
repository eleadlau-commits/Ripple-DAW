//! Ripple Spectral as a VST3 plug-in, made in this process from its factory and driven as a
//! host drives one: sample-accurate parameter points in each block, the transport in its
//! process context, in place and out of place, and not one allocator call in `process`.

// The VST3 enum types differ between Windows and other systems.
#![allow(clippy::unnecessary_cast)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::c_void;
use vst3::{Class, ComPtr, ComWrapper, Interface, Steinberg::Vst::*, Steinberg::*};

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

/// One parameter's points this block.
struct Queue {
    id: ParamID,
    points: Vec<(i32, f64)>,
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id
    }
    unsafe fn getPointCount(&self) -> int32 {
        self.points.len() as int32
    }
    unsafe fn getPoint(&self, i: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        match self.points.get(i as usize) {
            Some(&(o, v)) => {
                *offset = o;
                *value = v;
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
    unsafe fn addPoint(&self, _o: int32, _v: ParamValue, _i: *mut int32) -> tresult {
        kResultFalse
    }
}

/// A block's parameter changes.
struct Changes(Vec<ComWrapper<Queue>>);

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 {
        self.0.len() as int32
    }
    unsafe fn getParameterData(&self, i: int32) -> *mut IParamValueQueue {
        self.0
            .get(i as usize)
            .and_then(|q| q.as_com_ref::<IParamValueQueue>())
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
    unsafe fn addParameterData(
        &self,
        _id: *const ParamID,
        _i: *mut int32,
    ) -> *mut IParamValueQueue {
        std::ptr::null_mut()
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
fn process_takes_points_and_transport_and_never_allocates() {
    unsafe {
        let factory = ComPtr::from_raw(ripple_plugin::vst3::factory(
            ripple_plugin_spectral::PLUGINS,
        ))
        .expect("a factory");
        assert_eq!(factory.countClasses(), 1);
        let f2 = factory.cast::<IPluginFactory2>().expect("IPluginFactory2");
        let mut info: PClassInfo2 = std::mem::zeroed();
        assert_eq!(f2.getClassInfo2(0, &mut info), kResultOk);
        let sub = std::ffi::CStr::from_ptr(info.subCategories.as_ptr());
        assert_eq!(sub, c"Fx|Filter|Delay");
        let mut obj: *mut c_void = std::ptr::null_mut();
        assert_eq!(
            factory.createInstance(
                info.cid.as_ptr(),
                IComponent::IID.as_ptr() as FIDString,
                &mut obj
            ),
            kResultOk
        );
        let component = ComPtr::from_raw(obj as *mut IComponent).unwrap();
        assert_eq!(component.initialize(std::ptr::null_mut()), kResultOk);
        let processor = component.cast::<IAudioProcessor>().unwrap();
        let controller = component
            .cast::<IEditController>()
            .expect("its own controller");
        let mut stereo = SpeakerArr::kStereo;
        let mut stereo2 = SpeakerArr::kStereo;
        assert_eq!(
            processor.setBusArrangements(&mut stereo, 1, &mut stereo2, 1),
            kResultTrue
        );
        let mut setup = ProcessSetup {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            maxSamplesPerBlock: 512,
            sampleRate: 48_000.0,
        };
        assert_eq!(processor.setupProcessing(&mut setup), kResultOk);
        assert_eq!(component.setActive(1), kResultOk);
        assert_eq!(processor.setProcessing(1), kResultOk);
        assert_eq!(processor.getLatencySamples(), 4096);

        let count = controller.getParameterCount();
        assert_eq!(count, 28);
        let mut ids = Vec::new();
        for i in 0..count {
            let mut p: ParameterInfo = std::mem::zeroed();
            assert_eq!(controller.getParameterInfo(i, &mut p), kResultOk);
            ids.push(p.id);
        }

        let mut seed = 3u32;
        let mut ctx: ProcessContext = std::mem::zeroed();
        ctx.state = (ProcessContext_::StatesAndFlags_::kPlaying
            | ProcessContext_::StatesAndFlags_::kTempoValid
            | ProcessContext_::StatesAndFlags_::kProjectTimeMusicValid) as u32;
        ctx.tempo = 132.0;
        ctx.sampleRate = 48_000.0;
        // Spectral Time synced to the beat, so the transport matters.
        let sync_id = ids[11 + 6];
        let mut last_sync = 0.0;
        let pool: Vec<u32> = ids.iter().copied().filter(|&i| i != sync_id).collect();
        for block in 0..300usize {
            let n = [512usize, 100, 1, 333][block % 4];
            let mut inl = noise(n, &mut seed);
            let mut inr = noise(n, &mut seed);
            let keep = (inl.clone(), inr.clone());
            let mut outl = vec![0.0f32; n];
            let mut outr = vec![0.0f32; n];
            let in_place = block % 5 == 4;
            let r = noise(8, &mut seed);
            let mut queues: Vec<ComWrapper<Queue>> = (0..4)
                .map(|k| {
                    let id = pool[(block * 5 + k * 7) % pool.len()];
                    let points = (0..2)
                        .map(|j| {
                            (
                                ((j * n) / 2) as i32,
                                (r[k * 2 + j] as f64 * 0.5 + 0.5).clamp(0.0, 1.0),
                            )
                        })
                        .collect();
                    ComWrapper::new(Queue { id, points })
                })
                .collect();
            if block % 10 == 0 {
                last_sync = 1.0 - last_sync;
                queues.push(ComWrapper::new(Queue {
                    id: sync_id,
                    points: vec![(0, last_sync)],
                }));
            }
            let changes = ComWrapper::new(Changes(queues));
            let changes_ptr = changes.to_com_ptr::<IParameterChanges>().unwrap();
            let mut ins = [inl.as_mut_ptr(), inr.as_mut_ptr()];
            let mut outs = if in_place {
                ins
            } else {
                [outl.as_mut_ptr(), outr.as_mut_ptr()]
            };
            let mut ib: AudioBusBuffers = std::mem::zeroed();
            ib.numChannels = 2;
            ib.__field0.channelBuffers32 = ins.as_mut_ptr();
            let mut ob: AudioBusBuffers = std::mem::zeroed();
            ob.numChannels = 2;
            ob.__field0.channelBuffers32 = outs.as_mut_ptr();
            ctx.projectTimeMusic = block as f64 * 0.25;
            let mut data: ProcessData = std::mem::zeroed();
            data.processMode = ProcessModes_::kRealtime as i32;
            data.symbolicSampleSize = SymbolicSampleSizes_::kSample32 as i32;
            data.numSamples = n as i32;
            data.numInputs = 1;
            data.numOutputs = 1;
            data.inputs = &mut ib;
            data.outputs = &mut ob;
            data.inputParameterChanges = changes_ptr.as_ptr();
            data.processContext = &mut ctx;

            CALLS.with(|c| c.set(0));
            WATCHING.with(|w| w.set(true));
            let r = processor.process(&mut data);
            WATCHING.with(|w| w.set(false));
            assert_eq!(r, kResultOk);
            assert_eq!(
                CALLS.with(|c| c.get()),
                0,
                "process allocates (block {block})"
            );
            let (l, rr) = if in_place {
                (&inl, &inr)
            } else {
                (&outl, &outr)
            };
            assert!(l.iter().chain(rr).all(|x| x.is_finite()));
            if !in_place {
                assert_eq!((inl, inr), keep, "the input is left as it was");
            }
            // The last point of each parameter is where it rests.
            assert_eq!(
                controller.getParamNormalized(sync_id),
                last_sync,
                "the host's controller reads what the audio half holds"
            );
        }
        assert_eq!(processor.setProcessing(0), kResultOk);
        assert_eq!(component.setActive(0), kResultOk);
        assert_eq!(component.terminate(), kResultOk);
    }
}
