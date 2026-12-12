//! Builds the vendored libpd (vendor/libpd: Pd 0.56 and libpd's wrapper, BSD-3) and Ripple's
//! shim (csrc/) with `cc`, as a multi-instance build (`PDINSTANCE`, `PDTHREADS`): every patch
//! gets a Pd instance of its own. With MSVC, csrc/win/pthread.h stands in for a pthreads library.
//!
//! Checking the Windows build from another system (`cargo clippy --target
//! x86_64-pc-windows-msvc` on Linux) has no MSVC to compile C with: then nothing is compiled and
//! a warning says so (a check links nothing; a real build on Windows compiles it all).

use std::path::{Path, PathBuf};

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let vendor = root.join("vendor/libpd");
    let src = vendor.join("pure-data/src");
    let target = std::env::var("TARGET").unwrap();
    let host = std::env::var("HOST").unwrap();
    let msvc = target.contains("msvc");
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-changed=vendor");
    println!("cargo:rerun-if-changed=build.rs");
    if target.contains("wasm32") {
        // The browser's engine doesn't link libpd: it imports the calls from the page, which
        // forwards them to libpd built as a module of its own (scripts/build-pd-wasm.sh).
        return;
    }
    if msvc && !host.contains("windows") && std::env::var_os("CC_x86_64_pc_windows_msvc").is_none()
    {
        println!("cargo:warning=libpd is not compiled when checking an MSVC build from {host}");
        return;
    }

    let mut b = cc::Build::new();
    b.warnings(false).opt_level(2);
    let skip = ["m_memory.c"]; // csrc/ripple_memory.c takes its place
    for f in c_files(&src) {
        if !skip.iter().any(|s| f.ends_with(s)) {
            b.file(f);
        }
    }
    for x in [
        "bob~", "bonk~", "choice", "fiddle~", "loop~", "lrshift~", "pique", "sigmund~",
    ] {
        b.file(vendor.join(format!("pure-data/extra/{x}/{x}.c")));
    }
    for f in [
        "z_libpd.c",
        "z_hooks.c",
        "x_libpdreceive.c",
        "s_libpdmidi.c",
    ] {
        b.file(vendor.join("libpd_wrapper").join(f));
    }
    b.file(root.join("csrc/ripple_pd.c"))
        .file(root.join("csrc/ripple_memory.c"))
        .file(root.join("csrc/ripple_pd_edit.c"))
        .include(root.join("csrc"))
        .include(vendor.join("libpd_wrapper"))
        .include(&src)
        .define("PD", "1")
        .define("PD_INTERNAL", "1")
        .define("USEAPI_DUMMY", "1")
        .define("PDINSTANCE", "1")
        .define("PDTHREADS", "1")
        .define("LIBPD_NO_NUMERIC", "1");
    if msvc {
        b.include(root.join("csrc/win"))
            .define("WIN32_LEAN_AND_MEAN", None)
            .define("WINVER", "0x0601")
            .define("_CRT_SECURE_NO_WARNINGS", None)
            .define("_WINSOCK_DEPRECATED_NO_WARNINGS", None)
            .define("PD_LONGINTTYPE", "long long")
            .flag("/std:c11")
            .flag("/experimental:c11atomics");
        println!("cargo:rustc-link-lib=ws2_32");
    } else {
        b.define("HAVE_UNISTD_H", "1")
            .flag("-Wno-int-to-pointer-cast")
            .flag("-Wno-pointer-to-int-cast")
            .flag("-fno-strict-aliasing");
        if target.contains("linux") {
            b.define("HAVE_ALLOCA_H", "1").define("HAVE_ENDIAN_H", "1");
        }
        if target.contains("windows") {
            println!("cargo:rustc-link-lib=ws2_32");
        }
    }
    b.compile("ripple_pd");
    if !msvc && !target.contains("windows") {
        println!("cargo:rustc-link-lib=m");
        println!("cargo:rustc-link-lib=pthread");
    }
}

fn c_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "c"))
        .collect();
    v.sort();
    v
}
