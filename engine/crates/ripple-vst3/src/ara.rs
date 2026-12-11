//! ARA 2 hosting (Celemony's Audio Random Access, the API Melodyne edits through): an ARA
//! plug-in's document controller holds the song's audio as ARA's model, and its VST3 instances
//! play it back as playback renderers on their tracks.
//!
//! [`Module::ara`] finds a module's ARA factory ([`AraFactory`]). A [`Document`] is one document
//! controller of a factory (one per factory per project, so several ARA plug-ins can each have
//! their own): [`Document::apply`] brings its model in line with the song's (a [`Model`]:
//! region sequences for tracks, audio sources for recordings, and one audio modification and
//! playback region per clip), the plug-in reading each source's samples through the host's
//! audio reader. Plug-ins made with [`Module::instantiate_ara`] are bound to it with all three
//! roles; [`Vst3::ara_track`] makes one the playback renderer of a region sequence (a track):
//! it then plays that track's clips at the song's position, and its input (the track's Session
//! clips, its live input) still passes through it ([`crate::Processor`]).
//!
//! [`Document::store`] and [`Document::restore`] are the plug-in's edits as an archive for the
//! song. Everything here runs on the document controller's thread (the UI thread), as ARA asks;
//! the audio thread only reads a gate that keeps it out of `process` while a renderer's regions
//! change (ARA allows that only while the plug-in is switched off).

use crate::{Error, Module, Vst3};
use ripple_ara::sys::*;
use ripple_ara::{IMainFactory, IMainFactoryTrait, IPlugInEntryPoint2, IPlugInEntryPoint2Trait};
use ripple_engine::{Sample, SAMPLE_RATE};
use std::collections::HashMap;
use std::ffi::{c_void, CStr, CString};
use std::ptr::{self, null, null_mut};
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use vst3::Steinberg::Vst::{IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentTrait};
use vst3::Steinberg::*;
use vst3::{ComPtr, Interface};

const RATE: f64 = SAMPLE_RATE as f64;

/// A module's ARA factory, initialised for Ripple; uninitialised when the last user lets go.
pub struct AraFactory {
    factory: *const ARAFactory,
    _main: ComPtr<IMainFactory>,
    _module: Arc<Module>,
    /// The factory's persistent ID: which document controller a plug-in belongs to.
    pub id: String,
    pub name: String,
    /// The ID its archives carry, and older ones it still reads.
    pub archive_id: String,
    pub compatible: Vec<String>,
    /// Whether its playback regions may last longer or shorter than their audio (time stretch).
    pub stretches: bool,
}

// SAFETY: an ARA factory is plain data and functions; its calls are made on one thread.
unsafe impl Send for AraFactory {}
unsafe impl Sync for AraFactory {}

impl Drop for AraFactory {
    fn drop(&mut self) {
        unsafe {
            if let Some(f) = ptr::read_unaligned(self.factory).uninitializeARA {
                f();
            }
        }
    }
}

unsafe fn text(p: *const std::ffi::c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

impl Module {
    /// The module's ARA factory, if it has one that speaks ARA 2: initialised for Ripple
    /// (keep one per module: each initialises ARA once).
    pub fn ara(self: &Arc<Self>) -> Option<Arc<AraFactory>> {
        let factory = self.factory();
        unsafe {
            for i in 0..factory.countClasses() {
                let mut info: PClassInfo = std::mem::zeroed();
                if factory.getClassInfo(i, &mut info) != kResultOk
                    || crate::read_cstring(&info.category) != ripple_ara::MAIN_FACTORY_CLASS
                {
                    continue;
                }
                let mut obj: *mut c_void = null_mut();
                if factory.createInstance(
                    info.cid.as_ptr(),
                    IMainFactory::IID.as_ptr() as FIDString,
                    &mut obj,
                ) != kResultOk
                {
                    continue;
                }
                let Some(main) = ComPtr::from_raw(obj as *mut IMainFactory) else {
                    continue;
                };
                let f = main.getFactory();
                if f.is_null() {
                    continue;
                }
                let fac = ptr::read_unaligned(f);
                if fac.lowestSupportedApiGeneration > ripple_ara::API_GENERATION
                    || fac.highestSupportedApiGeneration < ripple_ara::API_GENERATION
                {
                    continue;
                }
                let config = ARAInterfaceConfiguration {
                    structSize: std::mem::size_of::<ARAInterfaceConfiguration>(),
                    desiredApiGeneration: ripple_ara::API_GENERATION,
                    assertFunctionAddress: null_mut(),
                };
                fac.initializeARAWithConfiguration?(&config);
                let compatible = (0..fac.compatibleDocumentArchiveIDsCount)
                    .map(|k| text(*fac.compatibleDocumentArchiveIDs.add(k)))
                    .collect();
                return Some(Arc::new(AraFactory {
                    factory: f,
                    _main: main,
                    _module: self.clone(),
                    id: text(fac.factoryID),
                    name: text(fac.plugInName),
                    archive_id: text(fac.documentArchiveID),
                    compatible,
                    stretches: fac.supportedPlaybackTransformationFlags
                        & kARAPlaybackTransformationTimestretch
                        != 0,
                }));
            }
        }
        None
    }

    /// As [`Module::instantiate_in`], bound to `doc`'s document controller with all three
    /// roles (playback renderer, editor renderer, editor view): it plays the regions of the
    /// track [`Vst3::ara_track`] gives it.
    pub fn instantiate_ara(
        self: &Arc<Self>,
        cid: &[u8; 16],
        max_block: usize,
        mode: crate::Mode,
        doc: &Document,
    ) -> Result<(Vst3, crate::Processor), Error> {
        unsafe { crate::make(self, cid, max_block, mode, Some(doc)) }
    }
}

/// One clip of the song as ARA sees it: an audio modification of its recording and a playback
/// region on its track's region sequence.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionModel {
    /// Persistent: the clip's id (the modification's ID; the region's is it with `/r`).
    pub id: String,
    pub name: String,
    /// The region sequence (track) it is on.
    pub track: i64,
    /// Its recording: an [`SourceModel::id`].
    pub source: String,
    /// Where it plays, seconds on the song's time line, and for how long.
    pub start: f64,
    pub len: f64,
    /// Where in its recording it starts, seconds, and how much of it plays (more or less than
    /// `len` when it is warped: the plug-in stretches it, if it can).
    pub offset: f64,
    pub source_len: f64,
}

