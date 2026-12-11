//! The COM objects a host hands to plug-ins: its application context, a byte stream for state,
//! the note list and parameter changes for each block, and the handler that hears a plug-in's
//! own editor change a parameter. The block objects are sized up front and never allocate.

use std::cell::{Cell, RefCell, UnsafeCell};
use std::ffi::c_void;
use vst3::{Class, ComRef, Steinberg::Vst::*, Steinberg::*};

pub(crate) fn copy_wstring(src: &str, dst: &mut [TChar]) {
    let mut len = 0;
    for (s, d) in src.encode_utf16().zip(dst.iter_mut()) {
        *d = s as TChar;
        len += 1;
    }
    if let Some(end) = dst.get_mut(len.min(dst.len().saturating_sub(1))) {
        *end = 0;
    }
}

pub(crate) fn read_cstring(src: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = src
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

pub(crate) fn read_wstring(src: &[TChar]) -> String {
    let units: Vec<u16> = src
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u16)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The host's own context: its name. It makes no objects for plug-ins.
pub(crate) struct HostApp;

impl Class for HostApp {
    type Interfaces = (IHostApplication,);
}

impl IHostApplicationTrait for HostApp {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        copy_wstring("Ripple", &mut *name);
        kResultOk
    }

    unsafe fn createInstance(
        &self,
        _cid: *mut TUID,
        _iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        *obj = std::ptr::null_mut();
        kNotImplemented
    }
}

/// A plug-in's state as bytes, read and written through IBStream.
pub(crate) struct Stream {
    pub data: RefCell<Vec<u8>>,
    pub pos: Cell<usize>,
}

impl Stream {
    pub fn new(data: Vec<u8>) -> Self {
        Self {
            data: RefCell::new(data),
            pos: Cell::new(0),
        }
    }
}

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buffer: *mut c_void, num_bytes: int32, read: *mut int32) -> tresult {
        let data = self.data.borrow();
        let pos = self.pos.get().min(data.len());
        let n = (num_bytes.max(0) as usize).min(data.len() - pos);
        std::ptr::copy_nonoverlapping(data[pos..].as_ptr(), buffer as *mut u8, n);
        self.pos.set(pos + n);
        if !read.is_null() {
            *read = n as int32;
        }
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, num_bytes: int32, written: *mut int32) -> tresult {
        let n = num_bytes.max(0) as usize;
        let mut data = self.data.borrow_mut();
        let pos = self.pos.get();
        if data.len() < pos + n {
            data.resize(pos + n, 0);
        }
        std::ptr::copy_nonoverlapping(buffer as *const u8, data[pos..].as_mut_ptr(), n);
        self.pos.set(pos + n);
        if !written.is_null() {
            *written = n as int32;
        }
        kResultOk
    }

    unsafe fn seek(&self, pos: int64, mode: int32, result: *mut int64) -> tresult {
        let len = self.data.borrow().len() as i64;
        let base = match mode as u32 {
            m if m == IBStream_::IStreamSeekMode_::kIBSeekSet as u32 => 0,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekCur as u32 => self.pos.get() as i64,
            m if m == IBStream_::IStreamSeekMode_::kIBSeekEnd as u32 => len,
            _ => return kInvalidArgument,
        };
        let to = (base + pos).max(0);
        self.pos.set(to as usize);
        if !result.is_null() {
            *result = to;
        }
        kResultOk
    }

    unsafe fn tell(&self, pos: *mut int64) -> tresult {
        if !pos.is_null() {
            *pos = self.pos.get() as int64;
        }
        kResultOk
    }
}

/// The most notes one block hands a plug-in.
pub(crate) const EVENTS: usize = 512;

/// A block's notes. Filled by the audio thread before `process`, read by the plug-in during it.
pub(crate) struct Events {
    list: UnsafeCell<[Event; EVENTS]>,
    count: Cell<usize>,
}

// SAFETY: only the audio thread touches it, one block at a time.
unsafe impl Send for Events {}
unsafe impl Sync for Events {}

impl Events {
    pub fn new() -> Self {
        // SAFETY: Event is plain data; all zero is a valid (empty) value.
        Self {
            list: UnsafeCell::new(unsafe { std::mem::zeroed() }),
            count: Cell::new(0),
        }
    }

    pub fn clear(&self) {
        self.count.set(0);
    }

    pub fn push(&self, e: Event) -> bool {
        let n = self.count.get();
        if n >= EVENTS {
            return false;
        }
        // SAFETY: n is in range and no reference into the list is held.
        unsafe { (*self.list.get())[n] = e };
        self.count.set(n + 1);
        true
    }
}

impl Class for Events {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for Events {
    unsafe fn getEventCount(&self) -> int32 {
        self.count.get() as int32
    }

