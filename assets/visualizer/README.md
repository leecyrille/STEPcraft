# preset-costs.csv

The reference cost of every preset in the Cream of the Crop pack: mean GPU
time per frame in milliseconds at 960x540, measured with OpenGL timer
queries after 5 warm-up frames over 20 frames of a synthetic beat.

Measured on an NVIDIA RTX 2080 Ti on 2026-12-20 with
`stepcraft visualizer-bench --size 960x540 --warmup 5 --frames 20`.

Other machines scale it by their own factor (the benchmark the game offers
on first run, or what it learns while showing presets); see
`crates/stepcraft/src/visualizer/quality.rs` for how it is used.

What it showed (9,795 presets): median 0.49 ms, 90th percentile 5.4 ms,
99th 11.6 ms, worst 29.5 ms. 9.7% of the presets go over a 60 fps budget
(a third of the frame, 5.6 ms); 1.1% go over twice that.
