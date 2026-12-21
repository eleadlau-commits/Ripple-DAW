# Native UI prototype (not part of the app)

The question: would Ripple Workspace's screen be faster and lighter drawn natively in Rust than
as today's page in WebView2? This draws the arrangement view of the same 500-track song in two
Rust toolkits on `wgpu` (DX12 on Windows), and plays a fixed 20 s script that today's page also
plays (`app/web/lite/bench-ui.js`), so the three can be compared on one machine.

| Program | Toolkit | Licence | How it draws |
|---|---|---|---|
| `proto_egui` | egui 0.38 / eframe | MIT or Apache-2.0 | Immediate mode: lays out and paints what is on screen every frame |
| `proto_iced` | iced 0.14 | MIT | Retained widgets; one canvas draws the visible song each frame |
| today's app | WebView2 page | | DOM track heads, WebGL2 timeline, 2D canvas text |

Slint was left out for its licence (GPL, or its own royalty-free licence) under Ripple's no-GPL
rule; vizia for its maturity.

**The song:** 500 tracks, 24 MIDI clips of 32 notes on each (12,000 clips, 384,000 notes), from
one seeded generator. **The script** (one step per frame, 1,200 frames): 0-8 s scroll down
through every track and back, 8-14 s zoom in eightfold and out, 14-20 s scroll along the song
with the playhead moving. Meters move every frame. The arrangement area is the size the page
gives it at 1600 x 900 (the prototypes leave `CHROME_H` for the top bar).

**The report** (JSON): frame intervals with vsync off (mean, p50, p95, p99, max), work per
frame, frames over 16.7 and 8.3 ms, peak memory. `tools/ui-proto/measure.ps1` runs all three
three times on Windows and adds each program's whole process tree's peak memory (WebView2's
processes included), which is the fair memory number.

```sh
cargo run --release --bin proto_egui -- --out egui.json     # --hold keeps it open, looping
cargo run --release --bin proto_iced -- --out iced.json
node tools/ui-proto/bench-page.cjs                           # today's page in Chromium
```

Limits: MIDI clips only (no audio waveforms); the prototypes draw no interaction, menus or
device panel; the page's numbers include its whole frame loop (meters, mixer, session) because
that is what the app pays.
