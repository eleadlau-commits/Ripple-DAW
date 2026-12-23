# Third-party sources

Ripple Workspace contains no third-party code in its engine or app beyond the Rust crates and
npm packages its manifests list (each under its own licence), the machine-learning models
and the code around them listed under "Stem separation and audio to MIDI", and the
MIT-licensed DSP translated into Rust that the sections below name, with its licence text.
The rest of the DSP below was written for Ripple from published descriptions: papers, books
and articles that explain the methods. No code was copied from them, and nothing comes from
GPL, LGPL or AGPL projects or from any commercial product. Each is also credited in a comment
where it is used. Code ported from permissively licensed projects (MIT) is marked as such in
its section, with the licence text.
npm packages its manifests list (each under its own licence), and the machine-learning models
and the code around them listed under "Stem separation and audio to MIDI" at the end. The DSP below was written for

npm packages its manifests list (each under its own licence) and the ARA API declarations
below (Apache-2.0). The DSP below was written for
Ripple from published descriptions: papers, books and articles that explain the methods. No
code was copied from them, and nothing comes from GPL, LGPL or AGPL projects or from any
commercial product. Each is also credited in a comment where it is used.

## Wavetable synth (`engine/crates/ripple-engine/src/wavetable.rs`)

| What | Source |
|---|---|
| Band-limited mipmapped wavetables (one table per octave, harmonics cut so nothing folds into the audible band) | T. Stilson and J. O. Smith, "Alias-Free Digital Synthesis of Classic Analog Waveforms", ICMC 1996; Nigel Redmon, EarLevel Engineering, "Wavetable oscillator" article series, 2012 |
| Zero-delay-feedback state-variable filter (TPT) | Vadim Zavalishin, *The Art of VA Filter Design*, rev. 2.1.2 (Native Instruments, 2020), ch. 4; Andrew Simper (Cytomic), "Solving the continuous SVF equations using trapezoidal integration and equivalent currents", 2013 |
| Four-pole ladder with the zero-delay feedback solved in closed form | Zavalishin, *The Art of VA Filter Design*, ch. 5 |
| The tables' FFT | Our own radix-2 FFT (`master.rs`), the textbook Cooley-Tukey algorithm |
| Parabolic sine for the sub oscillator | The well-known parabolic approximation with its "extra precision" refinement (public-domain folklore, for example the devmaster.net forum post by Nicolas Capens, 2006) |
| Window for the aliasing test | F. J. Harris, "On the Use of Windows for Harmonic Analysis with the Discrete Fourier Transform", Proc. IEEE 66(1), 1978 (4-term Blackman-Harris) |

## Inserts (`engine/crates/ripple-engine/src/inserts.rs`, `devices.rs`)

| What | Source |
|---|---|
| EQ Eight's bells, shelves, cuts and notch | Robert Bristow-Johnson, "Cookbook formulae for audio EQ biquad filter coefficients" (public); the 48 dB/oct cuts use the section Q's of an 8th-order Butterworth filter (pole angles; any filter-design text) |
| Halfband oversampling filters (2x, 4x) for the Saturator | Windowed-sinc design with a Kaiser window (J. F. Kaiser, "Nonrecursive digital filter design using the I0-sinh window function", 1974), run polyphase as in R. E. Crochiere and L. R. Rabiner, *Multirate Digital Signal Processing* (Prentice-Hall, 1983). The tap values were generated for Ripple with NumPy |
| Antiderivative anti-aliasing of the Saturator's curves (and their antiderivatives for the tape and fold curves) | J. D. Parker, V. Zavalishin and E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution", DAFx-16, 2016 |
| Fast tanh (7th-order continued fraction) | J. H. Lambert's continued fraction for tanh (1768), truncated |
| Glue Compressor's curve and dual release | The curve is Ripple's existing soft-knee compressor (`fx::gain_reduction`); the blend of a fast and a slow release is our own take on the program-dependent release that bus-compressor literature describes |
| Utility's DC blocker | The standard one-pole, one-zero DC blocker, y[n] = x[n] - x[n-1] + R y[n-1] (J. O. Smith, *Introduction to Digital Filters*, CCRMA, "DC blocker") |
| Redux | A sample-and-hold rate reducer and a uniform mid-tread quantiser (textbook) |

## Sampler (`engine/crates/ripple-engine/src/sampler.rs`, `core/lite.js`)

| What | Source |
|---|---|
| Loop crossfade (blending the end of the loop with the material one loop length earlier) | The standard equal-gain loop crossfade that sampler manuals and texts describe (for example C. Roads, *The Computer Music Tutorial*, MIT Press, 1996, "Sampling") |
| Slicing by transients | Ripple's own onset detector (`stretch::transients`) |

## Round two devices (`engine/crates/ripple-engine/src/kinds/echo.rs`, `kinds/drum_buss.rs`, `kinds/roar.rs`, `kinds/shifter.rs`, `kinds/vocoder.rs`, `kinds/hybrid.rs`, `convolution.rs`, `drift.rs`, `fm.rs`, `fx2.rs`)

