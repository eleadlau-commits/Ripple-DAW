//! Push 2's display, driven from the desktop app over USB, from Ableton's published "Ableton
//! Push 2 MIDI and Display Interface Manual" (github.com/Ableton/push-interface, "Display
//! Interface"; see THIRD_PARTY.md). Nothing here comes from Live's own scripts.
//!
//! - Push 2 is a composite USB device (vendor 0x2982, product 0x1967): MIDI, and a bulk
//!   interface (interface 0, OUT endpoint 0x01) for the display. On Windows that interface is
//!   bound to WinUSB, so the app opens it through WinUSB with the `windows` crate (no libusb).
//! - A frame is a 16-byte header (FF CC AA 88, then twelve zeros) and 160 lines of 2,048 bytes:
//!   960 pixels of 16 bits (little endian; blue in the top 5 bits, green 6, red the low 5),
//!   then 128 filler bytes. Each line is XORed with the signal-shaping pattern 0xFFE7F3E7 (the
//!   bytes E7 F3 E7 FF, over and over). It is sent in 16 KB writes.
//! - The display shows a frame until the next one; with none for 2 seconds it goes black, so
//!   the last frame is sent again every half second.
//!
//! The page draws the frames (`app/web/lite/push-display.js`) and sends them (`pushdisplay`)
//! packed as runs: [count (u16 LE), pixel (u16 LE)]..., about 40 KB for a typical frame instead
//! of 300 KB. This module unpacks a frame, encodes it to the manual's format and hands it to the
//! writer thread. Never on the audio thread.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// The display's size in pixels.
pub const WIDTH: usize = 960;
pub const HEIGHT: usize = 160;
/// One line over USB: 1,920 bytes of pixels and 128 of filler.
pub const LINE_BYTES: usize = 2048;
/// A frame's pixel data (without its header).
pub const FRAME_BYTES: usize = HEIGHT * LINE_BYTES;
/// The fixed frame header.
pub const HEADER: [u8; 16] = [0xff, 0xcc, 0xaa, 0x88, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
/// The signal-shaping pattern, as the bytes are sent.
pub const XOR: [u8; 4] = [0xe7, 0xf3, 0xe7, 0xff];
/// USB ids and the display's endpoint.
pub const VENDOR: u16 = 0x2982;
pub const PRODUCT: u16 = 0x1967;
pub const ENDPOINT: u8 = 0x01;
/// The size of each write (the manual suggests 16 KB buffers).
pub const CHUNK: usize = 16 * 1024;
/// How often the last frame is sent again (the display goes black after 2 s without one).
pub const REFRESH: Duration = Duration::from_millis(500);

/// A pixel from 8-bit red, green and blue: the manual's 16-bit layout.
pub fn pixel(r: u8, g: u8, b: u8) -> u16 {
    ((b as u16 >> 3) << 11) | ((g as u16 >> 2) << 5) | (r as u16 >> 3)
}

/// A frame packed as runs ([count u16 LE, pixel u16 LE]...) back to its 960 × 160 pixels; None
/// if it doesn't add up to exactly one frame.
pub fn unpack(runs: &[u8]) -> Option<Vec<u16>> {
    let (quads, rest) = runs.as_chunks::<4>();
    if !rest.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(WIDTH * HEIGHT);
    for r in quads {
        let n = u16::from_le_bytes([r[0], r[1]]) as usize;
        let p = u16::from_le_bytes([r[2], r[3]]);
        if n == 0 || out.len() + n > WIDTH * HEIGHT {
            return None;
        }
        out.resize(out.len() + n, p);
    }
    (out.len() == WIDTH * HEIGHT).then_some(out)
}

/// The pixel data of a frame as it goes over USB: each line's 960 pixels little endian, its
/// filler, and the whole line XORed with the pattern. `pixels` is 960 × 160, top line first.
pub fn encode(pixels: &[u16]) -> Vec<u8> {
    let mut out = vec![0u8; FRAME_BYTES];
    for (y, line) in out.as_chunks_mut::<LINE_BYTES>().0.iter_mut().enumerate() {
        let row = pixels.get(y * WIDTH..(y + 1) * WIDTH).unwrap_or(&[]);
        for (x, p) in row.iter().enumerate() {
            line[2 * x..2 * x + 2].copy_from_slice(&p.to_le_bytes());
        }
        for (i, b) in line.iter_mut().enumerate() {
            *b ^= XOR[i & 3];
        }
    }
    out
}

/// Whether a USB device instance id is Push 2's display interface (interface 0 of the
/// composite device: "USB\VID_2982&PID_1967&MI_00\...").
pub fn is_display_interface(instance: &str) -> bool {
    let up = instance.to_ascii_uppercase();
    up.contains(&format!("VID_{VENDOR:04X}&PID_{PRODUCT:04X}"))
        && (up.contains("&MI_00") || !up.contains("&MI_"))
}

/// A GUID in registry form ("{6BDD1FC6-810F-11D0-BEC7-08002BE2092F}") as its four parts.
pub fn parse_guid(s: &str) -> Option<(u32, u16, u16, [u8; 8])> {
    let s = s.trim().trim_start_matches('{').trim_end_matches('}');
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5
        || [8, 4, 4, 4, 12]
            != [
                parts[0].len(),
                parts[1].len(),
                parts[2].len(),
                parts[3].len(),
                parts[4].len(),
            ]
    {
        return None;
    }
    let a = u32::from_str_radix(parts[0], 16).ok()?;
    let b = u16::from_str_radix(parts[1], 16).ok()?;
    let c = u16::from_str_radix(parts[2], 16).ok()?;
    let tail = format!("{}{}", parts[3], parts[4]);
    let mut d = [0u8; 8];
    for (i, x) in d.iter_mut().enumerate() {
        *x = u8::from_str_radix(&tail[2 * i..2 * i + 2], 16).ok()?;
    }
    Some((a, b, c, d))
}

/// What the writer thread shares with the page's side.
#[derive(Default)]
struct Shared {
    /// The frame to show (encoded), or None: let the display go dark.
    frame: Option<Arc<Vec<u8>>>,
    /// A new frame since the writer last looked.
    fresh: bool,
    /// The writer is running.
    running: bool,
    /// Asked to stop.
    quit: bool,
    /// Frames written, and whether the display is open now (for tests and the status).
    written: u64,
    open: bool,
}

/// Push 2's display: the page's frames, sent by a thread of its own (started with the first
/// frame).
#[derive(Default)]
pub struct Display {
    shared: Arc<(Mutex<Shared>, Condvar)>,
}

impl Display {
    /// Shows a frame the page packed (`runs`, see [`unpack`]); an empty one lets the display go
    /// dark. Returns whether it was a frame.
    pub fn show(&self, runs: &[u8]) -> bool {
        let frame = if runs.is_empty() {
            None
        } else {
            match unpack(runs) {
                Some(px) => Some(Arc::new(encode(&px))),
                None => return false,
            }
        };
        let (lock, cv) = &*self.shared;
        let Ok(mut s) = lock.lock() else {
            return false;
        };
        let start = frame.is_some() && !s.running;
        s.frame = frame;
        s.fresh = true;
        if start {
            s.running = true;
            s.quit = false;
            let shared = self.shared.clone();
            if std::thread::Builder::new()
                .name("push-display".into())
                .spawn(move || writer(shared))
                .is_err()
            {
                s.running = false;
            }
        }
        cv.notify_all();
        true
    }

    /// The frame showing now, encoded as it goes over USB (without its header).
    pub fn current(&self) -> Option<Arc<Vec<u8>>> {
        self.shared.0.lock().ok().and_then(|s| s.frame.clone())
    }

    /// Whether the display is open (Windows, with a Push 2 plugged in).
    pub fn open(&self) -> bool {
        self.shared.0.lock().is_ok_and(|s| s.open)
    }

    /// Frames written to the display so far.
    pub fn written(&self) -> u64 {
        self.shared.0.lock().map(|s| s.written).unwrap_or(0)
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            s.quit = true;
            s.frame = None;
        }
        cv.notify_all();
    }
}

