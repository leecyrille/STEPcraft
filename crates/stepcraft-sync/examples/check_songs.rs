//! Checks every song under the given folders with FFmpeg as the decoder and
//! prints a JSON line per song, without touching any StepStream config.
//! `check_songs OUT_DIR FOLDER...`

use std::path::{Path, PathBuf};

use stepcraft_chart::{find_simfile, load_song_file};
use stepcraft_sync::{Checker, Item};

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

fn item(file: PathBuf) -> Option<Item> {
    let dir = file.parent()?;
    let song = load_song_file(&file).ok()?;
    let named = song.music.map(|m| dir.join(m.trim()));
    let music = named.filter(|p| p.is_file()).or_else(|| {
        let mut files = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path());
        files.find(|p| {
            p.extension()
                .is_some_and(|e| ["ogg", "opus", "mp3", "wav"].iter().any(|x| e == *x))
        })
    })?;
    Some(Item {
        id: file.display().to_string(),
        hash: file.display().to_string(),
        file,
        music,
    })
}

fn decode(p: &Path) -> Result<(Vec<f32>, u32), String> {
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(p)
        .args([
            "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let pcm = out.stdout.chunks_exact(4);
    Ok((
        pcm.map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect(),
        48_000,
    ))
}

fn main() {
    let args: Vec<PathBuf> = std::env::args().skip(1).map(PathBuf::from).collect();
    let mut files = Vec::new();
    for a in &args[1..] {
        walk(a, &mut files);
    }
    let (checker, _) = Checker::open(&args[0]);
    checker.start(files.into_iter().filter_map(item).collect(), decode);
    checker.wait(|_| {});
    for e in checker.timing().songs.values() {
        println!("{}", serde_json::to_string(e).expect("json"));
    }
}
