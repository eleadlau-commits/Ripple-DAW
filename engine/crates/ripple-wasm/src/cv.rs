//! The CV set's and the MIDI Monitor's board (`ripple_engine::kinds::cv_io`): what a device
//! measured (a voltage, a tempo heard, a calibration, the last MIDI messages), for its card.

use ripple_engine::kinds::cv_io::{board_read, BOARD_WORDS};

thread_local! {
    static BOARD: std::cell::Cell<[f32; BOARD_WORDS]> = const { std::cell::Cell::new([0.0; BOARD_WORDS]) };
}

/// Copies board slot `slot` (0-based) out and returns where its `BOARD_WORDS` numbers are.
#[no_mangle]
pub extern "C" fn rl_cv_board_ptr(slot: u32) -> usize {
    BOARD.with(|b| {
        let mut words = [0.0; BOARD_WORDS];
        board_read(slot as usize, &mut words);
        b.set(words);
        b.as_ptr() as usize
    })
}
