//! **Ripple Stems** as an ARA 2 VST3 plug-in: a host hands it whole clips, it separates each
//! recording into drums, bass, other and vocals in the background (Demucs, [`crate::demucs`]),
//! and plays the clips back as a remix of their stems, each stem with its own level.
//!
//! - **Document controller.** When the host lets it read an audio source's samples, it reads
//!   the whole recording through the host's audio reader and starts separating it on a thread
//!   of its own (the model is downloaded first if it isn't here yet). The host hears of the
//!   analysis' progress, and its end, at its next `notifyModelUpdates`.
//! - **Playback renderer.** It plays its playback regions at the song's position (stretched when
//!   a region's durations differ), ignoring its input as ARA asks: until a recording's stems are
//!   ready the recording itself, then the sum of its stems through the four levels (Vocals,
//!   Drums, Bass, Other: the plug-in's parameters, -70 dB being off), eased over each block.
//!   `process` only reads what the analysis made: it never allocates, frees, locks or blocks.
//! - **State** is the four levels as JSON; the ARA archive holds nothing of its own (the stems
//!   are made again when a song opens).
//! - Without a document controller it passes its input through.
//!
//! The ARA side follows `ripple-testara` (the test plug-in of Ripple's ARA host); the
//! parameters' ranges and texts are `ripple-plugin`'s ([`ripple_plugin::spec::Field`]).

#![allow(non_upper_case_globals, non_snake_case, clippy::missing_safety_doc)]
// The VST3 enum types differ between Windows and other systems.
#![allow(clippy::unnecessary_cast)]

use crate::demucs::{separate, Error, Quality, RATE};
use crate::{dsp, runtime};
use ripple_ara::sys::*;
use ripple_ara::{
    IMainFactory, IMainFactoryTrait, IPlugInEntryPoint, IPlugInEntryPoint2,
    IPlugInEntryPoint2Trait, IPlugInEntryPointTrait,
};
use ripple_plugin::spec::Field;
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{self, null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use vst3::{uid, Class, ComRef, ComWrapper, Steinberg::Vst::*, Steinberg::*};

pub const NAME: &str = "Ripple Stems";

/// The levels, in the order the page lays out stems (top down): the plug-in's parameters, ids
/// 0 to 3. Each maps to its source in [`crate::demucs::SOURCES`] order by `SOURCE`.
pub const LEVELS: [Field; 4] = [
    Field::linear("vocals", "Vocals", -70.0, 6.0, 0.0, "dB"),
    Field::linear("drums", "Drums", -70.0, 6.0, 0.0, "dB"),
    Field::linear("bass", "Bass", -70.0, 6.0, 0.0, "dB"),
    Field::linear("other", "Other", -70.0, 6.0, 0.0, "dB"),
];
/// Each level's source (index into the stems, in the model's order).
const SOURCE: [usize; 4] = [3, 0, 1, 2];

/// A level's gain: dB to amplitude, the bottom of the range off.
pub fn gain_of(db: f64) -> f32 {
    if db <= -69.95 {
        0.0
    } else {
        10f64.powf(db / 20.0) as f32
    }
}

fn copy_cstring(src: &str, dst: &mut [c_char]) {
    for (i, d) in dst.iter_mut().enumerate() {
        *d = *src.as_bytes().get(i).unwrap_or(&0) as c_char;
    }
    if let Some(last) = dst.last_mut() {
        *last = 0;
    }
}

fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut n = 0;
    for (s, d) in src.encode_utf16().zip(dst.iter_mut()) {
        *d = s as TChar;
        n += 1;
    }
    let n = n.min(dst.len().saturating_sub(1));
    if let Some(z) = dst.get_mut(n) {
        *z = 0;
    }
}

unsafe fn read_wstring(s: *const TChar) -> String {
    if s.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *s.add(n) != 0 && n < 4096 {
        n += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(s as *const u16, n))
}

// ---- The ARA factory ----

struct Shared<T>(T);
// SAFETY: plain constant data with pointers to statics.
unsafe impl<T> Sync for Shared<T> {}

pub const FACTORY_ID: &CStr = c"com.ripple.stems";
pub const ARCHIVE_ID: &CStr = c"com.ripple.stems.archive.1";

static FACTORY: Shared<ARAFactory> = Shared(ARAFactory {
    structSize: std::mem::size_of::<ARAFactory>(),
    lowestSupportedApiGeneration: kARAAPIGeneration_2_0_Final,
    highestSupportedApiGeneration: kARAAPIGeneration_2_0_Final,
    factoryID: FACTORY_ID.as_ptr(),
    initializeARAWithConfiguration: Some(initialize),
    uninitializeARA: Some(uninitialize),
    plugInName: c"Ripple Stems".as_ptr(),
    manufacturerName: c"Ripple".as_ptr(),
    informationURL: ripple_plugin::spec::URL.as_ptr(),
    version: c"0.1.0".as_ptr(),
    createDocumentControllerWithDocument: Some(create_document_controller),
    documentArchiveID: ARCHIVE_ID.as_ptr(),
    compatibleDocumentArchiveIDsCount: 0,
    compatibleDocumentArchiveIDs: null(),
    analyzeableContentTypesCount: 0,
    analyzeableContentTypes: null(),
    supportedPlaybackTransformationFlags: kARAPlaybackTransformationTimestretch,
    supportsStoringAudioFileChunks: 0,
});

unsafe extern "C" fn initialize(_config: *const ARAInterfaceConfiguration) {}
unsafe extern "C" fn uninitialize() {}

// ---- The document controller's model ----

/// A recording, once read, and its stems once separated (set once, by the analysis; read by
/// the renderers without locking).
struct Audio {
    left: Vec<f32>,
    right: Vec<f32>,
    rate: f64,
    stems: OnceLock<crate::demucs::Stems>,
}

struct Source {
    host: ARAAudioSourceHostRef,
    id: String,
    samples: usize,
    channels: usize,
    rate: f64,
    /// `Arc<Audio>` as a raw pointer, null until read.
    audio: AtomicPtr<Audio>,
    /// Stops its analysis when it goes.
    cancel: Arc<AtomicBool>,
}

impl Source {
    fn audio(&self) -> Option<&Audio> {
        // SAFETY: published once, freed only when the source goes (no region plays it then).
        unsafe { self.audio.load(Ordering::Acquire).as_ref() }
    }
}

struct Modification {
    host: ARAAudioModificationHostRef,
    id: String,
    source: *mut Source,
}

struct Region {
    modification: *mut Modification,
    props: RegionTimes,
}

