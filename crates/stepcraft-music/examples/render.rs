//! Render a track to a WAV file, without an audio device.
//!
//! ```text
//! cargo run --release -p stepcraft-music --example render -- out.wav red-line "intro:128:4:0.1 verse:128:8:0.2-0.6 build:128:4:0.8 drop:128:8:1"
//! ```
//!
//! Each section is `kind:bpm:bars:intensity`, where the intensity may be a
//! range to move through, and may end in `+2` to lift the key by two semitones
//! or `!` for a breakthrough on its first beat (`drop:128:8:0.5+2!`). More `TRACK "plan"` pairs carry on in another track.

use std::io::Write;
use stepcraft_audio::StreamSource;
use stepcraft_music::{Layer, SectionKind, Session, Track};

const SR: u32 = 48_000;

fn wav(path: &str, samples: &[f32]) -> std::io::Result<()> {
    let bytes = samples.len() as u32 * 2;
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x02\0")?;
    f.write_all(&SR.to_le_bytes())?;
    f.write_all(&(SR * 4).to_le_bytes())?;
    f.write_all(b"\x04\0\x10\0data")?;
    f.write_all(&bytes.to_le_bytes())?;
    for s in samples {
        f.write_all(&((s.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes())?;
    }
    f.flush()
}

fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [out, plan @ ..] = &args[..] else {
        eprintln!("usage: render OUT.wav TRACK \"kind:bpm:bars:intensity ...\" [TRACK \"...\"]");
        std::process::exit(2);
    };
    let first = Track::by_id(&plan[0]).expect("unknown track");
    let (mut session, mut stream) = Session::new(first, SR);
    let mut steps = Vec::new();
    let began = std::time::Instant::now();
    for pair in plan.chunks(2) {
        session.set_track(Track::by_id(&pair[0]).expect("unknown track"));
        for part in pair[1].split_whitespace() {
            let f: Vec<&str> = part.split(':').collect();
            let kind = *SectionKind::ALL
                .iter()
                .find(|k| k.name() == f[0])
                .expect("unknown section");
            let key = f[3].trim_end_matches('!').split_once('+');
            session.set_key(key.map_or(0, |(_, k)| k.parse().unwrap()));
            let seg = session.queue(kind, f[1].parse().unwrap(), f[2].parse().unwrap());
            let big = f[3].ends_with('!');
            let (level, _) = f[3]
                .trim_end_matches('!')
                .split_once('+')
                .unwrap_or((f[3].trim_end_matches('!'), ""));
            let (a, b) = level.split_once('-').unwrap_or((level, level));
            let (a, b): (f32, f32) = (a.parse().unwrap(), b.parse().unwrap());
            steps.push((seg, a, b, big));
            session.wait_ready();
        }
    }
    let took = began.elapsed().as_secs_f64();
    let end = session.end_time();
    eprintln!("{end:.1} s of music rendered in {took:.2} s");
    let total = ((end + 2.5) * SR as f64) as usize;
    let mut pcm = vec![0.0f32; total * 2];
    let began = std::time::Instant::now();
    for (i, block) in pcm.chunks_mut(512).enumerate() {
        let t = (i * 256) as f64 / SR as f64;
        if let Some((s, a, b, _)) = steps.iter().rev().find(|(s, ..)| t + 0.05 >= s.start_time) {
            let x = ((t - s.start_time) / (s.end_time() - s.start_time)).clamp(0.0, 1.0);
            session.set_intensity(a + (b - a) * x as f32);
        }
        let near = |s: f64| t + 0.05 >= s && t + 0.05 - 256.0 / (SR as f64) < s;
        if steps.iter().any(|(s, .., big)| *big && near(s.start_time)) {
            session.breakthrough();
        }
        stream.render((i * 256) as i64, block);
    }
    let mixed = began.elapsed().as_secs_f64();
    eprintln!("mixed in {mixed:.2} s");
    let gains = session.layer_gains();
    for (l, g) in Layer::ALL.iter().zip(gains) {
        eprint!("{} {g:.2}  ", l.name());
    }
    eprintln!();
    wav(out, &pcm)
}
