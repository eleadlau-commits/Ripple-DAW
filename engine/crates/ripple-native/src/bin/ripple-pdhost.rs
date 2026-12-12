//! An isolated Pd patch's process on its own (the desktop app runs itself with `--pdhost`
//! instead): see `ripple_native::pd_host`. Its argument is the shared memory's name.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    ripple_native::pd_host::child_main(&args)
}