| What | Source |
|---|---|
| Echo's read heads (4-point, 3rd-order Hermite interpolation; also the Roar feedback line) | Olli Niemitalo, "Polynomial Interpolators for High-Quality Resampling of Oversampled Audio", 2001 |
| Echo's and Roar's loop filters (zero-delay-feedback state-variable filter) | Andrew Simper (Cytomic), "Linear Trapezoidal Integrated SVF", 2013; Zavalishin, *The Art of VA Filter Design*, ch. 4 |
| Echo's in-loop reverb (four-line feedback delay network, Householder matrix, Schroeder allpasses) | J.-M. Jot and A. Chaigne, "Digital delay networks for designing artificial reverberators", AES 90th Convention, 1991; M. R. Schroeder, "Natural sounding artificial reverberation", JAES 10(3), 1962 |
| Echo's wow and flutter figures | V. Välimäki, S. Bilbao, J. O. Smith, J. S. Abel, J. Pakarinen and D. Berners, "Virtual analog effects", in U. Zölzer (ed.), *DAFX*, 2nd ed. (Wiley, 2011), section 12.4 |
| Drum Buss drive with antiderivative anti-aliasing | Parker, Zavalishin and Le Bivic, DAFx-16, 2016 (as above) |
| Drum Buss transient shaper (fast against slow envelope) | J. D. Reiss and A. McPherson, *Audio Effects: Theory, Implementation and Application* (CRC, 2014), ch. 6 |
| Drum Buss Boom (two-pole resonator, radius from T60) | J. O. Smith, *Introduction to Digital Filters* (CCRMA, 2007), "The Two-Pole Resonator" |
| Roar's wavefolders | F. Esqueda, H. Pöntynen, J. D. Parker and S. Bilbao, "Virtual Analog Models of the Lockhart and Serge Wavefolders", Applied Sciences 7(12), 2017 (their character; the curves here are plain sine and triangle folds) |
| Roar's oversampling and band split | Crochiere and Rabiner (as above); the existing 4th-order Linkwitz-Riley crossover (`effects::Crossover`) |
| Shifter, pitch mode (two Hann grains, each spliced where the waveform matches best) | W. Verhelst and M. Roelands, "An overlap-add technique based on waveform similarity (WSOLA) for high quality time-scale modification of speech", ICASSP 1993; E. Moulines and F. Charpentier, "Pitch-synchronous waveform processing techniques for text-to-speech synthesis using diphones", Speech Communication 9, 1990 |
| Shifter, frequency mode (Hilbert transformer: two chains of four 2nd-order allpasses; the coefficients are Niemitalo's published values) | Olli Niemitalo, "Hilbert transform", yehar.com, 2001 (published for free use) |
| Vocoder (channel vocoder) | H. Dudley, "The Vocoder", Bell Labs Record 18, 1939; U. Zölzer (ed.), *DAFX*, 2nd ed., section 8.3 |
| Vocoder band passes | Robert Bristow-Johnson's cookbook (as above), Q from bandwidth in octaves |
| Band-limited saw and pulse (Vocoder carrier, Drift) | V. Välimäki and A. Huovilainen, "Antialiasing oscillators in subtractive synthesis", IEEE Signal Processing Magazine 24(2), 2007 (polyBLEP) |
| Noise (Echo hiss, Vocoder, Hybrid's responses, Drift's drift) | G. Marsaglia, "Xorshift RNGs", Journal of Statistical Software 8(14), 2003 |
| Partitioned convolution with no extra delay (non-uniform partition) | W. G. Gardner, "Efficient convolution without input-output delay", JAES 43(3), 1995; G. García, "Optimal filter partition for efficient convolution with short input/output delay", AES 113th Convention, 2002 |
| Uniformly partitioned overlap-save with a frequency-domain delay line | F. Wefers, *Partitioned convolution algorithms for real-time auralization*, PhD thesis, RWTH Aachen, 2015, ch. 5 |
| Two real channels in one complex FFT; the FFT itself (iterative radix-2/radix-4 Cooley-Tukey) | A. V. Oppenheim and R. W. Schafer, *Discrete-Time Signal Processing*, 3rd ed. (Pearson, 2010); J. O. Smith, *Mathematics of the DFT* (CCRMA, 2007) |
| Hybrid Reverb's synthetic impulse responses (early taps, three-band decaying noise tail) | J. A. Moorer, "About this reverberation business", Computer Music Journal 3(2), 1979; J.-M. Jot, "An analysis/synthesis approach to real-time artificial reverberation", ICASSP 1992; V. Välimäki, J. D. Parker, L. Savioja, J. O. Smith and J. S. Abel, "Fifty years of artificial reverberation", IEEE TASLP 20(5), 2012 |
| Drift's filters (TPT state-variable and ladder) | Zavalishin, *The Art of VA Filter Design*, ch. 4 and 5 (the existing `wavetable.rs` filters) |
| Drift's oscillator and filter drift (low-passed noise on pitch and cutoff) | W. Pirkle, *Designing Software Synthesizer Plug-Ins in C++*, 2nd ed. (Focal, 2021), the analog-modelling chapters |
| FM synthesis (phase modulation of sines) | J. Chowning, "The synthesis of complex audio spectra by means of frequency modulation", JAES 21(7), 1973 |
| FM's algorithms and operator feedback (averaging the last two outputs) | The published four-operator algorithm charts of Yamaha's DX/TX instruments (1-8) and the DX7's documented feedback; three more common wirings |

## Other published methods


- **Ramer-Douglas-Peucker line simplification** (`thinPoints` in `core/lite.js`): thins written
  automation and the Simplify Envelope command. U. Ramer, "An iterative procedure for the
  polygonal approximation of plane curves", Computer Graphics and Image Processing 1 (1972);
  D. Douglas and T. Peucker, "Algorithms for the reduction of the number of points required to
  represent a digitized line or its caricature", The Canadian Cartographer 10 (1973). An
  algorithm from the literature, written here from its description.

## Ableton Link (`engine/crates/ripple-native/src/link.rs`)

Ableton's own Link library is GPL-2.0 (or a commercial licence), and the Rust crates found for
Link (`rusty_link`, which wraps it, and `ableton-link-rs`, GPL-3.0) are GPL too, so none of
them is used. Ripple's Link peer was written from a public clean-room protocol description:

| What | Source |
|---|---|
| Wire format, discovery (Alive, Response, ByeBye on 224.76.78.75:20808), ping/pong measurement, session election, timeline and start/stop rules | structuresound, "link-wire-spec" v0.5.1, chapters 0 to 2, <https://github.com/structuresound/link-wire-spec>. Specification text under the Creative Commons Attribution 4.0 International licence, <https://creativecommons.org/licenses/by/4.0/legalcode>. Not affiliated with or endorsed by Ableton. No code from that repository was used (it holds none beyond MIT test tooling), only the facts its text documents |
| The design: ghost time, the median filter over ping/pong offsets, the older session winning | F. Goltz, "Ableton Link: A technology to synchronize music software", Proceedings of the Linux Audio Conference 2018, <https://lac.linuxaudio.org/2018/pdf/24-paper.pdf> |

"Ableton" and "Link" are Ableton AG's trademarks; Ripple names them only to say what it
works with.

## MIDI clock (`engine/crates/ripple-native/src/clock.rs`, `app/web/lite/midiclock.js`)

Timing clock (24 a quarter note), Start, Continue, Stop and Song Position Pointer as the MIDI
1.0 Detailed Specification (MIDI Association) defines them.

## Grid controllers (`app/web/lite/grid.js`)

The Launchpad's programmer-mode note and controller layout and its LED colour palette, from
Novation's published programmer's reference manuals for the Launchpad X and Launchpad Mini
MK3 (public documentation).

The Programmer / Live mode switch SysEx (`app/web/lite/surfaces/launchpad.js`: F0h 00h 20h 29h
02h, the model byte 0Ch / 0Dh / 0Eh, 0Eh, mode, F7h) and the drum layout (four 4 × 4 blocks from
note 36), from Novation's programmer's reference manuals for the Launchpad X, the Launchpad Mini
[MK3] and the Launchpad Pro [MK3] (`LPP3_prog_ref_guide_200415.pdf`), public documentation
published by Focusrite/Novation. Only the facts they document were used.

The factory controller layouts of the knob controllers in `app/web/lite/surfaces/encoders.js`
(DJ TechTools MIDI Fighter Twister, Behringer X-Touch Mini, Novation Launch Control XL, Arturia
BeatStep) are from their makers' public user documentation.

## Push-class controller surface (`app/web/lite/surface*.js`, `ripple-native/src/surface.rs`)

Push 2's User-mode MIDI: its port names, the Set MIDI Mode SysEx (F0 00 21 1D 01 01 0A mode F7),
the pad, button, scene and encoder numbers (its MIDI mapping chart), the encoders' two's
complement relative values and touch notes, the LED colour indices and animation channels, and
the Set LED Color Palette Entry (03h) and Reapply Color Palette (05h) SysEx with the documented
default palette entries, from Ableton's "Ableton Push 2 MIDI and Display Interface Manual"
(github.com/Ableton/push-interface, published by Ableton for developers). Push 3's port names
from Ableton's public "Push 3 MIDI FAQ". Nothing was taken from Live's control surface scripts.

Push depth (`surface-depth.js`, `push-display.js`, `ripple-native/src/push_display.rs`), from the
same manual: the Repeat, Duplicate, Quantize and Fixed Length button numbers and the scene
buttons' rate labels (its `Push2-map.json`), the touch strip's touch note, its pitch bend and mod
wheel messages and the Set Touch Strip Configuration SysEx (17h) with the manual's two example
configurations, the Set Display Brightness SysEx (08h), and the display interface: the USB ids
and bulk endpoint, the 16-byte frame header, 160 lines of 960 16-bit pixels plus 128 filler
bytes, the pixel layout and the XOR signal-shaping pattern. The display is opened with WinUSB
through Microsoft's `windows` crate (MIT or Apache-2.0); libusb (LGPL), which the manual's
example uses, is not used.

The Launchpad Pro MK3 and the other MK3s' RGB LED SysEx (03h, lighting type 03h) from
`LPP3_prog_ref_guide_200415.pdf`; the first Launchpad Pro's layout select (2Ch, 03h Programmer)
and RGB LED SysEx (0Bh) from Novation's "Launchpad Pro Programmers Reference Guide 1.01". Public
documentation published by Focusrite/Novation; only the facts they document were used.
## Round three devices (`engine/crates/ripple-engine/src/kinds/auto_pan.rs`, `kinds/beat_repeat.rs`, `kinds/grain_delay.rs`, `kinds/amp.rs`, `kinds/cabinet.rs`, `kinds/corpus.rs`, `kinds/spectral_resonator.rs`, `kinds/spectral_time.rs`, `spectral.rs`; their pictures in `app/web/lite/fx3curves.js`)

All written for Ripple from the published descriptions below; no code was copied, and nothing
was taken from Ableton's devices or any other product (the device names and controls follow
the common vocabulary of DAW effects). No recorded impulse responses are used: the Cabinet is
modelled with filters.