/// A recording: its audio and the ID the song knows it by.
#[derive(Clone)]
pub struct SourceModel {
    pub id: String,
    pub name: String,
    pub sample: Arc<Sample>,
}

/// A track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackModel {
    pub track: i64,
    pub name: String,
    /// 0..1 each.
    pub color: Option<[f32; 3]>,
}

/// The song as an ARA document controller sees it.
#[derive(Clone, Default)]
pub struct Model {
    pub tracks: Vec<TrackModel>,
    pub sources: Vec<SourceModel>,
    pub regions: Vec<RegionModel>,
    /// The song's tempo (bpm) and time signature (`beats`/`unit`; unit 0 is 4), for the
    /// musical context.
    pub bpm: f64,
    pub beats: u32,
    pub unit: u32,
}

struct SourceEntry {
    dormant: bool,
    id: CString,
    name: CString,
    sample: Arc<Sample>,
    plug: ARAAudioSourceRef,
}

struct ModEntry {
    dormant: bool,
    source: String,
    plug: ARAAudioModificationRef,
}

struct RegionEntry {
    model: RegionModel,
    plug: ARAPlaybackRegionRef,
}

struct TrackEntry {
    model: TrackModel,
    plug: ARARegionSequenceRef,
}

/// A plug-in instance bound to the document controller.
struct Renderer {
    ext: ARAPlugInExtensionInstance,
    component: ComPtr<IComponent>,
    processor: Option<ComPtr<IAudioProcessor>>,
    gate: Arc<Gate>,
    track: Option<i64>,
    /// Its playback regions now.
    regions: Vec<ARAPlaybackRegionRef>,
    /// The region sequence its editor renderer previews.
    previews: Option<ARARegionSequenceRef>,
}

/// Keeps a renderer's audio half out of `process` while its regions change: the audio thread
/// never waits (it plays the block without the plug-in), the control side waits at most one
/// block for it to leave.
pub(crate) struct Gate(AtomicU8);

const OPEN: u8 = 0;
const BUSY: u8 = 1;
const SHUT: u8 = 2;

impl Gate {
    pub(crate) fn new() -> Self {
        Gate(AtomicU8::new(OPEN))
    }

