//! The page's device modules, generated from the registry's manifests (M28,
//! `docs/device-sdk.md`): for every kind and instrument with a [`Manifest`],
//! `core/devices/generated/<key>.js` holds its code, name, role, layout, automatable
//! parameters, settings maker (each saved field held to its range, with its default), presets,
//! about and check-lite hints. The hand-written `core/devices/<name>.js` spreads it into
//! `registerDevice` / `registerInstrument` and keeps only its card and what is not data.
//!
//! `cargo run -p ripple-engine --example manifests` writes the files (`scripts/build-web.sh`
//! runs it); `tests/manifests.rs` fails when one is out of date, and checks every manifest
//! against its settings struct ([`problems`]). Control side only: nothing here is on the audio
//! thread.

use crate::chain::{kinds, KindInfo, Role};
use crate::instrument::{instruments, InstrumentInfo};
use ripple_device_sdk::{Field, Manifest, Saved, Shape, Value};
use std::fmt::Write;

/// The folder the modules go in, from the repo root.
pub const FOLDER: &str = "core/devices/generated";

/// One device with a manifest: a kind, or an instrument with its parameters' holder.
#[derive(Debug, Clone, Copy)]
pub enum Entry {
    Kind(&'static KindInfo, &'static Manifest),
    Instrument(
        &'static InstrumentInfo,
        &'static KindInfo,
        &'static Manifest,
    ),
}

impl Entry {
    pub fn manifest(&self) -> &'static Manifest {
        match self {
            Entry::Kind(_, m) | Entry::Instrument(_, _, m) => m,
        }
    }
    /// Its module's file name in [`FOLDER`].
    pub fn file(&self) -> String {
        format!("{}.js", self.manifest().key)
    }
}

/// Every device in the registry with a manifest, in registry order (kinds first).
pub fn all() -> Vec<Entry> {
    let mut out: Vec<Entry> = kinds()
        .filter(|k| k.params_for.is_none())
        .filter_map(|k| k.manifest.map(|m| Entry::Kind(k, m)))
        .collect();
    for i in instruments() {
        if let Some(m) = i.manifest {
            let holder = kinds()
                .find(|k| k.params_for == Some(i.code))
                .unwrap_or_else(|| panic!("{i:?} has no parameters' holder"));
            out.push(Entry::Instrument(i, holder, m));
        }
    }
    out
}

/// Every generated module: (file name, its text).
pub fn modules() -> Vec<(String, String)> {
    all().iter().map(|e| (e.file(), module(e))).collect()
}

// ---- The check ----

/// What is wrong with the registry's manifests, if anything: a manifest that disagrees with its
/// kind (code, key, role, how many numbers), data that names what isn't there, and a settings
/// struct that reads the fields otherwise (defaults don't come back as they went, or numbers
/// out of range aren't held to the field's range).
pub fn problems() -> Vec<String> {
    let mut out = Vec::new();
    for e in all() {
        let m = e.manifest();
        out.extend(m.problems());
        let (code, name, floats, role) = match e {
            Entry::Kind(k, _) => (k.code, k.name, k.floats, k.role),
            Entry::Instrument(i, h, _) => {
                if h.manifest.map(|hm| (hm.key, hm.code)) != Some((m.key, m.code)) {
                    out.push(format!("{}: its holder has another manifest", m.key));
                }
                if i.name != m.key {
                    out.push(format!("{}: the instrument is {}", m.key, i.name));
                }
                if i.floats != m.fields.len() {
                    out.push(format!(
                        "{}: {} numbers, {} fields",
                        m.key,
                        i.floats,
                        m.fields.len()
                    ));
                }
                (h.code, m.key, h.floats, h.role)
            }
        };
        if code != m.code || name != m.key || role != m.role {
            out.push(format!("{}: the kind is {name} ({code}, {role:?})", m.key));
        }
        if m.fields.len() > floats {
            out.push(format!(
                "{}: {} fields, {floats} numbers",
                m.key,
                m.fields.len()
            ));
        }
        out.extend(round_trip_problems(m, floats));
    }
    out
}

