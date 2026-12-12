//! A sandboxed plug-in's own window, opened in its sandbox (M25: bug 1 of the M24 referee).
//!
//! The child owns a top-level window and the plug-in's view (`IPlugView`) lives inside it. On
//! Windows the window is owned by the app's main window (passed by its HWND), so it stays above
//! it, hides and shows with it, and has no taskbar button of its own: the model Bitwig ships.
//! The child places it over the app's window (each one a little further down and right) and
//! fits it to the screen; resizing goes both ways (the person drags its edge and the plug-in
//! settles the size, or the plug-in asks and the window follows).
//!
//! The thread that made the plug-in is its UI thread: it pumps the window messages, and the
//! control lines from the host are served on it too ([`Pump`]), also inside the modal loops the
//! plug-in's own menus and dialogs run (a timer reaches them there). Keys typed into the
//! window go to the plug-in, as its messages are translated here.
//!
//! The cost of ownership across processes: Windows joins the two UI threads' input while the
//! window is open, so a plug-in whose UI hangs can stall the app's input until it is closed
//! (a crash only closes the window).
//!
//! Elsewhere (no desktop app yet) the view is opened with no window at all ("headless"), which
//! only the test plug-in's stub view takes: the tests drive the same lines everywhere.

use crate::{Editor, Vst3};
use std::cell::{Cell, RefCell};

/// Where a window of `size` goes over its owner's rectangle (left, top, right, bottom), the
/// `cascade`th one opened (moved down and right by `step` each, eight places then over), kept
/// inside the screen's work area: centred across, a third of the way down, its title bar never
/// above the top or off the left.
pub fn place(
    owner: [i32; 4],
    work: [i32; 4],
    size: (i32, i32),
    cascade: u32,
    step: i32,
) -> (i32, i32) {
    let shift = (cascade % 8) as i32 * step;
    let x = owner[0] + (owner[2] - owner[0] - size.0) / 2 + shift;
    let y = owner[1] + (owner[3] - owner[1] - size.1) / 3 + shift;
    let x = x.min(work[2] - size.0).max(work[0]);
    let y = y.min(work[3] - size.1).max(work[1]);
    (x, y)
}

/// Parses a size answer: "W H".
pub fn parse_size(s: &str) -> Option<(i32, i32)> {
    let mut f = s.split(' ');
    let w = f.next()?.parse().ok()?;
    let h = f.next()?.parse().ok()?;
    Some((w, h))
}

/// The window open now (one per sandbox: a sandbox holds one plug-in).
struct Open {
    editor: Editor,
    #[cfg(windows)]
    hwnd: isize,
    /// Headless: the size the view last settled on.
    #[cfg(not(windows))]
    size: Cell<(i32, i32)>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// Set while the window is resized from here, so its WM_SIZE doesn't tell the view again.
    static FITTING: Cell<bool> = const { Cell::new(false) };
    /// What the pump runs: the control lines and the plug-in's own edits ([`Pump::run`]).
    static SERVICE: RefCell<Option<Box<dyn FnMut()>>> = const { RefCell::new(None) };
    /// The headless view's last asked-for size.
    #[cfg(not(windows))]
    static ASKED: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
}

/// Runs the service, unless it is already running further up this thread (a plug-in's modal
/// loop inside a control request).
fn serve() {
    SERVICE.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if let Some(f) = s.as_mut() {
                f();
            }
        }
    });
}

/// Whether the window is open.
pub fn is_open() -> bool {
    OPEN.with(|o| o.try_borrow().map(|o| o.is_some()).unwrap_or(true))
}

/// Closes the window, if open: the view is removed first, then the window goes.
pub fn close() {
    let open = OPEN.with(|o| o.try_borrow_mut().ok().and_then(|mut o| o.take()));
    if let Some(open) = open {
        #[cfg(windows)]
        let hwnd = open.hwnd;
        drop(open.editor);
        #[cfg(windows)]
        // SAFETY: our window, on its thread.
        unsafe {
            win::DestroyWindow(hwnd);
        }
    }
}