/// The writer: sends the newest frame, and the last one again every [`REFRESH`]; opens the
/// display when it can (every 2 s while it isn't there), and lets it go when there is no frame.
fn writer(shared: Arc<(Mutex<Shared>, Condvar)>) {
    let (lock, cv) = &*shared;
    let mut usb: Option<usb::Device> = None;
    let mut next_try = std::time::Instant::now();
    loop {
        let frame = {
            let Ok(mut s) = lock.lock() else {
                return;
            };
            if !s.fresh && !s.quit {
                s = match cv.wait_timeout(s, REFRESH) {
                    Ok((g, _)) => g,
                    Err(_) => return,
                };
            }
            s.fresh = false;
            if s.quit || s.frame.is_none() {
                s.running = false;
                s.open = false;
                return; // dropping `usb` closes the display
            }
            s.frame.clone()
        };
        let Some(frame) = frame else { continue };
        if usb.is_none() && std::time::Instant::now() >= next_try {
            usb = usb::Device::open();
            next_try = std::time::Instant::now() + Duration::from_secs(2);
        }
        let ok = usb.as_mut().is_some_and(|d| d.write_frame(&frame));
        if !ok {
            usb = None;
        }
        if let Ok(mut s) = lock.lock() {
            s.open = ok;
            if ok {
                s.written += 1;
            }
        }
    }
}