/// The settings struct and the fields agree: the defaults come back as they went, and each
/// number past its range comes back held to it. `floats`: how many numbers the kind reads
/// (those past the fields, which the page's own code works out, are 0).
pub fn round_trip_problems(m: &Manifest, floats: usize) -> Vec<String> {
    let mut out = Vec::new();
    let Some(rt) = m.round_trip else {
        return out;
    };
    let mut def = m.defaults();
    def.resize(floats.max(def.len()), 0.0);
    let back = rt(&def);
    for (i, f) in m.fields.iter().enumerate() {
        if f.is_saved() && back.get(i) != Some(&def[i]) {
            out.push(format!(
                "{}: {}'s default {} comes back as {:?}",
                m.key,
                f.key,
                def[i],
                back.get(i)
            ));
        }
    }
    for (i, f) in m.fields.iter().enumerate() {
        if !f.is_saved() || f.saved == Saved::Counter {
            continue;
        }
        let span = f.max - f.min;
        let tries: &[(f64, f64)] = match f.shape {
            Shape::Linear | Shape::Log | Shape::Int => {
                &[(f.max + span + 1.0, f.max), (f.min - span - 1.0, f.min)]
            }
            Shape::Bool | Shape::Choice(_) => &[],
        };
        for &(v, want) in tries {
            let mut x = def.clone();
            x[i] = v as f32;
            let got = rt(&x).get(i).copied();
            if got != Some(want as f32) {
                out.push(format!(
                    "{}: {} at {v} comes back as {got:?}, not {want}",
                    m.key, f.key
                ));
            }
        }
        if let Shape::Choice(names) = f.shape {
            let mut x = def.clone();
            x[i] = names.len() as f32 + 3.0;
            let got = rt(&x).get(i).copied().unwrap_or(-1.0);
            if !(0.0..names.len() as f32).contains(&got) {
                out.push(format!(
                    "{}: {} past its choices comes back as {got}",
                    m.key, f.key
                ));
            }
        }
    }
    out
}

// ---- The module ----

/// A number as JavaScript writes it (the shortest that reads back the same).
fn js_num(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    format!("{v}")
}

fn js_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('\'');
    for c in s.chars() {
        match c {
            '\'' => o.push_str("\\'"),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c => o.push(c),
        }
    }
    o.push('\'');
    o
}

/// A key as an object's property (quoted when it isn't a plain name).
fn js_key(k: &str) -> String {
    let plain = k
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain {
        k.into()
    } else {
        js_str(k)
    }
}

fn js_value(f: Option<&Field>, v: &Value) -> String {
    match (f.map(|f| f.saved), v) {
        (Some(Saved::NumericChoice), Value::Name(n)) => entry(n, true),
        (_, Value::Num(x)) => js_num(*x),
        (_, Value::Flag(b)) => b.to_string(),
        (_, Value::Name(n)) => js_str(n),
    }
}

/// A choice's entry as the page saves it: a numeric choice's entries that are numbers as
/// numbers ('auto' stays a name).
fn entry(name: &str, numeric: bool) -> String {
    match name.parse::<f64>() {
        Ok(v) if numeric && v.is_finite() => js_num(v),
        _ => js_str(name),
    }
}

/// Settings as an object: a dotted key ('res.1.semis') is a field of an object (or of a list's
/// entry) inside, as the page writes it.
fn js_object(m: &Manifest, pairs: &[(&str, Value)]) -> String {
    enum Part {
        Leaf(String),
        Branch(Vec<(String, Part)>),
    }
    fn put(tree: &mut Vec<(String, Part)>, path: &[&str], v: String) {
        let (head, rest) = (path[0], &path[1..]);
        if rest.is_empty() {
            tree.push((head.into(), Part::Leaf(v)));
            return;
        }
        if !tree.iter().any(|(k, _)| k == head) {
            tree.push((head.into(), Part::Branch(Vec::new())));
        }
        if let Some((_, Part::Branch(b))) = tree.iter_mut().find(|(k, _)| k == head) {
            put(b, rest, v);
        }
    }
    fn text(tree: &[(String, Part)]) -> String {
        let list = tree
            .iter()
            .all(|(k, _)| k.chars().all(|c| c.is_ascii_digit()));
        let inner: Vec<String> = tree
            .iter()
            .map(|(k, p)| {
                let v = match p {
                    Part::Leaf(v) => v.clone(),
                    Part::Branch(b) => text(b),
                };
                if list {
                    v
                } else {
                    format!("{}: {v}", js_key(k))
                }
            })
            .collect();
        if list {
            format!("[{}]", inner.join(", "))
        } else {
            format!("{{ {} }}", inner.join(", "))
        }
    }
    let mut tree = Vec::new();
    for (k, v) in pairs {
        let path: Vec<&str> = k.split('.').collect();
        put(&mut tree, &path, js_value(m.field(k), v));
    }
    if tree.is_empty() {
        return "{  }".into();
    }
    text(&tree)
}