#[derive(Clone, Copy)]
struct RegionTimes {
    mod_start: f64,
    mod_len: f64,
    play_start: f64,
    play_len: f64,
}

impl RegionTimes {
    unsafe fn of(p: *const ARAPlaybackRegionProperties) -> Self {
        let p = ptr::read_unaligned(p);
        Self {
            mod_start: p.startInModificationTime,
            mod_len: p.durationInModificationTime,
            play_start: p.startInPlaybackTime,
            play_len: p.durationInPlaybackTime,
        }
    }
}

/// What the analysis threads tell the host at its next `notifyModelUpdates` (the source's
/// host reference as an address).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Notice {
    Started(usize),
    Progress(usize, f32),
    Done(usize),
}

struct Doc {
    instance: ARADocumentControllerInstance,
    host: ARADocumentControllerHostInstance,
    sources: Vec<*mut Source>,
    modifications: Vec<*mut Modification>,
    regions: Vec<*mut Region>,
    renderers: Vec<*const Renderer>,
    notices: Arc<Mutex<Vec<Notice>>>,
}

unsafe fn doc<'a>(r: ARADocumentControllerRef) -> &'a mut Doc {
    &mut *(r as *mut Doc)
}

unsafe fn id_of(p: ARAPersistentID) -> String {
    if p.is_null() {
        return String::new();
    }
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

unsafe extern "C" fn create_document_controller(
    host: *const ARADocumentControllerHostInstance,
    _properties: *const ARADocumentProperties,
) -> *const ARADocumentControllerInstance {
    let d = Box::into_raw(Box::new(Doc {
        instance: ARADocumentControllerInstance {
            structSize: std::mem::size_of::<ARADocumentControllerInstance>(),
            documentControllerRef: null_mut(),
            documentControllerInterface: &DC_INTERFACE.0,
        },
        host: ptr::read_unaligned(host),
        sources: Vec::new(),
        modifications: Vec::new(),
        regions: Vec::new(),
        renderers: Vec::new(),
        notices: Arc::new(Mutex::new(Vec::new())),
    }));
    (*d).instance.documentControllerRef = d as ARADocumentControllerRef;
    ptr::addr_of!((*d).instance)
}

unsafe fn free_source(s: *mut Source) {
    let s = Box::from_raw(s);
    s.cancel.store(true, Ordering::Relaxed);
    let a = s.audio.swap(null_mut(), Ordering::AcqRel);
    if !a.is_null() {
        drop(Arc::from_raw(a));
    }
}

unsafe extern "C" fn destroy_document_controller(r: ARADocumentControllerRef) {
    let d = Box::from_raw(r as *mut Doc);
    // Renderers may outlive their document controller (ARA allows either order).
    for &rd in &d.renderers {
        (*rd).doc.store(null_mut(), Ordering::SeqCst);
        if let Ok(mut list) = (*rd).regions.lock() {
            list.clear();
        }
    }
    for &x in &d.regions {
        drop(Box::from_raw(x));
    }
    for &x in &d.modifications {
        drop(Box::from_raw(x));
    }
    for &x in &d.sources {
        free_source(x);
    }
}

unsafe extern "C" fn get_factory(_r: ARADocumentControllerRef) -> *const ARAFactory {
    &FACTORY.0
}

unsafe extern "C" fn nothing(_r: ARADocumentControllerRef) {}

unsafe extern "C" fn notify_model_updates(r: ARADocumentControllerRef) {
    let d = doc(r);
    let notices = std::mem::take(&mut *d.notices.lock().unwrap_or_else(|e| e.into_inner()));
    let Some(m) = d.host.modelUpdateControllerInterface.as_ref() else {
        return;
    };
    let m = ptr::read_unaligned(m);
    let host = d.host.modelUpdateControllerHostRef;
    for n in notices {
        let (s, state, share) = match n {
            Notice::Started(s) => (s, kARAAnalysisProgressStarted, 0.0),
            Notice::Progress(s, p) => (s, kARAAnalysisProgressUpdated, p),
            Notice::Done(s) => (s, kARAAnalysisProgressCompleted, 1.0),
        };
        // Only for sources still here.
        if !d.sources.iter().any(|&x| (*x).host as usize == s) {
            continue;
        }
        let s = s as ARAAudioSourceHostRef;
        if let Some(f) = m.notifyAudioSourceAnalysisProgress {
            f(host, s, state, share);
        }
        if state == kARAAnalysisProgressCompleted {
            if let Some(f) = m.notifyAudioSourceContentChanged {
                f(host, s, null(), kARAContentUpdateEverythingChanged);
            }
        }
    }
}

unsafe extern "C" fn restoring(
    _r: ARADocumentControllerRef,
    _a: ARAArchiveReaderHostRef,
) -> ARABool {
    1
}

const MAGIC: &[u8] = b"RSTEMS1\n";

unsafe fn write_archive(d: &Doc, writer: ARAArchiveWriterHostRef) -> ARABool {
    let a = ptr::read_unaligned(d.host.archivingControllerInterface);
    let Some(write) = a.writeBytesToArchive else {
        return 0;
    };
    write(
        d.host.archivingControllerHostRef,
        writer,
        0,
        MAGIC.len(),
        MAGIC.as_ptr(),
    )
}

unsafe extern "C" fn store_document(
    r: ARADocumentControllerRef,
    w: ARAArchiveWriterHostRef,
) -> ARABool {
    write_archive(doc(r), w)
}

unsafe extern "C" fn store_objects(
    r: ARADocumentControllerRef,
    w: ARAArchiveWriterHostRef,
    _filter: *const ARAStoreObjectsFilter,
) -> ARABool {
    write_archive(doc(r), w)
}

unsafe extern "C" fn restore_objects(
    r: ARADocumentControllerRef,
    reader: ARAArchiveReaderHostRef,
    _filter: *const ARARestoreObjectsFilter,
) -> ARABool {
    let d = doc(r);
    let a = ptr::read_unaligned(d.host.archivingControllerInterface);
    let (Some(size), Some(read)) = (a.getArchiveSize, a.readBytesFromArchive) else {
        return 0;
    };
    let n = size(d.host.archivingControllerHostRef, reader);
    let mut bytes = vec![0u8; n];
    if n > 0
        && read(
            d.host.archivingControllerHostRef,
            reader,
            0,
            n,
            bytes.as_mut_ptr(),
        ) == 0
    {
        return 0;
    }
    bytes.starts_with(MAGIC) as ARABool
}

unsafe extern "C" fn update_document(
    _r: ARADocumentControllerRef,
    _p: *const ARADocumentProperties,
) {
}

unsafe extern "C" fn create_musical_context(
    _r: ARADocumentControllerRef,
    _h: ARAMusicalContextHostRef,
    _p: *const ARAMusicalContextProperties,
) -> ARAMusicalContextRef {
    Box::into_raw(Box::new(0u8)) as ARAMusicalContextRef
}

unsafe extern "C" fn update_musical_context(
    _r: ARADocumentControllerRef,
    _m: ARAMusicalContextRef,
    _p: *const ARAMusicalContextProperties,
) {
}

unsafe extern "C" fn update_musical_context_content(
    _r: ARADocumentControllerRef,
    _m: ARAMusicalContextRef,
    _range: *const ARAContentTimeRange,
    _f: ARAContentUpdateFlags,
) {
}

unsafe extern "C" fn destroy_musical_context(
    _r: ARADocumentControllerRef,
    m: ARAMusicalContextRef,
) {
    drop(Box::from_raw(m as *mut u8));
}

unsafe extern "C" fn create_audio_source(
    r: ARADocumentControllerRef,
    host: ARAAudioSourceHostRef,
    p: *const ARAAudioSourceProperties,
) -> ARAAudioSourceRef {
    let p = ptr::read_unaligned(p);
    let s = Box::into_raw(Box::new(Source {
        host,
        id: id_of(p.persistentID),
        samples: p.sampleCount.max(0) as usize,
        channels: p.channelCount.max(1) as usize,
        rate: if p.sampleRate > 0.0 {
            p.sampleRate
        } else {
            RATE as f64
        },
        audio: AtomicPtr::new(null_mut()),
        cancel: Arc::new(AtomicBool::new(false)),
    }));
    doc(r).sources.push(s);
    s as ARAAudioSourceRef
}

unsafe extern "C" fn update_audio_source(
    _r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    p: *const ARAAudioSourceProperties,
) {
    let p = ptr::read_unaligned(p);
    (*(s as *mut Source)).id = id_of(p.persistentID);
}

unsafe extern "C" fn update_audio_source_content(
    _r: ARADocumentControllerRef,
    _s: ARAAudioSourceRef,
    _range: *const ARAContentTimeRange,
    _f: ARAContentUpdateFlags,
) {
}

/// Separates a recording on a thread of its own, telling the host how far it is.
fn analyse(
    audio: Arc<Audio>,
    host: usize,
    notices: Arc<Mutex<Vec<Notice>>>,
    cancel: Arc<AtomicBool>,
) {
    let tell = move |n: Notice| {
        if let Ok(mut list) = notices.lock() {
            // Only the latest progress of a source waits.
            if let Notice::Progress(s, _) = n {
                list.retain(|m| !matches!(m, Notice::Progress(t, _) if *t == s));
            }
            list.push(n);
        }
    };
    tell(Notice::Started(host));
    let _ = std::thread::Builder::new()
        .name("ripple-stems-ara".into())
        .spawn(move || {
            let cancelled = || cancel.load(Ordering::Relaxed);
            let result = (|| {
                let path = runtime::ensure_model(
                    &mut |p| tell(Notice::Progress(host, 0.2 * p)),
                    &cancelled,
                )?;
                let net = runtime::shared(&path)?;
                let mut net = net.lock().unwrap_or_else(|e| e.into_inner());
                let at48 = |x: &[f32]| dsp::resample(x, audio.rate.round() as u32, RATE);
                let (l, r) = if audio.rate.round() as u32 == RATE {
                    (audio.left.clone(), audio.right.clone())
                } else {
                    (at48(&audio.left), at48(&audio.right))
                };
                let mut stems = separate(
                    &l,
                    &r,
                    &mut *net,
                    Quality::Fast,
                    &mut |p| tell(Notice::Progress(host, 0.2 + 0.8 * p)),
                    &cancelled,
                )?;
                if audio.rate.round() as u32 != RATE {
                    for s in stems.iter_mut() {
                        s.left = dsp::resample(&s.left, RATE, audio.rate.round() as u32);
                        s.right = dsp::resample(&s.right, RATE, audio.rate.round() as u32);
                        s.left.resize(audio.left.len(), 0.0);
                        s.right.resize(audio.left.len(), 0.0);
                    }
                }
                Ok::<_, Error>(stems)
            })();
            match result {
                Ok(stems) => {
                    let _ = audio.stems.set(stems);
                    tell(Notice::Done(host));
                }
                Err(Error::Cancelled) => {}
                Err(Error::Failed(e)) => {
                    // The recording keeps playing as it is.
                    eprintln!("Ripple Stems: {e}");
                    *LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                    tell(Notice::Done(host));
                }
            }
        });
}

/// The last analysis' error, if one failed (for hosts' logs and the tests).
pub static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

/// The last analysis' error into `buf` (up to `len` bytes); returns its length, 0 for none.
/// For the tests, from the loaded library.
#[no_mangle]
pub unsafe extern "C" fn ripple_stems_last_error(buf: *mut u8, len: usize) -> usize {
    let e = LAST_ERROR.lock().unwrap_or_else(|e| e.into_inner());
    let Some(e) = e.as_deref() else {
        return 0;
    };
    let n = e.len().min(len);
    if !buf.is_null() {
        std::ptr::copy_nonoverlapping(e.as_ptr(), buf, n);
    }
    e.len().max(1)
}

/// Reads the whole source through the host's audio reader and starts separating it.
unsafe extern "C" fn enable_samples_access(
    r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    on: ARABool,
) {
    let d = doc(r);
    let s = &mut *(s as *mut Source);
    if on == 0 || !s.audio.load(Ordering::Acquire).is_null() {
        return;
    }
    let a = ptr::read_unaligned(d.host.audioAccessControllerInterface);
    let (Some(create), Some(read), Some(destroy)) = (
        a.createAudioReaderForSource,
        a.readAudioSamples,
        a.destroyAudioReader,
    ) else {
        return;
    };
    let host = d.host.audioAccessControllerHostRef;
    let reader = create(host, s.host, 0);
    if reader.is_null() {
        return;
    }
    let mut chans: Vec<Vec<f32>> = vec![vec![0.0; s.samples]; s.channels];
    let piece = 1 << 16;
    let mut at = 0;
    let mut ok = true;
    while at < s.samples && ok {
        let n = piece.min(s.samples - at);
        let ptrs: Vec<*mut c_void> = chans
            .iter_mut()
            .map(|c| c[at..].as_mut_ptr() as *mut c_void)
            .collect();
        ok = read(host, reader, at as i64, n as i64, ptrs.as_ptr()) != 0;
        at += n;
    }
    destroy(host, reader);
    if !ok || s.samples == 0 {
        return;
    }
    let right = chans.get(1).cloned().unwrap_or_else(|| chans[0].clone());
    let audio = Arc::new(Audio {
        left: std::mem::take(&mut chans[0]),
        right,
        rate: s.rate,
        stems: OnceLock::new(),
    });
    s.audio.store(
        Arc::into_raw(audio.clone()) as *mut Audio,
        Ordering::Release,
    );
    analyse(audio, s.host as usize, d.notices.clone(), s.cancel.clone());
}

unsafe extern "C" fn deactivate_source(
    _r: ARADocumentControllerRef,
    _s: ARAAudioSourceRef,
    _d: ARABool,
) {
}

unsafe extern "C" fn destroy_audio_source(r: ARADocumentControllerRef, s: ARAAudioSourceRef) {
    let d = doc(r);
    let s = s as *mut Source;
    d.sources.retain(|&x| x != s);
    free_source(s);
}

unsafe extern "C" fn create_audio_modification(
    r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    host: ARAAudioModificationHostRef,
    p: *const ARAAudioModificationProperties,
) -> ARAAudioModificationRef {
    let p = ptr::read_unaligned(p);
    let m = Box::into_raw(Box::new(Modification {
        host,
        id: id_of(p.persistentID),
        source: s as *mut Source,
    }));
    doc(r).modifications.push(m);
    m as ARAAudioModificationRef
}

unsafe extern "C" fn clone_audio_modification(
    r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    host: ARAAudioModificationHostRef,
    p: *const ARAAudioModificationProperties,
) -> ARAAudioModificationRef {
    create_audio_modification(
        r,
        (*(m as *mut Modification)).source as ARAAudioSourceRef,
        host,
        p,
    )
}

unsafe extern "C" fn update_audio_modification(
    _r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    p: *const ARAAudioModificationProperties,
) {
    let p = ptr::read_unaligned(p);
    (*(m as *mut Modification)).id = id_of(p.persistentID);
}

unsafe extern "C" fn deactivate_modification(
    _r: ARADocumentControllerRef,
    _m: ARAAudioModificationRef,
    _d: ARABool,
) {
}

unsafe extern "C" fn destroy_audio_modification(
    r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
) {
    let d = doc(r);
    let m = m as *mut Modification;
    d.modifications.retain(|&x| x != m);
    let _ = (*m).host;
    drop(Box::from_raw(m));
}

unsafe extern "C" fn create_playback_region(
    r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    _host: ARAPlaybackRegionHostRef,
    p: *const ARAPlaybackRegionProperties,
) -> ARAPlaybackRegionRef {
    let x = Box::into_raw(Box::new(Region {
        modification: m as *mut Modification,
        props: RegionTimes::of(p),
    }));
    doc(r).regions.push(x);
    x as ARAPlaybackRegionRef
}

unsafe extern "C" fn update_playback_region(
    _r: ARADocumentControllerRef,
    x: ARAPlaybackRegionRef,
    p: *const ARAPlaybackRegionProperties,
) {
    (*(x as *mut Region)).props = RegionTimes::of(p);
}

unsafe extern "C" fn destroy_playback_region(r: ARADocumentControllerRef, x: ARAPlaybackRegionRef) {
    let d = doc(r);
    let x = x as *mut Region;
    d.regions.retain(|&y| y != x);
    for &rd in &d.renderers {
        if let Ok(mut list) = (*rd).regions.lock() {
            list.retain(|&y| y != x);
        }
    }
    drop(Box::from_raw(x));
}

unsafe extern "C" fn source_analysis_incomplete(
    _r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    _t: ARAContentType,
) -> ARABool {
    (*(s as *mut Source))
        .audio()
        .is_none_or(|a| a.stems.get().is_none()) as ARABool
}

unsafe extern "C" fn request_analysis(
    r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    _n: ARASize,
    _t: *const ARAContentType,
) {
    enable_samples_access(r, s, 1);
}

/// The content functions for sources, modifications and regions alike: none has content a
/// host reads (the stems are played, not described).
macro_rules! no_content {
    ($($available:ident, $grade:ident, $reader:ident: $t:ty;)*) => {$(
        unsafe extern "C" fn $available(_r: ARADocumentControllerRef, _x: $t, _c: ARAContentType) -> ARABool {
            0
        }
        unsafe extern "C" fn $grade(_r: ARADocumentControllerRef, _x: $t, _c: ARAContentType) -> ARAContentGrade {
            kARAContentGradeInitial
        }
        unsafe extern "C" fn $reader(
            _r: ARADocumentControllerRef,
            _x: $t,
            _c: ARAContentType,
            _range: *const ARAContentTimeRange,
        ) -> ARAContentReaderRef {
            null_mut()
        }
    )*};
}

no_content! {
    source_available, source_grade, source_reader: ARAAudioSourceRef;
    modification_available, modification_grade, modification_reader: ARAAudioModificationRef;
    region_available, region_grade, region_reader: ARAPlaybackRegionRef;
}

unsafe extern "C" fn reader_count(
    _r: ARADocumentControllerRef,
    _c: ARAContentReaderRef,
) -> ARAInt32 {
    0
}

unsafe extern "C" fn reader_event(
    _r: ARADocumentControllerRef,
    _c: ARAContentReaderRef,
    _i: ARAInt32,
) -> *const c_void {
    null()
}

unsafe extern "C" fn destroy_reader(_r: ARADocumentControllerRef, _c: ARAContentReaderRef) {}

unsafe extern "C" fn create_region_sequence(
    _r: ARADocumentControllerRef,
    _h: ARARegionSequenceHostRef,
    _p: *const ARARegionSequenceProperties,
) -> ARARegionSequenceRef {
    Box::into_raw(Box::new(0u8)) as ARARegionSequenceRef
}

unsafe extern "C" fn update_region_sequence(
    _r: ARADocumentControllerRef,
    _s: ARARegionSequenceRef,
    _p: *const ARARegionSequenceProperties,
) {
}

unsafe extern "C" fn destroy_region_sequence(
    _r: ARADocumentControllerRef,
    s: ARARegionSequenceRef,
) {
    drop(Box::from_raw(s as *mut u8));
}

unsafe extern "C" fn head_and_tail(
    _r: ARADocumentControllerRef,
    _x: ARAPlaybackRegionRef,
    head: *mut ARATimeDuration,
    tail: *mut ARATimeDuration,
) {
    *head = 0.0;
    *tail = 0.0;
}

unsafe extern "C" fn algorithms(_r: ARADocumentControllerRef) -> ARAInt32 {
    0
}

unsafe extern "C" fn algorithm(
    _r: ARADocumentControllerRef,
    _i: ARAInt32,
) -> *const ARAProcessingAlgorithmProperties {
    null()
}

unsafe extern "C" fn algorithm_of(_r: ARADocumentControllerRef, _s: ARAAudioSourceRef) -> ARAInt32 {
    0
}

unsafe extern "C" fn request_algorithm(
    _r: ARADocumentControllerRef,
    _s: ARAAudioSourceRef,
    _i: ARAInt32,
) {
}

unsafe extern "C" fn licensed(
    _r: ARADocumentControllerRef,
    _dialog: ARABool,
    _n: ARASize,
    _t: *const ARAContentType,
    _f: ARAPlaybackTransformationFlags,
) -> ARABool {
    1
}

unsafe extern "C" fn file_chunk(
    _r: ARADocumentControllerRef,
    _w: ARAArchiveWriterHostRef,
    _s: ARAAudioSourceRef,
    _id: *mut ARAPersistentID,
    _open: *mut ARABool,
) -> ARABool {
    0
}

unsafe extern "C" fn preserving(
    _r: ARADocumentControllerRef,
    _m: ARAAudioModificationRef,
) -> ARABool {
    0
}

static DC_INTERFACE: Shared<ARADocumentControllerInterface> =
    Shared(ARADocumentControllerInterface {
        structSize: std::mem::size_of::<ARADocumentControllerInterface>(),
        destroyDocumentController: Some(destroy_document_controller),
        getFactory: Some(get_factory),
        beginEditing: Some(nothing),
        endEditing: Some(nothing),
        notifyModelUpdates: Some(notify_model_updates),
        beginRestoringDocumentFromArchive: Some(restoring),
        endRestoringDocumentFromArchive: Some(restoring),
        storeDocumentToArchive: Some(store_document),
        updateDocumentProperties: Some(update_document),
        createMusicalContext: Some(create_musical_context),
        updateMusicalContextProperties: Some(update_musical_context),
        updateMusicalContextContent: Some(update_musical_context_content),
        destroyMusicalContext: Some(destroy_musical_context),
        createAudioSource: Some(create_audio_source),
        updateAudioSourceProperties: Some(update_audio_source),
        updateAudioSourceContent: Some(update_audio_source_content),
        enableAudioSourceSamplesAccess: Some(enable_samples_access),
        deactivateAudioSourceForUndoHistory: Some(deactivate_source),
        destroyAudioSource: Some(destroy_audio_source),
        createAudioModification: Some(create_audio_modification),
        cloneAudioModification: Some(clone_audio_modification),
        updateAudioModificationProperties: Some(update_audio_modification),
        deactivateAudioModificationForUndoHistory: Some(deactivate_modification),
        destroyAudioModification: Some(destroy_audio_modification),
        createPlaybackRegion: Some(create_playback_region),
        updatePlaybackRegionProperties: Some(update_playback_region),
        destroyPlaybackRegion: Some(destroy_playback_region),
        isAudioSourceContentAvailable: Some(source_available),
        isAudioSourceContentAnalysisIncomplete: Some(source_analysis_incomplete),
        requestAudioSourceContentAnalysis: Some(request_analysis),
        getAudioSourceContentGrade: Some(source_grade),
        createAudioSourceContentReader: Some(source_reader),
        isAudioModificationContentAvailable: Some(modification_available),
        getAudioModificationContentGrade: Some(modification_grade),
        createAudioModificationContentReader: Some(modification_reader),
        isPlaybackRegionContentAvailable: Some(region_available),
        getPlaybackRegionContentGrade: Some(region_grade),
        createPlaybackRegionContentReader: Some(region_reader),
        getContentReaderEventCount: Some(reader_count),
        getContentReaderDataForEvent: Some(reader_event),
        destroyContentReader: Some(destroy_reader),
        createRegionSequence: Some(create_region_sequence),
        updateRegionSequenceProperties: Some(update_region_sequence),
        destroyRegionSequence: Some(destroy_region_sequence),
        getPlaybackRegionHeadAndTailTime: Some(head_and_tail),
        restoreObjectsFromArchive: Some(restore_objects),
        storeObjectsToArchive: Some(store_objects),
        getProcessingAlgorithmsCount: Some(algorithms),
        getProcessingAlgorithmProperties: Some(algorithm),
        getProcessingAlgorithmForAudioSource: Some(algorithm_of),
        requestProcessingAlgorithmForAudioSource: Some(request_algorithm),
        isLicensedForCapabilities: Some(licensed),
        storeAudioSourceToAudioFileChunk: Some(file_chunk),
        isAudioModificationPreservingAudioSourceSignal: Some(preserving),
    });

// ---- The plug-in instance: a playback renderer ----

/// A plug-in instance's ARA side, once bound.
struct Renderer {
    doc: AtomicPtr<Doc>,
    /// Its playback regions: changed only while it is not active (ARA's rule), so the lock is
    /// never contended in `process`.
    regions: Mutex<Vec<*mut Region>>,
    roles: ARAPlugInInstanceRoleFlags,
    extension: Cell<ARAPlugInExtensionInstance>,
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let d = self.doc.load(Ordering::SeqCst);
        if !d.is_null() {
            unsafe {
                (*d).renderers.retain(|&r| !std::ptr::eq(r, self));
            }
        }
    }
}