// ---- Windows ----

#[cfg(windows)]
#[allow(non_snake_case, clippy::upper_case_acronyms)]
mod win {
    use std::ffi::c_void;
    pub type WndProc = unsafe extern "system" fn(isize, u32, usize, isize) -> isize;
    #[repr(C)]
    pub struct WNDCLASSEXW {
        pub size: u32,
        pub style: u32,
        pub proc_: Option<WndProc>,
        pub cls_extra: i32,
        pub wnd_extra: i32,
        pub instance: isize,
        pub icon: isize,
        pub cursor: isize,
        pub background: isize,
        pub menu_name: *const u16,
        pub class_name: *const u16,
        pub icon_small: isize,
    }
    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    pub struct RECT {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }
    #[repr(C)]
    #[derive(Default)]
    pub struct MSG {
        pub hwnd: isize,
        pub message: u32,
        pub wparam: usize,
        pub lparam: isize,
        pub time: u32,
        pub pt: [i32; 2],
        pub private: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    pub struct MONITORINFO {
        pub size: u32,
        pub monitor: RECT,
        pub work: RECT,
        pub flags: u32,
    }
    pub const WS_CAPTION: u32 = 0x00C0_0000;
    pub const WS_SYSMENU: u32 = 0x0008_0000;
    pub const WS_THICKFRAME: u32 = 0x0004_0000;
    pub const WS_CLIPCHILDREN: u32 = 0x0200_0000;
    pub const WM_DESTROY: u32 = 0x0002;
    pub const WM_SIZE: u32 = 0x0005;
    pub const WM_CLOSE: u32 = 0x0010;
    pub const WM_TIMER: u32 = 0x0113;
    pub const WM_DPICHANGED: u32 = 0x02E0;
    pub const WM_APP: u32 = 0x8000;
    pub const SIZE_MINIMIZED: usize = 1;
    pub const SWP_NOMOVE: u32 = 0x0002;
    pub const SWP_NOZORDER: u32 = 0x0004;
    pub const SWP_NOACTIVATE: u32 = 0x0010;
    pub const SWP_FRAMECHANGED: u32 = 0x0020;
    pub const SW_SHOW: i32 = 5;
    pub const SW_RESTORE: i32 = 9;
    pub const GWL_STYLE: i32 = -16;
    pub const HWND_MESSAGE: isize = -3;
    pub const MONITOR_DEFAULTTOPRIMARY: u32 = 1;
    pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
    pub const IDC_ARROW: usize = 32512;
    pub const PER_MONITOR_AWARE_V2: isize = -4;
    #[link(name = "user32")]
    extern "system" {
        pub fn RegisterClassExW(c: *const WNDCLASSEXW) -> u16;
        pub fn CreateWindowExW(
            ex: u32,
            class: *const u16,
            title: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: isize,
            menu: isize,
            instance: isize,
            param: *mut c_void,
        ) -> isize;
        pub fn DefWindowProcW(h: isize, msg: u32, w: usize, l: isize) -> isize;
        pub fn DestroyWindow(h: isize) -> i32;
        pub fn ShowWindow(h: isize, cmd: i32) -> i32;
        pub fn IsIconic(h: isize) -> i32;
        pub fn SetWindowPos(
            h: isize,
            after: isize,
            x: i32,
            y: i32,
            w: i32,
            h_: i32,
            flags: u32,
        ) -> i32;
        pub fn GetClientRect(h: isize, r: *mut RECT) -> i32;
        pub fn GetWindowRect(h: isize, r: *mut RECT) -> i32;
        pub fn AdjustWindowRectExForDpi(
            r: *mut RECT,
            style: u32,
            menu: i32,
            ex: u32,
            dpi: u32,
        ) -> i32;
        pub fn GetDpiForWindow(h: isize) -> u32;
        pub fn SetForegroundWindow(h: isize) -> i32;
        pub fn AllowSetForegroundWindow(pid: u32) -> i32;
        pub fn MonitorFromWindow(h: isize, flags: u32) -> isize;
        pub fn GetMonitorInfoW(m: isize, info: *mut MONITORINFO) -> i32;
        pub fn GetMessageW(m: *mut MSG, h: isize, min: u32, max: u32) -> i32;
        pub fn TranslateMessage(m: *const MSG) -> i32;
        pub fn DispatchMessageW(m: *const MSG) -> isize;
        pub fn PostMessageW(h: isize, msg: u32, w: usize, l: isize) -> i32;
        pub fn SetTimer(h: isize, id: usize, ms: u32, f: *const c_void) -> usize;
        pub fn LoadCursorW(instance: isize, name: usize) -> isize;
        pub fn SetWindowLongPtrW(h: isize, index: i32, value: isize) -> isize;
        pub fn SetProcessDpiAwarenessContext(ctx: isize) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetModuleHandleW(name: *const u16) -> isize;
    }
    #[link(name = "ole32")]
    extern "system" {
        pub fn OleInitialize(reserved: *mut c_void) -> i32;
    }
}

#[cfg(windows)]
const STYLE: u32 = win::WS_CAPTION | win::WS_SYSMENU | win::WS_CLIPCHILDREN;

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    super::shm::wide(s)
}

