//! The registry's manifests (M28, `docs/device-sdk.md`): each agrees with its kind and its
//! settings struct, and the page's generated modules (`core/devices/generated`) are up to date.

use ripple_engine::manifests::{all, modules, problems, FOLDER};
use std::path::PathBuf;

#[test]
fn manifests_agree_with_their_kinds_and_settings() {
    let p = problems();
    assert!(p.is_empty(), "{}", p.join("\n"));
    assert!(!all().is_empty());
}

#[test]
fn generated_modules_are_up_to_date() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(FOLDER);
    for (file, text) in modules() {
        // A checkout that writes CRLF (git on Windows) has the same module.
        let on_disk = std::fs::read_to_string(dir.join(&file))
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            on_disk == text,
            "{FOLDER}/{file} is out of date: run `cargo run -p ripple-engine --example manifests`"
        );
    }
}