/// The name a choice's list goes by in the module (`LISTS.shape`, `LISTS['osc.0.wave']`).
fn list_ref(key: &str) -> String {
    let k = js_key(key);
    if k.starts_with('\'') {
        format!("LISTS[{k}]")
    } else {
        format!("LISTS.{k}")
    }
}

fn list_literal(f: &Field) -> Option<String> {
    if let Saved::OneOf(values) | Saved::Exactly(values) = f.saved {
        let items: Vec<String> = values.iter().map(|v| js_num(*v)).collect();
        return Some(format!("[{}]", items.join(", ")));
    }
    let Shape::Choice(names) = f.shape else {
        return None;
    };
    let items: Vec<String> = names
        .iter()
        .map(|n| entry(n, f.saved == Saved::NumericChoice))
        .collect();
    Some(format!("[{}]", items.join(", ")))
}

/// How the saved value at `get` is read: held to its range, its default when it is anything else.
fn read(f: &Field, get: &str) -> String {
    let d = js_num(f.default);
    match f.shape {
        Shape::Bool => match f.saved {
            Saved::Truthy => format!("{get} == null ? {} : !!{get}", f.default != 0.0),
            Saved::StrictFlag => {
                format!("typeof {get} === 'boolean' ? {get} : {}", f.default != 0.0)
            }
            _ if f.default != 0.0 => format!("{get} !== false"),
            _ => format!("!!{get}"),
        },
        Shape::Choice(names) => {
            let def = names[f.default as usize];
            let def = entry(def, f.saved == Saved::NumericChoice);
            if f.saved == Saved::NumericChoice {
                format!("pick({}, num({get}, {def}), {def})", list_ref(f.key))
            } else if f.saved == Saved::TextChoice {
                format!("pick({}, String({get} ?? {def}), {def})", list_ref(f.key))
            } else {
                format!("pick({}, {get}, {def})", list_ref(f.key))
            }
        }
        _ if matches!(f.saved, Saved::OneOf(_)) => {
            format!("pick({}, num({get}, {d}), {d})", list_ref(f.key))
        }
        _ if matches!(f.saved, Saved::Exactly(_)) => {
            format!("pick({}, {get}, {d})", list_ref(f.key))
        }
        Shape::Int if f.saved == Saved::Counter => {
            format!("Math.max(0, Math.round(num({get}, {d})))")
        }
        Shape::Int => format!(
            "clamp(Math.round(num({get}, {d})), {}, {})",
            js_num(f.min),
            js_num(f.max)
        ),
        Shape::Linear | Shape::Log => {
            format!(
                "clamp(num({get}, {d}), {}, {})",
                js_num(f.min),
                js_num(f.max)
            )
        }
    }
}

/// The settings as a tree: a dotted key ('osc.0.wave', 'amp.attack') is a field of an object
/// (or of an array's entry, for a number) inside the settings.
enum Node {
    Leaf(&'static Field),
    Branch(Vec<(String, Node)>),
}

fn insert(tree: &mut Vec<(String, Node)>, path: &[&str], f: &'static Field) {
    let (head, rest) = (path[0], &path[1..]);
    if rest.is_empty() {
        if !tree.iter().any(|(k, _)| k == head) {
            tree.push((head.into(), Node::Leaf(f)));
        }
        return;
    }
    if !tree.iter().any(|(k, _)| k == head) {
        tree.push((head.into(), Node::Branch(Vec::new())));
    }
    if let Some((_, Node::Branch(b))) = tree.iter_mut().find(|(k, _)| k == head) {
        insert(b, rest, f);
    }
}

fn accessor(base: &str, seg: &str) -> String {
    if seg.chars().all(|c| c.is_ascii_digit()) {
        // An entry of a list: only a list has entries (a saved object `{ 0: .. }` has none).
        format!("at({base}, {seg})")
    } else {
        format!("{base}?.{seg}")
    }
}

fn emit(tree: &[(String, Node)], get: &str, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    let array = tree
        .iter()
        .all(|(k, _)| k.chars().all(|c| c.is_ascii_digit()));
    out.push_str(if array { "[\n" } else { "{\n" });
    for (k, n) in tree {
        let g = accessor(get, k);
        out.push_str(&pad);
        out.push_str("  ");
        if !array {
            let _ = write!(out, "{}: ", js_key(k));
        }
        match n {
            Node::Leaf(f) => out.push_str(&read(f, &g)),
            Node::Branch(b) => emit(b, &g, indent + 2, out),
        }
        out.push_str(",\n");
    }
    out.push_str(&pad);
    out.push_str(if array { "]" } else { "}" });
}

fn role(r: Role) -> &'static str {
    match r {
        Role::Audio => "audio",
        Role::Midi => "midi",
        Role::Rack => "rack",
        Role::Instrument | Role::Params => "instrument",
        Role::MidiRack => "midiRack",
    }
}