    unsafe fn getEvent(&self, index: int32, e: *mut Event) -> tresult {
        if index < 0 || index as usize >= self.count.get() || e.is_null() {
            return kInvalidArgument;
        }
        *e = (*self.list.get())[index as usize];
        kResultOk
    }

    unsafe fn addEvent(&self, e: *mut Event) -> tresult {
        if e.is_null() || !self.push(*e) {
            return kResultFalse;
        }
        kResultOk
    }
}

/// The most parameters that change in one block.
pub(crate) const PARAMS: usize = 64;
/// The most points one parameter has in one block (automation gives two: its ends).
pub(crate) const POINTS: usize = 8;

/// A parameter point: (frame offset, normalised value).
pub(crate) type Point = (i32, ParamValue);

/// Adds `p` to the first `n` of `points` (sorted by offset; one per offset, the later value
/// winning) and returns the new count. When full, the last point gives way.
pub(crate) fn add_point(points: &mut [Point], n: usize, p: Point) -> usize {
    let n = n.min(points.len());
    let at = points[..n].partition_point(|q| q.0 < p.0);
    if at < n && points[at].0 == p.0 {
        points[at].1 = p.1;
        return n;
    }
    if points.is_empty() {
        return 0;
    }
    let n2 = (n + 1).min(points.len());
    let at = at.min(n2 - 1);
    points.copy_within(at..n2 - 1, at + 1);
    points[at] = p;
    n2
}

/// The points of a block (`points`, sorted, offsets from the block's start) that fall in the
/// piece of `len` frames starting at `from`, moved to the piece's start, into `out`; returns
/// how many. A plug-in ramps between points and holds after the last, so when the line goes
/// on past the piece it also gets the line's value at the piece's last frame.
pub(crate) fn window(points: &[Point], from: i32, len: i32, out: &mut [Point]) -> usize {
    let to = from + len;
    let mut n = 0;
    for p in points.iter().filter(|p| p.0 >= from && p.0 < to) {
        if n < out.len() {
            out[n] = (p.0 - from, p.1);
            n += 1;
        }
    }
    let next = points.iter().find(|p| p.0 >= to);
    let prev = points.iter().rev().find(|p| p.0 < to);
    if let (Some(&(b, vb)), Some(&(a, va))) = (next, prev) {
        let end = len - 1;
        if a - from != end && n < out.len() {
            let t = (to - 1 - a) as f64 / (b - a) as f64;
            out[n] = (end, va + (vb - va) * t);
            n += 1;
        }
    }
    n
}

/// One parameter's points for a block (offsets from the block's start), and those of the
/// piece of it the plug-in is processing now, which is what the plug-in reads.
pub(crate) struct Queue {
    id: Cell<ParamID>,
    points: Cell<[Point; POINTS]>,
    count: Cell<usize>,
    view: Cell<[Point; POINTS + 1]>,
    view_count: Cell<usize>,
}

impl Queue {
    fn new() -> Self {
        Self {
            id: Cell::new(0),
            points: Cell::new([(0, 0.0); POINTS]),
            count: Cell::new(0),
            view: Cell::new([(0, 0.0); POINTS + 1]),
            view_count: Cell::new(0),
        }
    }

    fn add(&self, offset: i32, value: ParamValue) {
        let mut pts = self.points.get();
        let n = add_point(&mut pts, self.count.get(), (offset.max(0), value));
        self.points.set(pts);
        self.count.set(n);
    }

    fn window(&self, from: i32, len: i32) -> usize {
        let pts = self.points.get();
        let mut view = [(0, 0.0); POINTS + 1];
        let n = window(&pts[..self.count.get()], from, len, &mut view);
        self.view.set(view);
        self.view_count.set(n);
        n
    }
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }

    unsafe fn getPointCount(&self) -> int32 {
        self.view_count.get() as int32
    }

    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        if index < 0
            || index as usize >= self.view_count.get()
            || offset.is_null()
            || value.is_null()
        {
            return kInvalidArgument;
        }
        let (o, v) = self.view.get()[index as usize];
        *offset = o;
        *value = v;
        kResultOk
    }

    unsafe fn addPoint(&self, offset: int32, value: ParamValue, index: *mut int32) -> tresult {
        // For output changes (outputParameterChanges): kept to the piece.
        let mut view = self.view.get();
        let n = add_point(&mut view, self.view_count.get(), (offset.max(0), value));
        self.view.set(view);
        self.view_count.set(n);
        if !index.is_null() {
            *index = view[..n]
                .iter()
                .position(|p| p.0 == offset.max(0))
                .unwrap_or(0) as int32;
        }
        kResultOk
    }
}

