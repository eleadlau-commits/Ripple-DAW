use crate::report::{self, FrameMeter, Log};
use ripple_native::export::{
    folder_path, list_folder, render_export_stems, render_realtime, write_export, write_project,
    OfflineBuild, Rendered,
};
use ripple_native::project::{self, SaveError, SongFile};
use ripple_native::{audio, audio_devices, config, files as places, midi, sync, Backend, Msg};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tao::dpi::PhysicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Window, WindowBuilder, WindowId};
use wry::http::{header, Request, Response, StatusCode};
use wry::WebViewBuilder;

/// Frames per audio callback unless the person chose another size.
const BUFFER: u32 = 128;
/// The sizes the page offers; the driver may refuse some.
const BUFFERS: [u32; 5] = [32, 64, 128, 256, 512];

/// Where the app keeps its own settings: %APPDATA%\Ripple Workspace\settings.json.
fn settings_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Ripple Workspace")
            .join("settings.json"),
    )
}

fn read_settings() -> Value {
    settings_path()
        .map(|p| audio_devices::file::read(&p))
        .unwrap_or_else(|| json!({}))
}

fn write_setting(key: &str, value: Value) {
    let Some(path) = settings_path() else { return };
    let _ = audio_devices::file::update(&path, |s| s[key] = value);
}

/// The devices there are, for the page: their keys (what `audiodevice` takes) and, for the
/// picker, each with its driver and label.
fn devices_json(listed: &[audio_devices::Listed]) -> (Value, Value) {
    (
        json!(listed.iter().map(|l| l.choice.key()).collect::<Vec<_>>()),
        json!(listed
            .iter()
            .map(audio_devices::listed_json)
            .collect::<Vec<_>>()),
    )
}

/// Where songs keep their files on this computer: Documents\Ripple Workspace, each song in a
/// folder of its own (its exports in its Exports folder).
fn projects_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(|h| PathBuf::from(h).join("Documents"))
        .unwrap_or_else(std::env::temp_dir)
        .join("Ripple Workspace")
}

