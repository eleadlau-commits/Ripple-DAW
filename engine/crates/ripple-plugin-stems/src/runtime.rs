//! The network itself: Demucs (`htdemucs-v1.onnx`, the release `models-v1`, made by
//! `tools/models/export_htdemucs.py`) in ONNX Runtime (Microsoft, MIT licence), through pyke's
//! `ort` crate (MIT OR Apache-2.0).
//!
//! **ONNX Runtime** is Microsoft's own build of the library, loaded when it is first needed
//! (`ort`'s `load-dynamic`): `onnxruntime.dll` beside the plug-in's binary (inside its `.vst3`
//! bundle) or beside the app, or where `ORT_DYLIB_PATH` says. Nothing is linked or downloaded
//! while building. The pinned version is [`ORT_VERSION`] (the one `ort` speaks, and the page's
//! ONNX Runtime Web too).
//!
//! **The model** (174 MB) is not shipped: it is downloaded the first time it is needed, checked
//! against its SHA-256 ([`MODEL`]) and kept in one folder that the app and the plug-in share
//! ([`models_dir`]: `%LOCALAPPDATA%\Ripple Workspace\Models` on Windows), or read from where
//! `RIPPLE_STEMS_MODEL` says. Downloading uses the system's `curl` (part of Windows 10 and 11),
//! so there is no HTTP or TLS code in the plug-in.

use crate::demucs::{Error, Network, SOURCES};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// The ONNX Runtime release Ripple pins (Microsoft's builds, `ort`'s API 31).
pub const ORT_VERSION: &str = "1.31.1";

/// A file Ripple downloads: its name, size, SHA-256 and where it comes from.
pub struct Download {
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub url: &'static str,
}

/// Demucs v4 (htdemucs, signature 955717e8, MIT) as ONNX: the same file and checksum as the
/// page's (`app/web/lite/ml.js`), from the release it was published to.
pub const MODEL: Download = Download {
    name: "htdemucs-v1.onnx",
    size: 174_264_731,
    sha256: "c897e0cbb71a2bf5349bd928a74ed0ba8223fc367983dc0db9371cf9a6083b5e",
    url: "https://github.com/eleadlau-commits/Ripple-DAW/releases/download/models-v1/htdemucs-v1.onnx",
};

/// The library's file name on this system.
pub const ORT_FILE: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "libonnxruntime.dylib"
} else {
    "libonnxruntime.so"
};

/// The folder of the binary this code is in (the plug-in's library, or the app).
pub fn own_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStringExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetModuleHandleExW(
                flags: u32,
                name: *const u16,
                module: *mut *mut std::ffi::c_void,
            ) -> i32;
            fn GetModuleFileNameW(module: *mut std::ffi::c_void, name: *mut u16, size: u32) -> u32;
        }
        const FROM_ADDRESS: u32 = 0x4;
        const UNCHANGED_REFCOUNT: u32 = 0x2;
        let mut module = std::ptr::null_mut();
        let here = own_dir as *const u16;
        if GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, here, &mut module) == 0 {
            return None;
        }
        let mut buf = vec![0u16; 32_768];
        let n = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
        if n == 0 {
            return None;
        }
        PathBuf::from(std::ffi::OsString::from_wide(&buf[..n]))
            .parent()
            .map(Path::to_path_buf)
    }
    #[cfg(unix)]
    unsafe {
        use std::os::unix::ffi::OsStrExt;
        #[repr(C)]
        struct DlInfo {
            fname: *const std::ffi::c_char,
            fbase: *mut std::ffi::c_void,
            sname: *const std::ffi::c_char,
            saddr: *mut std::ffi::c_void,
        }
        extern "C" {
            fn dladdr(addr: *const std::ffi::c_void, info: *mut DlInfo) -> i32;
        }
        let mut info: DlInfo = std::mem::zeroed();
        if dladdr(own_dir as *const std::ffi::c_void, &mut info) == 0 || info.fname.is_null() {
            return None;
        }
        let name = std::ffi::CStr::from_ptr(info.fname);
        let path = PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes()));
        // An executable may report itself by its bare name.
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_exe().ok()?
        };
        path.parent().map(Path::to_path_buf)
    }
}