unsafe extern "C" fn add_region(r: ARAPlaybackRendererRef, x: ARAPlaybackRegionRef) {
    let r = &*(r as *const Renderer);
    let mut list = r.regions.lock().unwrap();
    if !list.contains(&(x as *mut Region)) {
        list.push(x as *mut Region);
    }
}

unsafe extern "C" fn remove_region(r: ARAPlaybackRendererRef, x: ARAPlaybackRegionRef) {
    let r = &*(r as *const Renderer);
    r.regions.lock().unwrap().retain(|&y| y != x as *mut Region);
}

unsafe extern "C" fn editor_region(_r: ARAEditorRendererRef, _x: ARAPlaybackRegionRef) {}
unsafe extern "C" fn editor_sequence(_r: ARAEditorRendererRef, _s: ARARegionSequenceRef) {}
unsafe extern "C" fn view_selection(_v: ARAEditorViewRef, _s: *const ARAViewSelection) {}
unsafe extern "C" fn view_hide(_v: ARAEditorViewRef, _n: ARASize, _s: *const ARARegionSequenceRef) {
}
unsafe extern "C" fn ext_region(_e: ARAPlugInExtensionRef, _x: ARAPlaybackRegionRef) {}

static PLAYBACK: Shared<ARAPlaybackRendererInterface> = Shared(ARAPlaybackRendererInterface {
    structSize: std::mem::size_of::<ARAPlaybackRendererInterface>(),
    addPlaybackRegion: Some(add_region),
    removePlaybackRegion: Some(remove_region),
});