/// Its module's text.
pub fn module(e: &Entry) -> String {
    let m = e.manifest();
    let mut o = String::new();
    let source = match e {
        Entry::Kind(..) => "kind",
        Entry::Instrument(..) => "instrument",
    };
    let _ = writeln!(
        o,
        "// {} ({source} {}): generated from its manifest (ripple_engine::kinds) by\n\
         // `cargo run -p ripple-engine --example manifests`. Do not edit: change the manifest.\n\
         import {{ IMPORTS }} from '../registry.js';\n",
        m.name, m.key
    );
    // Choice lists.
    let lists: Vec<(&str, String)> = m
        .fields
        .iter()
        .chain(m.extra)
        .filter_map(|f| list_literal(f).map(|l| (f.key, l)))
        .fold(Vec::new(), |mut v, (k, l)| {
            if !v.iter().any(|(o, _)| *o == k) {
                v.push((k, l));
            }
            v
        });
    o.push_str("// The choices' entries, by field.\nexport const LISTS = {");
    for (k, l) in &lists {
        let _ = write!(o, "\n  {}: {l},", js_key(k));
    }
    o.push_str(if lists.is_empty() {
        "};\n\n"
    } else {
        "\n};\n\n"
    });
    // Number fields' ranges (for cards' knobs).
    let ranges: Vec<&Field> = m
        .fields
        .iter()
        .chain(m.extra)
        .filter(|f| f.is_saved() && f.saved != Saved::Counter)
        .filter(|f| matches!(f.shape, Shape::Linear | Shape::Log | Shape::Int))
        .fold(Vec::new(), |mut v, f| {
            if !v.iter().any(|o: &&Field| o.key == f.key) {
                v.push(f);
            }
            v
        });
    o.push_str("// The numbers' ranges, by field: [min, max].\nexport const RANGES = {");
    for f in &ranges {
        let _ = write!(
            o,
            "\n  {}: [{}, {}],",
            js_key(f.key),
            js_num(f.min),
            js_num(f.max)
        );
    }
    o.push_str(if ranges.is_empty() {
        "};\n\n"
    } else {
        "\n};\n\n"
    });
    // Settings maker.
    let mut tree = Vec::new();
    let saved: Vec<&'static Field> = m
        .fields
        .iter()
        .chain(m.extra)
        .filter(|f| f.is_saved())
        .collect();
    let ordered = m
        .saved_order
        .iter()
        .filter_map(|k| saved.iter().find(|f| f.key == *k));
    for f in ordered.chain(&saved).copied() {
        let path: Vec<&str> = f.key.split('.').collect();
        insert(&mut tree, &path, f);
    }
    if m.fields.iter().chain(m.extra).any(|f| {
        f.is_saved()
            && f.key
                .split('.')
                .any(|seg| seg.chars().all(|c| c.is_ascii_digit()))
    }) {
        o.push_str("// Entry i of a saved list (nothing when it isn't one).\nconst at = (list, i) => (Array.isArray(list) ? list[i] : undefined);\n\n");
    }
    o.push_str("// Its saved settings, each held to its range (its default when missing or wrong).\nexport const settingsOf = (x) => (");
    emit(&tree, "x", 0, &mut o);
    o.push_str(");\n\n");
    // Layout and parameters.
    o.push_str("// The engine's numbers, in from_floats order ([field, list]: a choice sent as its index).\nexport const layout = [");
    for f in m.fields {
        match f.shape {
            Shape::Choice(_) => {
                let _ = write!(o, "\n  [{}, {}],", js_str(f.key), list_ref(f.key));
            }
            _ => {
                let _ = write!(o, "\n  {},", js_str(f.key));
            }
        }
    }
    o.push_str("\n];\n\n");
    o.push_str("// What automation, macros, clip envelopes, modulators and knob surfaces move.\nexport const params = [");
    for f in m.params() {
        let p = f.param.expect("a parameter");
        let _ = write!(
            o,
            "\n  kp({}, {}, {}, {}, {}, {}),",
            js_str(f.key),
            js_str(p.name),
            js_num(p.min),
            js_num(p.max),
            js_str(p.unit),
            p.log
        );
    }
    o.push_str(if m.params().is_empty() {
        "];\n\n"
    } else {
        "\n];\n\n"
    });
    // The numbers the page sends (an instrument's rl_synth3).
    if matches!(e, Entry::Instrument(..)) {
        o.push_str(
        "// Settings as the engine's numbers, in layout order.\nexport const floatsOf = (s) => [",
    );
        for f in m.fields {
            let get = f.key.split('.').fold("s".to_string(), |g, seg| {
                if seg.chars().all(|c| c.is_ascii_digit()) {
                    format!("{g}[{seg}]")
                } else {
                    format!("{g}.{seg}")
                }
            });
            let v = match (f.shape, f.saved) {
                (_, Saved::Computed) => "0".to_string(),
                (Shape::Bool, _) => format!("{get} ? 1 : 0"),
                (Shape::Choice(_), _) => format!("{}.indexOf({get})", list_ref(f.key)),
                _ => get,
            };
            let _ = write!(o, "\n  {v},");
        }
        o.push_str("\n];\n\n");
    }
    // Presets and the check.
    if !m.presets.is_empty() {
        o.push_str(
            "// Factory presets: [name, settings over the defaults].\nexport const presets = [",
        );
        for (name, pairs) in m.presets {
            let _ = write!(o, "\n  [{}, {}],", js_str(name), js_object(m, pairs));
        }
        o.push_str("\n];\n\n");
    }
    let mut check = Vec::new();
    if !m.check.card.is_empty() {
        check.push(format!("card: {}", js_str(m.check.card)));
    }
    if !m.check.heard.is_empty() {
        check.push(format!("heard: {}", js_object(m, m.check.heard)));
    }
    if !check.is_empty() {
        let _ = writeln!(
            o,
            "// What scripts/check-lite.cjs looks for.\nexport const check = {{ {} }};\n",
            check.join(", ")
        );
    }
    let about = (!m.about.is_empty()).then(|| format!("  about: {},\n", js_str(m.about)));
    let extras = |o: &mut String| {
        if !m.presets.is_empty() {
            o.push_str("  presets,\n");
        }
        if !check.is_empty() {
            o.push_str("  check,\n");
        }
    };
    match e {
        Entry::Kind(k, _) => {
            o.push_str("// Its entry for registerDevice (core/devices/registry.js), but for its card.\nexport default {\n");
            let _ = writeln!(o, "  key: {},", js_str(m.key));
            o.push_str(about.as_deref().unwrap_or(""));
            let _ = writeln!(
                o,
                "  kind: {{\n    code: {}, name: {}, role: {}, settings: (x) => settingsOf(x),\n    layout, params,{}\n  }},",
                m.code,
                js_str(m.name),
                js_str(role(m.role)),
                if k.modulator { " modulator: true," } else { "" }
            );
            extras(&mut o);
            o.push_str("};\n");
        }
        Entry::Instrument(i, _, _) => {
            o.push_str("// Its entry for registerInstrument (core/devices/registry.js), but for its card.\nexport default {\n");
            let _ = writeln!(
                o,
                "  key: {}, name: {}, code: {},",
                js_str(m.key),
                js_str(m.name),
                i.code
            );
            o.push_str(about.as_deref().unwrap_or(""));
            if !m.tags.is_empty() {
                let _ = writeln!(o, "  tags: {},", js_str(&m.tags.join(" ")));
            }
            o.push_str("  of: (x) => settingsOf(x),\n  floats: (s) => floatsOf(s),\n");
            let _ = writeln!(o, "  device: {{ code: {}, layout, params }},", m.code);
            extras(&mut o);
            o.push_str("};\n");
        }
    }
    // Import only the helpers the module uses.
    let used: Vec<&str> = ["kp", "num", "clamp", "pick"]
        .into_iter()
        .filter(|h| o.contains(&format!("{h}(")))
        .collect();
    let imports = if used.is_empty() {
        String::new()
    } else {
        format!("import {{ {} }} from '../registry.js';\n", used.join(", "))
    };
    o.replacen("import { IMPORTS } from '../registry.js';\n", &imports, 1)
}