| What | Source |
|---|---|
| Auto Pan's constant-power (sine-law) levels | The constant-power pan law, e.g. C. Roads, *The Computer Music Tutorial* (MIT Press, 1996), "Spatialization" |
| Grain Delay's grains (Hann windows overlapped by half, constant overlap-add) | U. Zölzer (ed.), *DAFX*, 2nd ed. (Wiley, 2011), ch. 7 "Time-segment processing"; C. Roads, *Microsound* (MIT Press, 2001) |
| Grain Delay's read heads (4-point Hermite) | Olli Niemitalo, "Polynomial Interpolators for High-Quality Resampling of Oversampled Audio", 2001 (as for Echo) |
| Amp's gain stages: antiderivative anti-aliasing of the clipper x/√(1+x²) (its first-order form simplifies to (x+x₁)/(√(1+x²)+√(1+x₁²))) | J. D. Parker, V. Zavalishin and E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution", DAFx-16, 2016 |
| Amp's tone stack (the Fender Bassman's treble/middle/bass network as a third-order transfer function, bilinear transform; Marshall parts in the same network) | D. T. Yeh and J. O. Smith, "Discretization of the '59 Fender Bassman Tone Stack", DAFx-06, 2006 |
| Cabinet's speaker and microphone figures | J. Pakarinen and D. T. Yeh, "A Review of Digital Techniques for Modeling Vacuum-Tube Guitar Amplifiers", Computer Music Journal 33(2), 2009; the filters are Robert Bristow-Johnson's cookbook biquads (public) |
| Corpus: modal synthesis with two-pole resonators, normalised for steady level | J.-M. Adrien, "The missing link: modal synthesis", in *Representations of Musical Signals* (MIT Press, 1991); J. O. Smith, *Physical Audio Signal Processing* (CCRMA, 2010), "Modal Representation" and "The Two-Pole Resonator" |
| Corpus's mode ratios (free beam, tuned bar, closed pipe, circular membrane's Bessel zeros, simply supported rectangular plate) | N. H. Fletcher and T. D. Rossing, *The Physics of Musical Instruments*, 2nd ed. (Springer, 1998), ch. 2-3 |
| The spectral devices' short-time transform (Hann windows, four times overlapped, weighted overlap-add) | J. B. Allen, "Short term spectral analysis, synthesis, and modification by discrete Fourier transform", IEEE Trans. ASSP 25(3), 1977; J. O. Smith, *Spectral Audio Signal Processing* (CCRMA, 2011) |
| Spectral Time's freezer (each bin's true frequency from the phase difference between frames) and Spectral Resonator's resynthesis | J. L. Flanagan and R. M. Golden, "Phase vocoder", Bell System Technical Journal 45, 1966; M. Dolson, "The phase vocoder: a tutorial", Computer Music Journal 10(4), 1986 |
| Spectral Time's per-bin delays with feedback | V. Verfaille, U. Zölzer and D. Arfib, "Adaptive Digital Audio Effects (A-DAFx)", IEEE Trans. ASLP 14(5), 2006; Zölzer (ed.), *DAFX*, ch. 7 |
| Two real channels in one complex FFT | Oppenheim and Schafer, *Discrete-Time Signal Processing* (as for the convolution reverb); our own FFT (`convolution.rs`) |

## Warping in real time (`engine/crates/ripple-engine/src/pvoc.rs`, `stretch.rs`, `autowarp.rs`)

| What | Source |
|---|---|
| Phase vocoder with identity phase locking (Complex) | J. Laroche and M. Dolson, "Improved phase vocoder time-scale modification of audio", IEEE Trans. Speech and Audio Processing 7(3), 1999 |
| Transposition by moving each peak's region in frequency | J. Laroche and M. Dolson, "New phase-vocoder techniques for pitch-shifting, harmonizing and other exotic effects", IEEE WASPAA 1999 |
| Frames over an attack taken one to one (analysis hop equal to synthesis hop at transients), phases started afresh there | C. Duxbury, M. Davies and M. Sandler, "Improved time-scaling of musical audio using phase locking at transients", AES 112th Convention, 2002; A. Röbel, "A new approach to transient processing in the phase vocoder", DAFx-03, 2003 |
| Spectral envelope by the real cepstrum, liftered (Complex Pro's formants) | A. V. Oppenheim and R. W. Schafer, *Discrete-Time Signal Processing*, "Cepstrum analysis"; A. Röbel and X. Rodet, "Efficient spectral envelope estimation and its application to pitch shifting and envelope preservation", DAFx-05, 2005 |
| Running maximum in constant time per bin | M. van Herk, "A fast algorithm for local minimum and maximum filters on rectangular and octagonal kernels", Pattern Recognition Letters 13, 1992 |
| Arctangent polynomial | M. Abramowitz and I. A. Stegun, *Handbook of Mathematical Functions*, 1964, formula 4.4.47 |
| Auto-warp beat tracking | D. P. W. Ellis, "Beat Tracking by Dynamic Programming", Journal of New Music Research 36(1), 2007 |

## Round four sound (`engine/crates/ripple-engine/src/kinds/pedal.rs`, `kinds/erosion.rs`, `kinds/vinyl.rs`, `kinds/resonators.rs`, `kinds/spectrum.rs`, `kinds/tuner.rs`, `modulators.rs`, `analog.rs`, `electric.rs`, the Simpler modes in `sampler.rs`, the user impulse response in `kinds/hybrid.rs`; `core/sound4.js`, `app/web/lite/devices4.js`)

All written for Ripple from the published descriptions below; no code was copied, and nothing
was taken from Ableton's devices or any other product (device names and controls follow the
common vocabulary of DAW effects and instruments). A user impulse response is the person's own
file, converted to the project's 48 kHz float WAV and kept in the song.

| What | Source |
|---|---|
| Pedal's curves (tanh, hard clip, biased tanh) anti-aliased by their antiderivatives | J. D. Parker, V. Zavalishin and E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution", DAFx-16, 2016 |
| Pedal's overdrive mid hump (high-pass before the clipper, low-pass after) | D. T. Yeh, J. S. Abel and J. O. Smith, "Simplified, physically-informed models of distortion and overdrive guitar effects pedals", DAFx-07, 2007 |
| Pedal's tone stack, Resonators' input filter | Robert Bristow-Johnson, "Cookbook formulae for audio EQ biquad filter coefficients" (public) |
| Erosion (a short delay moved by a sine or a band of noise: phase modulation) | J. O. Smith, *Physical Audio Signal Processing* (CCRMA, 2010), "Variable delay lines" and "Vibrato simulation" |
| Vinyl Distortion's tracing (even-order) and pinch (odd-order, opposite per channel) distortion | J. G. Woodward, "Stereo playback distortion", JAES 11(2), 1963 |
| Resonators: tuned feedback combs with a damping low-pass (Karplus-Strong), Mode B by negative feedback | K. Karplus and A. Strong, "Digital synthesis of plucked-string and drum timbres", Computer Music Journal 7(2), 1983; D. A. Jaffe and J. O. Smith, "Extensions of the Karplus-Strong plucked-string algorithm", same issue |
| Tuner's pitch (YIN) | A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator for speech and music", JASA 111(4), 2002 |
| Spectrum's bands | the output analyser's own (`master.rs`) |
| LFO, Envelope Follower, Shaper: waves and tempo sync as Auto Filter's; peak follower with separate rise and fall (one-pole) | U. Zölzer (ed.), *DAFX*, 2nd ed. (Wiley, 2011), ch. 4 "Nonlinear processing" |
| Analog's oscillators (polyBLEP saw and pulse) | V. Välimäki and A. Huovilainen, "Antialiasing oscillators in subtractive synthesis", IEEE Signal Processing Magazine 24(2), 2007 |
| Analog's filters (zero-delay-feedback state-variable filter) | V. Zavalishin, *The Art of VA Filter Design* (Native Instruments, 2012), ch. 4; A. Simper, "Linear trapezoidal integrated SVF" (Cytomic, 2013) |
| Electric's hammer (a raised-cosine force pulse, shorter for harder felt and blows) | A. Stulov, "Hysteretic model of the grand piano hammer felt", JASA 97(4), 1995 |
| Electric's tine and tone bar (modal resonators; the clamped-free beam's overtone ratio 6.27) | J. O. Smith, *Physical Audio Signal Processing*, "Modal representation"; N. H. Fletcher and T. D. Rossing, *The Physics of Musical Instruments*, 2nd ed. (Springer, 1998), ch. 2 |
| Electric's pickup (asymmetric saturating function of the tine's displacement) | M. Shear, "Electric piano modelling", MSc thesis, UC Santa Barbara, 2011; F. Pfeifle and R. Bader, "Real-time finite-difference physical models of musical instruments on a FPGA", DAFx-12, 2012 |
| The Sampler's slices at a song tempo (each slice cut to its length at the song's tempo, with a short fade) | the "beats" style of slice-based time stretching, e.g. U. Zölzer (ed.), *DAFX*, ch. 7 "Time-segment processing" |
| Hybrid Reverb's user impulse response (energy-normalised, played by our own partitioned convolution) | W. G. Gardner, "Efficient convolution without input-output delay", JAES 43(3), 1995 (as for the convolution reverb) |

## Notes and expression (M19 W2: `engine/crates/ripple-engine/src/odds.rs`, `mpe.rs`, `fm.rs`, `simd.rs`; `app/web/lite/notegen.js`)

