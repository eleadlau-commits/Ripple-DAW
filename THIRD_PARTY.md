# Third-party sources

Ripple Workspace contains no third-party code in its engine or app beyond the Rust crates and
npm packages its manifests list (each under its own licence). The DSP below was written for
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