#[cfg(windows)]
mod usb {
    //! WinUSB through the `windows` crate: find interface 0 of the Push 2 among the USB devices,
    //! read the interface GUID its WinUSB binding registered ("DeviceInterfaceGUIDs"), open the
    //! matching device path and write the display's bulk endpoint.
    use super::{is_display_interface, parse_guid, CHUNK, ENDPOINT, HEADER};
    use windows::core::{GUID, PCWSTR};
    use windows::Win32::Devices::DeviceAndDriverInstallation::{
        SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiEnumDeviceInterfaces,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceInterfaceDetailW,
        SetupDiOpenDevRegKey, DICS_FLAG_GLOBAL, DIGCF_ALLCLASSES, DIGCF_DEVICEINTERFACE,
        DIGCF_PRESENT, DIREG_DEV, HDEVINFO, SP_DEVICE_INTERFACE_DATA,
        SP_DEVICE_INTERFACE_DETAIL_DATA_W, SP_DEVINFO_DATA,
    };
    use windows::Win32::Devices::Usb::{
        WinUsb_Free, WinUsb_Initialize, WinUsb_SetPipePolicy, WinUsb_WritePipe,
        PIPE_TRANSFER_TIMEOUT, WINUSB_INTERFACE_HANDLE,
    };
    use windows::Win32::Foundation::{CloseHandle, GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Registry::{RegCloseKey, RegQueryValueExW, KEY_READ};

    pub struct Device {
        file: HANDLE,
        usb: WINUSB_INTERFACE_HANDLE,
    }

    // The handles are only used from the writer thread that opened them.
    unsafe impl Send for Device {}

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn from_wide(w: &[u16]) -> String {
        let end = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        String::from_utf16_lossy(&w[..end])
    }

    /// The device interface GUIDs WinUSB registered for a device (its "DeviceInterfaceGUIDs",
    /// or the older single "DeviceInterfaceGUID").
    unsafe fn interface_guids(set: HDEVINFO, info: &SP_DEVINFO_DATA) -> Vec<GUID> {
        let mut out = Vec::new();
        let Ok(key) = (unsafe {
            SetupDiOpenDevRegKey(set, info, DICS_FLAG_GLOBAL.0, 0, DIREG_DEV, KEY_READ.0)
        }) else {
            return out;
        };
        for name in ["DeviceInterfaceGUIDs", "DeviceInterfaceGUID"] {
            let name = wide(name);
            let mut buf = vec![0u16; 1024];
            let mut len = (buf.len() * 2) as u32;
            let err = unsafe {
                RegQueryValueExW(
                    key,
                    PCWSTR(name.as_ptr()),
                    None,
                    None,
                    Some(buf.as_mut_ptr().cast()),
                    Some(&mut len),
                )
            };
            if err.is_err() {
                continue;
            }
            buf.truncate(len as usize / 2);
            for s in buf.split(|&c| c == 0).filter(|s| !s.is_empty()) {
                if let Some((a, b, c, d)) = parse_guid(&String::from_utf16_lossy(s)) {
                    out.push(GUID::from_values(a, b, c, d));
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        let _ = unsafe { RegCloseKey(key) };
        out
    }

    /// The device paths of the interfaces of class `guid` that are Push 2's display.
    unsafe fn paths(guid: &GUID) -> Vec<String> {
        let mut out = Vec::new();
        let Ok(set) = (unsafe {
            SetupDiGetClassDevsW(
                Some(guid),
                PCWSTR::null(),
                None,
                DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
            )
        }) else {
            return out;
        };
        for i in 0..64 {
            let mut data = SP_DEVICE_INTERFACE_DATA {
                cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..Default::default()
            };
            if unsafe { SetupDiEnumDeviceInterfaces(set, None, guid, i, &mut data) }.is_err() {
                break;
            }
            // The detail: a size, then the path in a buffer of that size (u32-aligned).
            let mut need = 0u32;
            let _ = unsafe {
                SetupDiGetDeviceInterfaceDetailW(set, &data, None, 0, Some(&mut need), None)
            };
            if need == 0 {
                continue;
            }
            let mut buf = vec![0u32; (need as usize).div_ceil(4)];
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            unsafe {
                (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32
            };
            if unsafe {
                SetupDiGetDeviceInterfaceDetailW(set, &data, Some(detail), need, None, None)
            }
            .is_err()
            {
                continue;
            }
            let start = unsafe { std::ptr::addr_of!((*detail).DevicePath) }.cast::<u16>();
            let chars = (need as usize - 4) / 2;
            let path = from_wide(unsafe { std::slice::from_raw_parts(start, chars) });
            if is_display_interface(&path.replace('#', "\\")) {
                out.push(path);
            }
        }
        let _ = unsafe { SetupDiDestroyDeviceInfoList(set) };
        out
    }

    impl Device {
        /// The first Push 2 display there is, opened; None if there is none (or it is busy).
        pub fn open() -> Option<Device> {
            unsafe {
                let set = SetupDiGetClassDevsW(
                    None,
                    PCWSTR(wide("USB").as_ptr()),
                    None,
                    DIGCF_ALLCLASSES | DIGCF_PRESENT,
                )
                .ok()?;
                let mut guids = Vec::new();
                for i in 0..512 {
                    let mut info = SP_DEVINFO_DATA {
                        cbSize: std::mem::size_of::<SP_DEVINFO_DATA>() as u32,
                        ..Default::default()
                    };
                    if SetupDiEnumDeviceInfo(set, i, &mut info).is_err() {
                        break;
                    }
                    let mut id = [0u16; 512];
                    if SetupDiGetDeviceInstanceIdW(set, &info, Some(&mut id), None).is_err() {
                        continue;
                    }
                    if is_display_interface(&from_wide(&id)) {
                        guids.extend(interface_guids(set, &info));
                    }
                }
                let _ = SetupDiDestroyDeviceInfoList(set);
                for guid in guids {
                    for path in paths(&guid) {
                        let w = wide(&path);
                        let Ok(file) = CreateFileW(
                            PCWSTR(w.as_ptr()),
                            (GENERIC_READ | GENERIC_WRITE).0,
                            FILE_SHARE_READ | FILE_SHARE_WRITE,
                            None,
                            OPEN_EXISTING,
                            FILE_FLAG_OVERLAPPED,
                            None,
                        ) else {
                            continue;
                        };
                        let mut usb = WINUSB_INTERFACE_HANDLE::default();
                        if WinUsb_Initialize(file, &mut usb).is_err() {
                            let _ = CloseHandle(file);
                            continue;
                        }
                        let timeout: u32 = 1000;
                        let _ = WinUsb_SetPipePolicy(
                            usb,
                            ENDPOINT,
                            PIPE_TRANSFER_TIMEOUT,
                            4,
                            (&timeout as *const u32).cast(),
                        );
                        return Some(Device { file, usb });
                    }
                }
                None
            }
        }

        /// The header, then the frame in 16 KB writes; false if the display is gone.
        pub fn write_frame(&mut self, frame: &[u8]) -> bool {
            unsafe {
                if WinUsb_WritePipe(self.usb, ENDPOINT, &HEADER, None, None).is_err() {
                    return false;
                }
                for part in frame.chunks(CHUNK) {
                    if WinUsb_WritePipe(self.usb, ENDPOINT, part, None, None).is_err() {
                        return false;
                    }
                }
            }
            true
        }
    }

    impl Drop for Device {
        fn drop(&mut self) {
            unsafe {
                let _ = WinUsb_Free(self.usb);
                let _ = CloseHandle(self.file);
            }
        }
    }
}

#[cfg(not(windows))]
mod usb {
    //! No USB display here (the desktop app is Windows only): frames are kept, not sent.
    pub struct Device;

    impl Device {
        pub fn open() -> Option<Device> {
            None
        }

        pub fn write_frame(&mut self, _frame: &[u8]) -> bool {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runs(px: &[u16]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < px.len() {
            let mut n = 1;
            while i + n < px.len() && px[i + n] == px[i] && n < 65535 {
                n += 1;
            }
            out.extend_from_slice(&(n as u16).to_le_bytes());
            out.extend_from_slice(&px[i].to_le_bytes());
            i += n;
        }
        out
    }

    #[test]
    fn pixels_are_the_manuals_16_bits() {
        assert_eq!(pixel(255, 0, 0), 0x001f, "red in the low 5 bits");
        assert_eq!(pixel(0, 255, 0), 0x07e0, "green in the middle 6");
        assert_eq!(pixel(0, 0, 255), 0xf800, "blue in the top 5");
        assert_eq!(pixel(255, 255, 255), 0xffff);
    }

    #[test]
    fn a_frame_is_160_lines_of_2048_bytes_xored_with_the_pattern() {
        let mut px = vec![0u16; WIDTH * HEIGHT];
        px[0] = pixel(255, 0, 0); // top left red
        px[WIDTH * HEIGHT - 1] = pixel(0, 0, 255); // bottom right blue
        let f = encode(&px);
        assert_eq!(f.len(), 160 * 2048);
        assert_eq!(FRAME_BYTES + HEADER.len(), 327_696);
        // A black line is the pattern itself: E7 F3 E7 FF, over and over, filler included.
        let line = &f[LINE_BYTES..2 * LINE_BYTES];
        assert!(line.as_chunks::<4>().0.iter().all(|c| *c == XOR));
        // Little endian, then XORed: 0x001F → 1F 00 → 1F^E7, 00^F3.
        assert_eq!(&f[0..4], &[0x1f ^ 0xe7, 0xf3, 0xe7, 0xff]);
        // The last pixel of the last line sits at 1918..1920 of it, before the 128 filler bytes.
        let last = (HEIGHT - 1) * LINE_BYTES + 1918;
        assert_eq!(&f[last..last + 2], &[0xe7, 0xf8 ^ 0xff]);
        assert!(f[(HEIGHT - 1) * LINE_BYTES + 1920..]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|c| *c == XOR));
        // XOR twice is the identity: the pixels come back.
        let mut back = f.clone();
        for (i, b) in back.iter_mut().enumerate() {
            *b ^= XOR[i & 3];
        }
        assert_eq!(u16::from_le_bytes([back[0], back[1]]), pixel(255, 0, 0));
        assert_eq!(
            HEADER,
            [0xff, 0xcc, 0xaa, 0x88, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn runs_unpack_to_one_frame_or_nothing() {
        let mut px = vec![0u16; WIDTH * HEIGHT];
        for (i, p) in px.iter_mut().enumerate().take(5000) {
            *p = (i / 7) as u16;
        }
        let r = runs(&px);
        assert_eq!(unpack(&r).unwrap(), px);
        assert!(unpack(&r[..r.len() - 4]).is_none(), "a pixel short");
        let mut more = r.clone();
        more.extend_from_slice(&[1, 0, 0, 0]);
        assert!(unpack(&more).is_none(), "a pixel over");
        assert!(unpack(&[0, 0, 0, 0]).is_none(), "an empty run");
        assert!(unpack(&r[..3]).is_none());
    }

    #[test]
    fn the_display_interface_is_found_by_its_ids() {
        assert!(is_display_interface(
            r"USB\VID_2982&PID_1967&MI_00\7&2A1B&0&0000"
        ));
        assert!(is_display_interface(
            r"\\?\usb\vid_2982&pid_1967&mi_00\7&2a1b&0&0000\{guid}"
        ));
        assert!(
            !is_display_interface(r"USB\VID_2982&PID_1967&MI_01\7&2A1B&0&0001"),
            "its MIDI interface"
        );
        assert!(
            !is_display_interface(r"USB\VID_2982&PID_1969&MI_00\x"),
            "another product"
        );
        assert_eq!(
            parse_guid("{6BDD1FC6-810F-11D0-BEC7-08002BE2092F}"),
            Some((
                0x6bdd1fc6,
                0x810f,
                0x11d0,
                [0xbe, 0xc7, 0x08, 0x00, 0x2b, 0xe2, 0x09, 0x2f]
            ))
        );
        assert_eq!(parse_guid("not a guid"), None);
    }

    #[test]
    fn the_display_keeps_the_last_frame_and_goes_dark_on_an_empty_one() {
        let d = Display::default();
        let px = vec![pixel(0, 255, 0); WIDTH * HEIGHT];
        assert!(d.show(&runs(&px)));
        let f = d.current().unwrap();
        assert_eq!(f.len(), FRAME_BYTES);
        assert_eq!(&f[0..2], &[0xe0 ^ 0xe7, 0x07 ^ 0xf3]);
        assert!(!d.show(&[1, 0]), "not a frame");
        assert!(d.current().is_some(), "a bad frame keeps the last");
        assert!(d.show(&[]));
        assert!(d.current().is_none());
        assert!(!d.open(), "no Push 2 here");
    }
}
