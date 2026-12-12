//! `ripple-stems`: Ripple Stems' offline pass from a terminal.
//!
//! ```text
//! ripple-stems song.wav [--out folder] [--best] [--model htdemucs-v1.onnx]
//! ```
//!
//! Writes "song (Drums).wav", "(Bass)", "(Other)" and "(Vocals)" (48 kHz 32-bit float) into the
//! folder (the recording's own by default). Demucs is downloaded once (174 MB, checked) unless
//! `--model` names it; ONNX Runtime is the one beside this program, or `ORT_DYLIB_PATH`.

use ripple_plugin_stems::demucs::Quality;
use ripple_plugin_stems::offline::render_stems;
use ripple_plugin_stems::runtime::Separator;
use std::io::Write;
use std::path::PathBuf;

fn main() {
    let mut input = None;
    let mut out = None;
    let mut model = None;
    let mut quality = Quality::Fast;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--out" => out = args.next().map(PathBuf::from),
            "--model" => model = args.next().map(PathBuf::from),
            "--best" => quality = Quality::Best,
            "-h" | "--help" => {
                println!(
                    "ripple-stems song.wav [--out folder] [--best] [--model htdemucs-v1.onnx]"
                );
                return;
            }
            _ => input = Some(PathBuf::from(a)),
        }
    }
    let Some(input) = input else {
        eprintln!(
            "usage: ripple-stems song.wav [--out folder] [--best] [--model htdemucs-v1.onnx]"
        );
        std::process::exit(2);
    };
    let out = out.unwrap_or_else(|| input.parent().map(PathBuf::from).unwrap_or_default());
    let mut net = match model.as_deref().map(Separator::load).transpose() {
        Ok(n) => n,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    let mut last = String::new();
    let mut progress = |phase: &str, share: f32| {
        let line = format!("\r{phase} {:3}%", (share * 100.0).round());
        if line != last {
            eprint!("{line}");
            let _ = std::io::stderr().flush();
            last = line;
        }
    };
    let net = net
        .as_mut()
        .map(|n| n as &mut dyn ripple_plugin_stems::demucs::Network);
    match render_stems(&input, &out, quality, net, &mut progress) {
        Ok(files) => {
            eprintln!();
            for f in files {
                println!("{}", f.display());
            }
        }
        Err(e) => {
            eprintln!("\n{e}");
            std::process::exit(1);
        }
    }
}