/// Shows a file selected in an Explorer window (a problem report, just saved).
fn show_in_explorer(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

/// Opens a file with the program Windows opens its kind with (a `.pd` file: Pure Data).
fn open_with_system(path: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd")
        .args(["/C", "start", ""])
        .arg(path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

/// The browser's Places: the folders the person added, as saved.
fn saved_places() -> Vec<PathBuf> {
    read_settings()["places"]
        .as_array()
        .map(|l| {
            l.iter()
                .filter_map(|p| p.as_str().map(PathBuf::from))
                .collect()
        })
        .unwrap_or_default()
}

fn places_answer(kind: &str, list: &[PathBuf], added: Option<&Path>) -> Value {
    json!({
        "type": kind,
        "list": list.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>(),
        "path": added.map(|p| p.to_string_lossy()),
    })
}

fn save_places(list: &[PathBuf]) {
    write_setting(
        "places",
        json!(list.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>()),
    );
}

/// The system's folder picker; the folder chosen, if any. Modal over `owner`.
fn pick_folder(owner: isize) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    #[repr(C)]
    struct BrowseInfo {
        owner: isize,
        root: *const std::ffi::c_void,
        display: *mut u16,
        title: *const u16,
        flags: u32,
        callback: *const std::ffi::c_void,
        param: isize,
        image: i32,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHBrowseForFolderW(bi: *mut BrowseInfo) -> *mut std::ffi::c_void;
        fn SHGetPathFromIDListW(list: *const std::ffi::c_void, path: *mut u16) -> i32;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoTaskMemFree(p: *mut std::ffi::c_void);
    }
    let title: Vec<u16> = "Add a folder to the browser's Places\0"
        .encode_utf16()
        .collect();
    let mut display = [0u16; 260];
    let mut info = BrowseInfo {
        owner,
        root: std::ptr::null(),
        display: display.as_mut_ptr(),
        title: title.as_ptr(),
        // Folders only, the resizable dialog with its New Folder button.
        flags: 0x1 | 0x40,
        callback: std::ptr::null(),
        param: 0,
        image: 0,
    };
    // SAFETY: `info` and the buffers it points to live across the call; the item list the
    // dialog returns is read once and freed with CoTaskMemFree as the shell asks.
    unsafe {
        let list = SHBrowseForFolderW(&mut info);
        if list.is_null() {
            return None;
        }
        let mut path = [0u16; 32768];
        let ok = SHGetPathFromIDListW(list, path.as_mut_ptr());
        CoTaskMemFree(list);
        if ok == 0 {
            return None;
        }
        let n = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        Some(PathBuf::from(std::ffi::OsString::from_wide(&path[..n])))
    }
}

/// The song open in the window and where it is saved: shared by the page's messages, its
/// requests (POST /save, GET /song, the song's own folders) and the event loop (the file
/// windows, the title bar, closing).
#[derive(Default)]
struct SongFiles {
    /// The project the open song is saved in: Save writes there, and its Exports, Versions...
    /// go there. None for a song not saved yet (or opened from a loose .ripple file).
    current: Option<SongFile>,
    /// The project last saved or opened here: the page names it when that song is open.
    last: Option<SongFile>,
    /// Where the next POST /save writes (chosen by Save or the Save window), and the folder
    /// whose media and folders it copies first (Save As, or the song's folder before its
    /// first save).
    pending: Option<(SongFile, Option<PathBuf>)>,
    /// A song read by the Open window, waiting for GET /song.
    opened: Option<String>,
    /// The title bar's name and whether the song has unsaved changes (the page says).
    name: String,
    dirty: bool,
}

impl SongFiles {
    /// The song's own folder for its Exports, Versions, Patches...: its project once saved.
    fn song_dir(&self, title: &str) -> PathBuf {
        project::song_dir(self.current.as_ref(), &projects_dir(), title)
    }
}

/// Where the Save and Open windows start: where a project was saved last, else Documents\Ripple
/// Workspace.
fn projects_at() -> PathBuf {
    read_settings()["projectsAt"]
        .as_str()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| {
            let d = projects_dir();
            let _ = std::fs::create_dir_all(&d);
            d
        })
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Windows' Save or Open window (comdlg32), modal over `owner`: the file chosen, if any. `save`
/// suggests `name`; Open takes .ripple and .briktion files.
fn file_dialog(owner: isize, save: bool, start: &Path, name: &str) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    #[repr(C)]
    struct OpenFileName {
        size: u32,
        owner: isize,
        instance: isize,
        filter: *const u16,
        custom_filter: *mut u16,
        max_custom_filter: u32,
        filter_index: u32,
        file: *mut u16,
        max_file: u32,
        file_title: *mut u16,
        max_file_title: u32,
        initial_dir: *const u16,
        title: *const u16,
        flags: u32,
        file_offset: u16,
        file_extension: u16,
        default_ext: *const u16,
        custom_data: isize,
        hook: *const std::ffi::c_void,
        template_name: *const u16,
        reserved_ptr: *const std::ffi::c_void,
        reserved: u32,
        flags_ex: u32,
    }
    #[link(name = "comdlg32")]
    extern "system" {
        fn GetSaveFileNameW(ofn: *mut OpenFileName) -> i32;
        fn GetOpenFileNameW(ofn: *mut OpenFileName) -> i32;
    }
    // Pairs of (shown, pattern), each NUL-ended, then one more NUL.
    let filter: Vec<u16> = if save {
        "Ripple Workspace song (*.ripple)\0*.ripple\0\0"
    } else {
        "Songs (*.ripple, *.briktion)\0*.ripple;*.briktion\0All files\0*.*\0\0"
    }
    .encode_utf16()
    .collect();
    let title = wide(if save {
        "Save the song: its project folder is made here"
    } else {
        "Open a song"
    });
    let dir: Vec<u16> = start
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let ext = wide(project::EXT);
    let mut file = [0u16; 32768];
    for (i, c) in name.encode_utf16().take(file.len() - 1).enumerate() {
        file[i] = c;
    }
    // Explorer style, no change of the working folder, the folder must exist (and Open: the
    // file too). Replacing is asked by the app (the song goes into a folder of its own).
    const EXPLORER: u32 = 0x0008_0000;
    const NOCHANGEDIR: u32 = 0x8;
    const PATHMUSTEXIST: u32 = 0x800;
    const FILEMUSTEXIST: u32 = 0x1000;
    let mut ofn = OpenFileName {
        size: std::mem::size_of::<OpenFileName>() as u32,
        owner,
        instance: 0,
        filter: filter.as_ptr(),
        custom_filter: std::ptr::null_mut(),
        max_custom_filter: 0,
        filter_index: 1,
        file: file.as_mut_ptr(),
        max_file: file.len() as u32,
        file_title: std::ptr::null_mut(),
        max_file_title: 0,
        initial_dir: dir.as_ptr(),
        title: title.as_ptr(),
        flags: EXPLORER | NOCHANGEDIR | PATHMUSTEXIST | if save { 0 } else { FILEMUSTEXIST },
        file_offset: 0,
        file_extension: 0,
        default_ext: ext.as_ptr(),
        custom_data: 0,
        hook: std::ptr::null(),
        template_name: std::ptr::null(),
        reserved_ptr: std::ptr::null(),
        reserved: 0,
        flags_ex: 0,
    };
    // SAFETY: `ofn` and every buffer it points to live across the call; `file` is as long as
    // `max_file` says.
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok == 0 {
        return None;
    }
    let n = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(PathBuf::from(std::ffi::OsString::from_wide(&file[..n])))
}

/// A question in a message box over `owner`; the button pressed (IDYES 6, IDNO 7, IDCANCEL 2).
fn ask_box(owner: isize, text: &str, kind: u32) -> i32 {
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    let (text, title) = (wide(text), wide("Ripple Workspace"));
    // SAFETY: both strings are NUL-terminated UTF-16; `owner` is the app's window (or 0).
    unsafe { MessageBoxW(owner as *mut _, text.as_ptr(), title.as_ptr(), kind) }
}
const MB_YESNO: u32 = 0x4;
const MB_YESNOCANCEL: u32 = 0x3;
const MB_ICONWARNING: u32 = 0x30;
const IDYES: i32 = 6;
const IDNO: i32 = 7;

/// The page's Save: where it goes (the open project, or the Save window's choice) and the
/// media that folder (or the one it copies) has, so the page leaves their audio out. Run on
/// the event loop; the lock isn't held while a window is up (the page's requests go on).
fn save_target(files: &Mutex<SongFiles>, owner: isize, save_as: bool, title: &str) -> Value {
    let (current, name) = {
        let f = files.lock().unwrap();
        (f.current.clone(), f.name.clone())
    };
    let answer = |song: &SongFile, from: Option<&Path>| {
        let mut media = project::media_ids(&song.dir);
        if let Some(from) = from {
            media.extend(project::media_ids(from));
        }
        media.sort();
        media.dedup();
        json!({ "type": "savetarget", "path": song.file.to_string_lossy(), "name": song.name(), "media": media })
    };
    if let (false, Some(cur)) = (save_as, current.as_ref()) {
        files.lock().unwrap().pending = Some((cur.clone(), None));
        return answer(cur, None);
    }
    // Save As copies the open project; a first save the song's folder (its exports, versions,
    // patches made before it was saved).
    let from = match &current {
        Some(c) => Some(c.dir.clone()),
        None => Some(project::song_dir(None, &projects_dir(), title)).filter(|d| d.is_dir()),
    };
    let suggested = if save_as && !name.is_empty() {
        format!("{} copy", project::suggested_name(&name))
    } else {
        project::suggested_name(title)
    };
    let start = current
        .as_ref()
        .and_then(|c| c.dir.parent().map(Path::to_path_buf))
        .unwrap_or_else(projects_at);
    let Some(chosen) = file_dialog(owner, true, &start, &suggested) else {
        return json!({ "type": "savetarget", "cancelled": true });
    };
    let Some(target) = project::plan(&chosen) else {
        return json!({ "type": "savetarget", "error": "the song needs a name" });
    };
    if target.replaces && current.as_ref() != Some(&target.song) {
        let q = format!(
            "\u{201c}{}\u{201d} is already saved there. Replace it with this song?",
            target.song.file.display()
        );
        if ask_box(owner, &q, MB_YESNO | MB_ICONWARNING) != IDYES {
            return json!({ "type": "savetarget", "cancelled": true });
        }
    }
    let a = answer(&target.song, from.as_deref());
    files.lock().unwrap().pending = Some((target.song, from));
    a
}

/// The page's Open: the Open window, then the song read (its media from its project folder)
/// and kept for GET /song.
fn open_song(files: &Mutex<SongFiles>, owner: isize, log: &Log) -> Value {
    let start = {
        let f = files.lock().unwrap();
        f.current
            .as_ref()
            .and_then(|c| c.dir.parent().map(Path::to_path_buf))
    }
    .unwrap_or_else(projects_at);
    let Some(chosen) = file_dialog(owner, false, &start, "") else {
        return json!({ "type": "opensong", "cancelled": true });
    };
    open_file(files, &chosen, log)
}

/// A song file read for the page (the Open window's choice, or a .ripple opened from Explorer):
/// its project's media put back from its Media folder ([`project::open`]), the text kept for
/// GET /song, and its project remembered so Save writes back there once the page has it open.
fn open_file(files: &Mutex<SongFiles>, chosen: &Path, log: &Log) -> Value {
    match project::open(chosen) {
        Ok(o) => {
            log.add(format!(
                "song: opened {}{}",
                chosen.display(),
                if o.missing.is_empty() {
                    String::new()
                } else {
                    format!(" ({} media missing)", o.missing.len())
                }
            ));
            let name = chosen
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut f = files.lock().unwrap();
            f.opened = Some(o.text);
            // The page names it once the song is open (its doc message): then it is current.
            f.last = o.project.clone();
            json!({ "type": "opensong", "path": chosen.to_string_lossy(), "name": name, "project": o.project.is_some(), "missing": o.missing })
        }
        Err(e) => json!({ "type": "opensong", "error": e }),
    }
}

/// A JSON list of names (MIDI inputs), skipping anything else.
fn names_of(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The buffer size saved last time, if it is one we offer.
fn saved_buffer() -> u32 {
    read_settings()["buffer"]
        .as_u64()
        .map(|b| b as u32)
        .filter(|b| BUFFERS.contains(b))
        .unwrap_or(BUFFER)
}

enum UserEvent {
    /// About 30 times a second: status to the page, freeing, driver resets.
    Tick,
    /// An answer for the page.
    Reply(Value),
    /// Open a plug-in's own window: track, slot.
    Editor(usize, i32),
    /// A plug-in asked for its window to be this size.
    Resize(WindowId, i32, i32),
    /// The page asked for another buffer size.
    Buffer(u32),
    /// The page asked for another device, by key (an ASIO driver's name, `WASAPI: …`).
    Device(String),
    /// The page asked for the devices to be listed again (Refresh).
    ListDevices,
    /// The page asked to close the device and open it again (Restart audio).
    RestartAudio,
    /// The page switched these MIDI inputs off (and every other on).
    MidiOff(Vec<String>),
    /// The page asked to add a folder to the browser's Places (the folder picker).
    AddPlace,
    /// An export finished rendering: its frames (left then right) wait at GET /render; or why
    /// it didn't (a real-time render cancelled, or without an interface).
    Rendered(Result<usize, String>),
    /// An export's song is being built: the next few of its messages (plug-ins load here).
    OfflineStep,
    /// The page's Report a problem asked for the app's part (report.rs).
    Report,
    /// The page's Save (Save As: true) with the song's title: where it goes.
    SaveTarget(bool, String),
    /// The page's Open: the Open window.
    OpenSong,
    /// The title bar changed (the song's name, unsaved changes).
    Doc,
    /// The page saved on the way out: close.
    Close,
}

/// A plug-in's window: the host window and the plug-in's view inside it.
struct EditorWindow {
    // The view goes before the window it lives in.
    editor: ripple_native::ripple_vst3::Editor,
    window: Window,
    key: (usize, i32),
}

/// Shows a message box with what went wrong (there is no console).
/// Whether a window the page asks for is one of its panel windows: an empty one (about:blank),
/// which the page fills with a panel (app/web/lite/detach.js).
pub fn panel_window(url: &str) -> bool {
    matches!(url, "" | "about:blank")
}

pub fn fail(msg: &str) {
    let text: Vec<u16> = format!("{msg}\0").encode_utf16().collect();
    let title: Vec<u16> = "Ripple Workspace\0".encode_utf16().collect();
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(
            hwnd: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    // SAFETY: both strings are NUL-terminated UTF-16.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
    }
}

/// The folder holding `app/web` and `core`: next to the exe (`web/`) when installed, or the
/// repository when run from a build.
fn web_root() -> Result<PathBuf, String> {
    if let Some(p) = std::env::var_os("RIPPLE_WEB") {
        return Ok(PathBuf::from(p));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    for dir in exe.ancestors().skip(1) {
        for root in [dir.join("web"), dir.to_path_buf()] {
            if root.join("app/web/index.html").is_file() && root.join("core").is_dir() {
                return Ok(root);
            }
        }
    }
    Err(
        "Ripple Workspace's page is missing: keep the web folder next to ripple-workspace.exe"
            .into(),
    )
}

fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" | "briktion" | "ripple" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn respond(status: StatusCode, kind: &str, body: Vec<u8>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, kind)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Cow::Owned(body))
        .expect("a valid response")
}

/// Reads `[frames: u32][left: f32 × frames][right: f32 × frames]`, little-endian.
pub fn read_sample(body: &[u8]) -> Option<(Vec<f32>, Vec<f32>)> {
    let n = u32::from_le_bytes(body.get(..4)?.try_into().ok()?) as usize;
    let floats = body.get(4..4 + 8 * n)?;
    let f = |b: &[u8]| {
        b.as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect::<Vec<f32>>()
    };
    Some((f(&floats[..4 * n]), f(&floats[4 * n..])))
}

/// Writes takes as `[count: u32]` then per take `[track: u32][start: f64][frames: u32][left][right]`.
fn write_takes(takes: &[ripple_engine::Recording]) -> Vec<u8> {
    let mut out = (takes.len() as u32).to_le_bytes().to_vec();
    for t in takes {
        out.extend_from_slice(&(t.track as u32).to_le_bytes());
        out.extend_from_slice(&(t.start as f64).to_le_bytes());
        let n = t.sample.frames() as usize;
        out.extend_from_slice(&(n as u32).to_le_bytes());
        for ch in [&t.sample.left, &t.sample.right] {
            for x in &ch[..n] {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    out
}

/// [`write_takes`], then `[length: u32]` and `about` as JSON: what the recording lost and why
/// (a page that doesn't read it stops after the takes).
fn write_takes_with(takes: &[ripple_engine::Recording], about: &Value) -> Vec<u8> {
    let mut out = write_takes(takes);
    let text = about.to_string().into_bytes();
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(&text);
    out
}

/// Separate to Stems (ripple_plugin_stems::jobs): GET /stems/model says whether Demucs is here
/// yet; POST /stems?quality=&from=&to= with a recording (as POST /sample's body) starts a
/// separation (only frames from..to of the stems kept, when given) and answers its job; GET /stems?job= its progress; GET /stems/result?job= its four stems (once);
/// DELETE /stems?job= cancels it.
fn stems_route(
    jobs: &ripple_plugin_stems::jobs::Jobs,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
) -> Response<Cow<'static, [u8]>> {
    use ripple_plugin_stems::demucs::Quality;
    let json = |v: Value| {
        respond(
            StatusCode::OK,
            "application/json",
            v.to_string().into_bytes(),
        )
    };
    let gone = || {
        respond(
            StatusCode::NOT_FOUND,
            "text/plain",
            b"no such separation".to_vec(),
        )
    };
    let job = places::query_param(query, "job")
        .and_then(|j| j.parse::<u64>().ok())
        .unwrap_or(0);
    match (method, path) {
        ("GET", "/stems/model") => json(ripple_plugin_stems::jobs::model_status()),
        ("POST", "/stems") => match read_sample(body) {
            Some((l, r)) => {
                let q = Quality::parse(&places::query_param(query, "quality").unwrap_or_default());
                let frame = |k| places::query_param(query, k).and_then(|v| v.parse::<usize>().ok());
                let keep = ripple_plugin_stems::jobs::part(frame("from"), frame("to"));
                json(json!({ "job": jobs.start_part(l, r, q, keep) }))
            }
            None => respond(
                StatusCode::BAD_REQUEST,
                "text/plain",
                b"bad recording".to_vec(),
            ),
        },
        ("GET", "/stems") => jobs.status(job).map_or_else(gone, json),
        ("GET", "/stems/result") => jobs.take(job).map_or_else(gone, |b| {
            respond(StatusCode::OK, "application/octet-stream", b)
        }),
        ("DELETE", "/stems") => {
            jobs.cancel(job);
            json(json!({}))
        }
        _ => gone(),
    }
}

pub fn run() -> Result<(), String> {
    let root = web_root()?;
    let (backend, engine) = Backend::new(config(4096));
    let backend = Arc::new(Mutex::new(backend));
    let buffer = saved_buffer();
    // What the app does with the interface, MIDI and plug-ins, for a problem report.
    let log = Arc::new(Log::default());
    log.add(format!(
        "Ripple Workspace {} starting ({} {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));

    // The interface: the device chosen last time (the first-run flow), else the first that
    // opens of an interface's own ASIO driver, a generic one (ASIO4ALL), then Windows audio
    // (WASAPI); inputs too where there are any. The devices are listed before any is open:
    // ASIO loads one driver at a time (audio_devices.rs).
    let saved_device = audio_devices::Saved::read(&read_settings()).device;
    let listed = audio::list();
    log.add(format!(
        "audio: devices {:?}",
        listed.iter().map(|l| l.choice.key()).collect::<Vec<_>>()
    ));
    let tries =
        audio_devices::startup_tries(saved_device.as_deref(), &listed, audio::main_driver());
    let mut engine = Some(engine);
    let mut opened = Err(audio::NO_DRIVER.to_string());
    // Why a driver didn't open, for the first-run line and the report.
    let mut open_errors: Vec<String> = Vec::new();
    for (choice, record) in tries {
        // An engine that went into a failed attempt is gone with it: a fresh one.
        let e = engine.take().unwrap_or_else(|| {
            let (b, e) = Backend::new(config(4096));
            *backend.lock().unwrap() = b;
            e
        });
        let key = choice.key();
        opened = audio::Audio::start(Some(&key), audio::Options { buffer, record }, e);
        let which = choice.label();
        let how = if record {
            "with inputs"
        } else {
            "outputs only"
        };
        match &opened {
            Ok(a) => {
                log.add(format!(
                    "audio: opened {} at {buffer} frames, {how}",
                    a.device_name()
                ));
                break;
            }
            Err(e) => {
                log.add(format!("audio: {which} ({how}): {e}"));
                if !open_errors.contains(e) {
                    open_errors.push(e.clone());
                }
            }
        }
    }
    let audio = opened.map_err(|e| format!("The audio interface could not be opened: {e}"))?;
    let audio = Arc::new(Mutex::new(audio));

    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // MIDI keyboards, straight into the engine with their timestamps (the page says which
    // tracks hear them, and is told each note for recording and each controller for mapping). If there is no MIDI here, the
    // page's Web MIDI takes over.
    let mut midi_in = {
        let mut b = backend.lock().unwrap();
        let targets = b.midi_targets();
        let mapped = b.midi_mapped();
        let clock = audio.lock().unwrap().shared.clone();
        let notes = proxy.clone();
        let controls = proxy.clone();
        b.live_input().map(|live| {
            midi::MidiInputs::new(
                live,
                targets,
                mapped,
                clock,
                Box::new(move |device, channel, pitch, velocity, t| {
                    let _ = notes.send_event(UserEvent::Reply(json!({
                        "type": "midiin", "device": device, "channel": channel, "pitch": pitch, "velocity": velocity, "t": t
                    })));
                }),
                // Controllers too, for MIDI mapping (kind 0 a CC, 1 bend, 2 pressure), and a
                // note's own expression for recording (3 bend, 4 slide, 5 pressure; `number`
                // its pitch).
                Box::new(move |device, channel, kind, number, value| {
                    use ripple_engine::EventKind as K;
                    let kind = match kind {
                        K::Bend => 1,
                        K::Pressure => 2,
                        K::NoteBend => 3,
                        K::NoteSlide => 4,
                        K::NotePressure => 5,
                        _ => 0,
                    };
                    let _ = controls.send_event(UserEvent::Reply(json!({
                        "type": "midicc", "device": device, "channel": channel, "kind": kind, "number": number, "value": value
                    })));
                }),
            )
        })
    };
    // A grid controller's pads play as notes here too, as the page's table says (surface.rs).
    if let Some(m) = midi_in.as_ref() {
        m.set_pads(backend.lock().unwrap().surface_pads());
    }
    // The inputs switched off last time (the first-run flow) stay off.
    if let Some(m) = midi_in.as_mut() {
        m.set_off(names_of(&read_settings()["midiOff"]));
    }
    let mut midi_ok = midi_in.as_mut().is_some_and(|m| m.refresh().is_ok());
    match midi_in.as_ref() {
        Some(m) if midi_ok => log.add(format!("midi: inputs {:?}", m.inputs())),
        Some(_) => log.add("midi: the inputs couldn't be listed"),
        None => log.add("midi: no native MIDI; the page's Web MIDI takes over"),
    }
    // MIDI clock in: to the page, which follows it (midiclock.js).
    // Each message carries the beat the engine was heard on at its stamp (`beat`, while the
    // transport rolls), so the page's phase lock compares the two at one instant.
    if let Some(m) = midi_in.as_mut() {
        let clock = proxy.clone();
        let status = backend.lock().unwrap().engine_status();
        let shared = audio.lock().unwrap().shared.clone();
        m.on_clock(Box::new(move |device, data, t| {
            let beat = shared.clock.read().and_then(|point| {
                let late = shared
                    .out_latency_ns
                    .load(std::sync::atomic::Ordering::Relaxed) as i64;
                let (rolling, beat) = ripple_native::clock::beat_now(&status, &point, t, late);
                rolling.then_some(beat)
            });
            let _ = clock.send_event(UserEvent::Reply(json!({
                "type": "midiclock", "device": device, "data": data, "t": t, "beat": beat
            })));
        }));
    }
    // MIDI outputs (a grid controller's lights, MIDI clock out) and Ableton Link.
    let sync = {
        let status = backend.lock().unwrap().engine_status();
        let shared = audio.lock().unwrap().shared.clone();
        Arc::new(Mutex::new(sync::Sync::start(
            status,
            shared,
            midi::MidiOutputs::default(),
        )))
    };
    // The External Instrument's MIDI, sent as its frames are heard (ripple_native::external).
    let _external_midi = {
        let shared = audio.lock().unwrap().shared.clone();
        let outputs: Arc<Mutex<dyn ripple_native::external::PortOut>> =
            sync.lock().unwrap().outputs.clone();
        ripple_native::external::MidiSender::start(shared, outputs)
    };
    let sync_ipc = sync.clone();
    let mut ticks: u64 = 0;
    let window = crate::icon::with_icon(WindowBuilder::new())
        .with_title("Ripple Workspace")
        .with_inner_size(tao::dpi::LogicalSize::new(1600.0, 960.0))
        .with_maximized(true)
        .build(&event_loop)
        .map_err(|e| e.to_string())?;

    let files = root.clone();
    // The browser's Places: shared by the IPC (listing), the protocol (reading files) and the
    // event loop (the folder picker adds to it).
    let place_list: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(saved_places()));
    let places_proto = place_list.clone();
    let places_ipc = place_list.clone();
    let b_proto = backend.clone();
    let b_ipc = backend.clone();
    let reply = proxy.clone();
    // An export: the song being built (a few messages per turn of the event loop, so the window
    // keeps running while its plug-ins load), then the offline song (its plug-ins' control
    // halves stay on this thread until the render is done), and the render waiting for the
    // page's master passes and GET /render (see ripple_native::export).
    // (the song, its frames, whether it renders in real time through the interface)
    type Build = std::rc::Rc<std::cell::RefCell<Option<(OfflineBuild, u64, bool)>>>;
    let building: Build = Default::default();
    let building_ipc = building.clone();
    let offline: std::rc::Rc<std::cell::RefCell<Option<Backend>>> = Default::default();
    let offline_ipc = offline.clone();
    let rendered: Arc<Mutex<Option<Rendered>>> = Default::default();
    // Cancel for a real-time render (the page's "rendercancel").
    let render_cancel: Arc<AtomicBool> = Default::default();
    let cancel_ipc = render_cancel.clone();
    let cancel_loop = render_cancel.clone();
    // An export's stems, rendered with it in one pass, each fetched once (GET /stem?i=k).
    let stems: Arc<Mutex<Vec<Option<Rendered>>>> = Default::default();
    let stems_proto = stems.clone();
    let stems_loop = stems.clone();
    let stems_ipc = stems.clone();
    let rendered_proto = rendered.clone();
    let rendered_ipc = rendered.clone();
    let rendered_loop = rendered.clone();
    // Separate to Stems: Demucs through ONNX Runtime on this machine, a job per recording.
    let stem_jobs = Arc::new(ripple_plugin_stems::jobs::Jobs::default());
    let log_proto = log.clone();
    // A .ripple file opened from Explorer: the page asks for it at start (GET /launch, once).
    let launch_path = std::env::current_dir()
        .ok()
        .and_then(|cwd| crate::launch::song_arg(std::env::args_os().skip(1), &cwd));
    if let Some(p) = &launch_path {
        log.add(format!("song: opening {} (given at start)", p.display()));
    }
    let launch_proto = Mutex::new(launch_path.clone());
    let open_now = {
        let a = audio.lock().unwrap();
        (a.device_name(), a.route())
    };
    let audio_proto = audio.clone();
    let song_files: Arc<Mutex<SongFiles>> = Default::default();
    let files_proto = song_files.clone();
    let files_ipc = song_files.clone();
    let webview = WebViewBuilder::new()
        .with_initialization_script(format!(
            "window.__RIPPLE_NATIVE__ = {};",
            json!({
                "buffer": buffer,
                "buffers": BUFFERS,
                // The devices there are (keys) and the one open (the first-run flow picks);
                // the list with each one's driver, and where the sound goes.
                "devices": devices_json(&listed).0,
                "deviceList": devices_json(&listed).1,
                "device": open_now.0,
                "route": open_now.1,
                // The driver asked for (last time's), and why any didn't open: the first-run
                // line says so when another is in use.
                "wanted": saved_device,
                "openErrors": open_errors,
                // The song given on the command line (a .ripple file opened from Explorer).
                "openPath": launch_path.as_ref().map(|p| p.to_string_lossy()),
            })
        ))
        .with_custom_protocol("ripple".into(), move |_id, req: Request<Vec<u8>>| {
            let path = req.uri().path().to_string();
            match (req.method().as_str(), path.as_str()) {
                ("GET", "/launch") => match launch_proto.lock().unwrap().take() {
                    // The song given on the command line, opened once as the Open window opens
                    // one (its media from its project's Media folder): the answer is the Open
                    // window's, and the text follows from GET /song.
                    Some(p) => respond(
                        StatusCode::OK,
                        "application/json",
                        open_file(&files_proto, &p, &log_proto).to_string().into_bytes(),
                    ),
                    None => respond(StatusCode::NOT_FOUND, "text/plain", b"no song was given".to_vec()),
                },
                ("POST", "/sample") => match read_sample(req.body()) {
                    Some((l, r)) => {
                        let id = b_proto.lock().unwrap().add_sample(l, r);
                        respond(
                            StatusCode::OK,
                            "application/json",
                            json!({ "id": id }).to_string().into_bytes(),
                        )
                    }
                    None => respond(
                        StatusCode::BAD_REQUEST,
                        "text/plain",
                        b"bad sample".to_vec(),
                    ),
                },
                ("GET", "/render") => respond(
                    StatusCode::OK,
                    "application/octet-stream",
                    rendered_proto
                        .lock()
                        .unwrap()
                        .take()
                        .map(Rendered::into_bytes)
                        .unwrap_or_default(),
                ),
                ("GET", "/stem") => {
                    let i = req
                        .uri()
                        .query()
                        .and_then(|q| places::query_param(q, "i"))
                        .and_then(|i| i.parse::<usize>().ok())
                        .unwrap_or(usize::MAX);
                    let bytes = stems_proto
                        .lock()
                        .unwrap()
                        .get_mut(i)
                        .and_then(Option::take)
                        .map(Rendered::into_bytes)
                        .unwrap_or_default();
                    respond(StatusCode::OK, "application/octet-stream", bytes)
                }
                ("POST", "/export") => {
                    // An export's encoded file, written into the song's Exports folder (or a
                    // frozen track's recording into its Frozen folder).
                    let q = req.uri().query().unwrap_or("");
                    let song = places::query_param(q, "song").unwrap_or_default();
                    let name = places::query_param(q, "name").unwrap_or_default();
                    let folder = places::query_param(q, "folder").unwrap_or_else(|| "Exports".into());
                    let dir = files_proto.lock().unwrap().song_dir(&song);
                    let written = folder_path(&dir, &folder, &name)
                        .ok_or_else(|| "a file name is needed".to_string())
                        .and_then(|p| write_export(&p, req.body()).map_err(|e| e.to_string()));
                    match written {
                        Ok(p) => respond(
                            StatusCode::OK,
                            "application/json",
                            json!({ "path": p.to_string_lossy() }).to_string().into_bytes(),
                        ),
                        Err(e) => respond(StatusCode::INTERNAL_SERVER_ERROR, "text/plain", e.into_bytes()),
                    }
                }
                (method @ ("GET" | "PUT" | "DELETE"), "/project") => {
                    // A file of the song's own folder the page keeps by name (its versions):
                    // GET lists the folder (no name) or reads a file, PUT writes one, DELETE
                    // removes one.
                    let q = req.uri().query().unwrap_or("");
                    let song = places::query_param(q, "song").unwrap_or_default();
                    let folder = places::query_param(q, "folder").unwrap_or_default();
                    let name = places::query_param(q, "name");
                    let dir = files_proto.lock().unwrap().song_dir(&song);
                    let path = name.as_deref().and_then(|n| folder_path(&dir, &folder, n));
                    let done = match (method, path) {
                        ("GET", None) if name.is_none() => Ok(json!(list_folder(&dir, &folder))
                            .to_string()
                            .into_bytes()),
                        ("GET", Some(p)) => std::fs::read(p).map_err(|e| e.to_string()),
                        ("PUT", Some(p)) => write_project(&p, req.body()).map(|_| Vec::new()).map_err(|e| e.to_string()),
                        ("DELETE", Some(p)) => std::fs::remove_file(p).map(|_| Vec::new()).map_err(|e| e.to_string()),
                        _ => Err("a file name in one of the song's folders is needed".to_string()),
                    };
                    match done {
                        Ok(bytes) => respond(StatusCode::OK, "application/octet-stream", bytes),
                        Err(e) => respond(StatusCode::NOT_FOUND, "text/plain", e.into_bytes()),
                    }
                }
                ("POST", "/save") => {
                    // The song's text, written where the page's Save said (savetarget): its
                    // project folder with its media (ripple_native::project).
                    let mut f = files_proto.lock().unwrap();
                    let Some((song, from)) = f.pending.clone() else {
                        return respond(StatusCode::BAD_REQUEST, "text/plain", b"no save was asked for".to_vec());
                    };
                    let text = String::from_utf8_lossy(req.body());
                    match project::save(&song, &text, from.as_deref()) {
                        Ok(s) => {
                            log_proto.add(format!(
                                "song: saved {} ({} media written, {} kept, {} files copied)",
                                song.file.display(), s.written, s.kept, s.copied
                            ));
                            if let Some(at) = song.dir.parent() {
                                write_setting("projectsAt", json!(at.to_string_lossy()));
                            }
                            f.pending = None;
                            f.current = Some(song.clone());
                            f.last = Some(song.clone());
                            respond(
                                StatusCode::OK,
                                "application/json",
                                json!({ "path": song.file.to_string_lossy(), "name": song.name(), "dir": song.dir.to_string_lossy(), "written": s.written, "kept": s.kept, "copied": s.copied })
                                    .to_string()
                                    .into_bytes(),
                            )
                        }
                        Err(SaveError::Missing(ids)) => respond(
                            StatusCode::CONFLICT,
                            "application/json",
                            json!({ "missing": ids }).to_string().into_bytes(),
                        ),
                        Err(e) => {
                            log_proto.add(format!("song: saving {} failed: {e}", song.file.display()));
                            respond(StatusCode::INTERNAL_SERVER_ERROR, "text/plain", e.to_string().into_bytes())
                        }
                    }
                }
                ("GET", "/song") => match files_proto.lock().unwrap().opened.take() {
                    // A song the Open window read, with its media inline (once).
                    Some(text) => respond(StatusCode::OK, "application/json", text.into_bytes()),
                    None => respond(StatusCode::NOT_FOUND, "text/plain", b"no song was opened".to_vec()),
                },
                ("GET", "/file") => {
                    // A file from one of the browser's Places, for importing (copied into the
                    // song) or previewing.
                    let path = req
                        .uri()
                        .query()
                        .and_then(|q| places::query_param(q, "path"))
                        .unwrap_or_default();
                    let list = places_proto.lock().unwrap().clone();
                    match places::read_audio(Path::new(&path), &list) {
                        Ok(bytes) => respond(StatusCode::OK, "application/octet-stream", bytes),
                        Err(e) => respond(StatusCode::FORBIDDEN, "text/plain", e.into_bytes()),
                    }
                }
                (method, "/stems" | "/stems/model" | "/stems/result") => {
                    stems_route(&stem_jobs, method, &path, req.uri().query().unwrap_or(""), req.body())
                }
                ("POST", "/report") => {
                    // A problem report the page made (report.js): saved in Documents\Ripple
                    // Workspace\Problem reports and shown in Explorer. Nothing is sent anywhere.
                    let name = req
                        .uri()
                        .query()
                        .and_then(|q| places::query_param(q, "name"))
                        .unwrap_or_default();
                    let written = report::report_path(&projects_dir(), &name)
                        .ok_or_else(|| "a report needs a name".to_string())
                        .and_then(|p| write_export(&p, req.body()).map_err(|e| e.to_string()));
                    match written {
                        Ok(p) => {
                            log_proto.add(format!("report: saved {}", p.display()));
                            show_in_explorer(&p);
                            respond(
                                StatusCode::OK,
                                "application/json",
                                json!({ "path": p.to_string_lossy() }).to_string().into_bytes(),
                            )
                        }
                        Err(e) => respond(StatusCode::INTERNAL_SERVER_ERROR, "text/plain", e.into_bytes()),
                    }
                }
                ("GET", "/takes") => {
                    // `end=1`: recording ends here and now, and the takes come back whole
                    // whatever order the page's messages arrive in (gaps-found 5); with what
                    // the recording lost and why, in words.
                    let end = req
                        .uri()
                        .query()
                        .and_then(|q| places::query_param(q, "end"))
                        .is_some_and(|v| v == "1");
                    let (device, inputs) = {
                        let a = audio_proto.lock().unwrap();
                        let open = if a.options.record { a.shared.in_channels.load(Ordering::Relaxed) as usize } else { 0 };
                        (a.device_name(), open)
                    };
                    let mut b = b_proto.lock().unwrap();
                    let takes = if end { b.finish_takes() } else { b.take_takes() };
                    let report = b.take_report();
                    let note = ripple_native::recording::take_note(
                        report,
                        &device,
                        inputs,
                        &b.armed_inputs(),
                        &[],
                    );
                    drop(b);
                    if let Some(n) = &note {
                        log_proto.add(format!("recording: {n}"));
                    }
                    let about = json!({ "dropped": report.dropped, "missed": report.missed, "note": note });
                    respond(
                        StatusCode::OK,
                        "application/octet-stream",
                        write_takes_with(&takes, &about),
                    )
                }
                (_, p) => {
                    let rel = p.trim_start_matches('/');
                    let file = files.join(rel);
                    // Only what is inside the web folder.
                    let inside = file
                        .canonicalize()
                        .ok()
                        .zip(files.canonicalize().ok())
                        .is_some_and(|(f, r)| f.starts_with(r));
                    match std::fs::read(&file) {
                        Ok(bytes) if inside => respond(StatusCode::OK, mime(&file), bytes),
                        _ => respond(StatusCode::NOT_FOUND, "text/plain", b"not found".to_vec()),
                    }
                }
            }
        })
        .with_ipc_handler(move |req: Request<String>| {
            // Plug-in windows are made on the event loop, which owns the windows.
            if let Ok(v) = serde_json::from_str::<Value>(req.body()) {
                if sync_ipc.lock().is_ok_and(|mut s| s.handle(&v)) {
                    return;
                }
                if v["type"] == "audiodevice" {
                    let name = v["name"].as_str().unwrap_or("").to_string();
                    let _ = reply.send_event(UserEvent::Device(name));
                    return;
                }
                if v["type"] == "audiodevices" {
                    // Refresh: the devices listed again (an interface plugged in since).
                    let _ = reply.send_event(UserEvent::ListDevices);
                    return;
                }
                if v["type"] == "restartaudio" {
                    let _ = reply.send_event(UserEvent::RestartAudio);
                    return;
                }
                if v["type"] == "midiinputs" {
                    let _ = reply.send_event(UserEvent::MidiOff(names_of(&v["off"])));
                    return;
                }
                if v["type"] == "buffer" {
                    let frames = v["frames"].as_u64().unwrap_or(0) as u32;
                    if BUFFERS.contains(&frames) {
                        let _ = reply.send_event(UserEvent::Buffer(frames));
                    }
                    return;
                }
                // The browser's Places: listed here, added with the folder picker on the
                // event loop (it owns the window the picker sits over).
                match v["type"].as_str() {
                    Some("places") => {
                        let list = places_ipc.lock().unwrap().clone();
                        let _ = reply
                            .send_event(UserEvent::Reply(places_answer("places", &list, None)));
                        return;
                    }
                    Some("removeplace") => {
                        let mut list = places_ipc.lock().unwrap();
                        let gone = PathBuf::from(v["path"].as_str().unwrap_or(""));
                        list.retain(|p| *p != gone);
                        save_places(&list);
                        let _ = reply
                            .send_event(UserEvent::Reply(places_answer("places", &list, None)));
                        return;
                    }
                    Some("pdopen") => {
                        // A patch device's patch, opened in Pd (whatever opens .pd files)
                        // from the song's Patches folder, for editing; the page reads it back.
                        let song = v["song"].as_str().unwrap_or("");
                        let name = v["name"].as_str().unwrap_or("");
                        let dir = files_ipc.lock().unwrap().song_dir(song);
                        let answer = match folder_path(&dir, "Patches", name) {
                            Some(p) if p.is_file() => match open_with_system(&p) {
                                Ok(()) => json!({ "type": "pdopen", "path": p.to_string_lossy() }),
                                Err(e) => json!({ "type": "pdopen", "error": e.to_string() }),
                            },
                            _ => json!({ "type": "pdopen", "error": "the patch isn't in the song's Patches folder" }),
                        };
                        let _ = reply.send_event(UserEvent::Reply(answer));
                        return;
                    }
                    Some("addplace") => {
                        let _ = reply.send_event(UserEvent::AddPlace);
                        return;
                    }
                    // Save, Save As and Open: the file windows sit over the main window, on
                    // the event loop.
                    Some("savetarget") => {
                        let title = v["title"].as_str().unwrap_or("").to_string();
                        let _ = reply.send_event(UserEvent::SaveTarget(v["as"].as_bool().unwrap_or(false), title));
                        return;
                    }
                    Some("opensong") => {
                        let _ = reply.send_event(UserEvent::OpenSong);
                        return;
                    }
                    Some("doc") => {
                        // The title bar, and which saved song the page has open: none (a new
                        // song, or one from anywhere else) saves nowhere until asked where.
                        let mut f = files_ipc.lock().unwrap();
                        f.name = v["name"].as_str().unwrap_or("").to_string();
                        f.dirty = v["dirty"].as_bool().unwrap_or(false);
                        let file = v["file"].as_str().map(PathBuf::from);
                        f.current = match file {
                            Some(p) => f.last.clone().filter(|l| l.file == p),
                            None => None,
                        };
                        let _ = reply.send_event(UserEvent::Doc);
                        return;
                    }
                    Some("close") => {
                        let _ = reply.send_event(UserEvent::Close);
                        return;
                    }
                    Some("listdir") => {
                        let list = places_ipc.lock().unwrap().clone();
                        let answer = places::list_answer(v["path"].as_str().unwrap_or(""), &list);
                        let _ = reply.send_event(UserEvent::Reply(answer));
                        return;
                    }
                    _ => {}
                }
                if v["type"] == "report" {
                    let _ = reply.send_event(UserEvent::Report);
                    return;
                }
                if v["type"] == "rendercancel" {
                    cancel_ipc.store(true, Ordering::Relaxed);
                    return;
                }
                if v["type"] == "render" {
                    // An export through this engine (with the plug-ins): built here, rendered
                    // on its own thread, then fetched from /render.
                    let frames = v["frames"].as_u64().unwrap_or(0);
                    let messages: Vec<Msg> = v["messages"]
                        .as_array()
                        .map(|l| {
                            l.iter()
                                .filter_map(|m| serde_json::from_value(m.clone()).ok())
                                .collect()
                        })
                        .unwrap_or_default();
                    let start = v["start"].as_u64().unwrap_or(0);
                    // A song with a device that hears the interface (External, CV In) plays
                    // through it in real time (ripple_native::export::render_realtime).
                    let realtime = v["realtime"].as_bool().unwrap_or(false);
                    let stem_lanes: Vec<usize> = v["stems"]
                        .as_array()
                        .map(|l| l.iter().filter_map(|x| x.as_u64().map(|x| x as usize)).collect())
                        .unwrap_or_default();
                    if offline_ipc.borrow().is_some() || building_ipc.borrow().is_some() {
                        // One at a time: replacing a render's song would drop its plug-ins'
                        // control halves while their audio halves still run.
                        let _ = reply.send_event(UserEvent::Reply(
                            json!({ "type": "render", "error": "an export is already rendering" }),
                        ));
                        return;
                    }
                    // The live backend's lock only for what the export shares with it (its
                    // audio, by reference): not while the plug-ins load.
                    let parts = b_ipc.lock().unwrap().offline_parts();
                    *rendered_ipc.lock().unwrap() = None;
                    stems_ipc.lock().unwrap().clear();
                    let build = OfflineBuild::new(parts, messages, start).with_stems(stem_lanes);
                    let build = if realtime { build.realtime() } else { build };
                    cancel_ipc.store(false, Ordering::Relaxed);
                    *building_ipc.borrow_mut() = Some((build, frames, realtime));
                    let _ = reply.send_event(UserEvent::OfflineStep);
                    return;
                }
                if v["type"] == "masterpass" {
                    // A pass over the kept render, on its own thread: through a master chain
                    // (measured only, or kept), or normalized. Only the measure goes back.
                    let answer = |v: Value| {
                        let _ = reply.send_event(UserEvent::Reply(v));
                    };
                    if offline_ipc.borrow().is_some() || building_ipc.borrow().is_some() {
                        return answer(
                            json!({ "type": "masterpass", "error": "the export is still rendering" }),
                        );
                    }
                    let Some(mut r) = rendered_ipc.lock().unwrap().take() else {
                        return answer(
                            json!({ "type": "masterpass", "error": "no export is waiting" }),
                        );
                    };
                    let chain: Vec<Msg> = v["chain"]
                        .as_array()
                        .map(|l| {
                            l.iter()
                                .filter_map(|m| serde_json::from_value(m.clone()).ok())
                                .collect()
                        })
                        .unwrap_or_default();
                    let keep = v["keep"].as_bool().unwrap_or(false);
                    let normalize = v["normalize"].as_bool().unwrap_or(false);
                    let (proxy, out) = (reply.clone(), rendered_ipc.clone());
                    std::thread::spawn(move || {
                        let m = if normalize {
                            let m = r.measure();
                            r.normalize(m)
                        } else if chain.is_empty() {
                            r.measure()
                        } else {
                            r.master_pass(chain, keep)
                        };
                        *out.lock().unwrap() = Some(r);
                        // Too quiet or short to measure (-inf) goes as null.
                        let _ = proxy.send_event(UserEvent::Reply(json!({
                            "type": "masterpass", "lufs": m.lufs, "truePeak": m.true_peak, "peak": m.peak
                        })));
                    });
                    return;
                }
                if v["type"] == "editor" {
                    let track = v["track"].as_u64().unwrap_or(0) as usize;
                    let slot = v["slot"].as_i64().unwrap_or(0) as i32;
                    let _ = reply.send_event(UserEvent::Editor(track, slot));
                    return;
                }
            }
            let Ok(msg) = serde_json::from_str::<Msg>(req.body()) else {
                return;
            };
            if let Some(answer) = b_ipc.lock().unwrap().handle(msg) {
                let _ = reply.send_event(UserEvent::Reply(answer));
            }
        })
        .with_url("http://ripple.localhost/app/web/index.html")
        // The page's own panel windows (the mixer, devices or browser on another screen:
        // app/web/lite/detach.js) are empty windows it fills itself; WebView2 makes them as
        // windows of its own, sharing the page's process. Nothing else opens a window.
        .with_new_window_req_handler(|url, _features| {
            if panel_window(&url) {
                wry::NewWindowResponse::Allow
            } else {
                wry::NewWindowResponse::Deny
            }
        })
        .with_devtools(cfg!(debug_assertions))
        .build(&window)
        .map_err(|e| format!("WebView2 could not start: {e}"))?;

    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(33));
        if proxy.send_event(UserEvent::Tick).is_err() {
            break;
        }
    });

    let main_hwnd = window.hwnd();
    let resize = event_loop.create_proxy();
    let steps = event_loop.create_proxy();
    let mut editors: HashMap<WindowId, EditorWindow> = HashMap::new();
    // The buffer the driver actually runs at, measured from its callbacks.
    let mut meter = FrameMeter::default();
    // The driver's dropouts and resets as last logged, so the log says when they grow.
    let (mut logged_late, mut logged_resets) = (0u64, 0u64);
    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UserEvent::Editor(track, slot)) => {
                // A sandboxed plug-in's window is its sandbox's own, owned by this one (so it
                // stays above it) and placed over it; a second click brings it to the front.
                // If it can't open there, the page offers to run the plug-in in the app.
                let sandboxed = backend
                    .lock()
                    .unwrap()
                    .open_sandboxed_editor(track, slot, main_hwnd);
                if let Some(opened) = sandboxed {
                    if let Err(e) = opened {
                        log.add(format!("plug-in {track}:{slot}: window failed in its sandbox: {e}"));
                        let _ = webview.evaluate_script(&format!(
                            "window.__ripple && window.__ripple({})",
                            json!({ "type": "editorfailed", "track": track, "slot": slot, "message": e })
                        ));
                    }
                    return;
                }
                // One window per plug-in: a second click brings it to the front.
                if let Some(e) = editors.values().find(|e| e.key == (track, slot)) {
                    e.window.set_focus();
                    return;
                }
                let made = crate::icon::with_icon(WindowBuilder::new())
                    .with_title("Plug-in")
                    .with_resizable(false)
                    .with_owner_window(main_hwnd)
                    .with_inner_size(PhysicalSize::new(400, 300))
                    .build(target);
                let Ok(win) = made else { return };
                let id = win.id();
                let proxy = resize.clone();
                let on_resize: Box<dyn Fn(i32, i32)> = Box::new(move |w, h| {
                    let _ = proxy.send_event(UserEvent::Resize(id, w, h));
                });
                // SAFETY: the window is live and this is the UI thread.
                let opened = unsafe {
                    backend.lock().unwrap().open_editor(
                        track,
                        slot,
                        win.hwnd() as *mut std::ffi::c_void,
                        on_resize,
                    )
                };
                match opened {
                    Ok((editor, (w, h), name)) => {
                        win.set_title(&name);
                        win.set_resizable(editor.resizable());
                        win.set_inner_size(PhysicalSize::new(w as u32, h as u32));
                        editors.insert(
                            id,
                            EditorWindow {
                                editor,
                                window: win,
                                key: (track, slot),
                            },
                        );
                    }
                    Err(e) => {
                        log.add(format!("plug-in {track}:{slot}: window failed: {e}"));
                        drop(win);
                        let _ = webview.evaluate_script(&format!(
                            "window.__ripple && window.__ripple({})",
                            json!({ "type": "error", "message": e })
                        ));
                    }
                }
            }
            Event::UserEvent(UserEvent::Device(name)) => {
                let result = audio.lock().unwrap().set_device(&name);
                let (now, route) = {
                    let a = audio.lock().unwrap();
                    (a.device_name(), a.route())
                };
                if result.is_ok() {
                    // Remembered: the next start opens it first.
                    if let Some(path) = settings_path() {
                        let saved = audio_devices::Saved { device: Some(now.clone()), buffer: None };
                        let _ = audio_devices::file::update(&path, |s| saved.write(s));
                    }
                }
                meter.restart();
                log.add(match &result {
                    Ok(Some(n)) => format!("audio: switched to {now}: {n}"),
                    Ok(None) => format!("audio: switched to {now}"),
                    Err(e) => format!("audio: {e}; {now} stays"),
                });
                let answer = json!({ "type": "audiodevice", "name": now, "route": route, "error": result.err() });
                let _ = webview
                    .evaluate_script(&format!("window.__ripple && window.__ripple({answer})"));
            }
            Event::UserEvent(UserEvent::ListDevices) => {
                let listed = audio::list();
                let (keys, list) = devices_json(&listed);
                log.add(format!("audio: devices listed again {keys}"));
                let answer = json!({
                    "type": "audiodevices", "devices": keys, "deviceList": list,
                    "device": audio.lock().unwrap().device_name(),
                });
                let _ = webview
                    .evaluate_script(&format!("window.__ripple && window.__ripple({answer})"));
            }
            Event::UserEvent(UserEvent::RestartAudio) => {
                let result = audio.lock().unwrap().restart();
                let (now, route) = {
                    let a = audio.lock().unwrap();
                    (a.device_name(), a.route())
                };
                meter.restart();
                log.add(match &result {
                    Ok(()) => format!("audio: restarted {now}"),
                    Err(e) => format!("audio: restart failed: {e}"),
                });
                let answer = json!({ "type": "restartaudio", "name": now, "route": route, "error": result.err() });
                let _ = webview
                    .evaluate_script(&format!("window.__ripple && window.__ripple({answer})"));
            }
            Event::UserEvent(UserEvent::MidiOff(off)) => {
                log.add(format!("midi: inputs off {off:?}"));
                write_setting("midiOff", json!(off));
                if let Some(m) = midi_in.as_mut() {
                    m.set_off(off);
                    midi_ok = m.refresh().is_ok();
                }
            }
            Event::UserEvent(UserEvent::Buffer(frames)) => {
                let result = audio.lock().unwrap().set_buffer(frames);
                let now = audio.lock().unwrap().options.buffer;
                if result.is_ok() {
                    write_setting("buffer", json!(frames));
                }
                meter.restart();
                log.add(match &result {
                    Ok(()) => format!("audio: buffer {now} frames"),
                    Err(e) => format!("audio: {frames} frames refused ({e}); {now} stays"),
                });
                let answer = json!({ "type": "buffer", "frames": now, "error": result.err() });
                let _ = webview
                    .evaluate_script(&format!("window.__ripple && window.__ripple({answer})"));
            }
            Event::UserEvent(UserEvent::Resize(id, w, h)) => {
                if let Some(e) = editors.get(&id) {
                    e.window
                        .set_inner_size(PhysicalSize::new(w.max(1) as u32, h.max(1) as u32));
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::Resized(size),
                ..
            } if editors.contains_key(&window_id) => {
                if let Some(e) = editors.get(&window_id) {
                    e.editor.resized(size.width as i32, size.height as i32);
                }
            }
            Event::WindowEvent {
                window_id,
                event: WindowEvent::CloseRequested,
                ..
            } if editors.contains_key(&window_id) => {
                editors.remove(&window_id); // the view is removed, then the window closes
            }
            Event::UserEvent(UserEvent::Tick) => {
                let mut status = {
                    let mut b = backend.lock().unwrap();
                    b.collect();
                    b.status()
                };
                // Keyboards plugged in or out: looked for every two seconds.
                ticks += 1;
                if let Some(m) = midi_in.as_mut() {
                    if ticks.is_multiple_of(60) {
                        midi_ok = m.refresh().is_ok();
                    }
                    status["midi"] = if midi_ok {
                        json!({ "devices": m.count(), "mpe": m.mpe(), "inputs": m.inputs(), "off": m.off() })
                    } else {
                        Value::Null
                    };
                }
                if let Ok(mut a) = audio.lock() {
                    let sh = &a.shared;
                    let ms = |ns: u64| ns as f64 / 1e6;
                    let frames = meter.update(
                        std::time::Instant::now(),
                        sh.callbacks.load(Ordering::Relaxed),
                    );
                    let (late, resets) = (
                        sh.late.load(Ordering::Relaxed),
                        sh.resets.load(Ordering::Relaxed),
                    );
                    if late > logged_late || resets > logged_resets {
                        log.add(format!("audio: {late} dropouts, {resets} driver resets so far"));
                        (logged_late, logged_resets) = (late, resets);
                    }
                    status["audio"] = json!({
                        "buffer": a.options.buffer,
                        // Frames per callback as measured (the driver's own buffer).
                        "frames": frames,
                        "device": a.device_name(),
                        "driver": a.choice.driver.id(),
                        "running": a.running(),
                        "route": a.route(),
                        "inMs": ms(sh.in_latency_ns.load(std::sync::atomic::Ordering::Relaxed)),
                        "outMs": ms(sh.out_latency_ns.load(std::sync::atomic::Ordering::Relaxed)),
                        "late": sh.late.load(std::sync::atomic::Ordering::Relaxed),
                        "outputs": sh.out_channels.load(std::sync::atomic::Ordering::Relaxed),
                        // The interface's inputs by name, for the tracks' input menus and
                        // headers (gaps-found 7): none when it was opened without them.
                        "inputs": ripple_native::recording::inputs_json(
                            &a.device_name(),
                            &[],
                            if a.options.record { sh.in_channels.load(Ordering::Relaxed) as usize } else { 0 },
                        ),
                    });
                    backend
                        .lock()
                        .unwrap()
                        .set_record_offset(a.shared.record_offset());
                    if let Err(e) = a.poll() {
                        log.add(format!("audio: reopening after a driver reset failed: {e}"));
                        let _ = webview.evaluate_script(&format!(
                            "window.__ripple && window.__ripple({})",
                            json!({ "type": "error", "message": e })
                        ));
                    }
                }
                let mut nudge = 0;
                if let Ok(mut s) = sync.lock() {
                    if ticks.is_multiple_of(60) {
                        s.refresh();
                    }
                    status["sync"] = s.status();
                    for e in s.take_events() {
                        let _ = webview
                            .evaluate_script(&format!("window.__ripple && window.__ripple({e})"));
                    }
                    nudge = s.take_nudge();
                }
                // Link's phase lock moves the transport into phase with the session.
                if nudge != 0 {
                    let _ = backend.lock().unwrap().handle(Msg::Nudge {
                        frames: nudge as f64,
                    });
                }
                let _ = webview
                    .evaluate_script(&format!("window.__ripple && window.__ripple({status})"));
            }
            Event::UserEvent(UserEvent::OfflineStep) => {
                // A few milliseconds of the export's song a turn; status and the page's other
                // messages go on in between.
                let done = match building.borrow_mut().as_mut() {
                    Some((b, ..)) => b.step(Duration::from_millis(8)),
                    None => return,
                };
                if !done {
                    let _ = steps.send_event(UserEvent::OfflineStep);
                    return;
                }
                let Some((build, frames, realtime)) = building.borrow_mut().take() else {
                    return;
                };
                let (song, mut engine) = build.finish();
                *offline.borrow_mut() = Some(song);
                let (proxy, out, stem_out, cancel) = (
                    steps.clone(),
                    rendered_loop.clone(),
                    stems_loop.clone(),
                    cancel_loop.clone(),
                );
                std::thread::spawn(move || {
                    let progress = |p: f32| {
                        let _ = proxy.send_event(UserEvent::Reply(
                            json!({ "type": "renderprogress", "p": p }),
                        ));
                    };
                    let done = if realtime {
                        // Played by the audio callback, beside the live song; the engine is
                        // freed on this thread before the event below.
                        render_realtime(engine, frames, progress, &cancel)
                            .map_err(|e| e.message().to_string())
                    } else {
                        let r = render_export_stems(&mut engine, frames, progress);
                        drop(engine); // its plug-ins' audio halves, before their control halves
                        Ok(r)
                    };
                    let done = done.map(|(r, s)| {
                        let n = r.frames();
                        *out.lock().unwrap() = Some(r);
                        *stem_out.lock().unwrap() = s.into_iter().map(Some).collect();
                        n
                    });
                    let _ = proxy.send_event(UserEvent::Rendered(done));
                });
            }
            Event::UserEvent(UserEvent::AddPlace) => {
                let chosen = pick_folder(main_hwnd);
                let mut list = place_list.lock().unwrap();
                let added = chosen.filter(|d| places::add_place(&mut list, d.clone()));
                if added.is_some() {
                    save_places(&list);
                }
                let v = places_answer("addplace", &list, added.as_deref());
                let _ =
                    webview.evaluate_script(&format!("window.__ripple && window.__ripple({v})"));
            }
            Event::UserEvent(UserEvent::SaveTarget(save_as, title)) => {
                let v = save_target(&song_files, main_hwnd, save_as, &title);
                let _ =
                    webview.evaluate_script(&format!("window.__ripple && window.__ripple({v})"));
            }
            Event::UserEvent(UserEvent::OpenSong) => {
                let v = open_song(&song_files, main_hwnd, &log);
                let _ =
                    webview.evaluate_script(&format!("window.__ripple && window.__ripple({v})"));
            }
            Event::UserEvent(UserEvent::Doc) => {
                let title = {
                    let f = song_files.lock().unwrap();
                    project::window_title(&f.name, f.dirty)
                };
                window.set_title(&title);
            }
            Event::UserEvent(UserEvent::Close) => *flow = ControlFlow::Exit,
            Event::UserEvent(UserEvent::Rendered(done)) => {
                offline.borrow_mut().take(); // the export's plug-ins, now their audio is gone
                let v = match done {
                    Ok(frames) => json!({ "type": "render", "frames": frames }),
                    Err(e) => {
                        log.add(format!("export: {e}"));
                        json!({ "type": "render", "error": e })
                    }
                };
                let _ =
                    webview.evaluate_script(&format!("window.__ripple && window.__ripple({v})"));
            }
            Event::UserEvent(UserEvent::Report) => {
                // The app's part of a problem report: its log, the interface as it runs, MIDI,
                // the plug-ins with their sandboxes and late blocks, and its settings.
                let audio_now = audio.lock().map(|a| {
                    let sh = &a.shared;
                    let n = |x: &std::sync::atomic::AtomicU64| x.load(Ordering::Relaxed);
                    let callbacks = n(&sh.callbacks);
                    json!({
                        "driver": a.device_name(),
                        "drivers": audio::device_names().unwrap_or_default(),
                        "route": a.route(),
                        "running": a.running(),
                        "rate": 48_000,
                        "buffer": a.options.buffer,
                        "measuredFrames": meter.frames,
                        "inputs": a.options.record,
                        "inChannels": sh.in_channels.load(Ordering::Relaxed),
                        "outChannels": sh.out_channels.load(Ordering::Relaxed),
                        "inMs": n(&sh.in_latency_ns) as f64 / 1e6,
                        "outMs": n(&sh.out_latency_ns) as f64 / 1e6,
                        "callbacks": callbacks,
                        "meanCallbackMs": n(&sh.busy_ns) as f64 / 1e6 / callbacks.max(1) as f64,
                        "worstCallbackMs": n(&sh.worst_ns) as f64 / 1e6,
                        "dropouts": n(&sh.late),
                        "resets": n(&sh.resets),
                        "inputGaps": n(&sh.input_gaps),
                    })
                });
                let midi_now = midi_in.as_ref().map(|m| {
                    json!({ "inputs": m.inputs(), "off": m.off(), "mpe": m.mpe(), "listed": midi_ok })
                });
                let v = json!({
                    "type": "report",
                    "version": env!("CARGO_PKG_VERSION"),
                    "log": log.lines(),
                    "audio": audio_now.unwrap_or(Value::Null),
                    "midi": midi_now,
                    "sync": sync.lock().map(|s| s.status()).unwrap_or(Value::Null),
                    "plugins": backend.lock().unwrap().plugin_report(),
                    "settings": read_settings(),
                });
                let _ =
                    webview.evaluate_script(&format!("window.__ripple && window.__ripple({v})"));
            }
            Event::UserEvent(UserEvent::Reply(v)) => {
                let _ =
                    webview.evaluate_script(&format!("window.__ripple && window.__ripple({v})"));
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // Unsaved changes: asked first (Save saves, then the page closes the app).
                let (dirty, name) = {
                    let f = song_files.lock().unwrap();
                    (f.dirty, f.name.clone())
                };
                if !dirty {
                    *flow = ControlFlow::Exit;
                    return;
                }
                let q = format!("Save the changes to \u{201c}{name}\u{201d} before closing?");
                match ask_box(main_hwnd, &q, MB_YESNOCANCEL | MB_ICONWARNING) {
                    IDYES => {
                        let _ = webview.evaluate_script(
                            "window.__ripple && window.__ripple({ type: 'saveandclose' })",
                        );
                    }
                    IDNO => *flow = ControlFlow::Exit,
                    _ => {}
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::panel_window;

    #[test]
    fn only_the_pages_own_empty_windows_open() {
        assert!(panel_window("about:blank"));
        assert!(panel_window(""));
        assert!(!panel_window("https://example.com/"));
        assert!(!panel_window("http://ripple.localhost/app/web/index.html"));
    }
}