static EDITOR: Shared<ARAEditorRendererInterface> = Shared(ARAEditorRendererInterface {
    structSize: std::mem::size_of::<ARAEditorRendererInterface>(),
    addPlaybackRegion: Some(editor_region),
    removePlaybackRegion: Some(editor_region),
    addRegionSequence: Some(editor_sequence),
    removeRegionSequence: Some(editor_sequence),
});

static VIEW: Shared<ARAEditorViewInterface> = Shared(ARAEditorViewInterface {
    structSize: std::mem::size_of::<ARAEditorViewInterface>(),
    notifySelection: Some(view_selection),
    notifyHideRegionSequences: Some(view_hide),
});

static EXTENSION: Shared<ARAPlugInExtensionInterface> = Shared(ARAPlugInExtensionInterface {
    structSize: std::mem::size_of::<ARAPlugInExtensionInterface>(),
    setPlaybackRegion: Some(ext_region),
    removePlaybackRegion: Some(ext_region),
});

/// The VST3 class: component, processor and edit controller in one, and ARA's entry points.
pub struct StemsPlugin {
    renderer: Cell<Option<Box<Renderer>>>,
    active: Cell<bool>,
    /// The levels in dB, as f64 bits (the controller's and the processor's: one object).
    levels: [AtomicU64; 4],
    /// The gains the audio thread last played (audio thread only).
    gains: [AtomicU32; 4],
    rate: Cell<f64>,
}

