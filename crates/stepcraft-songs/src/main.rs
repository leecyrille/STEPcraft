//! Renders the StepStream Song Pack.
//!
//! ```text
//! cargo run --release -p stepcraft-songs -- OUT_DIR [song-id ...]
//! ```
//!
//! Writes a WAV and the notes as JSON for each song. `scripts/build-song-pack.py`
//! turns those into the pack.

// Clippy checks this file in its own crate.
#[allow(dead_code, clippy::all)]
#[path = "../../stepcraft-music/src/dsp.rs"]
mod dsp;
// Clippy checks this file in its own crate.
#[allow(dead_code, clippy::all)]
#[path = "../../stepcraft-music/src/instruments.rs"]
mod instruments;
mod song;
mod songs;
mod synth;

use std::io::Write;

fn wav(path: &std::path::Path, b: &dsp::Stereo) -> std::io::Result<()> {
    let rate = song::SR as u32;
    let bytes = b.len() as u32 * 4;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x02\0")?;
    f.write_all(&rate.to_le_bytes())?;
    f.write_all(&(rate * 4).to_le_bytes())?;
    f.write_all(b"\x04\0\x10\0data")?;
    f.write_all(&bytes.to_le_bytes())?;
    for (l, r) in b.l.iter().zip(&b.r) {
        for s in [l, r] {
            f.write_all(&((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes())?;
        }
    }
    f.flush()
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((out, only)) = args.split_first() else {
        eprintln!("usage: stepcraft-songs OUT_DIR [song-id ...]");
        std::process::exit(2);
    };
    let out = std::path::Path::new(out);
    std::fs::create_dir_all(out)?;
    for make in songs::ALL {
        let s = make();
        if !only.is_empty() && !only.iter().any(|o| o == s.id) {
            continue;
        }
        let began = std::time::Instant::now();
        let audio = s.render();
        wav(&out.join(format!("{}.wav", s.id)), &audio)?;
        std::fs::write(out.join(format!("{}.json", s.id)), s.notes_json())?;
        println!(
            "{:16} {:3} BPM {:5.1} s, rendered in {:.1} s",
            s.title,
            s.bpm,
            s.seconds(),
            began.elapsed().as_secs_f32()
        );
    }
    Ok(())
}
