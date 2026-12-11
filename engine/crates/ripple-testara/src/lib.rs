//! An ARA 2 test plug-in for Ripple's ARA host (crates/ripple-vst3/src/ara.rs). Not shipped.
//!
//! A VST3 effect ("Ripple Test ARA") with an ARA factory, implementing the ARA companion API
//! minimally, as Melodyne does its full form:
//!
//! - its document controller reads each audio source through the host's audio reader when the
//!   host enables access to its samples, and analyses it: one note over the whole source, its
//!   frequency from the zero crossings and its volume the peak, reported as
//!   `kARAContentTypeNotes` (and told to the host in `notifyModelUpdates`);
//! - each audio modification has a gain (1 to start): the "edit" a person would make in its
//!   window. Tests make it with [`ripple_testara_set_gain`], as if they had; the plug-in then
//!   tells the host the modification's content changed;
//! - as a playback renderer it plays its playback regions at the song's position (the region's
//!   source, through its modification's gain, stretched when the region's durations differ)
//!   and ignores its input, as ARA asks;
//! - its archive is the modifications' gains by persistent ID, restored by ID (or as the
//!   host's filter maps them).
//!
//! Without a document controller it passes its input through.

#![allow(non_upper_case_globals, non_snake_case, clippy::missing_safety_doc)]
// The VST3 enum types differ between Windows and other systems.
#![allow(clippy::unnecessary_cast)]

use ripple_ara::sys::*;
use ripple_ara::{
    IMainFactory, IMainFactoryTrait, IPlugInEntryPoint, IPlugInEntryPoint2,
    IPlugInEntryPoint2Trait, IPlugInEntryPointTrait,
};
use std::cell::Cell;
use std::ffi::{c_char, c_void, CStr};
use std::ptr::{self, null, null_mut};
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};
use std::sync::Mutex;
use vst3::{uid, Class, ComWrapper, Steinberg::Vst::*, Steinberg::*};

const RATE: f64 = 48_000.0;
const NAME: &str = "Ripple Test ARA";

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
    if n < dst.len() {
        dst[n] = 0;
    }
}

// ---- The ARA factory ----

struct Shared<T>(T);
// SAFETY: plain constant data with pointers to statics.
unsafe impl<T> Sync for Shared<T> {}

static CONTENT_TYPES: [ARAContentType; 1] = [kARAContentTypeNotes];

static FACTORY: Shared<ARAFactory> = Shared(ARAFactory {
    structSize: std::mem::size_of::<ARAFactory>(),
    lowestSupportedApiGeneration: kARAAPIGeneration_2_0_Final,
    highestSupportedApiGeneration: kARAAPIGeneration_2_0_Final,
    factoryID: c"org.ripple.testara".as_ptr(),
    initializeARAWithConfiguration: Some(initialize),
    uninitializeARA: Some(uninitialize),
    plugInName: c"Ripple Test ARA".as_ptr(),
    manufacturerName: c"Ripple".as_ptr(),
    informationURL: c"https://example.com".as_ptr(),
    version: c"1.0".as_ptr(),
    createDocumentControllerWithDocument: Some(create_document_controller),
    documentArchiveID: c"org.ripple.testara.archive.1".as_ptr(),
    compatibleDocumentArchiveIDsCount: 0,
    compatibleDocumentArchiveIDs: null(),
    analyzeableContentTypesCount: 1,
    analyzeableContentTypes: CONTENT_TYPES.as_ptr(),
    supportedPlaybackTransformationFlags: kARAPlaybackTransformationTimestretch,
    supportsStoringAudioFileChunks: 0,
});

/// How many times the host initialised ARA and not yet uninitialised it.
static INITIALIZED: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" fn initialize(config: *const ARAInterfaceConfiguration) {
    let generation = (*config).desiredApiGeneration;
    assert!(generation >= kARAAPIGeneration_2_0_Final, "an ARA 2 host");
    INITIALIZED.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn uninitialize() {
    INITIALIZED.fetch_sub(1, Ordering::SeqCst);
}