| What | Source |
|---|---|
| The hash a note's chance and velocity range roll from | SplitMix64's finaliser: G. L. Steele, D. Lea and C. H. Flood, "Fast splittable pseudorandom number generators", OOPSLA 2014 (constants public domain) |
| Seed's generator | Mulberry32 by Tommy Ettinger (public domain) |
| Euclidean rhythms | G. Toussaint, "The Euclidean algorithm generates traditional musical rhythms", BRIDGES 2005 (the even spreading Bjorklund's algorithm gives, written as a modular test) |
| Per-note expression | MMA RP-053, "MIDI Polyphonic Expression" (2018); VST3 note expression as Steinberg's VST 3 SDK documentation describes it (tuning, brightness, polyphonic pressure), through the `vst3` crate's bindings (MIT/Apache-2.0) |
| FM's four and eight lanes | Plain SSE/AVX and WebAssembly SIMD through Rust's `core::arch` intrinsics; no outside code |

## Stem separation and audio to MIDI (`app/web/lite/demucs.js`, `basicpitch.js`, `tomidi.js`, `spectral.js`, `ml.js`, `ml-jobs.js`, `convert.js`; `tools/models/`)

The two models and ONNX Runtime are third-party works, used under their licences. Demucs and
ONNX Runtime Web are downloaded on first use (not in the repository); Basic Pitch's model ships
in `app/web/lite/models/` with its licence and notice beside it.

| What | Source and licence |
|---|---|
| Demucs v4 (htdemucs, signature 955717e8): the pretrained network, exported to ONNX by `tools/models/export_htdemucs.py` | A. Défossez, "Hybrid Spectrogram and Waveform Source Separation", ISMIR MDX workshop, 2021; S. Rouard, F. Massa and A. Défossez, "Hybrid Transformers for Music Source Separation", ICASSP 2023. Code and weights: https://github.com/facebookresearch/demucs, **MIT licence**, Copyright (c) Meta Platforms, Inc. and affiliates (text below). The README states the release is MIT-licensed; no separate licence is given for the weights |
| Demucs's processing around the network, ported to JavaScript (`demucs.js`: chunking with triangular overlap-add, the shift trick, `TensorChunk.padded`, `_spec`/`_ispec`/`_magnitude`/`_mask`, the normalisation of `separate.py`; the export's `Core.forward` is `HTDemucs.forward` cut at the STFTs) | Demucs 4.0.1, `demucs/apply.py`, `htdemucs.py`, `spec.py`, `separate.py`, MIT licence (as above). Checked against Demucs itself by `app/web/lite/fixtures/ml-reference.json` (`tools/models/make_fixtures.py`) |
| Basic Pitch (ICASSP 2022 model, `models/basic-pitch.onnx`, the package's `nmp.onnx`) | R. M. Bittner, J. J. Bosch, D. Rubinstein, G. Meseguer-Brocal and S. Ewert, "A Lightweight Instrument-Agnostic Model for Polyphonic Note Transcription and Multipitch Estimation", ICASSP 2022. https://github.com/spotify/basic-pitch (basic-pitch 0.4.0), **Apache License 2.0**, Copyright 2022 Spotify AB; `models/basic-pitch.LICENSE` and `models/basic-pitch.NOTICE` are the package's own |
| Basic Pitch's windowing, unwrapping and note decoding, ported to JavaScript (`basicpitch.js`) | basic-pitch 0.4.0, `inference.py` and `note_creation.py`, Apache License 2.0 (as above). Changed: the melodia trick finds its next cell from one sorted list (same result), and no pitch bends are made. Checked against the package by the same fixtures |
| The same, ported to Rust for the native app (`engine/crates/ripple-plugin-stems/src/basicpitch.rs`, N7c) | From the page's `basicpitch.js` (Apache License 2.0, as above), step for step; tested against it with the page's stand-in network |
| ONNX Runtime Web 1.31.1 (`ort.webgpu.bundle.min.mjs`, `ort-wasm-simd-threaded.asyncify.wasm`), which runs both models (WebGPU, else WebAssembly) | https://github.com/microsoft/onnxruntime, **MIT licence**, Copyright (c) Microsoft Corporation |
| STFT and inverse STFT as `torch.stft`/`torch.istft` compute them; the real FFT | D. W. Griffin and J. S. Lim, "Signal estimation from modified short-time Fourier transform", IEEE Trans. ASSP 32(2), 1984; A. V. Oppenheim and R. W. Schafer, *Discrete-Time Signal Processing*, 3rd ed., ch. 9 (our own code) |
| The resampler to the models' rates (Kaiser-windowed sinc, polyphase) | J. O. Smith, "Digital Audio Resampling Home Page", CCRMA; J. F. Kaiser, 1974 (our own code) |
| Convert Melody (`tomidi.js`): YIN pitch tracking | A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator for speech and music", JASA 111(4), 2002 (our own code) |
| Convert Drums (`tomidi.js`): band-wise spectral flux, peak picking against a moving median | J. P. Bello, L. Daudet, S. Abdallah, C. Duxbury, M. Davies and M. B. Sandler, "A Tutorial on Onset Detection in Music Signals", IEEE Trans. Speech and Audio Processing 13(5), 2005; O. Gillet and G. Richard, "Automatic transcription of drum loops", ICASSP 2004 (our own code) |

Demucs's licence:

```
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

ONNX Runtime's licence is the same MIT text with "Copyright (c) Microsoft Corporation".

## Granulator, Clipper, Transient Shaper, Tape (M20: `engine/crates/ripple-engine/src/kinds/granulator.rs`, `clipper.rs`, `transient_shaper.rs`, `tape.rs`; `core/granular.js`, `core/devices/clipper.js`, `transient-shaper.js`, `tape.js`, `app/web/lite/granular-cards.js`)

Two of these are translations into Rust of MIT-licensed code (licence texts below); the others
were written for Ripple from published descriptions. Nothing was taken from Ableton's devices
or any other commercial product; the device names and controls follow the common vocabulary
of DAW effects and instruments and Ableton's public manual.

| What | Source |
|---|---|
| Granulator's grains: the window (a folded phase sharpened into a trapezoid or blended towards a raised cosine), the random stereo gains, the steady and random grain timing, the level normalised by the square root of the grains that overlap | Ported from Mutable Instruments Clouds, `clouds/dsp/grain.h` and `clouds/dsp/granular_sample_player.h`, Copyright 2014 Emilie Gillet, MIT licence, <https://github.com/pichenettes/eurorack> |
| Granular synthesis in general | C. Roads, *Microsound* (MIT Press, 2001) |
| Granulator's random grain timing as exponential gaps (a Poisson process) | Any probability text (the exponential distribution of the gaps of a Poisson process) |
| Tape: UnBox, Soften, the Spiral curve, the head bump, ADClip, the interleaved filter sets | Ported from Airwindows "Tape", `plugins/LinuxVST/src/Tape/TapeProc.cpp`, Copyright (c) 2018 Chris Johnson, MIT licence, <https://github.com/airwindows/airwindows> |
| Clipper's oversampling | The Saturator's halfband filters (see Inserts above) |
| Clipper's soft knee (linear, then a tanh into the ceiling) | U. Zölzer (ed.), *DAFX*, 2nd ed. (Wiley, 2011), ch. 4 "Nonlinear processing" |
| Clipper's analog curve (biased tanh, even harmonics) and its DC blocker | D. T. Yeh, J. S. Abel and J. O. Smith, "Simplified, physically-informed models of distortion and overdrive guitar effects pedals", DAFx-07, 2007; J. O. Smith, *Introduction to Digital Filters* (CCRMA), "DC blocker" |
| Transient Shaper's differential envelopes (fast against slow followers for the attack, slow-falling against fast-falling for the sustain, the gain from their gap in dB) | The method of the SPL Transient Designer as its published manual describes it; J. D. Reiss and A. P. McPherson, *Audio Effects: Theory, Implementation and Application* (CRC Press, 2014), ch. 6; U. Zölzer (ed.), *DAFX*, ch. 4, on envelope followers |

### Mutable Instruments Clouds (MIT)

```
Copyright 2014 Emilie Gillet.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

### Airwindows (MIT)

```
MIT License

Copyright (c) 2018 Chris Johnson

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Drum Synth, Mallet and Modal Resonator (`engine/crates/ripple-engine/src/drumsynth.rs`, `modal.rs`; `core/drumsynth.js`, `app/web/lite/drumsynth-ui.js`)

These are ports of MIT-licensed code (translated into Rust, not copied verbatim), under the
licence below.

| What | Source |
|---|---|
| 808 bass drum, 909-like bass drum, 808 snare (with extra modes), 909-like snare, hi-hat (six-square metallic noise and ring-modulated noise, swing and linear VCAs) | Mutable Instruments Plaits, `plaits/dsp/drums/analog_bass_drum.h`, `synthetic_bass_drum.h`, `analog_snare_drum.h`, `synthetic_snare_drum.h`, `hi_hat.h`, Copyright 2016 Emilie Gillet, MIT licence, https://github.com/pichenettes/eurorack |
| The filters those use (trapezoidal state-variable filter, one-pole, the tan approximations, SoftLimit/SoftClip, ONE_POLE/SLOPE) | Mutable Instruments stmlib, `stmlib/dsp/filter.h`, `stmlib/dsp/dsp.h`, Copyright 2012 Emilie Gillet, MIT licence, https://github.com/pichenettes/stmlib |
| The modal resonator bank (band-pass modes, Q from the decay, cosine position weighting, odd/even modes to the two sides) | Mutable Instruments Rings, `rings/dsp/resonator.cc`, Copyright 2015 Emilie Gillet, MIT licence (as above); the bank is run four modes per SIMD lane group in `modal.rs` |
| The same drum engines, consulted only | DaisySP `Source/Drums`, Copyright 2020 Electrosmith, Corp., MIT licence, https://github.com/electro-smith/DaisySP (we ported from Plaits directly) |
| Clap, tom skin, cymbal envelope, cowbell and rim shot | Ripple's own, from the TR-808's published circuit descriptions: K. J. Werner, J. S. Abel and J. O. Smith, "A physically-informed, circuit-bendable, digital model of the Roland TR-808 bass drum circuit", DAFx-14, 2014; Gordon Reid, "Synth Secrets" (Sound On Sound, 2002) on the 808's clap, cowbell, rim shot and cymbal |
| Body mode ratios (stiff string, free bar, tuned marimba bar, circular membrane, square plate, closed pipe) | N. H. Fletcher and T. D. Rossing, *The Physics of Musical Instruments*, 2nd ed. (Springer, 1998), chs. 2, 3 and 8; the membrane's Bessel zeros and the plate's (m² + n²)/2 series computed for Ripple |
| Band-limited squares and saws (polyBLEP) | Välimäki and Huovilainen, 2007 (as above) |
| Material (decay varying with frequency, wood to metal) | Ableton's public Live manual, Collision chapter, for what the control does; no code |

MIT licence (Plaits, Rings, stmlib; DaisySP's is the same text):

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software
> and associated documentation files (the "Software"), to deal in the Software without
> restriction, including without limitation the rights to use, copy, modify, merge, publish,
> distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
> Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or
> substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
> BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
> NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
> DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

## Tension and the split racks (M20: `engine/crates/ripple-engine/src/kinds/tension.rs`, `splitter.rs`; `core/tension.js`)

| What | Source |
|---|---|
| Tension's string: a digital waveguide cut at the excitation point, each side a round-trip delay line with an inverting reflection | J. O. Smith, *Physical Audio Signal Processing* (CCRMA, 2010), "Digital Waveguide Models" and "Bowed Strings" |
| The string's losses (loop gain from T60, one-pole loss filter) and tuning that allows for the filters' phase delay | D. A. Jaffe and J. O. Smith, "Extensions of the Karplus-Strong plucked-string algorithm", Computer Music Journal 7(2), 1983 |
| The string's stiffness (a chain of first-order allpasses: high partials travel faster and sit sharp) | S. A. Van Duyne and J. O. Smith, "A simplified approach to modeling dispersion caused by stiffness in strings and plates", ICMC 1994; J. Rauhala and V. Välimäki, "Tunable dispersion filter design for piano synthesis", IEEE Signal Processing Letters 13(5), 2006 |
| Fractional delay (third-order Lagrange interpolation) | T. I. Laakso, V. Välimäki, M. Karjalainen and U. K. Laine, "Splitting the unit delay", IEEE Signal Processing Magazine 13(1), 1996; V. Välimäki, PhD thesis, Helsinki University of Technology, 1995 |
| The bow (friction junction, reflection coefficient from the bow-string velocity difference) | M. E. McIntyre, R. T. Schumacher and J. Woodhouse, "On the oscillations of musical instruments", JASA 74(5), 1983; the table's shape `(abs(slope·Δv) + 0.75)^-4` as in P. Cook and G. Scavone's Synthesis ToolKit `BowTable` (STK licence, MIT-style: https://github.com/thestk/stk/blob/master/LICENSE), written from its description |
| The hammer (a mass on a nonlinear felt spring, F = K·c^2.5) | A. Chaigne and A. Askenfelt, "Numerical simulations of piano strings", JASA 95(2), 1994; Smith, PASP, "Piano hammer modeling" |
| The plectrum (drags the string until its force exceeds what it holds, then slips) | G. Evangelista and F. Eckerholm, "Player-instrument interaction models for digital waveguide synthesis of guitar: touch and collisions", IEEE TASLP 18(4), 2010 (simplified) |
| The exciter-resonator structure (bow, strike or pluck in front of one string, body after) | Émilie Gillet's Mutable Instruments Elements and Rings (MIT licence: https://github.com/pichenettes/eurorack/blob/master/LICENSE); structure only, no code |
| The bodies' mode frequencies (guitar, violin, cello, soundboard) | N. H. Fletcher and T. D. Rossing, *The Physics of Musical Instruments*, 2nd ed. (Springer, 1998), ch. 9, 10, 12 |
| Multiband Racks' crossovers (fourth-order Linkwitz-Riley; the higher crossovers' allpasses on the lower bands so the sum is flat) | S. H. Linkwitz, "Active crossover networks for noncoincident drivers", JAES 24(1), 1976; D. Self, *The Design of Active Crossovers* (Focal Press, 2011); R. Bristow-Johnson's cookbook for the sections |
| Mid-Side Racks (M = (L+R)/2, S = (L−R)/2 and back) | M. A. Gerzon, "Stereo shuffling: new approach, old technique", Studio Sound, July 1986 |
| The card's picture of the harmonics an exciter and a pickup leave (sin(πnx) at each, falling 1/n to 1/n²) | J. O. Smith, PASP, "Ideal plucked and struck strings" |
## ARA 2 (`engine/crates/ripple-ara`, `ripple-vst3/src/ara.rs`, `ripple-testara`)

| What | Source |
|---|---|
| The ARA 2 C API (`src/sys.rs`): its types, structs and constants, generated from `ARAInterface.h` with rust-bindgen | Celemony's ARA_API, release 2.3 (github.com/Celemony/ARA_API, commit 65ec5c4), Copyright (c) 2012-2025 Celemony Software GmbH, developed in cooperation with PreSonus Software Ltd. **Apache License 2.0** (http://www.apache.org/licenses/LICENSE-2.0; the full text is `engine/crates/ripple-ara/LICENSE-ARA_API.txt`). The generated file says how it was made; only the enum constants' type was changed (to ARA's 32-bit enums) |
| ARA's VST3 interfaces (`IMainFactory`, `IPlugInEntryPoint`, `IPlugInEntryPoint2`, their IIDs and the "ARA Main Factory Class" category) | `ARAVST3.h` of the same release (Apache-2.0), written out in Rust in the style of the `vst3` crate's bindings (MIT/Apache-2.0) |
| How a host drives ARA (document controller and its editing cycles, playback renderer roles, region changes only while a renderer is switched off, partial persistence) | The headers' own documentation and `ARA_API.pdf` of the same release; no code from Celemony's ARA_Library or examples was used |


## Effects round five (M21: `engine/crates/ripple-engine/src/kinds/{filter_delay,looper,channel_eq,eq_three,dynamic_tube,auto_shift,midi_shaper}.rs`, `vocoder.rs`, `stretch.rs` Texture; `core/devices/{filter-delay,looper,channel-eq,eq-three,dynamic-tube,auto-shift,midi-shaper}.js`)

No third-party code was copied or translated for these: each is written from the published
descriptions below. (Airwindows, DaisySP and Signalsmith were considered; none had a module that
matched these devices closely enough to port as it stands.) The controls each device has follow
the public Live 12 manual's chapters of the same names; nothing was taken from Ableton's software.

| What | Source |
|---|---|
| EQ Three's crossovers (Linkwitz-Riley, 24 dB as two Butterworth second-order sections, 48 dB as two fourth-order Butterworth filters) and the allpass that keeps the low band in phase | S. H. Linkwitz, "Active crossover networks for noncoincident drivers", JAES 24(1), 1976; D. Self, *The Design of Active Crossovers* (Focal Press, 2011), ch. 4 |
| Channel EQ's and EQ Three's sections (shelves, bell, Butterworth high and low passes, allpass) | R. Bristow-Johnson, "Cookbook formulae for audio EQ biquad filter coefficients" (the "Audio EQ Cookbook") |
| Channel EQ's mid band narrowing as its gain grows (proportional Q) | D. Self, *Small Signal Audio Design*, 3rd ed. (Focal Press, 2020), ch. 15 |
| Dynamic Tube's biased, asymmetric soft-clipping curve as a tube stage | J. Pakarinen and D. T. Yeh, "A review of digital techniques for modeling vacuum-tube guitar amplifiers", Computer Music Journal 33(2), 2009; D. T. Yeh, J. S. Abel and J. O. Smith, "Simplified, physically-informed models of distortion and overdrive guitar effects pedals", DAFx-07 |
| Envelope followers (Dynamic Tube's bias envelope, the Vocoder's unvoiced detector) | U. Zölzer (ed.), *DAFX: Digital Audio Effects*, 2nd ed. (Wiley, 2011), ch. 4 |
| DC blockers | J. O. Smith, *Introduction to Digital Filters* (CCRMA), "DC blocker" |
| Filter Delay's band passes (topology-preserving state-variable filter) | V. Zavalishin, *The Art of VA Filter Design*, rev. 2.1.2 (2020), ch. 4 |
| Filter Delay's and Looper's delay lines and interpolated reads | J. O. Smith, *Physical Audio Signal Processing* (CCRMA, 2010), "Delay lines" |
| Auto Shift's and the Vocoder's pitch tracker (YIN: difference function, cumulative mean normalised difference, absolute threshold, parabolic interpolation) | A. de Cheveigné and H. Kawahara, "YIN, a fundamental frequency estimator for speech and music", JASA 111(4), 2002 |
| Auto Shift's correction (a glide of the shift towards the nearest scale note, at a retune speed) | H. A. Hildebrand, US patent 5,973,252 (1999, expired): its description only |
| Auto Shift's shifting (Shifter's grains, each started where it best continues the other) | W. Verhelst and M. Roelands, "An overlap-add technique based on waveform similarity (WSOLA)", ICASSP 1993 |
| The Vocoder's voiced/unvoiced decision (share of energy above about 4 kHz) and Enhance (per-band gain control of the carrier) | B. Gold and C. M. Rader, "The channel vocoder", IEEE Trans. Audio and Electroacoustics 15(4), 1967; Zölzer, *DAFX*, section 8.3 |
| Texture warp mode (Hann grains at half-grain hops that sum to one, read from where the warp map puts them, scattered by a fixed hash per grain) | C. Roads, *Microsound* (MIT Press, 2001), ch. 3 and 5; B. Truax, "Real-time granular synthesis with a digital signal processor", Computer Music Journal 12(2), 1988 |
| The MIDI Shaper's curve (piecewise-linear breakpoints, as the Shaper modulator's) | standard breakpoint envelope; no source code |

## Looplet, Collision and Meld (M21: `engine/crates/ripple-engine/src/kinds/looplet.rs`, `collision.rs`, `meld.rs`; `core/devices/looplet.js`, `collision.js`, `meld.js`)

| What | Source |
|---|---|
| Looplet's idea (four playheads on one sample, each looping its own region) | Ableton's public announcement of Live 13's Looplet, for what it does; no code |
| Looplet's grain mode (two Hann-windowed grains half a grain apart, summing to one) | J. O. Smith, *Spectral Audio Signal Processing* (W3K, 2011), "Overlap-Add (OLA) STFT Processing" |
| Collision's structure (mallet and noise exciters, two resonators, "1 > 2" or "1 + 2") | Ableton's public Live manual, Collision chapter; no code |
| Collision's resonators | The modal bank of `kinds/modal.rs` (after Mutable Instruments Rings, MIT; see above) |
| Meld's idea (two macro oscillators, each an engine with two macro knobs, into a filter) | Ableton's public Live 12 manual, Meld chapter, for what it does; Mutable Instruments Plaits' macro-oscillator idea (MIT licence, https://github.com/pichenettes/eurorack); no code from either |
| Meld's analog engine (polyBLEP saw and pulse) | V. Välimäki and A. Huovilainen, "Antialiasing oscillators in subtractive synthesis", IEEE Signal Processing Magazine 24(2), 2007 |
| Meld's FM engine | J. Chowning, "The synthesis of complex audio spectra by means of frequency modulation", JAES 21(7), 1973 |
| Meld's filter (zero-delay-feedback state-variable filter) | A. Simper, "Linear trapezoidal integrated SVF" (Cytomic, 2013) |

## Instruments, M22 (`kinds/meld.rs`, `drum_synth.rs`, `poli.rs`, `bass.rs`; `core/devices/meld.js`, `poli.js`, `bass.js`, `core/drumsynth.js`)

| What | Source |
|---|---|
| Meld's further engines' ideas (swarm, chord, formant, string, modal, particle) | Mutable Instruments Plaits' engines of those names, for what they do (MIT licence, Copyright 2016 Emilie Gillet, https://github.com/pichenettes/eurorack); the arithmetic is Ripple's own, no Plaits code |
| Meld's scale awareness and MPE-driven modulation matrix | Ableton's public Live 12 manual, Meld chapter, for what it does; no code |
| Meld's phase distortion engine | M. Ishibashi, US patent 4,658,691 (Casio, 1987) |
| Meld's formant engine (vowel formants) | G. E. Peterson and H. L. Barney, "Control methods used in a study of the vowels", JASA 24(2), 1952 |
| Meld's string engine | K. Karplus and A. Strong, "Digital synthesis of plucked-string and drum timbres", and D. Jaffe and J. O. Smith, "Extensions of the Karplus-Strong plucked-string algorithm", Computer Music Journal 7(2), 1983 |
| The Drum Synth's new models' ideas (FM kick, noise snare and hat, modal tom, FM cymbal, clave, conga, shaker, clang, zap) | Ableton's public descriptions of Live 12 Suite's DS devices and Live 13's Drum Synth, for what they do; no code |
| The modal tom's mode ratios (an ideal circular membrane's) | P. M. Morse, *Vibration and Sound* (McGraw-Hill, 1948) |
| Poli's and Bass's ideas | Ableton's public descriptions of Live 12 Suite's Poli and Bass, for what they do; no code |
| Poli's and Bass's oscillators (polyBLEP saw, pulse from two saws) | V. Välimäki and A. Huovilainen, IEEE SPM 24(2), 2007 |
| Bass's ladder filter (four trapezoidal one-poles, the feedback solved in closed form, the input soft clipped) | V. Zavalishin, *The Art of VA Filter Design*, rev. 2.1.2 (2020), ch. 5; A. Huovilainen, "Non-linear digital implementation of the Moog ladder filter", DAFx-04, 2004 |
| Poli's chorus (two taps of one delay line swept in opposite phases) | the bucket-brigade chorus's well-known structure (J. Dattorro, "Effect design, part 2: delay-line modulation and chorus", JAES 45(10), 1997) |

## Live 13's small gaps, M25 (`kinds/drum_synth/more.rs`, `kinds/looplet.rs`, `kinds/console_eq.rs`, `kinds/opto_comp.rs`; `core/drumsynth.js`, `core/devices/looplet.js`)

No code from anyone: the arithmetic is Ripple's own, from the published sources below.

| What | Source |
|---|---|
| The Drum Synth's nine sound types (rimshot and FX added) and the kinds of model added (vintage kick, acoustic and modal snare, digital hat and cymbal, crackle, guiro, marbles, bongo, timpani, simple drum, FM tone, liquid, metallic, laser, noise sweep); Looplet's ping-pong and its tape stop and reverse artifacts; the classic devices' tube and British class A voicing | Ableton's public Live 13 Beta release notes (https://www.ableton.com/en/release-notes/live-13-beta/), for what they name and describe; no code, no presets, no names copied |
| Struck bodies as decaying sinusoids (modal synthesis), run as rotating phasors | J. O. Smith, *Physical Audio Signal Processing* (W3K, 2010), "Modal Representation" |
| The kettle drum's air-loaded modes, the free bar's Euler-Bernoulli modes, snare wires driven by the head | N. H. Fletcher and T. D. Rossing, *The Physics of Musical Instruments*, 2nd ed. (Springer, 1998), §2.15 and §18.2; T. D. Rossing, "Acoustics of percussion instruments" (1992) |
| The drip (a damped sine whose pitch rises) | K. van den Doel, "Physically-based models for liquid sounds", ACM Transactions on Applied Perception 2(4), 2005 |
| Looplet's head output following tape speed | Faraday's law of induction, as in M. Camras, *Magnetic Recording Handbook* (1988), ch. 1 |
| Console EQ's class A drive (biased soft clip, DC blocker) and the Opto's tube stage (a square term) | U. Zölzer (ed.), *DAFX*, 2nd ed. (Wiley, 2011), ch. 4; D. Self, *Small Signal Audio Design*, ch. 2 |

## Link Audio and the Tempo Follower (M22: `engine/crates/ripple-native/src/link.rs` `audio`, `tap.rs`, `tempo_follow.rs`; `engine/crates/ripple-engine/src/dsp.rs` `Onsets`, `tempo_of_onsets`)

| What | Source |
|---|---|
| Link Audio's idea (an app's audio shared as named channels with the apps in a Link session) | Ableton's public announcement of Link Audio, for what it does. Its wire format ships only in Ableton's GPL Link library, which was not read or used: Ripple's datagrams (`_rlau_v1`) are its own, so Link Audio works between copies of Ripple Workspace |
| Stamping each packet with the session's ghost time | F. Goltz, "Ableton Link: A technology to synchronize music software", LAC 2018 (ghost time; as for Link above) |
| The Tempo Follower's idea (the tempo set by what an audio input plays) | Ableton's public Live manual, "Tempo Follower", for what it does; no code |
| The onset strength (a hop's rise in log energy after a first difference) | J. P. Bello, L. Daudet, S. Abdallah, C. Duxbury, M. Davies and M. B. Sandler, "A tutorial on onset detection in music signals", IEEE Trans. Speech and Audio Processing 13(5), 2005 |
| The tempo (autocorrelation of the onset strength weighed by a log-Gaussian preference around 120 bpm) | D. P. W. Ellis, "Beat tracking by dynamic programming", Journal of New Music Research 36(1), 2007 |

## Live 13 surface (M22 W7: `engine/crates/ripple-engine/src/linphase.rs`, `splitter.rs`; `kinds/console_eq.rs`, `program_eq.rs`, `fet_comp.rs`, `opto_comp.rs`, `bus_comp.rs`, `clipper.rs` Delta, `transient_shaper.rs` sidechain; `core/devices/{console-eq,program-eq,fet-comp,opto-comp,bus-comp,classic-math}.js`; `app/web/lite/mixslots.js`, the returns' envelope clips in `session.js`)

| What | Source |
|---|---|
| What the features do (envelope clips on returns, device slots in the mixer, linear-phase crossovers, Clipper Delta, Transient Shaper sidechain) | Ableton's public announcement of Live 13, for what they do; no code |
| Linear-phase crossovers: windowed-sinc low passes (Blackman window), bands as complementary differences | J. O. Smith, *Spectral Audio Signal Processing* (W3K, 2011), "The window method for FIR filter design"; A. V. Oppenheim and R. W. Schafer, *Discrete-Time Signal Processing*, 3rd ed., §7.5 |
| Their convolution: uniformly partitioned overlap-save with a frequency-domain delay line | W. G. Gardner, "Efficient convolution without input-output delay", JAES 43(3), 1995; the FFT is the engine's own (`convolution.rs`) |
| Console EQ, Program EQ, the compressors' detector high pass and emphasis shelf | R. Bristow-Johnson, "Cookbook formulae for audio EQ biquad filter coefficients" (public domain) |
| FET, Opto and Bus Compressor: soft-knee static curves, smoothing in the dB domain, feedback detection | D. Giannoulis, M. Massberg and J. D. Reiss, "Digital dynamic range compressor design: a tutorial and analysis", JAES 60(6), 2012 |
| Drive and gain-cell colour (tanh and cubic soft clips) | U. Zölzer (ed.), *DAFX*, 2nd ed. (Wiley, 2011), ch. 4 |
| The five classic effects | Ripple's own designs in the general manner of console, program-EQ, FET, optical and bus dynamics; no named product is modelled, no circuit or code taken |

## Effects round six (M22: `engine/crates/ripple-engine/src/kinds/overdrive.rs` to `envelope_midi.rs`, `auto_shift.rs`, `effects.rs` Chorus and Phaser; `core/devices/overdrive.js` to `envelope-midi.js`; `app/web/lite/notegen.js` LFO and Ornament)

No code was copied: each device follows the public Live 12 manual for what it does, and the
published sources below for how.

| What | Source |
|---|---|
| What each device does (Overdrive, Align Delay, Spectral Blur, Re-Enveloper, Pitch Hack, Gated Delay, Color Limiter, PitchLoop89, CC Control, Pitch, Note Echo, MPE Control, Expression Control, Envelope MIDI; Chorus's Vibrato; Phaser's Flanger and Doubler; Auto Shift's formants and MIDI; the LFO and Ornament MIDI tools) | Ableton's public Live 12 manual, for the controls and behaviour; no code |
| Overdrive's soft clipper (a biased tanh, as a diode clipper's shape) and band pass | D. T. Yeh, J. S. Abel and J. O. Smith, "Simplified, physically-informed models of distortion and overdrive guitar effects pedals", DAFx-07; V. Zavalishin, *The Art of VA Filter Design*, rev. 2.1.2 (2020), ch. 4 |
| Align Delay's speed of sound | the ideal-gas formula c = 331.3·sqrt(1 + T/273.15) m/s |
| Spectral Blur (averaging each bin's power over time, with random phases) | U. Zölzer (ed.), *DAFX*, 2nd ed. (Wiley, 2011), ch. 7; T. Wishart, *Audible Design* (Orpheus the Pantomime, 1994) |
| Re-Enveloper (a quick and a slow follower per band; their ratio raised to a power as the gain) | Zölzer, *DAFX*, ch. 4 |
| Pitch Hack's and PitchLoop89's shifting (two crossfaded taps on a delay line sweeping at the shift's rate; grains read forwards or backwards) | Zölzer, *DAFX*, ch. 6; C. Roads, *Microsound* (MIT Press, 2001), ch. 5 |
| Color Limiter's look-ahead (a running minimum over the window, then a box average) | D. Lemire, "Streaming maximum-minimum filter using no more than three comparisons per element", Nordic Journal of Computing 13(4), 2006 |
| Auto Shift's formants (linear prediction by autocorrelation and the Levinson-Durbin recursion; whitening and re-colouring with a stretched envelope) | J. Makhoul, "Linear prediction: a tutorial review", Proc. IEEE 63(4), 1975 |
| The Phaser's Flanger and Doubler (a swept fractional delay, with feedback for the Flanger) | J. O. Smith, *Physical Audio Signal Processing* (CCRMA, 2010), "Flanging" and "Delay lines" |
## The patch library (`app/web/patches`)

Ripple's own patches, written for Ripple Workspace and dedicated to the public domain under
CC0 1.0 Universal (https://creativecommons.org/publicdomain/zero/1.0/); each file says so. The
algorithms are from the literature: Karplus and Strong, "Digital Synthesis of Plucked-String
and Drum Timbres" (Computer Music Journal 7(2), 1983); Chowning, "The Synthesis of Complex Audio
Spectra by Means of Frequency Modulation" (JAES 21(7), 1973); the logistic map (May, Nature 261,
1976).

## wasi-libc and compiler-rt (in `app/web/ripple_pd.wasm` only)

The browser's build of libpd links wasi-libc (https://github.com/WebAssembly/wasi-libc: Apache
2.0 with LLVM exception, MIT, and musl's MIT for most of the C library) and LLVM compiler-rt's
wasm32 builtins (Apache 2.0 with LLVM exception), from the build machine's packages (Ubuntu
`wasi-libc`, `libclang-rt-18-dev-wasm32`); nothing of them is vendored here. Their licences
allow binary distribution without notice in the binary (the LLVM exception), and musl's MIT
notice is: "Copyright © 2005-2020 Rich Felker, et al. Permission is hereby granted, free of
charge, to any person obtaining a copy of this software ... The above copyright notice and this
permission notice shall be included in all copies or substantial portions of the Software."
(https://git.musl-libc.org/cgit/musl/tree/COPYRIGHT). `engine/crates/ripple-pd/csrc/wasm/` is
Ripple's own (stand-ins for the threads, sockets and signals WASI lacks).

## Pure Data and libpd (`engine/crates/ripple-pd/vendor/libpd`; the Patch devices)

Vendored source, built by `engine/crates/ripple-pd/build.rs` for the desktop and by
`scripts/build-pd-wasm.sh` for the browser (`app/web/ripple_pd.wasm`, linked with wasi-libc and
compiler-rt's builtins: see below). Pure Data 0.56.5 (https://github.com/pure-data/pure-data, commit
f009fd8d7b537e209e09898d487fdf1bf547da2b): `src/` (the core, without `m_memory.c`, which
`csrc/ripple_memory.c` replaces) and `extra/` (`bob~`, `bonk~`, `choice`, `fiddle~`, `loop~`,
`lrshift~`, `pique`, `sigmund~`). libpd (https://github.com/libpd/libpd, commit
ba0dc63262901d658af8bbda5e619a60fa975e78): `libpd_wrapper/` (`z_libpd`, `z_hooks`,
`x_libpdreceive`, `s_libpdmidi`). Both are under the Standard Improved BSD License (BSD-3), each
with its `LICENSE.txt`. Every vendored file was checked: none carries a GPL, LGPL or AGPL notice.
Files with their own notice: `x_vexp*.c` (expr, IRCAM; points to the BSD `LICENSE.txt`),
`d_fft_fftsg.c` (Takuya Ooura's FFT, free use with notice), `s_utf8.c` (public domain), and
`extra/choice` and `extra/loop~` (permissive notices in the files). Ripple's own code around them
(`csrc/`, `src/`) is Ripple's; `csrc/ripple_pd.c`'s abstraction loader and `csrc/ripple_pd_edit.c`
(Pd's editor driven by the tests) follow Pd's `s_loader.c`, `m_class.c`, `g_editor.c`,
`g_text.c` and `m_binbuf.c` under the same licence. The patch view's reader and writer of Pd's
file format (`app/web/lite/pd-patchtext.js`) are written afresh after the same files.

```
This software is copyrighted by Miller Puckette and others.  The following
terms (the "Standard Improved BSD License") apply to all files associated with
the software unless explicitly disclaimed in individual files:

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above  
   copyright notice, this list of conditions and the following 
   disclaimer in the documentation and/or other materials provided
   with the distribution.
3. The name of the author may not be used to endorse or promote
   products derived from this software without specific prior 
   written permission.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR ``AS IS'' AND ANY
EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR
BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED
TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,   
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING
IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF
THE POSSIBILITY OF SUCH DAMAGE.
```
## Ripple's plug-ins (M22: `engine/crates/ripple-plugin`, `ripple-plugin-spectral`; `docs/plugin.md`)

| What | Source |
|---|---|
| The VST3 interfaces the wrapper implements (a single-component effect: `IComponent`, `IAudioProcessor`, `IEditController`, `IProcessContextRequirements`; `IPluginFactory2`) | The `vst3` crate's bindings (coupler-rs/vst3-rs, MIT or Apache-2.0) of Steinberg's VST 3 SDK headers (MIT since VST 3.8); the SDK's documentation for how a single-component plug-in, its parameters and its state behave. No SDK code |
| The CLAP plug-in API (entry, plug-in factory, `params`, `state`, `audio-ports`, `latency`, `tail`) | The `clap-sys` crate (MIT or Apache-2.0), Rust bindings of free-audio/clap (MIT); the CLAP headers' documentation for threading and event rules |
| The check run in CI | free-audio/clap-validator (MIT), downloaded by the workflow, not shipped |

## Cross-origin isolation for the browser's engine threads (M23: `app/web/coi-sw.js`, `app/web/lite/threads.js`)

| What | Source |
|---|---|
| A service worker that adds `Cross-Origin-Opener-Policy` and `Cross-Origin-Embedder-Policy` to the pages it controls (and `Cross-Origin-Resource-Policy` to their subresources), registered by the page and taking hold after one reload, for hosts that can't send headers (GitHub Pages) | coi-serviceworker by Guido Zuidhof, <https://github.com/gzuidhof/coi-serviceworker>, MIT licence (below). Written again for Ripple after its approach: Ripple's leaves a page Flowstate opened alone (it needs its opener), and registers only where the page would use threads |
| WebAssembly threads on shared memory (`wasi.thread-spawn`, `wasi_thread_start`), the engine's threads build | the WASI threads proposal, <https://github.com/WebAssembly/wasi-threads> (Apache-2.0 specification); Rust's `wasm32-wasip1-threads` target and wasi-libc start the threads; the page's side is `app/web/lite/wasi-threads.js` |

```
MIT License

Copyright (c) 2021 Guido Zuidhof

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Ripple Stems (M23 W5: `engine/crates/ripple-plugin-stems`; the desktop's Separate to Stems; `app/web/lite/stems-native.js`)

| What | Source |
|---|---|
| Demucs v4 (htdemucs) and the processing around it, ported again to Rust (`demucs.rs`, `dsp.rs`) from the page's `demucs.js` and `spectral.js`, step for step | As in *Stem separation and audio to MIDI* above (Demucs 4.0.1, **MIT licence**, Meta Platforms, Inc.; the same published methods for the FFT, STFT and resampler). Checked against the same PyTorch fixture (`app/web/lite/fixtures/ml-reference.json`) |
| Sharing the residual among the stems by their loudness (`share_residual`, `shareResidual`) | Ripple's own |
| ONNX Runtime 1.31.1, Microsoft's release build (`onnxruntime.dll`, `libonnxruntime.so`), loaded at run time; shipped beside `ripple-workspace.exe` and inside the Ripple Stems bundle with its `LICENSE` and `ThirdPartyNotices.txt` (`scripts/onnxruntime.sh`) | https://github.com/microsoft/onnxruntime, **MIT licence**, Copyright (c) Microsoft Corporation |
| The `ort` crate 2.0.0-rc.15 (Rust bindings of ONNX Runtime's C API, `load-dynamic`) | pykeio/ort, https://github.com/pykeio/ort, **MIT OR Apache-2.0** |
| The ARA 2 plug-in side (document controller, playback renderer) | The ARA API headers (Celemony, **Apache-2.0**; `ripple-ara`), modelled on Ripple's own `ripple-testara` |
| The tests' stand-in model (`tests/fixtures/tiny-demucs.onnx`, `tools/models/make_tiny_demucs.py`) | Ripple's own, made with the `onnx` Python package (Apache-2.0), not shipped |

## log1p and expm1 for tempo ramps (M29: `engine/crates/ripple-song/src/fdlibm.rs`)

Translated into Rust from fdlibm as kept in FreeBSD's msun (`s_log1p.c`, `s_expm1.c`), the same
code V8 uses for `Math.log1p` and `Math.expm1`, so a ramp's seconds and beats in ripple-song match
the page's to the last bit. Licence:

> Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
>
> Developed at SunPro, a Sun Microsystems, Inc. business.
> Permission to use, copy, modify, and distribute this
> software is freely granted, provided that this notice
> is preserved.

## The Windows installer (`installer/ripple-workspace.nsi`) and the app's icon

- **NSIS** (Nullsoft Scriptable Install System, https://nsis.sourceforge.io) builds
  `RippleWorkspaceSetup.exe`. Its installer stub and plug-ins are under the zlib/libpng licence;
  the installer is compressed with bzip2 (bzip2 licence). The LZMA compressor (CPL) is not used,
  so nothing GPL, LGPL or CPL is in the installer.
- **Microsoft Edge WebView2 Runtime bootstrapper** (`MicrosoftEdgeWebview2Setup.exe`, Microsoft),
  carried in the installer and run only when WebView2 is missing, as Microsoft's WebView2
  distribution terms allow (https://learn.microsoft.com/microsoft-edge/webview2/concepts/distribution).
- **resvg** (`@resvg/resvg-js`, MPL-2.0) draws the icon's sizes in `scripts/make-icon.mjs`, a
  tool run by hand; only its output, `app/web/brand/ripple-workspace.ico`, is in the repo.
- **winresource** (MIT) embeds the icon in `ripple-workspace.exe` and `ripple-workspace-native.exe`.

## Audio decoding (`engine/crates/ripple-bridge/src/decode/`; imports and songs opened in the native UI, `engine/crates/ripple-ui/src/import.rs`)

All used as dependencies, pure Rust, no C:

| What | Source |
|---|---|
| FLAC decoding | The `claxon` crate (Ruud van Asseldonk, Apache-2.0) |
| MP3 decoding (also MP3 in MP4) | The `nanomp3` and `nanomp3-core` crates (Robert B. Langer, MIT OR Apache-2.0), a Rust port of minimp3 by lieff (CC0) |
| Vorbis decoding (Ogg and WebM, N7c/N7d) | The `lewton` crate (est31, MIT OR Apache-2.0) and its `ogg` dependency (MIT OR Apache-2.0) |
| Opus decoding (Ogg Opus, Opus in WebM and MP4, N7d) | The `opus-pure` crate (Stephen Berry, BSD-3-Clause; <https://github.com/stephenberry/opus-pure>), a Rust implementation of RFC 6716/7845 |
| AAC decoding (M4A/MP4, AAC in Matroska, ADTS, N7d) | The `rusty_aac` crate (Remade With Rust, Apache-2.0; <https://github.com/Remade-With-Rust/remade_ffmpeg_rs>) |
| WebM/Matroska demuxing (N7d) | Our own, from the Matroska specification (IETF RFC 9559) and the WebM container guidelines |
| MP4/M4A/QuickTime demuxing, plain and fragmented (N7d) | Our own, from ISO/IEC 14496-12 (ISO base media file format) and 14496-14 (the `esds` box) |
| AIFF and AIFF-C reading, including the 80-bit extended sample rate | Our own, from Apple's "Audio Interchange File Format" specification (1989) and the AIFF-C draft (1991) |
| Conversion to 48 kHz | Ripple's own resampler (`ripple_bridge::media::resample`) |
| Test fixtures (`ripple-bridge/tests/fixtures/media/`) | Made with FFmpeg's tone generator and encoders; generated data, no third-party content |