impl Class for StemsPlugin {
    type Interfaces = (
        IComponent,
        IAudioProcessor,
        IEditController,
        IPlugInEntryPoint,
        IPlugInEntryPoint2,
    );
}

impl Default for StemsPlugin {
    fn default() -> Self {
        StemsPlugin {
            renderer: Cell::new(None),
            active: Cell::new(false),
            levels: LEVELS.map(|f| AtomicU64::new(f.default.to_bits())),
            gains: LEVELS.map(|f| AtomicU32::new(gain_of(f.default).to_bits())),
            rate: Cell::new(RATE as f64),
        }
    }
}

impl StemsPlugin {
    pub const CID: TUID = uid(0x52535445, 0x4D530001, 0x9A6B2C3D, 0x4E5F6071);

    fn level(&self, i: usize) -> f64 {
        f64::from_bits(self.levels[i].load(Ordering::Relaxed))
    }

    fn set_level(&self, i: usize, db: f64) {
        self.levels[i].store(LEVELS[i].hold(db).to_bits(), Ordering::Relaxed);
    }

    /// The state: `{"format":"ripple-stems","version":1,"vocals":0,...}` (dB).
    fn save(&self) -> Vec<u8> {
        let mut m = serde_json::Map::new();
        m.insert("format".into(), "ripple-stems".into());
        m.insert("version".into(), 1.into());
        for (i, f) in LEVELS.iter().enumerate() {
            m.insert(f.key.into(), serde_json::json!(self.level(i)));
        }
        serde_json::Value::Object(m).to_string().into_bytes()
    }