/// Where ONNX Runtime is loaded from: `ORT_DYLIB_PATH`, else beside this binary, else beside
/// the executable, else by its bare name (the system's search).
pub fn ort_library() -> PathBuf {
    if let Some(p) = std::env::var_os("ORT_DYLIB_PATH").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    let beside = |d: Option<PathBuf>| d.map(|d| d.join(ORT_FILE)).filter(|p| p.is_file());
    beside(own_dir())
        .or_else(|| {
            beside(
                std::env::current_exe()
                    .ok()
                    .and_then(|e| e.parent().map(Path::to_path_buf)),
            )
        })
        .unwrap_or_else(|| PathBuf::from(ORT_FILE))
}

/// The folder the model is kept in, shared by the app and the plug-in.
pub fn models_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("RIPPLE_MODELS_DIR").filter(|p| !p.is_empty()) {
        return PathBuf::from(d);
    }
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir)
        .join("Ripple Workspace")
        .join("Models")
}

/// Where the model is: `RIPPLE_STEMS_MODEL`, else in [`models_dir`].
pub fn model_path() -> PathBuf {
    match std::env::var_os("RIPPLE_STEMS_MODEL").filter(|p| !p.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => models_dir().join(MODEL.name),
    }
}

/// True when the model is in place (its size right; the checksum was checked as it came).
pub fn have_model() -> bool {
    let p = model_path();
    std::env::var_os("RIPPLE_STEMS_MODEL").is_some() && p.is_file()
        || std::fs::metadata(&p).is_ok_and(|m| m.len() == MODEL.size)
}

/// A file's SHA-256, in hex.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Downloads `what` from `url` to `dest` with the system's `curl`, checked against its size
/// and SHA-256: first into `dest` + `.part`, moved into place only when whole. `progress`
/// gets the share downloaded; `cancelled` stops it.
pub fn download(
    what: &Download,
    url: &str,
    dest: &Path,
    progress: &mut dyn FnMut(f32),
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Error> {
    let fail = |e: String| Error::Failed(e);
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d).map_err(|e| fail(format!("can't make {}: {e}", d.display())))?;
    }
    let part = dest.with_extension("part");
    let _ = std::fs::remove_file(&part);
    let mut child = std::process::Command::new("curl")
        .args(["-fsSL", "--retry", "2", "-o"])
        .arg(&part)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| fail(format!("can't download {} (curl: {e})", what.name)))?;
    let status = loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&part);
            return Err(Error::Cancelled);
        }
        if let Some(s) = child.try_wait().map_err(|e| fail(e.to_string()))? {
            break s;
        }
        let got = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        progress((got as f64 / what.size.max(1) as f64).min(1.0) as f32);
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = e.read_to_string(&mut err);
        }
        let _ = std::fs::remove_file(&part);
        return Err(fail(format!(
            "couldn't download {}: {}",
            what.name,
            err.trim()
        )));
    }
    let sum = sha256_file(&part).map_err(|e| fail(e.to_string()))?;
    if sum != what.sha256 {
        let _ = std::fs::remove_file(&part);
        return Err(fail(format!(
            "{} didn't download whole (its checksum is wrong); try again",
            what.name
        )));
    }
    std::fs::rename(&part, dest).map_err(|e| fail(e.to_string()))?;
    progress(1.0);
    Ok(())
}

/// The model, downloaded first if it isn't here (`RIPPLE_STEMS_MODEL_URL` overrides where
/// from). Returns its path.
pub fn ensure_model(
    progress: &mut dyn FnMut(f32),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, Error> {
    let path = model_path();
    if have_model() {
        return Ok(path);
    }
    let url = std::env::var("RIPPLE_STEMS_MODEL_URL").unwrap_or_else(|_| MODEL.url.to_string());
    download(&MODEL, &url, &path, progress, cancelled)?;
    Ok(path)
}

static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();

/// ONNX Runtime, loaded once per process.
pub fn environment() -> Result<&'static ort::environment::Environment, Error> {
    ENV.get_or_init(|| {
        let lib = ort_library();
        ort::init_from(&lib)
            .map_err(|e| {
                format!(
                    "ONNX Runtime couldn't be loaded from {}: {e}",
                    lib.display()
                )
            })?
            .with_name("ripple-stems")
            .build()
            .map_err(|e| format!("ONNX Runtime didn't start: {e}"))
    })
    .as_ref()
    .map_err(|e| Error::Failed(e.clone()))
}