    /// Audio thread: whether it may process now (then [`Gate::leave`] after).
    pub(crate) fn enter(&self) -> bool {
        self.0
            .compare_exchange(OPEN, BUSY, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    pub(crate) fn leave(&self) {
        let _ = self
            .0
            .compare_exchange(BUSY, OPEN, Ordering::Release, Ordering::Relaxed);
    }

    /// Control side: waits until the audio half is out of `process`, and keeps it out.
    fn shut(&self) {
        while self
            .0
            .compare_exchange(OPEN, SHUT, Ordering::AcqRel, Ordering::Relaxed)
            .is_err()
        {
            if self.0.load(Ordering::Relaxed) == SHUT {
                return;
            }
            std::thread::yield_now();
        }
    }

    fn open(&self) {
        self.0.store(OPEN, Ordering::Release);
    }
}

/// What the plug-in told the host since it last asked ([`Document::poll`]).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Updates {
    /// Its edits: a modification's or region's content changed, or its own document data.
    pub edits: u64,
    /// Sources whose analysis finished.
    pub analysed: u64,
}

struct Inner {
    factory: Arc<AraFactory>,
    host: ARADocumentControllerHostInstance,
    dc: ARADocumentControllerRef,
    iface: ARADocumentControllerInterface,
    context: ARAMusicalContextRef,
    bpm: f64,
    beats: u32,
    unit: u32,
    sources: HashMap<String, Box<SourceEntry>>,
    mods: HashMap<String, Box<ModEntry>>,
    regions: HashMap<String, Box<RegionEntry>>,
    tracks: HashMap<i64, Box<TrackEntry>>,
    renderers: HashMap<u64, Renderer>,
    next_renderer: u64,
    edits: AtomicU64,
    analysed: AtomicU64,
}

/// An ARA document controller: the song's audio as one ARA plug-in's model. Clones share it;
/// its plug-in instances keep it alive, and it goes when the last does.
#[derive(Clone)]
pub struct Document(Arc<Mutex<Box<Inner>>>);

// SAFETY: the document controller is only called with the lock held, on the UI thread; its
// raw pointers are the plug-in's objects and the host's own boxed entries.
unsafe impl Send for Inner {}

/// The controller's interface functions, which ARA lets a plug-in leave out past its size.
macro_rules! call {
    ($inner:expr, $f:ident ( $($arg:expr),* )) => {
        match $inner.iface.$f {
            Some(f) => Some(f($inner.dc $(, $arg)*)),
            None => None,
        }
    };
}

impl Document {
    /// A document controller of `factory`, for a song called `name`.
    pub fn new(factory: &Arc<AraFactory>, name: &str) -> Result<Document, Error> {
        let mut inner = Box::new(Inner {
            factory: factory.clone(),
            host: unsafe { std::mem::zeroed() },
            dc: null_mut(),
            iface: unsafe { std::mem::zeroed() },
            context: null_mut(),
            bpm: 120.0,
            beats: 4,
            unit: 4,
            sources: HashMap::new(),
            mods: HashMap::new(),
            regions: HashMap::new(),
            tracks: HashMap::new(),
            renderers: HashMap::new(),
            next_renderer: 1,
            edits: AtomicU64::new(0),
            analysed: AtomicU64::new(0),
        });
        let me = &*inner as *const Inner as *mut c_void;
        inner.host = ARADocumentControllerHostInstance {
            structSize: std::mem::size_of::<ARADocumentControllerHostInstance>(),
            audioAccessControllerHostRef: me as _,
            audioAccessControllerInterface: &AUDIO_ACCESS.0,
            archivingControllerHostRef: me as _,
            archivingControllerInterface: &ARCHIVING.0,
            contentAccessControllerHostRef: me as _,
            contentAccessControllerInterface: &CONTENT_ACCESS.0,
            modelUpdateControllerHostRef: me as _,
            modelUpdateControllerInterface: &MODEL_UPDATE.0,
            playbackControllerHostRef: null_mut(),
            playbackControllerInterface: null(),
        };
        let name = CString::new(name).unwrap_or_default();
        let props = ARADocumentProperties {
            structSize: std::mem::size_of::<ARADocumentProperties>(),
            name: name.as_ptr(),
        };
        unsafe {
            let f = ptr::read_unaligned(factory.factory);
            let create = f
                .createDocumentControllerWithDocument
                .ok_or(Error("the ARA plug-in makes no document".into()))?;
            let instance = create(&inner.host, &props);
            if instance.is_null() {
                return Err(Error(format!("{}: no ARA document", factory.name)));
            }
            let instance = ptr::read_unaligned(instance);
            inner.dc = instance.documentControllerRef;
            // Only as much of the interface as the plug-in has; the rest stays empty.
            let have = ptr::read_unaligned(instance.documentControllerInterface).structSize;
            let n = have.min(std::mem::size_of::<ARADocumentControllerInterface>());
            ptr::copy_nonoverlapping(
                instance.documentControllerInterface as *const u8,
                &mut inner.iface as *mut ARADocumentControllerInterface as *mut u8,
                n,
            );
            let ctx_name = c"Song";
            let ctx = ARAMusicalContextProperties {
                structSize: std::mem::size_of::<ARAMusicalContextProperties>(),
                name: ctx_name.as_ptr(),
                orderIndex: 0,
                color: null(),
            };
            call!(inner, beginEditing());
            inner.context = call!(inner, createMusicalContext(me as _, &ctx)).unwrap_or(null_mut());
            call!(inner, endEditing());
        }
        Ok(Document(Arc::new(Mutex::new(inner))))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Box<Inner>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn factory(&self) -> Arc<AraFactory> {
        self.lock().factory.clone()
    }

    /// Brings the document controller in line with `model`, in one editing cycle, and the
    /// renderers' regions with their tracks'.
    pub fn apply(&self, model: &Model) {
        let mut d = self.lock();
        unsafe { d.apply(model) }
    }

    /// Lets the plug-in tell what changed (its analysis, its edits), and returns the counts so
    /// far. Call it often on the UI thread.
    pub fn poll(&self) -> Updates {
        let d = self.lock();
        unsafe {
            call!(d, notifyModelUpdates());
        }
        Updates {
            edits: d.edits.load(Ordering::Relaxed),
            analysed: d.analysed.load(Ordering::Relaxed),
        }
    }

    /// The plug-in's edits as an archive, for the song (none if it couldn't write one).
    pub fn store(&self) -> Option<Vec<u8>> {
        let d = self.lock();
        let mut w = Writer(Vec::new());
        let wp = &mut w as *mut Writer as ARAArchiveWriterHostRef;
        let ok = unsafe {
            match d.iface.storeObjectsToArchive {
                Some(f) => f(d.dc, wp, null()),
                None => call!(d, storeDocumentToArchive(wp)).unwrap_or(0),
            }
        };
        (ok != 0).then_some(w.0)
    }

    /// Brings back an archive from [`Document::store`] (written by a plug-in with archive ID
    /// `archive_id`), onto the objects of the same IDs as now in the document: call it after
    /// [`Document::apply`] made them. False if the plug-in can't read it.
    pub fn restore(&self, bytes: &[u8], archive_id: &str) -> bool {
        let d = self.lock();
        let f = &d.factory;
        if !archive_id.is_empty()
            && archive_id != f.archive_id
            && !f.compatible.iter().any(|c| c == archive_id)
        {
            return false;
        }
        let reader = Reader {
            bytes: bytes.to_vec(),
            id: CString::new(if archive_id.is_empty() {
                f.archive_id.as_str()
            } else {
                archive_id
            })
            .unwrap_or_default(),
        };
        let rp = &reader as *const Reader as ARAArchiveReaderHostRef;
        unsafe {
            call!(d, beginEditing());
            let ok = call!(d, restoreObjectsFromArchive(rp, null())).unwrap_or(0);
            call!(d, endEditing());
            ok != 0
        }
    }

    /// The notes the plug-in found in a recording (`kARAContentTypeNotes`): frequency (Hz),
    /// volume, start and length (seconds). Empty until it has analysed it.
    pub fn notes(&self, source: &str) -> Vec<(f32, f32, f64, f64)> {
        let d = self.lock();
        let Some(s) = d.sources.get(source) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        unsafe {
            if call!(
                d,
                isAudioSourceContentAvailable(s.plug, kARAContentTypeNotes)
            ) != Some(1)
            {
                return out;
            }
            let Some(r) = call!(
                d,
                createAudioSourceContentReader(s.plug, kARAContentTypeNotes, null())
            ) else {
                return out;
            };
            if r.is_null() {
                return out;
            }
            let n = call!(d, getContentReaderEventCount(r)).unwrap_or(0);
            for i in 0..n {
                let e = call!(d, getContentReaderDataForEvent(r, i)).unwrap_or(null());
                if !e.is_null() {
                    let note = ptr::read_unaligned(e as *const ARAContentNote);
                    out.push((
                        note.frequency,
                        note.volume,
                        note.startPosition,
                        note.noteDuration,
                    ));
                }
            }
            call!(d, destroyContentReader(r));
        }
        out
    }

    /// The tracks and regions it holds now (tests): (track, region ids sorted).
    pub fn regions(&self) -> Vec<(i64, String)> {
        let d = self.lock();
        let mut v: Vec<(i64, String)> = d
            .regions
            .values()
            .map(|r| (r.model.track, r.model.id.clone()))
            .collect();
        v.sort();
        v
    }

    /// Registers a bound plug-in instance; returns its key.
    fn register(&self, r: Renderer) -> u64 {
        let mut d = self.lock();
        let id = d.next_renderer;
        d.next_renderer += 1;
        d.renderers.insert(id, r);
        id
    }

    pub(crate) fn unregister(&self, id: u64) {
        self.lock().renderers.remove(&id);
    }

    fn set_track(&self, id: u64, track: Option<i64>) {
        let mut d = self.lock();
        let d = &mut **d;
        if let Some(r) = d.renderers.get_mut(&id) {
            r.track = track;
        }
        unsafe { d.assign(Some(id)) }
    }

    fn select(&self, id: u64) {
        let d = self.lock();
        let Some(r) = d.renderers.get(&id) else {
            return;
        };
        let Some(view) = (unsafe { r.ext.editorViewInterface.as_ref() }) else {
            return;
        };
        let view = unsafe { ptr::read_unaligned(view) };
        let Some(notify) = view.notifySelection else {
            return;
        };
        let regions: Vec<ARAPlaybackRegionRef> = r.regions.clone();
        let seqs: Vec<ARARegionSequenceRef> = r
            .track
            .and_then(|t| d.tracks.get(&t))
            .map(|t| vec![t.plug])
            .unwrap_or_default();
        let sel = ARAViewSelection {
            structSize: std::mem::size_of::<ARAViewSelection>(),
            playbackRegionRefsCount: regions.len(),
            playbackRegionRefs: regions.as_ptr(),
            regionSequenceRefsCount: seqs.len(),
            regionSequenceRefs: seqs.as_ptr(),
            timeRange: null(),
        };
        unsafe { notify(r.ext.editorViewRef, &sel) }
    }
}

fn color_of(c: Option<[f32; 3]>) -> Option<ARAColor> {
    c.map(|[r, g, b]| ARAColor { r, g, b })
}

impl Inner {
    unsafe fn apply(&mut self, model: &Model) {
        call!(self, beginEditing());
        // The musical context: the song's tempo and bar.
        let unit = ripple_engine::meter_unit(model.unit);
        if model.bpm > 0.0
            && (model.bpm != self.bpm || model.beats != self.beats || unit != self.unit)
        {
            self.bpm = model.bpm;
            self.beats = model.beats.max(1);
            self.unit = unit;
            call!(
                self,
                updateMusicalContextContent(
                    self.context,
                    null(),
                    kARAContentUpdateEverythingChanged
                )
            );
        }
        // Tracks: made or renamed.
        for (i, t) in model.tracks.iter().enumerate() {
            let name = CString::new(t.name.as_str()).unwrap_or_default();
            let color = color_of(t.color);
            let props = ARARegionSequenceProperties {
                structSize: std::mem::size_of::<ARARegionSequenceProperties>(),
                name: name.as_ptr(),
                orderIndex: i as i32,
                musicalContextRef: self.context,
                color: color.as_ref().map_or(null(), |c| c as *const ARAColor),
            };
            match self.tracks.get_mut(&t.track) {
                Some(e) if e.model == *t => {}
                Some(e) => {
                    e.model = t.clone();
                    let plug = e.plug;
                    call!(self, updateRegionSequenceProperties(plug, &props));
                }
                None => {
                    let mut e = Box::new(TrackEntry {
                        model: t.clone(),
                        plug: null_mut(),
                    });
                    let host = &*e as *const TrackEntry as ARARegionSequenceHostRef;
                    e.plug = call!(self, createRegionSequence(host, &props)).unwrap_or(null_mut());
                    self.tracks.insert(t.track, e);
                }
            }
        }
        // Recordings: new ones made; one whose audio changed length is made again.
        let mut fresh = Vec::new();
        let mut gone_sources: Vec<String> = Vec::new();
        for s in &model.sources {
            match self.sources.get_mut(&s.id) {
                Some(e) if e.sample.frames() == s.sample.frames() => e.sample = s.sample.clone(),
                Some(_) => gone_sources.push(s.id.clone()),
                None => {}
            }
        }
        let wanted_regions: HashMap<&str, &RegionModel> = model
            .regions
            .iter()
            .filter(|r| model.sources.iter().any(|s| s.id == r.source))
            .filter(|r| model.tracks.iter().any(|t| t.track == r.track))
            .map(|r| (r.id.as_str(), r))
            .collect();
        // What goes: regions not wanted (or on a source made again, or moved to another
        // recording), then their modifications, then sources and tracks no longer used.
        let dead_regions: Vec<String> = self
            .regions
            .iter()
            .filter(|(id, e)| {
                wanted_regions
                    .get(id.as_str())
                    .is_none_or(|r| r.source != e.model.source || gone_sources.contains(&r.source))
            })
            .map(|(id, _)| id.clone())
            .collect();
        // Renderers let go of them first (switched off meanwhile).
        let mut reopen = Vec::new();
        for (key, r) in self.renderers.iter_mut() {
            let drop: Vec<ARAPlaybackRegionRef> = r
                .regions
                .iter()
                .copied()
                .filter(|p| dead_regions.iter().any(|id| self.regions[id].plug == *p))
                .collect();
            if drop.is_empty() {
                continue;
            }
            switch_off(r);
            reopen.push(*key);
            for p in drop {
                remove_region(r, p);
            }
        }
        for id in &dead_regions {
            if let Some(e) = self.regions.remove(id) {
                call!(self, destroyPlaybackRegion(e.plug));
            }
        }
        // Modifications: one whose clip moved to another recording (or whose recording is made
        // again) goes; one whose clip left the song sleeps (ARA's undo history), keeping its
        // edits for when the clip comes back (an undo).
        for id in self.mods.keys().cloned().collect::<Vec<_>>() {
            let want = wanted_regions.get(id.as_str());
            let m = self.mods.get_mut(&id).expect("listed");
            let gone =
                gone_sources.contains(&m.source) || want.is_some_and(|r| r.source != m.source);
            if gone {
                let plug = m.plug;
                self.mods.remove(&id);
                call!(self, destroyAudioModification(plug));
            } else if want.is_none() && !m.dormant {
                m.dormant = true;
                let plug = m.plug;
                call!(self, deactivateAudioModificationForUndoHistory(plug, 1));
            }
        }
        // Recordings: made again when their audio changed length, asleep when unused.
        for id in self.sources.keys().cloned().collect::<Vec<_>>() {
            let e = self.sources.get_mut(&id).expect("listed");
            let plug = e.plug;
            if gone_sources.contains(&id) {
                self.sources.remove(&id);
                call!(self, enableAudioSourceSamplesAccess(plug, 0));
                call!(self, destroyAudioSource(plug));
                continue;
            }
            let used = model.sources.iter().any(|s| s.id == id);
            if used == e.dormant {
                e.dormant = !used;
                call!(
                    self,
                    deactivateAudioSourceForUndoHistory(plug, (!used) as ARABool)
                );
            }
        }
        // Modifications of clips that came back wake up.
        for (id, m) in self.mods.iter_mut() {
            if m.dormant && wanted_regions.contains_key(id.as_str()) {
                m.dormant = false;
                let plug = m.plug;
                call!(self, deactivateAudioModificationForUndoHistory(plug, 0));
            }
        }
        for s in &model.sources {
            if self.sources.contains_key(&s.id) {
                continue;
            }
            let mut e = Box::new(SourceEntry {
                dormant: false,
                id: CString::new(s.id.as_str()).unwrap_or_default(),
                name: CString::new(s.name.as_str()).unwrap_or_default(),
                sample: s.sample.clone(),
                plug: null_mut(),
            });
            let props = ARAAudioSourceProperties {
                structSize: std::mem::size_of::<ARAAudioSourceProperties>(),
                name: e.name.as_ptr(),
                persistentID: e.id.as_ptr(),
                sampleCount: s.sample.frames() as i64,
                sampleRate: RATE,
                channelCount: 2,
                merits64BitSamples: 0,
                channelArrangementDataType: 0,
                channelArrangement: null(),
            };
            let host = &*e as *const SourceEntry as ARAAudioSourceHostRef;
            e.plug = call!(self, createAudioSource(host, &props)).unwrap_or(null_mut());
            if !e.plug.is_null() {
                fresh.push(e.plug);
                self.sources.insert(s.id.clone(), e);
            }
        }
        // Clips: a modification and a region each, made or moved.
        for r in model
            .regions
            .iter()
            .filter(|r| wanted_regions.contains_key(r.id.as_str()))
        {
            let Some(src) = self.sources.get(&r.source).map(|s| s.plug) else {
                continue;
            };
            let name = CString::new(r.name.as_str()).unwrap_or_default();
            if !self.mods.contains_key(&r.id) {
                let id = CString::new(r.id.as_str()).unwrap_or_default();
                let props = ARAAudioModificationProperties {
                    structSize: std::mem::size_of::<ARAAudioModificationProperties>(),
                    name: name.as_ptr(),
                    persistentID: id.as_ptr(),
                };
                let mut m = Box::new(ModEntry {
                    dormant: false,
                    source: r.source.clone(),
                    plug: null_mut(),
                });
                let host = &*m as *const ModEntry as ARAAudioModificationHostRef;
                m.plug =
                    call!(self, createAudioModification(src, host, &props)).unwrap_or(null_mut());
                if m.plug.is_null() {
                    continue;
                }
                self.mods.insert(r.id.clone(), m);
            }
            let modification = self.mods[&r.id].plug;
            let seq = self.tracks[&r.track].plug;
            let stretched = (r.source_len - r.len).abs() > 1e-6;
            let props = ARAPlaybackRegionProperties {
                structSize: std::mem::size_of::<ARAPlaybackRegionProperties>(),
                transformationFlags: if stretched && self.factory.stretches {
                    kARAPlaybackTransformationTimestretch
                } else {
                    kARAPlaybackTransformationNoChanges
                },
                startInModificationTime: r.offset,
                // A plug-in that can't stretch plays as much of the recording as fits.
                durationInModificationTime: if self.factory.stretches {
                    r.source_len
                } else {
                    r.len
                },
                startInPlaybackTime: r.start,
                durationInPlaybackTime: r.len,
                musicalContextRef: self.context,
                regionSequenceRef: seq,
                name: name.as_ptr(),
                color: null(),
            };
            match self.regions.get_mut(&r.id) {
                Some(e) if e.model == *r => {}
                Some(e) => {
                    e.model = r.clone();
                    let plug = e.plug;
                    call!(self, updatePlaybackRegionProperties(plug, &props));
                }
                None => {
                    let mut e = Box::new(RegionEntry {
                        model: r.clone(),
                        plug: null_mut(),
                    });
                    let host = &*e as *const RegionEntry as ARAPlaybackRegionHostRef;
                    e.plug = call!(self, createPlaybackRegion(modification, host, &props))
                        .unwrap_or(null_mut());
                    if !e.plug.is_null() {
                        self.regions.insert(r.id.clone(), e);
                    }
                }
            }
        }
        // Tracks no longer in the song (no region is on them now).
        for t in self.tracks.keys().copied().collect::<Vec<_>>() {
            if model.tracks.iter().any(|m| m.track == t) {
                continue;
            }
            let e = self.tracks.remove(&t).expect("listed");
            for r in self.renderers.values_mut() {
                if r.previews == Some(e.plug) {
                    preview(r, None);
                }
            }
            call!(self, destroyRegionSequence(e.plug));
        }
        call!(self, endEditing());
        // The plug-in may read the new recordings now (it analyses them).
        for s in fresh {
            call!(self, enableAudioSourceSamplesAccess(s, 1));
        }
        for key in reopen {
            if let Some(r) = self.renderers.get(&key) {
                switch_on(r);
            }
        }
        self.assign(None);
    }