    fn load(&self, bytes: &[u8]) -> bool {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
            return false;
        };
        if v["format"] != "ripple-stems" {
            return false;
        }
        for (i, f) in LEVELS.iter().enumerate() {
            self.set_level(i, v[f.key].as_f64().unwrap_or(f.default));
        }
        true
    }

    fn renderer(&self) -> Option<&Renderer> {
        // SAFETY: set once, at binding, before the plug-in is active; never taken out until
        // the plug-in goes.
        unsafe { (*self.renderer.as_ptr()).as_deref() }
    }

    unsafe fn bind(
        &self,
        dc: ARADocumentControllerRef,
        roles: ARAPlugInInstanceRoleFlags,
    ) -> *const ARAPlugInExtensionInstance {
        if self.renderer().is_some() || self.active.get() {
            return null();
        }
        let r = Box::new(Renderer {
            doc: AtomicPtr::new(dc as *mut Doc),
            regions: Mutex::new(Vec::new()),
            roles,
            extension: Cell::new(std::mem::zeroed()),
        });
        let rp = &*r as *const Renderer;
        doc(dc).renderers.push(rp);
        let has = |role| roles & role != 0;
        let pick = |role, p: *mut c_void| if has(role) { p } else { null_mut() };
        r.extension.set(ARAPlugInExtensionInstance {
            structSize: std::mem::size_of::<ARAPlugInExtensionInstance>(),
            plugInExtensionRef: rp as ARAPlugInExtensionRef,
            plugInExtensionInterface: &EXTENSION.0,
            playbackRendererRef: pick(kARAPlaybackRendererRole, rp as *mut c_void)
                as ARAPlaybackRendererRef,
            playbackRendererInterface: if has(kARAPlaybackRendererRole) {
                &PLAYBACK.0
            } else {
                null()
            },
            editorRendererRef: pick(kARAEditorRendererRole, rp as *mut c_void)
                as ARAEditorRendererRef,
            editorRendererInterface: if has(kARAEditorRendererRole) {
                &EDITOR.0
            } else {
                null()
            },
            editorViewRef: pick(kARAEditorViewRole, rp as *mut c_void) as ARAEditorViewRef,
            editorViewInterface: if has(kARAEditorViewRole) {
                &VIEW.0
            } else {
                null()
            },
        });
        let ext = r.extension.as_ptr() as *const ARAPlugInExtensionInstance;
        self.renderer.set(Some(r));
        ext
    }
}

impl IPlugInEntryPointTrait for StemsPlugin {
    unsafe fn getFactory(&self) -> *const ARAFactory {
        &FACTORY.0
    }
    unsafe fn bindToDocumentController(
        &self,
        dc: ARADocumentControllerRef,
    ) -> *const ARAPlugInExtensionInstance {
        self.bind(dc, ripple_ara::ALL_ROLES)
    }
}

