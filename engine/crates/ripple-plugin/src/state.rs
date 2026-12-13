//! A plug-in's state: its devices' settings as JSON, each device as the page saves it in a
//! track's `devices` (`{ "kind": "spectralResonator", "on": true, "pitch": 48, ... }`, without
//! the page's `id`), so a device's settings can go between Ripple and a plug-in as they are.
//! Read and written on the control side only.

use crate::spec::{PluginInfo, Saved, Shape};

/// The state's format.
pub const FORMAT: &str = "ripple-plugin";
pub const VERSION: u32 = 1;

/// `values` (flat, as [`PluginInfo::params`]) as the plug-in's state. The same values always
/// give the same bytes.
pub fn write(info: &PluginInfo, values: &[f64]) -> Vec<u8> {
    let mut s = String::with_capacity(64 + values.len() * 24);
    s.push_str(&format!(
        "{{\"format\":\"{FORMAT}\",\"version\":{VERSION},\"devices\":["
    ));
    let mut i = 0;
    for (d, dev) in info.devices.iter().enumerate() {
        if d > 0 {
            s.push(',');
        }
        s.push_str(&format!("{{\"kind\":{}", json_str(dev.kind)));
        for f in dev.fields {
            let v = f.hold(values.get(i).copied().unwrap_or(f.default));
            i += 1;
            // A number the page works out itself is not one of its settings.
            if !f.is_saved() {
                continue;
            }
            s.push_str(&format!(",{}:", json_str(f.key)));
            match f.shape {
                Shape::Bool => s.push_str(if v >= 0.5 { "true" } else { "false" }),
                Shape::Choice(names) => {
                    let name = names[v as usize];
                    // A numeric choice is saved as its number (24, not "24").
                    match name.parse::<f64>() {
                        Ok(n) if f.saved == Saved::NumericChoice => s.push_str(&json_num(n)),
                        _ => s.push_str(&json_str(name)),
                    }
                }
                _ => s.push_str(&json_num(v)),
            }
        }
        s.push('}');
    }
    s.push_str("]}");
    s.into_bytes()
}

/// The values (flat) a state holds: a device's missing fields take their defaults, every value
/// is held to its field, and devices are matched by kind (a device not in the state keeps its
/// defaults). `None` if the bytes aren't a plug-in state.
pub fn read(info: &PluginInfo, bytes: &[u8]) -> Option<Vec<f64>> {
    let root: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let devices = root.get("devices")?.as_array()?;
    if root.get("format")?.as_str()? != FORMAT {
        return None;
    }
    let mut out = info.defaults();
    let mut i = 0;
    for dev in info.devices {
        let saved = devices
            .iter()
            .find(|x| x.get("kind").and_then(|k| k.as_str()) == Some(dev.kind));
        for f in dev.fields {
            if let Some(v) = saved.and_then(|s| s.get(f.key)) {
                let n = match (f.shape, v) {
                    (_, serde_json::Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
                    (Shape::Choice(names), serde_json::Value::String(s)) => {
                        names.iter().position(|n| n == s).map(|p| p as f64)
                    }
                    (Shape::Choice(names), serde_json::Value::Number(x))
                        if f.saved == Saved::NumericChoice =>
                    {
                        let x = x.as_f64();
                        names
                            .iter()
                            .position(|n| n.parse::<f64>().ok() == x)
                            .map(|p| p as f64)
                    }
                    (_, v) => v.as_f64(),
                };
                if let Some(n) = n {
                    out[i] = f.hold(n);
                }
            }
            i += 1;
        }
    }
    Some(out)
}

fn json_str(s: &str) -> String {
    serde_json::Value::String(s.into()).to_string()
}

/// A number as JSON: whole numbers without a fraction (as the page writes them), the rest in
/// the shortest form that reads back to the same number.
fn json_num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{Device, Field};

    const DEVICES: &[Device] = &[
        Device {
            kind: "a",
            title: "A",
            fields: &[
                Field::flag("on", "On", true),
                Field::linear("mix", "Mix", 0.0, 1.0, 0.5, "%"),
                Field::choice("shape", "Shape", &["sine", "square"], 0),
            ],
        },
        Device {
            kind: "b",
            title: "B",
            fields: &[
                Field::log("decay", "Decay", 10.0, 20000.0, 800.0, "ms"),
                Field::int("n", "N", 1.0, 64.0, 24.0),
            ],
        },
    ];
    const PLUGIN: PluginInfo = PluginInfo {
        name: c"Test",
        clap_id: c"test",
        vst3_cid: [0; 16],
        description: c"",
        version: c"0",
        clap_features: &[c"audio-effect"],
        vst3_categories: c"Fx",
        devices: DEVICES,
    };

    #[test]
    fn state_is_the_devices_settings_as_the_page_saves_them() {
        let v = [0.0, 0.123456789, 1.0, 1234.5678, 7.0];
        let bytes = write(&PLUGIN, &v);
        assert_eq!(
            String::from_utf8(bytes.clone()).unwrap(),
            r#"{"format":"ripple-plugin","version":1,"devices":[{"kind":"a","on":false,"mix":0.123456789,"shape":"square"},{"kind":"b","decay":1234.5678,"n":7}]}"#
        );
        assert_eq!(read(&PLUGIN, &bytes).unwrap(), v);
        assert_eq!(write(&PLUGIN, &read(&PLUGIN, &bytes).unwrap()), bytes);
    }

    #[test]
    fn a_state_from_elsewhere_is_held_to_the_fields() {
        let s = br#"{"format":"ripple-plugin","devices":[{"kind":"b","decay":1e9,"n":3.6,"extra":1},{"kind":"a","on":1}]}"#;
        assert_eq!(read(&PLUGIN, s).unwrap(), [1.0, 0.5, 0.0, 20000.0, 4.0]);
        // Garbage, nothing, or something else's JSON is not a state.
        assert!(read(&PLUGIN, b"").is_none());
        assert!(read(&PLUGIN, b"\x00\x01").is_none());
        assert!(read(&PLUGIN, br#"{"devices":[]}"#).is_none());
        assert_eq!(
            read(&PLUGIN, br#"{"format":"ripple-plugin","devices":[]}"#).unwrap(),
            PLUGIN.defaults()
        );
    }
}