/// Lets the sandbox with process `pid` bring its window to the front (host side: Windows
/// gives the foreground only to the process that has it, or one it allows).
pub fn allow_foreground(pid: u32) {
    #[cfg(windows)]
    // SAFETY: a plain call.
    unsafe {
        win::AllowSetForegroundWindow(pid);
    }
    #[cfg(not(windows))]
    let _ = pid;
}

/// Gets this thread ready to be a plug-in's UI thread (before the plug-in is made): OLE for
/// its drag and drop, and sizes in physical pixels as the app's own.
pub fn ui_thread() {
    #[cfg(windows)]
    // SAFETY: plain calls, once, on this thread.
    unsafe {
        win::SetProcessDpiAwarenessContext(win::PER_MONITOR_AWARE_V2);
        win::OleInitialize(std::ptr::null_mut());
    }
}

#[cfg(windows)]
fn instance() -> isize {
    // SAFETY: the program's own module.
    unsafe { win::GetModuleHandleW(std::ptr::null()) }
}

#[cfg(windows)]
fn register(name: &[u16], proc_: win::WndProc) {
    let c = win::WNDCLASSEXW {
        size: std::mem::size_of::<win::WNDCLASSEXW>() as u32,
        style: 0,
        proc_: Some(proc_),
        cls_extra: 0,
        wnd_extra: 0,
        instance: instance(),
        icon: 0,
        // SAFETY: a system cursor.
        cursor: unsafe { win::LoadCursorW(0, win::IDC_ARROW) },
        background: 0,
        menu_name: std::ptr::null(),
        class_name: name.as_ptr(),
        icon_small: 0,
    };
    // SAFETY: the class lives for the process (registering twice fails harmlessly).
    unsafe {
        win::RegisterClassExW(&c);
    }
}

/// The window's outer size for a client area of `w` × `h`.
#[cfg(windows)]
unsafe fn outer(hwnd: isize, w: i32, h: i32) -> (i32, i32) {
    let mut r = win::RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let style = style_of(hwnd);
    win::AdjustWindowRectExForDpi(&mut r, style, 0, 0, win::GetDpiForWindow(hwnd).max(96));
    (r.right - r.left, r.bottom - r.top)
}

#[cfg(windows)]
thread_local! {
    static RESIZABLE: Cell<bool> = const { Cell::new(true) };
}

#[cfg(windows)]
fn style_of(_hwnd: isize) -> u32 {
    if RESIZABLE.with(|r| r.get()) {
        STYLE | win::WS_THICKFRAME
    } else {
        STYLE
    }
}

#[cfg(windows)]
unsafe fn client(hwnd: isize) -> (i32, i32) {
    let mut r = win::RECT::default();
    win::GetClientRect(hwnd, &mut r);
    (r.right - r.left, r.bottom - r.top)
}

