//! MP3 export for the browser, kept out of the engine's module so the audio thread never loads
//! it. A plain WebAssembly module with C exports, used by the export worker:
//!
//! 1. `mp3_input(frames)` returns where to write `frames` interleaved stereo f32 frames.
//! 2. `mp3_encode(frames, kbps)` encodes them at 48 kHz, CBR; returns the MP3's length in bytes,
//!    or -1 on failure.
//! 3. `mp3_output()` returns where those bytes are. `mp3_free()` releases both buffers.

use rusty_mp3::{Mp3Encoder, Mp3EncoderConfig};
use std::cell::RefCell;

thread_local! {
    static INPUT: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

const RATE: u32 = 48_000;

/// Encodes interleaved stereo f32 at 48 kHz to a CBR MP3 (with a LAME-style Info tag, so
/// players know its exact length).
pub fn encode(interleaved: &[f32], kbps: u32) -> Result<Vec<u8>, rusty_mp3::Error> {
    let mut enc = Mp3Encoder::new(Mp3EncoderConfig {
        bitrate_kbps: kbps,
        vbr_quality: None,
    });
    let mut out =
        Vec::with_capacity(interleaved.len() / 2 * kbps as usize / 8 / RATE as usize * 1000 + 4096);
    enc.push_pcm_f32(interleaved, 2, RATE)?;
    enc.finish();
    while let Ok(packet) = enc.next_packet() {
        out.extend_from_slice(&packet);
    }
    Ok(out)
}

#[no_mangle]
pub extern "C" fn mp3_input(frames: u32) -> usize {
    INPUT.with(|i| {
        let mut i = i.borrow_mut();
        i.clear();
        i.resize(frames as usize * 2, 0.0);
        i.as_mut_ptr() as usize
    })
}

#[no_mangle]
pub extern "C" fn mp3_encode(frames: u32, kbps: u32) -> i32 {
    let result = INPUT.with(|i| {
        let i = i.borrow();
        let n = (frames as usize * 2).min(i.len());
        encode(&i[..n], kbps)
    });
    match result {
        Ok(bytes) => OUTPUT.with(|o| {
            let len = bytes.len() as i32;
            *o.borrow_mut() = bytes;
            len
        }),
        Err(_) => -1,
    }
}

#[no_mangle]
pub extern "C" fn mp3_output() -> usize {
    OUTPUT.with(|o| o.borrow().as_ptr() as usize)
}

#[no_mangle]
pub extern "C" fn mp3_free() {
    INPUT.with(|i| *i.borrow_mut() = Vec::new());
    OUTPUT.with(|o| *o.borrow_mut() = Vec::new());
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_mp3::Mp3Decoder;

    #[test]
    fn encodes_a_second_of_stereo_that_decodes_back() {
        let pcm: Vec<f32> = (0..RATE as usize)
            .flat_map(|i| {
                let t = i as f32 / RATE as f32;
                [
                    0.5 * (std::f32::consts::TAU * 440.0 * t).sin(),
                    0.25 * (std::f32::consts::TAU * 660.0 * t).sin(),
                ]
            })
            .collect();
        let mp3 = encode(&pcm, 320).unwrap();
        // 320 kbps for a second is 40 kB, give or take the tag and padding.
        assert!(
            mp3.len() > 35_000 && mp3.len() < 45_000,
            "{} bytes",
            mp3.len()
        );
        let mut dec = Mp3Decoder::new();
        dec.push(&mp3);
        dec.flush();
        let mut frames = 0;
        let mut energy = [0.0f64; 2];
        while let Ok(f) = dec.next_frame() {
            assert_eq!(f.sample_rate, RATE);
            assert_eq!(f.channels, 2);
            for (i, s) in f.samples.iter().enumerate() {
                energy[i % 2] += (*s as f64).powi(2);
            }
            frames += f.samples.len() / 2;
        }
        assert!(frames >= RATE as usize, "decoded {frames} frames");
        assert!(
            energy[0] > energy[1] * 2.0,
            "left louder than right, as encoded"
        );
    }

    #[test]
    fn the_c_exports_round_trip() {
        let p = mp3_input(4800) as *mut f32;
        // SAFETY: mp3_input sized the buffer for 4800 stereo frames.
        unsafe { std::slice::from_raw_parts_mut(p, 9600).fill(0.1) };
        let n = mp3_encode(4800, 192);
        assert!(n > 0);
        assert_ne!(mp3_output(), 0);
        mp3_free();
    }
}
