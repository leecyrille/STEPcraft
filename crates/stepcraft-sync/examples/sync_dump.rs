//! Research dump: one JSON line per song with the lag curve of the whole song
//! and of 12 parts of it. `sync_dump OUT.jsonl THREADS FOLDER...`

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use stepcraft_chart::{find_simfile, load_song_file};
use stepcraft_sync::{measure, onset::Envelope};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(Some(f)) = find_simfile(dir) {
        out.push(f);
        return;
    }
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            walk(&e.path(), out);
        }
    }
}

fn one(file: &Path) -> Option<serde_json::Value> {
    let song = load_song_file(file).ok()?;
    let dir = file.parent()?;
    let music = song
        .music
        .as_ref()
        .map(|m| dir.join(m.trim()))
        .filter(|p| p.is_file())
        .or_else(|| {
            std::fs::read_dir(dir)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        ["ogg", "opus", "mp3", "wav"].contains(&&*e.to_lowercase())
                    })
                })
        })?;
    // FFmpeg, so the tool builds without libopus; same samples as the game's.
    let pcm = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&music)
        .args([
            "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-",
        ])
        .output()
        .ok()?
        .stdout;
    let mono: Vec<f32> = pcm
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let env = Envelope::new(&mono, 48_000);
    let ev = measure::events(&song);
    if ev.len() < 24 {
        return None;
    }
    let round = |c: Vec<f32>| {
        c.iter()
            .map(|v| (v * 1000.0).round() / 1000.0)
            .collect::<Vec<_>>()
    };
    let parts: Vec<_> = ev
        .chunks(ev.len().div_ceil(12))
        .map(|c| round(measure::curve(&env, c)))
        .collect();
    let (lo, hi) = song.timing.bpm_range();
    Some(serde_json::json!({
        "file": file, "ext": music.extension().and_then(|e| e.to_str()), "title": song.title,
        "bpm": [lo, hi], "offset": song.timing.offset(), "events": ev.len(),
        "span": [ev[0].time, ev[ev.len()-1].time], "audio": env.duration(),
        "curve": round(measure::curve(&env, &ev)), "parts": parts,
    }))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = Mutex::new(std::fs::File::create(&args[0]).expect("output file"));
    let threads: usize = args[1].parse().expect("threads");
    let mut files = Vec::new();
    for a in &args[2..] {
        walk(Path::new(a), &mut files);
    }
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while let Some(f) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match one(f) {
                        Some(v) => writeln!(out.lock().unwrap(), "{v}").expect("write"),
                        None => eprintln!("skipped {}", f.display()),
                    }
                }
            });
        }
    });
}