/// Sizes the window to a client area of `w` × `h` from here (the plug-in asked, or settled
/// on a size): the view isn't told again.
#[cfg(windows)]
unsafe fn fit(hwnd: isize, w: i32, h: i32) {
    let (ow, oh) = outer(hwnd, w.max(1), h.max(1));
    FITTING.with(|f| f.set(true));
    win::SetWindowPos(
        hwnd,
        0,
        0,
        0,
        ow,
        oh,
        win::SWP_NOMOVE | win::SWP_NOZORDER | win::SWP_NOACTIVATE,
    );
    FITTING.with(|f| f.set(false));
}

#[cfg(windows)]
unsafe extern "system" fn window_proc(hwnd: isize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        // The person resized it: the view settles the size, and the window takes that.
        win::WM_SIZE if wp != win::SIZE_MINIMIZED && !FITTING.with(|f| f.get()) => {
            let (w, h) = ((lp & 0xffff) as i32, ((lp >> 16) & 0xffff) as i32);
            let settled = OPEN.with(|o| {
                let o = o.try_borrow().ok()?;
                let open = o.as_ref().filter(|o| o.hwnd == hwnd)?;
                Some(open.editor.resized(w, h))
            });
            if let Some(s) = settled.filter(|&s| s != (w, h)) {
                fit(hwnd, s.0, s.1);
            }
            0
        }
        // Moved to a screen of another scale: the size Windows suggests.
        win::WM_DPICHANGED if lp != 0 => {
            let r = *(lp as *const win::RECT);
            win::SetWindowPos(
                hwnd,
                0,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                win::SWP_NOZORDER | win::SWP_NOACTIVATE,
            );
            0
        }
        win::WM_CLOSE => {
            close();
            0
        }
        win::WM_DESTROY => {
            // Destroyed under the view (its owner went): remove the view all the same.
            let left = OPEN.with(|o| {
                let mut o = o.try_borrow_mut().ok()?;
                if o.as_ref().is_some_and(|x| x.hwnd == hwnd) {
                    o.take()
                } else {
                    None
                }
            });
            drop(left);
            0
        }
        _ => win::DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(windows)]
unsafe extern "system" fn pump_proc(hwnd: isize, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        win::WM_APP | win::WM_TIMER => {
            serve();
            0
        }
        _ => win::DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Opens the plug-in's window over `owner` (an HWND; 0: none), or brings it to the front if it
/// is open; gives its client size.
#[cfg(windows)]
pub fn open(ctl: &Vst3, owner: isize, cascade: u32) -> Result<(i32, i32), String> {
    unsafe {
        if let Some(hwnd) = OPEN.with(|o| o.try_borrow().ok()?.as_ref().map(|o| o.hwnd)) {
            if win::IsIconic(hwnd) != 0 {
                win::ShowWindow(hwnd, win::SW_RESTORE);
            }
            win::SetForegroundWindow(hwnd);
            return Ok(client(hwnd));
        }
        let class = wide("RipplePlugView");
        register(&class, window_proc);
        let title = wide(&ctl.info.name);
        RESIZABLE.with(|r| r.set(true));
        let hwnd = win::CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            STYLE | win::WS_THICKFRAME,
            0,
            0,
            400,
            300,
            owner,
            0,
            instance(),
            std::ptr::null_mut(),
        );
        if hwnd == 0 {
            return Err(format!(
                "its window couldn't be made ({})",
                std::io::Error::last_os_error()
            ));
        }
        let on_resize: Box<dyn Fn(i32, i32)> = Box::new(move |w, h| fit(hwnd, w, h));
        let (editor, (w, h)) = match ctl.open_editor(hwnd as *mut std::ffi::c_void, on_resize) {
            Ok(x) => x,
            Err(e) => {
                win::DestroyWindow(hwnd);
                return Err(e.to_string());
            }
        };
        let resizable = editor.resizable();
        RESIZABLE.with(|r| r.set(resizable));
        if !resizable {
            win::SetWindowLongPtrW(hwnd, win::GWL_STYLE, STYLE as isize);
        }
        OPEN.with(|o| *o.borrow_mut() = Some(Open { editor, hwnd }));
        // Placed over the app's window, inside its screen's work area.
        let (ow, oh) = outer(hwnd, w, h);
        let mon = win::MonitorFromWindow(
            owner,
            if owner == 0 {
                win::MONITOR_DEFAULTTOPRIMARY
            } else {
                win::MONITOR_DEFAULTTONEAREST
            },
        );
        let mut info = win::MONITORINFO {
            size: std::mem::size_of::<win::MONITORINFO>() as u32,
            ..Default::default()
        };
        win::GetMonitorInfoW(mon, &mut info);
        let w4 = |r: win::RECT| [r.left, r.top, r.right, r.bottom];
        let mut over = info.work;
        if owner != 0 {
            win::GetWindowRect(owner, &mut over);
        }
        let step = 28 * win::GetDpiForWindow(hwnd).max(96) as i32 / 96;
        let (x, y) = place(w4(over), w4(info.work), (ow, oh), cascade, step);
        FITTING.with(|f| f.set(true));
        win::SetWindowPos(
            hwnd,
            0,
            x,
            y,
            ow,
            oh,
            win::SWP_NOZORDER | win::SWP_NOACTIVATE | win::SWP_FRAMECHANGED,
        );
        FITTING.with(|f| f.set(false));
        win::ShowWindow(hwnd, win::SW_SHOW);
        win::SetForegroundWindow(hwnd);
        Ok(client(hwnd))
    }
}

