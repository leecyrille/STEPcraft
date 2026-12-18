//! A small, self-authored test song: generated audio (clicks plus a bass
//! tone following the chart's BPM changes), a generated background image and
//! dance-single / dance-double charts at several meters. Used by tests, the
//! screenshot runs in docs/screenshots and `stepcraft gen-test-song DIR`.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// Song length in beats; the BPM changes from 120 to 150 at beat 24.
const BEATS: u32 = 40;
const RATE: u32 = 44_100;

/// (steps type, difficulty, meter) of every chart.
pub const CHARTS: [(&str, &str, u32); 6] = [
    ("dance-single", "Easy", 3),
    ("dance-single", "Medium", 5),
    ("dance-single", "Hard", 8),
    ("dance-single", "Challenge", 10),
    ("dance-double", "Medium", 6),
    ("dance-double", "Hard", 9),
];

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// Note grid for one chart: measures of 16 lines, notes from measure 1 to 8.
pub fn chart_notes(columns: usize, meter: u32, seed: u32) -> String {
    let lines_per_measure = 16;
    let measures = (BEATS / 4) as usize;
    let mut grid = vec![vec![b'0'; columns]; measures * lines_per_measure];
    let mut rng = Rng(seed.max(1));
    // Step spacing in 16ths by meter: quarters, eighths, then sixteenth bursts.
    let step = match meter {
        0..=4 => 4,
        5..=7 => 2,
        _ => 2,
    };
    let mut busy_until = vec![0usize; columns];
    let mut last_col = usize::MAX;
    let start = lines_per_measure;
    let end = (measures - 1) * lines_per_measure;
    let mut line = start;
    while line < end {
        let measure = line / lines_per_measure;
        let burst = meter >= 10 && measure % 2 == 0 && (line % lines_per_measure) >= 8;
        let r = rng.next();
        let mut col = (r as usize) % columns;
        if col == last_col {
            col = (col + 1 + (r as usize >> 8) % (columns - 1)) % columns;
        }
        if busy_until[col] <= line {
            let kind = r % 17;
            if meter >= 5 && kind == 0 && line + 8 < end {
                // Hold for two beats.
                grid[line][col] = b'2';
                grid[line + 8][col] = b'3';
                busy_until[col] = line + 9;
            } else if meter >= 8 && kind == 1 {
                grid[line][col] = b'M';
            } else {
                grid[line][col] = b'1';
                if meter >= 8 && kind == 2 {
                    // Jump.
                    let other = (col + columns / 2) % columns;
                    if busy_until[other] <= line {
                        grid[line][other] = b'1';
                    }
                }
            }
            last_col = col;
        }
        line += if burst { 1 } else { step };
    }
    let mut out = String::new();
    for (m, chunk) in grid.chunks(lines_per_measure).enumerate() {
        if m > 0 {
            out.push_str(",\n");
        }
        for l in chunk {
            out.push_str(std::str::from_utf8(l).unwrap());
            out.push('\n');
        }
    }
    out
}

/// The `.sm` text.
pub fn simfile() -> String {
    let mut s = String::new();
    s.push_str(
        "#TITLE:Stepcraft Test;\n#SUBTITLE:(generated);\n#ARTIST:STEPcraft;\n\
         #BANNER:;\n#BACKGROUND:bg.png;\n#MUSIC:song.wav;\n#OFFSET:0.000;\n\
         #SAMPLESTART:4.000;\n#SAMPLELENGTH:8.000;\n#SELECTABLE:YES;\n\
         #BPMS:0.000=120.000,24.000=150.000;\n#STOPS:;\n",
    );
    for (i, (ty, diff, meter)) in CHARTS.iter().enumerate() {
        let columns = if *ty == "dance-double" { 8 } else { 4 };
        let _ = write!(
            s,
            "\n#NOTES:\n     {ty}:\n     STEPcraft:\n     {diff}:\n     {meter}:\n     0,0,0,0,0:\n{};\n",
            chart_notes(columns, *meter, 0x9E37_79B9 ^ (i as u32 * 7919))
        );
    }
    s
}

/// Song time of `beat` for this song (120 BPM, 150 from beat 24, offset 0).
pub fn beat_time(beat: f64) -> f64 {
    if beat <= 24.0 {
        beat * 0.5
    } else {
        12.0 + (beat - 24.0) * 0.4
    }
}

/// 16-bit stereo WAV: a click on every beat (accented each measure) over a
/// soft bass note that changes with the BPM.
pub fn wav_bytes() -> Vec<u8> {
    let seconds = beat_time(f64::from(BEATS)) + 1.5;
    let frames = (seconds * f64::from(RATE)) as usize;
    let mut samples = vec![0f32; frames];
    for (i, s) in samples.iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        let freq = if t < 12.0 { 55.0 } else { 65.41 };
        *s += (0.12 * (std::f64::consts::TAU * freq * t).sin()) as f32;
    }
    for b in 0..=BEATS {
        let start = (beat_time(f64::from(b)) * f64::from(RATE)) as usize;
        let accent = b % 4 == 0;
        let freq = if accent { 1760.0 } else { 880.0 };
        for k in 0..(RATE as usize / 20) {
            if let Some(s) = samples.get_mut(start + k) {
                let t = k as f64 / f64::from(RATE);
                let env = (-t * 60.0).exp();
                *s += (0.5 * env * (std::f64::consts::TAU * freq * t).sin()) as f32;
            }
        }
    }
    let data_len = (frames * 4) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&v.to_le_bytes());
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// A colourful generated background (diagonal bands and rings).
pub fn background_png() -> Result<Vec<u8>> {
    let (w, h) = (640u32, 360u32);
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let band = ((fx * 6.0 + fy * 3.0).sin() * 0.5 + 0.5).powf(2.0);
        let dx = fx - 0.7;
        let dy = fy - 0.4;
        let ring = (((dx * dx + dy * dy).sqrt() * 40.0).sin() * 0.5 + 0.5) * 0.6;
        let r = 0.15 + 0.85 * band;
        let g = 0.25 + 0.5 * ring;
        let b = 0.9 - 0.5 * band;
        image::Rgb([(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8])
    });
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .context("encoding background")?;
    Ok(bytes)
}

/// Writes `<dir>/Test/Stepcraft Test/{song.sm, song.wav, bg.png}` and returns
/// the song folder.
pub fn write_test_song(dir: &Path) -> Result<PathBuf> {
    let song_dir = dir.join("Test").join("Stepcraft Test");
    fs::create_dir_all(&song_dir).with_context(|| format!("creating {}", song_dir.display()))?;
    fs::write(song_dir.join("song.sm"), simfile())?;
    fs::write(song_dir.join("song.wav"), wav_bytes())?;
    fs::write(song_dir.join("bg.png"), background_png()?)?;
    Ok(song_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simfile_parses_with_expected_charts() {
        let song = stepcraft_chart::parse_sm(&simfile()).unwrap();
        assert_eq!(song.charts.len(), CHARTS.len());
        let meters: Vec<i32> = song.charts.iter().map(|c| c.meter).collect();
        assert_eq!(meters, vec![3, 5, 8, 10, 6, 9]);
        for c in &song.charts {
            assert!(c.notes.len() > 10, "chart {} has notes", c.meter);
        }
        assert!((song.timing.time_at_beat(24.0) - 12.0).abs() < 1e-6);
        assert!((song.timing.time_at_beat(34.0) - beat_time(34.0)).abs() < 1e-6);
        assert_eq!(song.charts[4].columns, 8);
    }
}