    /// Gives each renderer (or just `only`) its track's regions.
    unsafe fn assign(&mut self, only: Option<u64>) {
        let tracks = &self.tracks;
        let regions = &self.regions;
        for (key, r) in self.renderers.iter_mut() {
            if only.is_some_and(|o| o != *key) {
                continue;
            }
            let want: Vec<ARAPlaybackRegionRef> = match r.track {
                Some(t) => {
                    let mut v: Vec<(&String, ARAPlaybackRegionRef)> = regions
                        .iter()
                        .filter(|(_, e)| e.model.track == t)
                        .map(|(id, e)| (id, e.plug))
                        .collect();
                    v.sort_by(|a, b| a.0.cmp(b.0));
                    v.into_iter().map(|x| x.1).collect()
                }
                None => Vec::new(),
            };
            let seq = r.track.and_then(|t| tracks.get(&t)).map(|t| t.plug);
            if r.previews != seq {
                preview(r, seq);
            }
            let mut same = want.len() == r.regions.len();
            same &= want.iter().all(|p| r.regions.contains(p));
            if same {
                continue;
            }
            switch_off(r);
            for p in r.regions.clone() {
                if !want.contains(&p) {
                    remove_region(r, p);
                }
            }
            for p in want {
                if !r.regions.contains(&p) {
                    if let Some(i) = r.ext.playbackRendererInterface.as_ref() {
                        if let Some(add) = ptr::read_unaligned(i).addPlaybackRegion {
                            add(r.ext.playbackRendererRef, p);
                        }
                    }
                    r.regions.push(p);
                }
            }
            switch_on(r);
        }
    }
}

/// Switches a renderer off (audio half kept out first), as ARA asks before its regions change.
unsafe fn switch_off(r: &Renderer) {
    r.gate.shut();
    if let Some(p) = &r.processor {
        p.setProcessing(0);
    }
    r.component.setActive(0);
}

unsafe fn switch_on(r: &Renderer) {
    r.component.setActive(1);
    if let Some(p) = &r.processor {
        p.setProcessing(1);
    }
    r.gate.open();
}

unsafe fn remove_region(r: &mut Renderer, p: ARAPlaybackRegionRef) {
    if let Some(i) = r.ext.playbackRendererInterface.as_ref() {
        if let Some(remove) = ptr::read_unaligned(i).removePlaybackRegion {
            remove(r.ext.playbackRendererRef, p);
        }
    }
    r.regions.retain(|&x| x != p);
}

/// The region sequence a renderer's editor renderer previews (allowed while it plays).
unsafe fn preview(r: &mut Renderer, seq: Option<ARARegionSequenceRef>) {
    if let Some(i) = r.ext.editorRendererInterface.as_ref() {
        let i = ptr::read_unaligned(i);
        if let (Some(old), Some(remove)) = (r.previews, i.removeRegionSequence) {
            remove(r.ext.editorRendererRef, old);
        }
        if let (Some(new), Some(add)) = (seq, i.addRegionSequence) {
            add(r.ext.editorRendererRef, new);
        }
    }
    r.previews = seq;
}

impl Drop for Inner {
    fn drop(&mut self) {
        unsafe {
            call!(self, beginEditing());
            for (_, e) in self.regions.drain() {
                call!(self, destroyPlaybackRegion(e.plug));
            }
            for (_, m) in self.mods.drain() {
                call!(self, destroyAudioModification(m.plug));
            }
            let sources: Vec<_> = self.sources.drain().collect();
            for (_, s) in &sources {
                call!(self, destroyAudioSource(s.plug));
            }
            for (_, t) in self.tracks.drain() {
                call!(self, destroyRegionSequence(t.plug));
            }
            if !self.context.is_null() {
                call!(self, destroyMusicalContext(self.context));
            }
            call!(self, endEditing());
            call!(self, destroyDocumentController());
        }
    }
}

/// Binds a new plug-in instance to `doc` (right after `initialize`, as ARA asks), all roles.
/// Returns the extension, or none if the plug-in is not an ARA one.
pub(crate) unsafe fn bind(
    component: &ComPtr<IComponent>,
    doc: &Document,
) -> Option<ARAPlugInExtensionInstance> {
    let entry = component.cast::<IPlugInEntryPoint2>()?;
    let dc = doc.lock().dc;
    let ext =
        entry.bindToDocumentControllerWithRoles(dc, ripple_ara::ALL_ROLES, ripple_ara::ALL_ROLES);
    (!ext.is_null()).then(|| ptr::read_unaligned(ext))
}

/// A plug-in instance's link to its document controller, kept with the plug-in.
pub(crate) struct Link {
    pub doc: Document,
    pub id: u64,
}

pub(crate) fn link(
    doc: &Document,
    ext: ARAPlugInExtensionInstance,
    component: &ComPtr<IComponent>,
    gate: Arc<Gate>,
) -> Link {
    let id = doc.register(Renderer {
        ext,
        component: component.clone(),
        processor: component.cast::<IAudioProcessor>(),
        gate,
        track: None,
        regions: Vec::new(),
        previews: None,
    });
    Link {
        doc: doc.clone(),
        id,
    }
}

impl Vst3 {
    /// Whether it is bound to an ARA document controller.
    pub fn is_ara(&self) -> bool {
        self.core.ara.get().is_some()
    }