/// The open window's client size.
#[cfg(windows)]
pub fn size() -> Option<(i32, i32)> {
    let hwnd = OPEN.with(|o| o.try_borrow().ok()?.as_ref().map(|o| o.hwnd))?;
    // SAFETY: our window.
    Some(unsafe { client(hwnd) })
}

/// Resizes the open window's client area as a person dragging its edge would (the view then
/// settles the size); gives the size it ends at.
#[cfg(windows)]
pub fn drag_to(w: i32, h: i32) -> Option<(i32, i32)> {
    let hwnd = OPEN.with(|o| o.try_borrow().ok()?.as_ref().map(|o| o.hwnd))?;
    // SAFETY: our window, on its thread (its WM_SIZE runs inside SetWindowPos).
    unsafe {
        let (ow, oh) = outer(hwnd, w, h);
        win::SetWindowPos(
            hwnd,
            0,
            0,
            0,
            ow,
            oh,
            win::SWP_NOMOVE | win::SWP_NOZORDER | win::SWP_NOACTIVATE,
        );
    }
    size()
}

// ---- Headless (no window: tests on systems without the desktop app) ----

#[cfg(not(windows))]
pub fn open(ctl: &Vst3, _owner: isize, _cascade: u32) -> Result<(i32, i32), String> {
    if let Some(s) = size() {
        return Ok(s);
    }
    ASKED.with(|a| a.set(None));
    let on_resize: Box<dyn Fn(i32, i32)> = Box::new(|w, h| ASKED.with(|a| a.set(Some((w, h)))));
    // SAFETY: a null parent: only a view that draws nothing takes it (the test plug-in's).
    let (editor, s) =
        unsafe { ctl.open_editor(std::ptr::null_mut(), on_resize) }.map_err(|e| e.to_string())?;
    OPEN.with(|o| {
        *o.borrow_mut() = Some(Open {
            editor,
            size: Cell::new(s),
        })
    });
    Ok(s)
}

#[cfg(not(windows))]
pub fn size() -> Option<(i32, i32)> {
    OPEN.with(|o| {
        let o = o.try_borrow().ok()?;
        let open = o.as_ref()?;
        if let Some(asked) = ASKED.with(|a| a.take()) {
            open.size.set(asked);
        }
        Some(open.size.get())
    })
}

