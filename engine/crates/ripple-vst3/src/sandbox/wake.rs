//! Waking the sandbox's child when a block comes and it sleeps: a futex on the shared job
//! number on Linux, a named event on Windows, a short sleep elsewhere. Waking is one system
//! call and never blocks, so the audio thread may do it.

use std::io;
use std::sync::atomic::AtomicU32;
use std::time::Duration;

#[cfg(target_os = "linux")]
pub struct Waker;

#[cfg(target_os = "linux")]
mod sys {
    use std::ffi::c_long;
    #[cfg(target_arch = "x86_64")]
    pub const SYS_FUTEX: c_long = 202;
    #[cfg(target_arch = "aarch64")]
    pub const SYS_FUTEX: c_long = 98;
    pub const FUTEX_WAIT: i32 = 0;
    pub const FUTEX_WAKE: i32 = 1;
    #[repr(C)]
    pub struct Timespec {
        pub sec: i64,
        pub nsec: i64,
    }
    extern "C" {
        pub fn syscall(n: c_long, ...) -> c_long;
    }
}

#[cfg(target_os = "linux")]
impl Waker {
    pub fn create(_name: &str) -> io::Result<Waker> {
        Ok(Waker)
    }

    pub fn open(_name: &str) -> io::Result<Waker> {
        Ok(Waker)
    }

    /// Wakes whoever waits on `word` (shared futex: no private flag).
    pub fn wake(&self, word: &AtomicU32) {
        // SAFETY: futex wake on a live, aligned u32 in shared memory.
        unsafe {
            sys::syscall(sys::SYS_FUTEX, word.as_ptr(), sys::FUTEX_WAKE, 1i32);
        }
    }

    /// Sleeps while `word` is `value`, for at most `timeout`.
    pub fn wait(&self, word: &AtomicU32, value: u32, timeout: Duration) {
        let ts = sys::Timespec {
            sec: timeout.as_secs() as i64,
            nsec: timeout.subsec_nanos() as i64,
        };
        // SAFETY: as above; the kernel compares the word to `value` before sleeping.
        unsafe {
            sys::syscall(
                sys::SYS_FUTEX,
                word.as_ptr(),
                sys::FUTEX_WAIT,
                value,
                &ts as *const sys::Timespec,
            );
        }
    }
}

#[cfg(windows)]
pub struct Waker {
    event: isize,
}

#[cfg(windows)]
mod sys {
    use std::ffi::c_void;
    pub const EVENT_MODIFY_STATE: u32 = 0x0002;
    pub const SYNCHRONIZE: u32 = 0x0010_0000;
    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateEventW(
            attrs: *const c_void,
            manual: i32,
            initial: i32,
            name: *const u16,
        ) -> isize;
        pub fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> isize;
        pub fn SetEvent(h: isize) -> i32;
        pub fn WaitForSingleObject(h: isize, ms: u32) -> u32;
        pub fn CloseHandle(h: isize) -> i32;
    }
}

#[cfg(windows)]
impl Waker {
    pub fn create(name: &str) -> io::Result<Waker> {
        let w = super::shm::wide(&format!("{name}-job"));
        // SAFETY: an auto-reset event, unset, by name.
        let event = unsafe { sys::CreateEventW(std::ptr::null(), 0, 0, w.as_ptr()) };
        if event == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Waker { event })
    }

    pub fn open(name: &str) -> io::Result<Waker> {
        let w = super::shm::wide(&format!("{name}-job"));
        // SAFETY: as above.
        let event =
            unsafe { sys::OpenEventW(sys::EVENT_MODIFY_STATE | sys::SYNCHRONIZE, 0, w.as_ptr()) };
        if event == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Waker { event })
    }

    pub fn wake(&self, _word: &AtomicU32) {
        // SAFETY: a live event handle.
        unsafe { sys::SetEvent(self.event) };
    }

    /// Sleeps until woken or `timeout`; a wake that came before the sleep returns at once
    /// (the event stays set), so none is lost.
    pub fn wait(&self, _word: &AtomicU32, _value: u32, timeout: Duration) {
        // SAFETY: as above.
        unsafe { sys::WaitForSingleObject(self.event, timeout.as_millis() as u32) };
    }
}

#[cfg(windows)]
impl Drop for Waker {
    fn drop(&mut self) {
        // SAFETY: opened in create/open.
        unsafe { sys::CloseHandle(self.event) };
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub struct Waker;

#[cfg(not(any(target_os = "linux", windows)))]
impl Waker {
    pub fn create(_name: &str) -> io::Result<Waker> {
        Ok(Waker)
    }
    pub fn open(_name: &str) -> io::Result<Waker> {
        Ok(Waker)
    }
    pub fn wake(&self, _word: &AtomicU32) {}
    pub fn wait(&self, _word: &AtomicU32, _value: u32, _timeout: Duration) {
        std::thread::sleep(Duration::from_micros(200));
    }
}
