//! Plug-ins take their parameters from the registry's manifests (`Device::of`): every registry
//! device with a manifest makes a plug-in whose parameters are its fields, whose defaults are
//! the manifest's, and whose state goes and comes back as the page saves it.

use ripple_engine::manifests::{all, Entry};
use ripple_plugin::spec::{Device, PluginInfo};
use ripple_plugin::state;

fn plugin(devices: &'static [Device]) -> PluginInfo {
    PluginInfo {
        name: c"Test",
        clap_id: c"test",
        vst3_cid: [0; 16],
        description: c"",
        version: c"0",
        clap_features: &[c"audio-effect"],
        vst3_categories: c"Fx",
        devices,
    }
}

#[test]
fn every_manifest_makes_a_plugin_device() {
    let mut n = 0;
    for e in all() {
        let Entry::Kind(k, m) = e else { continue };
        let devices: &'static [Device] = Box::leak(Box::new([Device::of(m)]));
        let p = plugin(devices);
        assert_eq!(devices[0].kind, k.name);
        assert_eq!(p.param_count(), m.fields.len(), "{m:?}");
        let def = p.defaults();
        for (d, f) in def.iter().zip(m.fields) {
            assert_eq!(*d, f.default, "{}.{}", m.key, f.key);
            assert_eq!(f.hold(*d), *d, "{}.{}", m.key, f.key);
        }
        // Its state is its saved settings: no number the page works out, and it reads back.
        let bytes = state::write(&p, &def);
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let saved = json["devices"][0].as_object().unwrap();
        for f in m.fields {
            assert_eq!(
                saved.contains_key(f.key),
                f.is_saved() || m.fields.iter().any(|o| o.key == f.key && o.is_saved()),
                "{}.{}",
                m.key,
                f.key
            );
        }
        assert_eq!(state::read(&p, &bytes).unwrap(), def, "{m:?}");
        n += 1;
    }
    assert!(n >= 40, "{n}");
}

#[test]
fn a_numeric_choice_is_saved_as_its_number() {
    let bus = all()
        .into_iter()
        .map(|e| e.manifest())
        .find(|m| m.key == "busComp")
        .unwrap();
    let devices: &'static [Device] = Box::leak(Box::new([Device::of(bus)]));
    let p = plugin(devices);
    let def = p.defaults();
    let text = String::from_utf8(state::write(&p, &def)).unwrap();
    // Attack 3 ms (a number), release Auto (a name), as the page saves them.
    assert!(text.contains(r#""attack":3,"#), "{text}");
    assert!(text.contains(r#""release":"auto""#), "{text}");
    let mut v = def.clone();
    let attack = bus.fields.iter().position(|f| f.key == "attack").unwrap();
    v[attack] = 5.0;
    let bytes = state::write(&p, &v);
    assert!(String::from_utf8(bytes.clone())
        .unwrap()
        .contains(r#""attack":30,"#));
    assert_eq!(state::read(&p, &bytes).unwrap(), v);
}
