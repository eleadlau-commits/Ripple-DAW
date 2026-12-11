//! A plug-in sandbox on its own (the desktop app runs itself with `--plughost` instead): see
//! `ripple_vst3::sandbox`. Arguments: the shared memory's name, the module, the class id in
//! hex, the largest block, the mode.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ripple_vst3::sandbox::child_main(&args)
}