/// True when ONNX Runtime loads here.
pub fn runtime_available() -> bool {
    environment().is_ok()
}

/// Demucs in an ONNX Runtime session: the [`Network`] the separation runs.
pub struct Separator {
    session: ort::session::Session,
    pub path: PathBuf,
}

impl Separator {
    /// Loads a model (Demucs's, or the tests' stand-in) with one thread per core but one.
    pub fn load(path: &Path) -> Result<Separator, Error> {
        let env = environment()?;
        let threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .saturating_sub(1)
            .max(1);
        let session = ort::session::Session::builder(env)
            .and_then(|b| b.with_intra_threads(threads).map_err(Into::into))
            .and_then(|mut b| b.commit_from_file(path))
            .map_err(|e| Error::Failed(format!("the model {} didn't load: {e}", path.display())))?;
        Ok(Separator {
            session,
            path: path.to_path_buf(),
        })
    }
}

impl Network for Separator {
    fn run(
        &mut self,
        mix: &[f32],
        spec: &[f32],
        frames: usize,
    ) -> Result<(Vec<f32>, Vec<f32>), Error> {
        use ort::value::TensorRef;
        let e = |e: ort::Error| Error::Failed(format!("the network failed: {e}"));
        let l = mix.len() / 2;
        let bins = spec.len() / (4 * frames.max(1));
        let a = TensorRef::from_array_view(([1usize, 2, l], mix)).map_err(e)?;
        let b = TensorRef::from_array_view(([1usize, 4, bins, frames], spec)).map_err(e)?;
        let out = self
            .session
            .run(ort::inputs!["mix" => a, "spec" => b])
            .map_err(e)?;
        let freq = out["freq"]
            .try_extract_tensor::<f32>()
            .map_err(e)?
            .1
            .to_vec();
        let time = out["time"]
            .try_extract_tensor::<f32>()
            .map_err(e)?
            .1
            .to_vec();
        if time.len() != SOURCES.len() * mix.len() {
            return Err(Error::Failed(format!(
                "the network gave {} samples, not {}",
                time.len(),
                SOURCES.len() * mix.len()
            )));
        }
        Ok((freq, time))
    }
}

/// The process's Demucs, loaded once (loading takes seconds) and shared by every separation:
/// one runs at a time, each using every core but one.
pub fn shared(path: &Path) -> Result<Arc<Mutex<Separator>>, Error> {
    static ONE: Mutex<Option<Arc<Mutex<Separator>>>> = Mutex::new(None);
    let mut one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = one.as_ref() {
        if s.lock().map(|s| s.path == path).unwrap_or(false) {
            return Ok(s.clone());
        }
    }
    let s = Arc::new(Mutex::new(Separator::load(path)?));
    *one = Some(s.clone());
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_are_checked_and_moved_into_place_whole() {
        let dir = std::env::temp_dir().join(format!("ripple-stems-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("source.bin");
        std::fs::write(&src, b"hello stems").unwrap();
        let sum = sha256_file(&src).unwrap();
        let leaked: &'static str = Box::leak(sum.into_boxed_str());
        let good = Download {
            name: "test.bin",
            size: 11,
            sha256: leaked,
            url: "",
        };
        let url = format!("file://{}", src.display());
        let dest = dir.join("out/test.bin");
        let mut seen = Vec::new();
        download(&good, &url, &dest, &mut |p| seen.push(p), &|| false).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello stems");
        assert_eq!(seen.last(), Some(&1.0));
        // A wrong checksum: nothing is kept.
        let bad = Download {
            sha256: "00",
            ..good
        };
        let dest2 = dir.join("out/bad.bin");
        let r = download(&bad, &url, &dest2, &mut |_| {}, &|| false);
        assert!(
            matches!(r, Err(Error::Failed(ref e)) if e.contains("checksum")),
            "{r:?}"
        );
        assert!(!dest2.exists() && !dest2.with_extension("part").exists());
        // Not there at all.
        let r = download(
            &good,
            &format!("file://{}/missing", dir.display()),
            &dest2,
            &mut |_| {},
            &|| false,
        );
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_its_own_folder() {
        let d = own_dir().expect("a folder");
        assert!(d.is_dir(), "{}", d.display());
    }
}
