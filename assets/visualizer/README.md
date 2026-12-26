# preset-costs.csv

The reference cost of every preset in the Cream of the Crop pack: mean GPU
time per frame in milliseconds at 960x540, measured with OpenGL timer
queries after 5 warm-up frames over 20 frames of a synthetic beat.

Measured on an NVIDIA RTX 2080 Ti on 2026-12-24 with projectM 4.2 (the commit in
`packaging/projectm/build.sh`, Visual C++ build) and
`stepcraft visualizer-bench --size 960x540 --warmup 5 --frames 20`: the mean of two
runs. Measure again when that commit changes, and bump `COST_TABLE` in `quality.rs`.

Other machines scale it by their own factor (the benchmark the game offers
on first run, or what it learns while showing presets); see
`crates/stepcraft/src/visualizer/quality.rs` for how it is used.

What it showed (9,795 presets): median 0.36 ms, 90th percentile 0.9 ms,
99th 9.6 ms, worst 32.2 ms. 2.2% of the presets go over a 60 fps budget
(a third of the frame, 5.6 ms); 0.3% go over twice that. With projectM 4.1.8 it was
9.7% and 1.1%, and all presets together took 2.3 times as long.

# lessons.txt

The presets behind the training lessons, by name, in three kinds. The file explains its
format; the rules are in docs/SPEC.md "Behind the lessons". Chosen on 2026-12-26 from pictures of about 960
of the pack's presets, then 65 of them watched for 10 s each. Left out: anything that jumped in
brightness, was nearly white, cost over 1.2 ms in the table above, or had a rude name.

# presets

Presets drawn for StepStream, under the game's MIT licence. They stay out of the usual rotation: a song asks for one by
name (docs/SPEC.md "Presets a song asks for"). Edit the `.milk` files directly; the picture is the `comp_` shader, and in
Train the `warp_` shader moves the steam. projectM falls back to a plain picture without a word if a shader has an
error, so look at the result. `flat` is one word to avoid as a variable name: it is reserved in GLSL.