/// How many document controllers are alive and how often ARA is initialised (tests).
#[no_mangle]
pub unsafe extern "C" fn ripple_testara_counts(controllers: *mut u32, initialized: *mut u32) {
    let n = DOCS.lock().map(|d| d.len()).unwrap_or(0) as u32;
    *controllers = n;
    *initialized = INITIALIZED.load(Ordering::SeqCst);
}

// ---- The document controller's model ----

struct Source {
    host: ARAAudioSourceHostRef,
    id: String,
    samples: usize,
    channels: usize,
    left: Vec<f32>,
    right: Vec<f32>,
    /// The analysis: one note over the whole source (`kARAContentTypeNotes`), once read.
    note: Option<ARAContentNote>,
}

struct Modification {
    host: ARAAudioModificationHostRef,
    id: String,
    source: *mut Source,
    gain: AtomicU32,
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

/// What the plug-in will tell the host in its next `notifyModelUpdates`.
enum Notice {
    Analysed(ARAAudioSourceHostRef),
    Edited(ARAAudioModificationHostRef),
}

struct Doc {
    instance: ARADocumentControllerInstance,
    host: ARADocumentControllerHostInstance,
    sources: Vec<*mut Source>,
    modifications: Vec<*mut Modification>,
    regions: Vec<*mut Region>,
    renderers: Vec<*const Renderer>,
    notices: Vec<Notice>,
    /// Gains from an archive for modifications not made yet, by persistent ID.
    restored: Vec<(String, f32)>,
}

/// The live document controllers (for the test hooks), as addresses.
static DOCS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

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
        notices: Vec::new(),
        restored: Vec::new(),
    }));
    (*d).instance.documentControllerRef = d as ARADocumentControllerRef;
    DOCS.lock().unwrap().push(d as usize);
    ptr::addr_of!((*d).instance)
}

unsafe extern "C" fn destroy_document_controller(r: ARADocumentControllerRef) {
    DOCS.lock().unwrap().retain(|&a| a != r as usize);
    let d = Box::from_raw(r as *mut Doc);
    // Renderers may outlive their document controller (ARA allows either order).
    for &rd in &d.renderers {
        (*rd).doc.store(null_mut(), Ordering::SeqCst);
    }
    for &x in &d.regions {
        drop(Box::from_raw(x));
    }
    for &x in &d.modifications {
        drop(Box::from_raw(x));
    }
    for &x in &d.sources {
        drop(Box::from_raw(x));
    }
}

unsafe extern "C" fn get_factory(_r: ARADocumentControllerRef) -> *const ARAFactory {
    &FACTORY.0
}

unsafe extern "C" fn nothing(_r: ARADocumentControllerRef) {}

unsafe extern "C" fn notify_model_updates(r: ARADocumentControllerRef) {
    let d = doc(r);
    let Some(m) = d.host.modelUpdateControllerInterface.as_ref() else {
        d.notices.clear();
        return;
    };
    let m = ptr::read_unaligned(m);
    let host = d.host.modelUpdateControllerHostRef;
    for n in std::mem::take(&mut d.notices) {
        match n {
            Notice::Analysed(s) => {
                if let Some(f) = m.notifyAudioSourceAnalysisProgress {
                    f(host, s, kARAAnalysisProgressCompleted, 1.0);
                }
                if let Some(f) = m.notifyAudioSourceContentChanged {
                    f(host, s, null(), kARAContentUpdateEverythingChanged);
                }
            }
            Notice::Edited(x) => {
                if let Some(f) = m.notifyAudioModificationContentChanged {
                    f(host, x, null(), kARAContentUpdateEverythingChanged);
                }
            }
        }
    }
}

unsafe extern "C" fn restoring_v1(
    _r: ARADocumentControllerRef,
    _a: ARAArchiveReaderHostRef,
) -> ARABool {
    0
}

const MAGIC: &[u8] = b"RTARA1\n";

/// The archive: the magic line, then `id\tgain\n` per modification.
unsafe fn archive(d: &Doc) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    for &m in &d.modifications {
        let gain = f32::from_bits((*m).gain.load(Ordering::Relaxed));
        out.extend_from_slice(format!("{}\t{gain}\n", (*m).id).as_bytes());
    }
    out
}

