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

#[test]
fn every_kind_has_a_manifest() {
    // M29: the 53 legacy kinds too (but a registered instrument's holder, whose instrument has it).
    for k in ripple_engine::chain::kinds() {
        if k.params_for.is_none() {
            assert!(
                k.manifest.is_some(),
                "{} ({}) has no manifest",
                k.name,
                k.code
            );
        }
    }
}

#[test]
fn the_built_in_instruments_holders_fields_are_their_parameters() {
    use ripple_engine::instparams as ip;
    use ripple_engine::kinds;
    let holders: [(&[&str], &ripple_engine::ripple_device_sdk::Manifest); 6] = [
        (&ip::SYNTH_FIELDS, &kinds::synth_params::MANIFEST),
        (&ip::SAMPLER_FIELDS, &kinds::sampler_params::MANIFEST),
        (&ip::WAVETABLE_FIELDS, &kinds::wavetable_params::MANIFEST),
        (&ip::DRIFT_FIELDS, &kinds::drift_params::MANIFEST),
        (&ip::FM_FIELDS, &kinds::fm_params::MANIFEST),
        (
            &ip::DRUM_SAMPLER_FIELDS,
            &kinds::drum_sampler_params::MANIFEST,
        ),
    ];
    for (fields, m) in holders {
        let keys: Vec<&str> = m.fields.iter().map(|f| f.key).collect();
        assert_eq!(keys, fields, "{m:?}");
        assert!(m.fields.iter().all(|f| f.param.is_some()), "{m:?}");
    }
}