/// A block's parameter changes: up to [`POINTS`] points each, at their frames. A block the
/// plug-in processes in pieces shows each piece its own points ([`Changes::window`]).
pub(crate) struct Changes {
    queues: Vec<vst3::ComWrapper<Queue>>,
    /// Queues in use this block.
    count: Cell<usize>,
    /// The queues with points in the current piece, in order: what the plug-in reads.
    shown: Cell<[u8; PARAMS]>,
    shown_count: Cell<usize>,
}

// SAFETY: only the audio thread touches it, one block at a time.
unsafe impl Send for Changes {}
unsafe impl Sync for Changes {}

impl Changes {
    pub fn new() -> Self {
        let queues = (0..PARAMS)
            .map(|_| vst3::ComWrapper::new(Queue::new()))
            .collect();
        Self {
            queues,
            count: Cell::new(0),
            shown: Cell::new([0; PARAMS]),
            shown_count: Cell::new(0),
        }
    }

    /// Forgets the block's changes.
    pub fn clear(&self) {
        self.count.set(0);
        self.shown_count.set(0);
    }

    /// Whether the current piece has no changes.
    pub fn is_empty(&self) -> bool {
        self.shown_count.get() == 0
    }

    fn queue(&self, id: ParamID) -> Option<&Queue> {
        let n = self.count.get();
        if let Some(q) = self.queues[..n].iter().find(|q| q.id.get() == id) {
            return Some(q);
        }
        let q = self.queues.get(n)?;
        q.id.set(id);
        q.count.set(0);
        q.view_count.set(0);
        self.count.set(n + 1);
        Some(q)
    }

    /// Sets a parameter at the block's start; a later value for the same one wins.
    pub fn set(&self, id: ParamID, value: ParamValue) -> bool {
        self.set_at(id, 0, value)
    }

    /// Sets a parameter at frame `offset` of the block; a later value at the same frame wins.
    pub fn set_at(&self, id: ParamID, offset: i32, value: ParamValue) -> bool {
        match self.queue(id) {
            Some(q) => {
                q.add(offset, value);
                true
            }
            None => false,
        }
    }

    /// Each parameter the plug-in wrote (outputParameterChanges) and the last value it gave
    /// it, in the order it first wrote them. Allocation-free: for the audio thread.
    pub fn each_last(&self, mut f: impl FnMut(ParamID, ParamValue)) {
        for q in &self.queues[..self.count.get()] {
            let n = q.view_count.get();
            if n > 0 {
                f(q.id.get(), q.view.get()[n - 1].1);
            }
        }
    }

    /// Shows the plug-in the points that fall in the piece of the block from frame `from`,
    /// `len` frames long (the whole block when it is processed in one go).
    pub fn window(&self, from: usize, len: usize) {
        let mut shown = [0u8; PARAMS];
        let mut n = 0;
        for (i, q) in self.queues[..self.count.get()].iter().enumerate() {
            if q.window(from as i32, len as i32) > 0 {
                shown[n] = i as u8;
                n += 1;
            }
        }
        self.shown.set(shown);
        self.shown_count.set(n);
    }
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 {
        self.shown_count.get() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        if index < 0 || index as usize >= self.shown_count.get() {
            return std::ptr::null_mut();
        }
        let q = self.shown.get()[index as usize] as usize;
        match self.queues.get(q) {
            Some(q) => q
                .as_com_ref::<IParamValueQueue>()
                .map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            None => std::ptr::null_mut(),
        }
    }

    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut int32,
    ) -> *mut IParamValueQueue {
        // For output changes (outputParameterChanges): the plug-in writes into a queue of ours.
        if id.is_null() || self.queue(*id).is_none() {
            return std::ptr::null_mut();
        }
        let i = self.queues[..self.count.get()]
            .iter()
            .position(|q| q.id.get() == *id)
            .unwrap_or(0);
        if !index.is_null() {
            *index = i as int32;
        }
        self.queues[i]
            .as_com_ref::<IParamValueQueue>()
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }
}

/// What the plug-in's own editor did to a parameter, as the host heard it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Gesture {
    /// It took hold of the parameter (beginEdit).
    Begin,
    /// It moved it (performEdit), or the audio half changed it (outputParameterChanges).
    Move,
    /// It let go (endEdit).
    End,
}

/// One parameter change the plug-in made itself, for the page: an editor's gesture or a move
/// from its audio half.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Edit {
    pub id: ParamID,
    /// The normalised value (for a Begin or End, the value it had when last moved, or NaN).
    pub value: ParamValue,
    pub gesture: Gesture,
}

/// The most editor gestures kept between two reads of [`Handler::take`]; older ones give way.
const GESTURES: usize = 4096;