    /// Makes it the playback renderer of `track`'s regions (none: of nothing; its input
    /// passes through). UI thread.
    pub fn ara_track(&self, track: Option<i64>) {
        if let Some(l) = self.core.ara.get() {
            l.doc.set_track(l.id, track);
        }
    }

    /// Its document controller.
    pub fn ara_document(&self) -> Option<Document> {
        self.core.ara.get().map(|l| l.doc.clone())
    }

    /// Tells its editor view to show its track's regions (before its window opens).
    pub fn ara_select(&self) {
        if let Some(l) = self.core.ara.get() {
            l.doc.select(l.id);
        }
    }
}

// ---- The host's interfaces, for the plug-in ----

struct Shared<T>(T);
// SAFETY: constant tables of functions.
unsafe impl<T> Sync for Shared<T> {}

unsafe fn inner<'a, T>(r: *mut T) -> &'a Inner {
    &*(r as *const Inner)
}

/// An audio reader: the recording it reads (kept even if the source goes meanwhile).
struct AudioReader {
    sample: Arc<Sample>,
    double: bool,
}

unsafe extern "C" fn create_audio_reader(
    _c: ARAAudioAccessControllerHostRef,
    source: ARAAudioSourceHostRef,
    use64: ARABool,
) -> ARAAudioReaderHostRef {
    let s = &*(source as *const SourceEntry);
    Box::into_raw(Box::new(AudioReader {
        sample: s.sample.clone(),
        double: use64 != 0,
    })) as ARAAudioReaderHostRef
}

/// Copies `n` frames of `sample` from `at` into the plug-in's buffers (left, right), as f32 or
/// f64; outside the recording is silence. False for a bad request.
fn read_into(sample: &Sample, at: i64, n: i64, double: bool, out: &[*mut c_void]) -> bool {
    if n < 0 || out.len() < 2 {
        return false;
    }
    for (ch, &buf) in out.iter().take(2).enumerate() {
        let src = if ch == 0 { &sample.left } else { &sample.right };
        for i in 0..n {
            let k = at + i;
            let v = if k >= 0 && (k as usize) < src.len() {
                src[k as usize]
            } else {
                0.0
            };
            unsafe {
                if double {
                    *(buf as *mut f64).add(i as usize) = v as f64;
                } else {
                    *(buf as *mut f32).add(i as usize) = v;
                }
            }
        }
    }
    true
}

unsafe extern "C" fn read_audio_samples(
    _c: ARAAudioAccessControllerHostRef,
    reader: ARAAudioReaderHostRef,
    at: ARASamplePosition,
    n: ARASampleCount,
    buffers: *const *mut c_void,
) -> ARABool {
    let r = &*(reader as *const AudioReader);
    let out = std::slice::from_raw_parts(buffers, 2);
    read_into(&r.sample, at, n, r.double, out) as ARABool
}

unsafe extern "C" fn destroy_audio_reader(
    _c: ARAAudioAccessControllerHostRef,
    reader: ARAAudioReaderHostRef,
) {
    drop(Box::from_raw(reader as *mut AudioReader));
}

static AUDIO_ACCESS: Shared<ARAAudioAccessControllerInterface> =
    Shared(ARAAudioAccessControllerInterface {
        structSize: std::mem::size_of::<ARAAudioAccessControllerInterface>(),
        createAudioReaderForSource: Some(create_audio_reader),
        readAudioSamples: Some(read_audio_samples),
        destroyAudioReader: Some(destroy_audio_reader),
    });

/// An archive being written: grows as the plug-in writes anywhere in it.
struct Writer(Vec<u8>);

/// An archive being read.
struct Reader {
    bytes: Vec<u8>,
    id: CString,
}

unsafe extern "C" fn archive_size(
    _c: ARAArchivingControllerHostRef,
    r: ARAArchiveReaderHostRef,
) -> ARASize {
    (*(r as *const Reader)).bytes.len()
}

unsafe extern "C" fn read_archive(
    _c: ARAArchivingControllerHostRef,
    r: ARAArchiveReaderHostRef,
    at: ARASize,
    n: ARASize,
    buf: *mut ARAByte,
) -> ARABool {
    let r = &*(r as *const Reader);
    match at.checked_add(n).and_then(|end| r.bytes.get(at..end)) {
        Some(src) => {
            ptr::copy_nonoverlapping(src.as_ptr(), buf, n);
            1
        }
        None => 0,
    }
}

unsafe extern "C" fn write_archive(
    _c: ARAArchivingControllerHostRef,
    w: ARAArchiveWriterHostRef,
    at: ARASize,
    n: ARASize,
    buf: *const ARAByte,
) -> ARABool {
    let w = &mut *(w as *mut Writer);
    let Some(end) = at.checked_add(n) else {
        return 0;
    };
    if w.0.len() < end {
        w.0.resize(end, 0);
    }
    ptr::copy_nonoverlapping(buf, w.0[at..end].as_mut_ptr(), n);
    1
}

unsafe extern "C" fn archive_progress(_c: ARAArchivingControllerHostRef, _v: f32) {}

unsafe extern "C" fn archive_id(
    _c: ARAArchivingControllerHostRef,
    r: ARAArchiveReaderHostRef,
) -> ARAPersistentID {
    (*(r as *const Reader)).id.as_ptr()
}

static ARCHIVING: Shared<ARAArchivingControllerInterface> =
    Shared(ARAArchivingControllerInterface {
        structSize: std::mem::size_of::<ARAArchivingControllerInterface>(),
        getArchiveSize: Some(archive_size),
        readBytesFromArchive: Some(read_archive),
        writeBytesToArchive: Some(write_archive),
        notifyDocumentArchivingProgress: Some(archive_progress),
        notifyDocumentUnarchivingProgress: Some(archive_progress),
        getDocumentArchiveID: Some(archive_id),
    });

/// The song's tempo and bar as ARA content: two tempo entries a beat apart (a steady tempo)
/// and one bar signature.
enum Content {
    Tempo([ARAContentTempoEntry; 2]),
    Bars([ARAContentBarSignature; 1]),
    None,
}

/// Seconds per beat (a quarter note) at `bpm`, and the bar (`beats`/`unit`).
pub fn tempo_content(bpm: f64, beats: u32, unit: u32) -> ([(f64, f64); 2], (i32, i32)) {
    let bpm = if bpm > 0.0 { bpm } else { 120.0 };
    let unit = ripple_engine::meter_unit(unit) as i32;
    ([(0.0, 0.0), (60.0 / bpm, 1.0)], (beats.max(1) as i32, unit))
}

unsafe extern "C" fn context_available(
    _c: ARAContentAccessControllerHostRef,
    _m: ARAMusicalContextHostRef,
    t: ARAContentType,
) -> ARABool {
    (t == kARAContentTypeTempoEntries || t == kARAContentTypeBarSignatures) as ARABool
}

unsafe extern "C" fn context_grade(
    _c: ARAContentAccessControllerHostRef,
    _m: ARAMusicalContextHostRef,
    _t: ARAContentType,
) -> ARAContentGrade {
    kARAContentGradeApproved
}

unsafe extern "C" fn context_reader(
    c: ARAContentAccessControllerHostRef,
    _m: ARAMusicalContextHostRef,
    t: ARAContentType,
    _range: *const ARAContentTimeRange,
) -> ARAContentReaderHostRef {
    let d = inner(c);
    let ([a, b], (num, den)) = tempo_content(d.bpm, d.beats, d.unit);
    let content = if t == kARAContentTypeTempoEntries {
        Content::Tempo([
            ARAContentTempoEntry {
                timePosition: a.0,
                quarterPosition: a.1,
            },
            ARAContentTempoEntry {
                timePosition: b.0,
                quarterPosition: b.1,
            },
        ])
    } else if t == kARAContentTypeBarSignatures {
        Content::Bars([ARAContentBarSignature {
            numerator: num,
            denominator: den,
            position: 0.0,
        }])
    } else {
        Content::None
    };
    Box::into_raw(Box::new(content)) as ARAContentReaderHostRef
}

unsafe extern "C" fn source_available(
    _c: ARAContentAccessControllerHostRef,
    _s: ARAAudioSourceHostRef,
    _t: ARAContentType,
) -> ARABool {
    0
}

unsafe extern "C" fn source_grade(
    _c: ARAContentAccessControllerHostRef,
    _s: ARAAudioSourceHostRef,
    _t: ARAContentType,
) -> ARAContentGrade {
    kARAContentGradeInitial
}

unsafe extern "C" fn source_reader(
    _c: ARAContentAccessControllerHostRef,
    _s: ARAAudioSourceHostRef,
    _t: ARAContentType,
    _range: *const ARAContentTimeRange,
) -> ARAContentReaderHostRef {
    Box::into_raw(Box::new(Content::None)) as ARAContentReaderHostRef
}

unsafe extern "C" fn reader_count(
    _c: ARAContentAccessControllerHostRef,
    r: ARAContentReaderHostRef,
) -> ARAInt32 {
    match &*(r as *const Content) {
        Content::Tempo(v) => v.len() as ARAInt32,
        Content::Bars(v) => v.len() as ARAInt32,
        Content::None => 0,
    }
}

unsafe extern "C" fn reader_event(
    _c: ARAContentAccessControllerHostRef,
    r: ARAContentReaderHostRef,
    i: ARAInt32,
) -> *const c_void {
    match &*(r as *const Content) {
        Content::Tempo(v) => v
            .get(i as usize)
            .map_or(null(), |e| e as *const _ as *const c_void),
        Content::Bars(v) => v
            .get(i as usize)
            .map_or(null(), |e| e as *const _ as *const c_void),
        Content::None => null(),
    }
}

unsafe extern "C" fn destroy_content_reader(
    _c: ARAContentAccessControllerHostRef,
    r: ARAContentReaderHostRef,
) {
    drop(Box::from_raw(r as *mut Content));
}

static CONTENT_ACCESS: Shared<ARAContentAccessControllerInterface> =
    Shared(ARAContentAccessControllerInterface {
        structSize: std::mem::size_of::<ARAContentAccessControllerInterface>(),
        isMusicalContextContentAvailable: Some(context_available),
        getMusicalContextContentGrade: Some(context_grade),
        createMusicalContextContentReader: Some(context_reader),
        isAudioSourceContentAvailable: Some(source_available),
        getAudioSourceContentGrade: Some(source_grade),
        createAudioSourceContentReader: Some(source_reader),
        getContentReaderEventCount: Some(reader_count),
        getContentReaderDataForEvent: Some(reader_event),
        destroyContentReader: Some(destroy_content_reader),
    });

unsafe extern "C" fn analysis_progress(
    c: ARAModelUpdateControllerHostRef,
    _s: ARAAudioSourceHostRef,
    state: ARAAnalysisProgressState,
    _v: f32,
) {
    if state == kARAAnalysisProgressCompleted {
        inner(c).analysed.fetch_add(1, Ordering::Relaxed);
    }
}

unsafe extern "C" fn source_changed(
    _c: ARAModelUpdateControllerHostRef,
    _s: ARAAudioSourceHostRef,
    _r: *const ARAContentTimeRange,
    _f: ARAContentUpdateFlags,
) {
}

unsafe extern "C" fn modification_changed(
    c: ARAModelUpdateControllerHostRef,
    _m: ARAAudioModificationHostRef,
    _r: *const ARAContentTimeRange,
    _f: ARAContentUpdateFlags,
) {
    inner(c).edits.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn region_changed(
    c: ARAModelUpdateControllerHostRef,
    _p: ARAPlaybackRegionHostRef,
    _r: *const ARAContentTimeRange,
    _f: ARAContentUpdateFlags,
) {
    inner(c).edits.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn document_changed(c: ARAModelUpdateControllerHostRef) {
    inner(c).edits.fetch_add(1, Ordering::Relaxed);
}

static MODEL_UPDATE: Shared<ARAModelUpdateControllerInterface> =
    Shared(ARAModelUpdateControllerInterface {
        structSize: std::mem::size_of::<ARAModelUpdateControllerInterface>(),
        notifyAudioSourceAnalysisProgress: Some(analysis_progress),
        notifyAudioSourceContentChanged: Some(source_changed),
        notifyAudioModificationContentChanged: Some(modification_changed),
        notifyPlaybackRegionContentChanged: Some(region_changed),
        notifyDocumentDataChanged: Some(document_changed),
    });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_gives_silence_past_the_ends() {
        let s = Sample::new(vec![1.0, 2.0, 3.0], vec![-1.0, -2.0, -3.0]);
        let (mut l, mut r) = ([9.0f32; 4], [9.0f32; 4]);
        let ptrs = [l.as_mut_ptr() as *mut c_void, r.as_mut_ptr() as *mut c_void];
        assert!(read_into(&s, -1, 4, false, &ptrs));
        assert_eq!(l, [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(r, [0.0, -1.0, -2.0, -3.0]);
        let (mut l, mut r) = ([0.0f64; 2], [0.0f64; 2]);
        let ptrs = [l.as_mut_ptr() as *mut c_void, r.as_mut_ptr() as *mut c_void];
        assert!(read_into(&s, 2, 2, true, &ptrs));
        assert_eq!((l, r), ([3.0, 0.0], [-3.0, 0.0]));
        assert!(!read_into(&s, 0, -1, false, &ptrs));
    }

    #[test]
    fn a_steady_tempo_is_two_entries_a_beat_apart() {
        let ([a, b], bar) = tempo_content(90.0, 3, 4);
        assert_eq!(a, (0.0, 0.0));
        assert!((b.0 - 60.0 / 90.0).abs() < 1e-12 && b.1 == 1.0);
        assert_eq!(bar, (3, 4));
        assert_eq!(tempo_content(0.0, 0, 0).1, (1, 4));
        assert_eq!(tempo_content(120.0, 7, 8).1, (7, 8));
    }

    #[test]
    fn the_gate_keeps_the_audio_half_out() {
        let g = Gate::new();
        assert!(g.enter());
        g.leave();
        g.shut();
        assert!(!g.enter(), "shut: the audio half plays without the plug-in");
        g.shut(); // twice is fine
        g.open();
        assert!(g.enter());
        g.leave();
    }

    #[test]
    fn archives_are_written_anywhere_and_read_back() {
        let mut w = Writer(Vec::new());
        unsafe {
            let wp = &mut w as *mut Writer as ARAArchiveWriterHostRef;
            assert_eq!(write_archive(null_mut(), wp, 2, 2, b"cd".as_ptr()), 1);
            assert_eq!(write_archive(null_mut(), wp, 0, 2, b"ab".as_ptr()), 1);
        }
        assert_eq!(w.0, b"abcd");
        let r = Reader {
            bytes: w.0,
            id: CString::new("x").unwrap(),
        };
        let rp = &r as *const Reader as ARAArchiveReaderHostRef;
        let mut buf = [0u8; 2];
        unsafe {
            assert_eq!(archive_size(null_mut(), rp), 4);
            assert_eq!(read_archive(null_mut(), rp, 1, 2, buf.as_mut_ptr()), 1);
            assert_eq!(
                read_archive(null_mut(), rp, 3, 2, buf.as_mut_ptr()),
                0,
                "past the end"
            );
        }
        assert_eq!(&buf, b"bc");
    }
}