#[cfg(not(windows))]
pub fn drag_to(w: i32, h: i32) -> Option<(i32, i32)> {
    OPEN.with(|o| {
        let o = o.try_borrow().ok()?;
        let open = o.as_ref()?;
        open.size.set(open.editor.resized(w, h));
        Some(open.size.get())
    })
}

// ---- The UI thread's loop ----

/// Wakes the [`Pump`] from another thread (a control line came).
#[derive(Clone)]
pub struct Nudge {
    #[cfg(windows)]
    hwnd: isize,
    #[cfg(not(windows))]
    thread: std::thread::Thread,
}

impl Nudge {
    pub fn nudge(&self) {
        #[cfg(windows)]
        // SAFETY: posting to a window is safe from any thread.
        unsafe {
            win::PostMessageW(self.hwnd, win::WM_APP, 0, 0);
        }
        #[cfg(not(windows))]
        self.thread.unpark();
    }
}

/// The plug-in's UI thread's loop: it serves the control lines when nudged and every 20 ms
/// (the plug-in's own edits are passed on then), and pumps the window's messages between.
pub struct Pump {
    nudge: Nudge,
}

impl Pump {
    /// Made on the thread that will run it.
    pub fn new() -> Pump {
        #[cfg(windows)]
        {
            let class = wide("RippleSandboxPump");
            register(&class, pump_proc);
            // SAFETY: a message-only window of this thread.
            let hwnd = unsafe {
                win::CreateWindowExW(
                    0,
                    class.as_ptr(),
                    class.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    win::HWND_MESSAGE,
                    0,
                    instance(),
                    std::ptr::null_mut(),
                )
            };
            Pump {
                nudge: Nudge { hwnd },
            }
        }
        #[cfg(not(windows))]
        Pump {
            nudge: Nudge {
                thread: std::thread::current(),
            },
        }
    }

    pub fn nudger(&self) -> Nudge {
        self.nudge.clone()
    }

    /// Serves with `service` for ever (it ends the process when the host goes).
    pub fn run(self, service: impl FnMut() + 'static) -> ! {
        SERVICE.with(|s| *s.borrow_mut() = Some(Box::new(service)));
        #[cfg(windows)]
        // SAFETY: this thread's own message loop.
        unsafe {
            win::SetTimer(self.nudge.hwnd, 1, 20, std::ptr::null());
            let mut m = win::MSG::default();
            while win::GetMessageW(&mut m, 0, 0, 0) > 0 {
                win::TranslateMessage(&m);
                win::DispatchMessageW(&m);
            }
            std::process::exit(0)
        }
        #[cfg(not(windows))]
        loop {
            serve();
            std::thread::park_timeout(std::time::Duration::from_millis(20));
        }
    }
}

impl Default for Pump {
    fn default() -> Self {
        Pump::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_goes_over_its_owner_and_stays_on_screen() {
        let work = [0, 0, 1920, 1040];
        // Centred across, a third of the way down.
        assert_eq!(
            place([100, 100, 1100, 700], work, (400, 300), 0, 28),
            (400, 200)
        );
        // Each next one a step down and right; the ninth back where the first was.
        assert_eq!(
            place([100, 100, 1100, 700], work, (400, 300), 1, 28),
            (428, 228)
        );
        assert_eq!(
            place([100, 100, 1100, 700], work, (400, 300), 8, 28),
            (400, 200)
        );
        // Kept inside the work area: off the right and bottom edges, pulled back.
        assert_eq!(
            place([1500, 800, 1920, 1040], work, (600, 400), 0, 28),
            (1320, 640)
        );
        // Bigger than the screen: its title bar and left edge stay on it.
        assert_eq!(place(work, work, (2400, 1400), 3, 28), (0, 0));
        // On a second screen to the left (negative coordinates).
        let left = [-1920, 0, 0, 1040];
        assert_eq!(place(left, left, (400, 300), 0, 28), (-1160, 246));
    }

    #[test]
    fn sizes_read_back() {
        assert_eq!(parse_size("320 200"), Some((320, 200)));
        assert_eq!(parse_size("320"), None);
        assert_eq!(parse_size("no"), None);
    }
}