/// Hears the plug-in's own editor change a parameter and passes it to the audio side.
pub(crate) struct Handler {
    pub edits: std::sync::Mutex<rtrb::Producer<(ParamID, ParamValue)>>,
    /// The plug-in said its latency changed (restartComponent with kLatencyChanged); the host
    /// reads it again on the UI thread.
    pub latency_changed: std::sync::atomic::AtomicBool,
    /// The editor's gestures since the page last asked (UI thread only: VST3 calls these
    /// from the thread the editor runs on).
    pub gestures: std::sync::Mutex<Vec<Edit>>,
}

impl Handler {
    /// Passes a value to the audio half (from the next block), without telling the page.
    pub fn to_audio(&self, id: ParamID, value: ParamValue) {
        if let Ok(mut q) = self.edits.lock() {
            let _ = q.push((id, value));
        }
    }

    fn gesture(&self, id: ParamID, value: ParamValue, gesture: Gesture) {
        if let Ok(mut g) = self.gestures.lock() {
            if g.len() >= GESTURES {
                g.remove(0);
            }
            g.push(Edit { id, value, gesture });
        }
    }

    /// The gestures since the last call, oldest first.
    pub fn take(&self) -> Vec<Edit> {
        self.gestures
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, id: ParamID) -> tresult {
        self.gesture(id, f64::NAN, Gesture::Begin);
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        self.to_audio(id, value);
        self.gesture(id, value, Gesture::Move);
        kResultOk
    }

    unsafe fn endEdit(&self, id: ParamID) -> tresult {
        self.gesture(id, f64::NAN, Gesture::End);
        kResultOk
    }

    unsafe fn restartComponent(&self, flags: int32) -> tresult {
        if flags & RestartFlags_::kLatencyChanged as int32 != 0 {
            self.latency_changed
                .store(true, std::sync::atomic::Ordering::Release);
        }
        kResultOk
    }
}

/// Reads a COM object's IID-typed pointer without taking a reference.
#[allow(dead_code)]
pub(crate) unsafe fn com_ref<'a, I: vst3::Interface>(p: *mut I) -> Option<ComRef<'a, I>> {
    ComRef::from_raw(p)
}

/// Hears a plug-in's window ask for a new size.
pub(crate) struct Frame {
    pub on_resize: Box<dyn Fn(i32, i32)>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame,);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        if size.is_null() {
            return kInvalidArgument;
        }
        let r = *size;
        (self.on_resize)(r.right - r.left, r.bottom - r.top);
        if let Some(v) = ComRef::from_raw(view) {
            v.onSize(size);
        }
        kResultOk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_stay_sorted_one_per_frame() {
        let mut p = [(0, 0.0); 3];
        let mut n = 0;
        n = add_point(&mut p, n, (63, 1.0));
        n = add_point(&mut p, n, (0, 0.5));
        n = add_point(&mut p, n, (0, 0.25)); // the later value wins
        assert_eq!(&p[..n], &[(0, 0.25), (63, 1.0)]);
        n = add_point(&mut p, n, (10, 0.1));
        assert_eq!(&p[..n], &[(0, 0.25), (10, 0.1), (63, 1.0)]);
        // Full: the last point gives way.
        n = add_point(&mut p, n, (5, 0.3));
        assert_eq!(&p[..n], &[(0, 0.25), (5, 0.3), (10, 0.1)]);
        n = add_point(&mut p, n, (99, 0.3));
        assert_eq!(&p[..n], &[(0, 0.25), (5, 0.3), (99, 0.3)]);
    }

    #[test]
    fn a_piece_sees_its_points_and_where_the_line_is_at_its_end() {
        // A ramp across a 512-frame block, processed in pieces of 128.
        let pts = [(0, 0.0), (511, 1.0)];
        let mut out = [(0, 0.0); POINTS + 1];
        let n = window(&pts, 0, 128, &mut out);
        assert_eq!(n, 2);
        assert_eq!(out[0], (0, 0.0));
        assert_eq!(out[1].0, 127);
        assert!((out[1].1 - 127.0 / 511.0).abs() < 1e-12);
        let n = window(&pts, 128, 128, &mut out);
        assert_eq!(n, 1);
        assert_eq!(out[0].0, 127);
        assert!((out[0].1 - 255.0 / 511.0).abs() < 1e-12);
        let n = window(&pts, 384, 128, &mut out);
        assert_eq!(&out[..n], &[(127, 1.0)]);
        // The whole block at once: the points as they are.
        let n = window(&pts, 0, 512, &mut out);
        assert_eq!(&out[..n], &pts);
        // Nothing before a later point: nothing to say yet.
        let n = window(&[(300, 0.5)], 0, 128, &mut out);
        assert_eq!(n, 0);
    }
}
