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

/// One parameter's new value for a block, at its start.
pub(crate) struct Queue {
    id: Cell<ParamID>,
    value: Cell<ParamValue>,
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }

    unsafe fn getPointCount(&self) -> int32 {
        1
    }

    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        *offset = 0;
        *value = self.value.get();
        kResultOk
    }

    unsafe fn addPoint(&self, _offset: int32, value: ParamValue, index: *mut int32) -> tresult {
        self.value.set(value);
        if !index.is_null() {
            *index = 0;
        }
        kResultOk
    }
}

/// A block's parameter changes, one point each.
pub(crate) struct Changes {
    queues: Vec<vst3::ComWrapper<Queue>>,
    count: Cell<usize>,
}

// SAFETY: only the audio thread touches it, one block at a time.
unsafe impl Send for Changes {}
unsafe impl Sync for Changes {}

impl Changes {
    pub fn new() -> Self {
        let queues = (0..PARAMS)
            .map(|_| {
                vst3::ComWrapper::new(Queue {
                    id: Cell::new(0),
                    value: Cell::new(0.0),
                })
            })
            .collect();
        Self {
            queues,
            count: Cell::new(0),
        }
    }

    pub fn clear(&self) {
        self.count.set(0);
    }

    pub fn is_empty(&self) -> bool {
        self.count.get() == 0
    }

    /// Sets a parameter for this block; a later value for the same one wins.
    pub fn set(&self, id: ParamID, value: ParamValue) -> bool {
        let n = self.count.get();
        if let Some(q) = self.queues[..n].iter().find(|q| q.id.get() == id) {
            q.value.set(value);
            return true;
        }
        if n >= PARAMS {
            return false;
        }
        self.queues[n].id.set(id);
        self.queues[n].value.set(value);
        self.count.set(n + 1);
        true
    }
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 {
        self.count.get() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        match self.queues.get(index as usize) {
            Some(q) if (index as usize) < self.count.get() => q
                .as_com_ref::<IParamValueQueue>()
                .map_or(std::ptr::null_mut(), |r| r.as_ptr()),
            _ => std::ptr::null_mut(),
        }
    }

    unsafe fn addParameterData(
        &self,
        id: *const ParamID,
        index: *mut int32,
    ) -> *mut IParamValueQueue {
        let n = self.count.get();
        if id.is_null() || !self.set(*id, 0.0) {
            return std::ptr::null_mut();
        }
        let i = self.queues[..self.count.get()]
            .iter()
            .position(|q| q.id.get() == *id)
            .unwrap_or(n);
        if !index.is_null() {
            *index = i as int32;
        }
        self.getParameterData(i as int32)
    }
}

/// Hears the plug-in's own editor change a parameter and passes it to the audio side.
pub(crate) struct Handler {
    pub edits: std::sync::Mutex<rtrb::Producer<(ParamID, ParamValue)>>,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler,);
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn performEdit(&self, id: ParamID, value: ParamValue) -> tresult {
        if let Ok(mut q) = self.edits.lock() {
            let _ = q.push((id, value));
        }
        kResultOk
    }

    unsafe fn endEdit(&self, _id: ParamID) -> tresult {
        kResultOk
    }

    unsafe fn restartComponent(&self, _flags: int32) -> tresult {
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