unsafe fn write_archive(d: &Doc, writer: ARAArchiveWriterHostRef) -> ARABool {
    let bytes = archive(d);
    let a = ptr::read_unaligned(d.host.archivingControllerInterface);
    let Some(write) = a.writeBytesToArchive else {
        return 0;
    };
    write(
        d.host.archivingControllerHostRef,
        writer,
        0,
        bytes.len(),
        bytes.as_ptr(),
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
    filter: *const ARARestoreObjectsFilter,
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
    let Some(body) = bytes.strip_prefix(MAGIC) else {
        return 0;
    };
    // The host's filter maps the archive's IDs to the current ones.
    let mut map: Vec<(String, String)> = Vec::new();
    if !filter.is_null() {
        let f = ptr::read_unaligned(filter);
        for i in 0..f.audioModificationIDsCount {
            map.push((
                id_of(*f.audioModificationArchiveIDs.add(i)),
                id_of(*f.audioModificationCurrentIDs.add(i)),
            ));
        }
    }
    for line in String::from_utf8_lossy(body).lines() {
        let Some((id, gain)) = line.split_once('\t') else {
            continue;
        };
        let Ok(gain) = gain.parse::<f32>() else {
            continue;
        };
        let id = if map.is_empty() {
            id.to_string()
        } else if let Some((_, now)) = map.iter().find(|(was, _)| was == id) {
            now.clone()
        } else {
            continue;
        };
        match d.modifications.iter().find(|&&m| (*m).id == id) {
            Some(&m) => (*m).gain.store(gain.to_bits(), Ordering::Relaxed),
            None => d.restored.push((id, gain)),
        }
    }
    1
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
    let rate = p.sampleRate;
    assert_eq!(rate, RATE, "the standard setup's rate");
    let s = Box::into_raw(Box::new(Source {
        host,
        id: id_of(p.persistentID),
        samples: p.sampleCount.max(0) as usize,
        channels: p.channelCount.max(1) as usize,
        left: Vec::new(),
        right: Vec::new(),
        note: None,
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

/// Reads the whole source through the host's audio reader and analyses it.
unsafe extern "C" fn enable_samples_access(
    r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    on: ARABool,
) {
    let d = doc(r);
    let s = &mut *(s as *mut Source);
    if on == 0 || s.note.is_some() {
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
    // In pieces, as plug-ins read.
    let piece = 4096;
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
    if !ok {
        return;
    }
    s.right = chans.get(1).cloned().unwrap_or_else(|| chans[0].clone());
    s.left = std::mem::take(&mut chans[0]);
    let peak = s
        .left
        .iter()
        .chain(&s.right)
        .fold(0.0f32, |m, x| m.max(x.abs()));
    let crossings = s
        .left
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    let seconds = s.samples as f64 / RATE;
    let frequency = if seconds > 0.0 {
        crossings as f64 / 2.0 / seconds
    } else {
        0.0
    };
    let pitch = if frequency > 0.0 {
        (69.0 + 12.0 * (frequency / 440.0).log2()).round() as i32
    } else {
        kARAInvalidPitchNumber
    };
    s.note = Some(ARAContentNote {
        frequency: frequency as f32,
        pitchNumber: pitch,
        volume: peak,
        startPosition: 0.0,
        attackDuration: 0.0,
        noteDuration: seconds,
        signalDuration: seconds,
    });
    d.notices.push(Notice::Analysed(s.host));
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
    d.notices
        .retain(|n| !matches!(n, Notice::Analysed(h) if *h == (*s).host));
    drop(Box::from_raw(s));
}

unsafe fn new_modification(
    d: &mut Doc,
    source: *mut Source,
    host: ARAAudioModificationHostRef,
    p: *const ARAAudioModificationProperties,
    gain: f32,
) -> ARAAudioModificationRef {
    let p = ptr::read_unaligned(p);
    let id = id_of(p.persistentID);
    let gain = match d.restored.iter().position(|(i, _)| *i == id) {
        Some(k) => d.restored.remove(k).1,
        None => gain,
    };
    let m = Box::into_raw(Box::new(Modification {
        host,
        id,
        source,
        gain: AtomicU32::new(gain.to_bits()),
    }));
    d.modifications.push(m);
    m as ARAAudioModificationRef
}

unsafe extern "C" fn create_audio_modification(
    r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    host: ARAAudioModificationHostRef,
    p: *const ARAAudioModificationProperties,
) -> ARAAudioModificationRef {
    new_modification(doc(r), s as *mut Source, host, p, 1.0)
}

unsafe extern "C" fn clone_audio_modification(
    r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    host: ARAAudioModificationHostRef,
    p: *const ARAAudioModificationProperties,
) -> ARAAudioModificationRef {
    let m = &*(m as *mut Modification);
    let gain = f32::from_bits(m.gain.load(Ordering::Relaxed));
    new_modification(doc(r), m.source, host, p, gain)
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
    d.notices
        .retain(|n| !matches!(n, Notice::Edited(h) if *h == (*m).host));
    drop(Box::from_raw(m));
}

unsafe extern "C" fn create_playback_region(
    r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    host: ARAPlaybackRegionHostRef,
    p: *const ARAPlaybackRegionProperties,
) -> ARAPlaybackRegionRef {
    let _ = host;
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

unsafe fn source_note(s: ARAAudioSourceRef) -> Option<ARAContentNote> {
    (*(s as *mut Source)).note
}

unsafe extern "C" fn source_content_available(
    _r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    t: ARAContentType,
) -> ARABool {
    (t == kARAContentTypeNotes && source_note(s).is_some()) as ARABool
}

unsafe extern "C" fn source_analysis_incomplete(
    _r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    t: ARAContentType,
) -> ARABool {
    (t == kARAContentTypeNotes && source_note(s).is_none()) as ARABool
}

unsafe extern "C" fn request_analysis(
    r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    _n: ARASize,
    _t: *const ARAContentType,
) {
    // Analysis happens as the samples are read; asked again, it reads them now.
    enable_samples_access(r, s, 1);
}

unsafe extern "C" fn source_grade(
    _r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    t: ARAContentType,
) -> ARAContentGrade {
    if t == kARAContentTypeNotes && source_note(s).is_some() {
        kARAContentGradeDetected
    } else {
        kARAContentGradeInitial
    }
}

/// A content reader: the events it holds.
struct Reader(Vec<ARAContentNote>);

unsafe extern "C" fn source_reader(
    _r: ARADocumentControllerRef,
    s: ARAAudioSourceRef,
    t: ARAContentType,
    _range: *const ARAContentTimeRange,
) -> ARAContentReaderRef {
    let notes = if t == kARAContentTypeNotes {
        source_note(s).into_iter().collect()
    } else {
        Vec::new()
    };
    Box::into_raw(Box::new(Reader(notes))) as ARAContentReaderRef
}

unsafe extern "C" fn modification_content_available(
    _r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    t: ARAContentType,
) -> ARABool {
    source_content_available(
        _r,
        (*(m as *mut Modification)).source as ARAAudioSourceRef,
        t,
    )
}

unsafe extern "C" fn modification_grade(
    r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    t: ARAContentType,
) -> ARAContentGrade {
    source_grade(
        r,
        (*(m as *mut Modification)).source as ARAAudioSourceRef,
        t,
    )
}

unsafe extern "C" fn modification_reader(
    r: ARADocumentControllerRef,
    m: ARAAudioModificationRef,
    t: ARAContentType,
    range: *const ARAContentTimeRange,
) -> ARAContentReaderRef {
    source_reader(
        r,
        (*(m as *mut Modification)).source as ARAAudioSourceRef,
        t,
        range,
    )
}

unsafe extern "C" fn region_content_available(
    r: ARADocumentControllerRef,
    x: ARAPlaybackRegionRef,
    t: ARAContentType,
) -> ARABool {
    modification_content_available(
        r,
        (*(x as *mut Region)).modification as ARAAudioModificationRef,
        t,
    )
}

unsafe extern "C" fn region_grade(
    r: ARADocumentControllerRef,
    x: ARAPlaybackRegionRef,
    t: ARAContentType,
) -> ARAContentGrade {
    modification_grade(
        r,
        (*(x as *mut Region)).modification as ARAAudioModificationRef,
        t,
    )
}

unsafe extern "C" fn region_reader(
    r: ARADocumentControllerRef,
    x: ARAPlaybackRegionRef,
    t: ARAContentType,
    range: *const ARAContentTimeRange,
) -> ARAContentReaderRef {
    modification_reader(
        r,
        (*(x as *mut Region)).modification as ARAAudioModificationRef,
        t,
        range,
    )
}

unsafe extern "C" fn reader_count(
    _r: ARADocumentControllerRef,
    c: ARAContentReaderRef,
) -> ARAInt32 {
    (*(c as *mut Reader)).0.len() as ARAInt32
}

unsafe extern "C" fn reader_event(
    _r: ARADocumentControllerRef,
    c: ARAContentReaderRef,
    i: ARAInt32,
) -> *const c_void {
    let events = &(*(c as *mut Reader)).0;
    match events.get(i as usize) {
        Some(n) => n as *const ARAContentNote as *const c_void,
        None => null(),
    }
}

unsafe extern "C" fn destroy_reader(_r: ARADocumentControllerRef, c: ARAContentReaderRef) {
    drop(Box::from_raw(c as *mut Reader));
}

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
    m: ARAAudioModificationRef,
) -> ARABool {
    (f32::from_bits((*(m as *mut Modification)).gain.load(Ordering::Relaxed)) == 1.0) as ARABool
}

static DC_INTERFACE: Shared<ARADocumentControllerInterface> =
    Shared(ARADocumentControllerInterface {
        structSize: std::mem::size_of::<ARADocumentControllerInterface>(),
        destroyDocumentController: Some(destroy_document_controller),
        getFactory: Some(get_factory),
        beginEditing: Some(nothing),
        endEditing: Some(nothing),
        notifyModelUpdates: Some(notify_model_updates),
        beginRestoringDocumentFromArchive: Some(restoring_v1),
        endRestoringDocumentFromArchive: Some(restoring_v1),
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
        isAudioSourceContentAvailable: Some(source_content_available),
        isAudioSourceContentAnalysisIncomplete: Some(source_analysis_incomplete),
        requestAudioSourceContentAnalysis: Some(request_analysis),
        getAudioSourceContentGrade: Some(source_grade),
        createAudioSourceContentReader: Some(source_reader),
        isAudioModificationContentAvailable: Some(modification_content_available),
        getAudioModificationContentGrade: Some(modification_grade),
        createAudioModificationContentReader: Some(modification_reader),
        isPlaybackRegionContentAvailable: Some(region_content_available),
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

/// The test's stand-in for an edit in the plug-in's window: sets the gain of the modification
/// with persistent ID `id` (in every live document controller) and tells the host at its next
/// `notifyModelUpdates`. Returns how many it found. Call it on the document controller's
/// thread, as the plug-in's window would.
#[no_mangle]
pub unsafe extern "C" fn ripple_testara_set_gain(id: *const c_char, gain: f32) -> u32 {
    let id = id_of(id);
    let docs = DOCS.lock().unwrap().clone();
    let mut found = 0;
    for a in docs {
        let d = &mut *(a as *mut Doc);
        for &m in &d.modifications {
            if (*m).id == id {
                (*m).gain.store(gain.to_bits(), Ordering::Relaxed);
                d.notices.push(Notice::Edited((*m).host));
                found += 1;
            }
        }
    }
    found
}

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

struct AraEffect {
    renderer: Cell<Option<Box<Renderer>>>,
    active: Cell<bool>,
}

impl Class for AraEffect {
    type Interfaces = (
        IComponent,
        IAudioProcessor,
        IPlugInEntryPoint,
        IPlugInEntryPoint2,
    );
}

impl AraEffect {
    const CID: TUID = uid(0x5A1C0E11, 0x7E574A2B, 0x9C3D8E21, 0x4F6A0B37);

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
            return null(); // only once, and before it is switched on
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
        r.extension.set(ARAPlugInExtensionInstance {
            structSize: std::mem::size_of::<ARAPlugInExtensionInstance>(),
            plugInExtensionRef: rp as ARAPlugInExtensionRef,
            plugInExtensionInterface: &EXTENSION.0,
            playbackRendererRef: if has(kARAPlaybackRendererRole) {
                rp as ARAPlaybackRendererRef
            } else {
                null_mut()
            },
            playbackRendererInterface: if has(kARAPlaybackRendererRole) {
                &PLAYBACK.0
            } else {
                null()
            },
            editorRendererRef: if has(kARAEditorRendererRole) {
                rp as ARAEditorRendererRef
            } else {
                null_mut()
            },
            editorRendererInterface: if has(kARAEditorRendererRole) {
                &EDITOR.0
            } else {
                null()
            },
            editorViewRef: if has(kARAEditorViewRole) {
                rp as ARAEditorViewRef
            } else {
                null_mut()
            },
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

impl IPlugInEntryPointTrait for AraEffect {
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

impl IPlugInEntryPoint2Trait for AraEffect {
    unsafe fn bindToDocumentControllerWithRoles(
        &self,
        dc: ARADocumentControllerRef,
        _known: ARAPlugInInstanceRoleFlags,
        assigned: ARAPlugInInstanceRoleFlags,
    ) -> *const ARAPlugInExtensionInstance {
        self.bind(dc, assigned)
    }
}

impl IPluginBaseTrait for AraEffect {
    unsafe fn initialize(&self, _context: *mut FUnknown) -> tresult {
        kResultOk
    }
    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IComponentTrait for AraEffect {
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
        if media as MediaTypes != MediaTypes_::kAudio || index != 0 {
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
    unsafe fn setState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
    unsafe fn getState(&self, _state: *mut IBStream) -> tresult {
        kResultOk
    }
}

impl IAudioProcessorTrait for AraEffect {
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
        if index != 0 {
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
    unsafe fn setupProcessing(&self, _setup: *mut ProcessSetup) -> tresult {
        kResultOk
    }
    unsafe fn setProcessing(&self, _state: TBool) -> tresult {
        kResultOk
    }
    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        let data = &*data;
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
        let Some(r) = self
            .renderer()
            .filter(|r| r.roles & kARAPlaybackRendererRole != 0)
        else {
            // Not in ARA mode: a plain effect that passes its input through.
            if data.numInputs >= 1 && (*data.inputs).numChannels >= 2 {
                let inp = &*data.inputs;
                out_l.copy_from_slice(std::slice::from_raw_parts(
                    *inp.__field0.channelBuffers32,
                    n,
                ));
                out_r.copy_from_slice(std::slice::from_raw_parts(
                    *inp.__field0.channelBuffers32.add(1),
                    n,
                ));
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
        for &x in regions.iter() {
            let x = &*x;
            let m = &*x.modification;
            let s = &*m.source;
            if s.left.is_empty() {
                continue; // not read yet
            }
            let gain = f32::from_bits(m.gain.load(Ordering::Relaxed));
            let t = x.props;
            let from = (t.play_start * RATE).round() as i64;
            let to = ((t.play_start + t.play_len) * RATE).round() as i64;
            let rate = if t.play_len > 0.0 {
                t.mod_len / t.play_len
            } else {
                1.0
            };
            for i in 0..n {
                let at = start + i as i64;
                if at < from || at >= to {
                    continue;
                }
                let k = (t.mod_start * RATE + (at - from) as f64 * rate) as usize;
                if k < s.left.len() {
                    out_l[i] += s.left[k] * gain;
                    out_r[i] += s.right[k] * gain;
                }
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

const MAIN_CID: TUID = uid(0x5A1C0E12, 0x7E574A2B, 0x9C3D8E21, 0x4F6A0B38);

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        let info = &mut *info;
        copy_cstring("Ripple", &mut info.vendor);
        copy_cstring("https://example.com", &mut info.url);
        copy_cstring("someone@example.com", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> i32 {
        2
    }

    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let info = &mut *info;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(NAME, &mut info.name);
        match index {
            0 => {
                info.cid = AraEffect::CID;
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
        let instance = match *(cid as *const TUID) {
            AraEffect::CID => ComWrapper::new(AraEffect {
                renderer: Cell::new(None),
                active: Cell::new(false),
            })
            .to_com_ptr::<FUnknown>(),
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

#[no_mangle]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory)
        .to_com_ptr::<IPluginFactory>()
        .unwrap()
        .into_raw()
}
