//! A block of memory two processes share, by name: a file in `/dev/shm` mapped on Unix, a
//! named file mapping on Windows. Hand-declared system calls (no extra crates).

use std::io;

pub struct Mapping {
    ptr: *mut u8,
    len: usize,
    #[cfg(unix)]
    path: Option<std::path::PathBuf>,
    #[cfg(windows)]
    handle: isize,
}

// SAFETY: a plain block of memory; what's in it is the users' business (see the sandbox).
unsafe impl Send for Mapping {}
unsafe impl Sync for Mapping {}

impl Mapping {
    pub fn ptr(&self) -> *mut u8 {
        self.ptr
    }
}

#[cfg(unix)]
mod sys {
    use std::ffi::c_void;
    pub const PROT_RW: i32 = 1 | 2;
    pub const MAP_SHARED: i32 = 1;
    extern "C" {
        pub fn mmap(
            addr: *mut c_void,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            off: i64,
        ) -> *mut c_void;
        pub fn munmap(addr: *mut c_void, len: usize) -> i32;
    }
}

#[cfg(unix)]
fn dir() -> std::path::PathBuf {
    let shm = std::path::Path::new("/dev/shm");
    if shm.is_dir() {
        shm.to_path_buf()
    } else {
        std::env::temp_dir()
    }
}

#[cfg(unix)]
impl Mapping {
    fn map(file: &std::fs::File, len: usize) -> io::Result<*mut u8> {
        use std::os::fd::AsRawFd;
        // SAFETY: a fresh shared mapping of a file at least `len` long.
        let p = unsafe {
            sys::mmap(
                std::ptr::null_mut(),
                len,
                sys::PROT_RW,
                sys::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        if p as isize == -1 || p.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(p as *mut u8)
    }

    /// Makes a new block of `len` bytes (zeroed) called `name`.
    pub fn create(name: &str, len: usize) -> io::Result<Mapping> {
        use std::os::unix::fs::OpenOptionsExt;
        let path = dir().join(name);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        file.set_len(len as u64)?;
        let ptr = Self::map(&file, len).inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;
        Ok(Mapping {
            ptr,
            len,
            path: Some(path),
        })
    }

    /// Opens the block another process made.
    pub fn open(name: &str, len: usize) -> io::Result<Mapping> {
        let path = dir().join(name);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)?;
        if file.metadata()?.len() < len as u64 {
            return Err(io::Error::other("too small"));
        }
        Ok(Mapping {
            ptr: Self::map(&file, len)?,
            len,
            path: None,
        })
    }
}

#[cfg(unix)]
impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: mapped in `map` with this length.
        unsafe { sys::munmap(self.ptr as *mut _, self.len) };
        if let Some(p) = &self.path {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    pub const PAGE_READWRITE: u32 = 4;
    pub const FILE_MAP_ALL_ACCESS: u32 = 0xF001F;
    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateFileMappingW(
            file: isize,
            attrs: *const c_void,
            protect: u32,
            high: u32,
            low: u32,
            name: *const u16,
        ) -> isize;
        pub fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> isize;
        pub fn MapViewOfFile(h: isize, access: u32, high: u32, low: u32, len: usize)
            -> *mut c_void;
        pub fn UnmapViewOfFile(p: *const c_void) -> i32;
        pub fn CloseHandle(h: isize) -> i32;
    }
}

#[cfg(windows)]
pub(super) fn wide(name: &str) -> Vec<u16> {
    format!("Local\\{name}").encode_utf16().chain([0]).collect()
}

#[cfg(windows)]
impl Mapping {
    fn view(handle: isize, len: usize) -> io::Result<Mapping> {
        // SAFETY: a valid mapping handle.
        let p = unsafe { sys::MapViewOfFile(handle, sys::FILE_MAP_ALL_ACCESS, 0, 0, len) };
        if p.is_null() {
            let e = io::Error::last_os_error();
            unsafe { sys::CloseHandle(handle) };
            return Err(e);
        }
        Ok(Mapping {
            ptr: p as *mut u8,
            len,
            handle,
        })
    }

    pub fn create(name: &str, len: usize) -> io::Result<Mapping> {
        let w = wide(&format!("{name}-mem"));
        // SAFETY: a page-file backed mapping (zeroed) of `len` bytes.
        let h = unsafe {
            sys::CreateFileMappingW(
                -1,
                std::ptr::null(),
                sys::PAGE_READWRITE,
                (len as u64 >> 32) as u32,
                len as u32,
                w.as_ptr(),
            )
        };
        if h == 0 {
            return Err(io::Error::last_os_error());
        }
        Self::view(h, len)
    }

    pub fn open(name: &str, len: usize) -> io::Result<Mapping> {
        let w = wide(&format!("{name}-mem"));
        // SAFETY: a name, null-terminated.
        let h = unsafe { sys::OpenFileMappingW(sys::FILE_MAP_ALL_ACCESS, 0, w.as_ptr()) };
        if h == 0 {
            return Err(io::Error::last_os_error());
        }
        Self::view(h, len)
    }
}

#[cfg(windows)]
impl Drop for Mapping {
    fn drop(&mut self) {
        let _ = self.len;
        // SAFETY: mapped and opened in `view`.
        unsafe {
            sys::UnmapViewOfFile(self.ptr as *const _);
            sys::CloseHandle(self.handle);
        }
    }
}