impl IPlugInEntryPoint2Trait for StemsPlugin {
    unsafe fn bindToDocumentControllerWithRoles(
        &self,
        dc: ARADocumentControllerRef,
        _known: ARAPlugInInstanceRoleFlags,
        assigned: ARAPlugInInstanceRoleFlags,
    ) -> *const ARAPlugInExtensionInstance {
        self.bind(dc, assigned)
    }
}

impl IPluginBaseTrait for StemsPlugin {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

/// Reads a whole stream (control side).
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
        if r != kResultOk || got <= 0 || out.len() > 1 << 20 {
            break;
        }
    }
    Some(out)
}

impl IComponentTrait for StemsPlugin {
    unsafe fn getControllerClassId(&self, _class_id: *mut TUID) -> tresult {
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
        bus.mediaType = MediaTypes_::kAudio as MediaType;
        bus.direction = dir;
        bus.channelCount = 2;
        copy_wstring(
            if dir as BusDirections == BusDirections_::kInput {
                "Input"
            } else {
                "Output"
            },
            &mut bus.name,
        );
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
        self.active.set(state != 0);
        kResultOk
    }
    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        match read_all(state) {
            Some(b) if self.load(&b) => kResultOk,
            _ => kResultFalse,
        }
    }
    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        let Some(s) = ComRef::from_raw(state) else {
            return kResultFalse;
        };
        let bytes = self.save();
        let mut wrote = 0;
        if s.write(
            bytes.as_ptr() as *mut c_void,
            bytes.len() as i32,
            &mut wrote,
        ) == kResultOk
            && wrote as usize == bytes.len()
        {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

impl IEditControllerTrait for StemsPlugin {
    unsafe fn setComponentState(&self, _state: *mut IBStream) -> tresult {
        kResultOk // the component's state is already this object's
    }
    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getParameterCount(&self) -> i32 {
        LEVELS.len() as i32
    }
    unsafe fn getParameterInfo(&self, index: i32, out: *mut ParameterInfo) -> tresult {
        let (Some(f), false) = (
            LEVELS.get(index.max(0) as usize),
            out.is_null() || index < 0,
        ) else {
            return kInvalidArgument;
        };
        let p = &mut *out;
        p.id = index as u32;
        copy_wstring(f.name, &mut p.title);
        copy_wstring(f.name, &mut p.shortTitle);
        copy_wstring(f.unit, &mut p.units);
        p.stepCount = 0;
        p.defaultNormalizedValue = f.to_normal(f.default);
        p.unitId = kRootUnitId;
        p.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as i32;
        kResultOk
    }
    unsafe fn getParamStringByValue(
        &self,
        id: ParamID,
        norm: ParamValue,
        string: *mut String128,
    ) -> tresult {
        match (LEVELS.get(id as usize), string.is_null()) {
            (Some(f), false) => {
                let v = f.from_normal(norm);
                copy_wstring(
                    &if gain_of(v) == 0.0 {
                        "Off".to_string()
                    } else {
                        f.text(v)
                    },
                    &mut *string,
                );
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }
    unsafe fn getParamValueByString(
        &self,
        id: ParamID,
        string: *mut TChar,
        norm: *mut ParamValue,
    ) -> tresult {
        let Some(f) = LEVELS.get(id as usize) else {
            return kInvalidArgument;
        };
        let text = read_wstring(string);
        let v = if text.trim().eq_ignore_ascii_case("off") {
            Some(f.min)
        } else {
            f.parse(&text)
        };
        match v {
            Some(v) if !norm.is_null() => {
                *norm = f.to_normal(v);
                kResultOk
            }
            _ => kResultFalse,
        }
    }
    unsafe fn normalizedParamToPlain(&self, id: ParamID, norm: ParamValue) -> ParamValue {
        LEVELS.get(id as usize).map_or(0.0, |f| f.from_normal(norm))
    }
    unsafe fn plainParamToNormalized(&self, id: ParamID, plain: ParamValue) -> ParamValue {
        LEVELS.get(id as usize).map_or(0.0, |f| f.to_normal(plain))
    }
    unsafe fn getParamNormalized(&self, id: ParamID) -> ParamValue {
        LEVELS
            .get(id as usize)
            .map_or(0.0, |f| f.to_normal(self.level(id as usize)))
    }
    unsafe fn setParamNormalized(&self, id: ParamID, norm: ParamValue) -> tresult {
        match LEVELS.get(id as usize) {
            Some(f) => {
                self.set_level(id as usize, f.from_normal(norm));
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
    unsafe fn setComponentHandler(&self, _handler: *mut IComponentHandler) -> tresult {
        kResultOk
    }
    unsafe fn createView(&self, _name: FIDString) -> *mut IPlugView {
        null_mut()
    }
}

/// One region's audio at `at` (frames on the song), stem mix `gains` (or the recording itself
/// before its stems are ready), added into `out`. Linear interpolation between source frames.
#[inline]
fn play_region(
    audio: &Audio,
    t: &RegionTimes,
    start: i64,
    rate: f64,
    gains: &[(f32, f32); 4],
    out_l: &mut [f32],
    out_r: &mut [f32],
) {
    let from = (t.play_start * rate).round() as i64;
    let to = ((t.play_start + t.play_len) * rate).round() as i64;
    let n = out_l.len() as i64;
    if to <= start || from >= start + n {
        return;
    }
    let speed = if t.play_len > 0.0 {
        t.mod_len / t.play_len
    } else {
        1.0
    } * audio.rate
        / rate;
    let base = t.mod_start * audio.rate;
    let len = audio.left.len();
    let stems = audio.stems.get();
    for i in (from.max(start) - start)..(to.min(start + n) - start) {
        let pos = base + (start + i - from) as f64 * speed;
        let k = pos as usize;
        if pos < 0.0 || k + 1 > len {
            continue;
        }
        let frac = (pos - k as f64) as f32;
        let k1 = (k + 1).min(len - 1);
        let at = |x: &[f32]| x[k] + (x[k1] - x[k]) * frac;
        let g = (i as f32 + 1.0) / n as f32; // where in the block's ramp
        let (l, r) = match stems {
            Some(st) => {
                let (mut l, mut r) = (0.0, 0.0);
                for (j, &(g0, g1)) in gains.iter().enumerate() {
                    let gain = g0 + (g1 - g0) * g;
                    if gain != 0.0 {
                        let s = &st[SOURCE[j]];
                        l += at(&s.left) * gain;
                        r += at(&s.right) * gain;
                    }
                }
                (l, r)
            }
            None => (at(&audio.left), at(&audio.right)),
        };
        out_l[i as usize] += l;
        out_r[i as usize] += r;
    }
}

impl IAudioProcessorTrait for StemsPlugin {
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
            kNotImplemented
        }
    }
    unsafe fn getLatencySamples(&self) -> u32 {
        0
    }
    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        if let Some(s) = setup.as_ref() {
            if s.sampleRate > 0.0 {
                self.rate.set(s.sampleRate);
            }
        }
        kResultOk
    }
    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let data = &*data;
        // The block's level changes: each parameter's last point.
        if let Some(pc) = ComRef::from_raw(data.inputParameterChanges) {
            for q in 0..pc.getParameterCount() {
                let Some(queue) = ComRef::from_raw(pc.getParameterData(q)) else {
                    continue;
                };
                let id = queue.getParameterId() as usize;
                let points = queue.getPointCount();
                let (mut at, mut v) = (0, 0.0);
                if let Some(f) = LEVELS.get(id) {
                    if points > 0 && queue.getPoint(points - 1, &mut at, &mut v) == kResultOk {
                        self.set_level(id, f.from_normal(v));
                    }
                }
            }
        }
        let n = data.numSamples.max(0) as usize;
        if data.numOutputs < 1 || n == 0 {
            return kResultOk;
        }
        let out = &*data.outputs;
        if out.numChannels < 2 {
            return kResultOk;
        }
        let out_l = std::slice::from_raw_parts_mut(*out.__field0.channelBuffers32, n);
        let out_r = std::slice::from_raw_parts_mut(*out.__field0.channelBuffers32.add(1), n);
        // Each level eased from what played last block to where it is now.
        let mut gains = [(0.0f32, 0.0f32); 4];
        for (j, g) in gains.iter_mut().enumerate() {
            let now = gain_of(self.level(j));
            *g = (
                f32::from_bits(self.gains[j].swap(now.to_bits(), Ordering::Relaxed)),
                now,
            );
        }
        let Some(r) = self
            .renderer()
            .filter(|r| r.roles & kARAPlaybackRendererRole != 0)
        else {
            // Not in ARA mode: a plain effect that passes its input through.
            if data.numInputs >= 1 && (*data.inputs).numChannels >= 2 {
                let inp = &*data.inputs;
                let (il, ir) = (
                    *inp.__field0.channelBuffers32,
                    *inp.__field0.channelBuffers32.add(1),
                );
                if il != out_l.as_mut_ptr() {
                    out_l.copy_from_slice(std::slice::from_raw_parts(il, n));
                }
                if ir != out_r.as_mut_ptr() {
                    out_r.copy_from_slice(std::slice::from_raw_parts(ir, n));
                }
            }
            return kResultOk;
        };
        // A playback renderer ignores its input.
        out_l.fill(0.0);
        out_r.fill(0.0);
        let Some(ctx) = data.processContext.as_ref() else {
            return kResultOk;
        };
        if ctx.state & ProcessContext_::StatesAndFlags_::kPlaying as u32 == 0 {
            return kResultOk;
        }
        let Ok(regions) = r.regions.try_lock() else {
            return kResultOk;
        };
        let start = ctx.projectTimeSamples;
        let rate = self.rate.get();
        for &x in regions.iter() {
            let x = &*x;
            let s = &*(*x.modification).source;
            if let Some(audio) = s.audio() {
                play_region(audio, &x.props, start, rate, &gains, out_l, out_r);
            }
        }
        kResultOk
    }
    unsafe fn getTailSamples(&self) -> u32 {
        0
    }
}

// ---- The module ----

struct MainFactory;

impl Class for MainFactory {
    type Interfaces = (IMainFactory,);
}

impl IMainFactoryTrait for MainFactory {
    unsafe fn getFactory(&self) -> *const ARAFactory {
        &FACTORY.0
    }
}

const MAIN_CID: TUID = uid(0x52535445, 0x4D530002, 0x9A6B2C3D, 0x4E5F6072);

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let Some(info) = info.as_mut() else {
            return kInvalidArgument;
        };
        copy_cstring("Ripple", &mut info.vendor);
        copy_cstring(
            ripple_plugin::spec::URL.to_str().unwrap_or(""),
            &mut info.url,
        );
        copy_cstring("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> i32 {
        2
    }

    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let Some(info) = info.as_mut() else {
            return kInvalidArgument;
        };
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(NAME, &mut info.name);
        match index {
            0 => {
                info.cid = StemsPlugin::CID;
                copy_cstring("Audio Module Class", &mut info.category);
                kResultOk
            }
            1 => {
                info.cid = MAIN_CID;
                copy_cstring(ripple_ara::MAIN_FACTORY_CLASS, &mut info.category);
                kResultOk
            }
            _ => kInvalidArgument,
        }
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
        let instance = match *(cid as *const TUID) {
            StemsPlugin::CID => ComWrapper::new(StemsPlugin::default()).to_com_ptr::<FUnknown>(),
            MAIN_CID => ComWrapper::new(MainFactory).to_com_ptr::<FUnknown>(),
            _ => None,
        };
        match instance {
            Some(i) => {
                let p = i.as_ptr();
                ((*(*p).vtbl).queryInterface)(p, iid as *mut TUID, obj)
            }
            None => kInvalidArgument,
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

#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleEntry(_bundle: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "macos")]
#[no_mangle]
extern "system" fn BundleExit() -> bool {
    true
}

#[no_mangle]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory)
        .to_com_ptr::<IPluginFactory>()
        .map_or(null_mut(), |p| p.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_gains_and_the_bottom_is_off() {
        assert_eq!(gain_of(0.0), 1.0);
        assert!((gain_of(-6.0) - 0.501).abs() < 1e-3);
        assert_eq!(gain_of(-70.0), 0.0);
        assert_eq!(LEVELS.map(|f| f.key), ["vocals", "drums", "bass", "other"]);
        for (k, s) in SOURCE.iter().enumerate() {
            assert_eq!(crate::demucs::SOURCES[*s], LEVELS[k].key);
        }
    }

    #[test]
    fn state_round_trips_and_refuses_garbage() {
        let a = StemsPlugin::default();
        a.set_level(2, -12.5);
        a.set_level(0, 100.0); // held to the range
        let b = StemsPlugin::default();
        assert!(b.load(&a.save()));
        assert_eq!(b.level(2), -12.5);
        assert_eq!(b.level(0), 6.0);
        assert!(!b.load(b"{\"format\":\"else\"}"));
        assert!(!b.load(b"nonsense"));
    }
}
