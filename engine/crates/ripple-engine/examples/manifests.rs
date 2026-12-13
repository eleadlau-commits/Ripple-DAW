//! Writes the page's device modules from the registry's manifests
//! (`core/devices/generated/<key>.js`, `ripple_engine::manifests`), removing any whose device
//! is gone. `--check`: writes nothing, and fails if a module is out of date (CI, after
//! `scripts/build-web.sh`). `scripts/build-web.sh` runs it.

use ripple_engine::manifests::{modules, problems, FOLDER};
use std::path::PathBuf;

fn main() {
    let check = std::env::args().any(|a| a == "--check");
    let problems = problems();
    if !problems.is_empty() {
        for p in &problems {
            eprintln!("{p}");
        }
        std::process::exit(1);
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(FOLDER);
    std::fs::create_dir_all(&dir).expect("the generated folder");
    let made = modules();
    let mut stale = Vec::new();
    for (file, text) in &made {
        let path = dir.join(file);
        // CRLF from a Windows checkout is the same module.
        let on_disk = std::fs::read_to_string(&path).map(|t| t.replace("\r\n", "\n"));
        if on_disk.ok().as_deref() != Some(text.as_str()) {
            stale.push(file.clone());
            if !check {
                std::fs::write(&path, text).expect("a generated module");
            }
        }
    }
    for entry in std::fs::read_dir(&dir)
        .expect("the generated folder")
        .flatten()
    {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.ends_with(".js") && !made.iter().any(|(f, _)| *f == name) {
            stale.push(name);
            if !check {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if check && !stale.is_empty() {
        eprintln!(
            "Out of date in {FOLDER}: {} (run `cargo run -p ripple-engine --example manifests`)",
            stale.join(", ")
        );
        std::process::exit(1);
    }
    println!(
        "{} device modules in {FOLDER} ({} written)",
        made.len(),
        if check { 0 } else { stale.len() }
    );
}
