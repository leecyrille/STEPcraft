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

/// The `.sm` text of the main test song.
pub fn simfile() -> String {
    simfile_for("Stepcraft Test", "STEPcraft", "banner.png", &CHARTS)
}

/// A `.sm` with the generated audio and background and the given charts.
pub fn simfile_for(
    title: &str,
    artist: &str,
    banner: &str,
    charts: &[(&str, &str, u32)],
) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        "#TITLE:{title};\n#SUBTITLE:(generated);\n#ARTIST:{artist};\n\
         #BANNER:{banner};\n#BACKGROUND:bg.png;\n#MUSIC:song.wav;\n#OFFSET:0.000;\n\
         #SAMPLESTART:4.000;\n#SAMPLELENGTH:8.000;\n#SELECTABLE:YES;\n\
         #BPMS:0.000=120.000,24.000=150.000;\n#STOPS:;\n",
    );
    for (i, (ty, diff, meter)) in charts.iter().enumerate() {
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

/// A generated banner (logo): flat `color` with big arrow chevrons and a
/// stripe in a contrasting shade, `w` x `h` pixels. With `clear_edge` the
/// leftmost eighth is transparent (the row colour must ignore it).
pub fn banner_png(w: u32, h: u32, color: [u8; 3], clear_edge: bool) -> Result<Vec<u8>> {
    let light = color.iter().map(|&c| u32::from(c)).sum::<u32>() > 3 * 150;
    let ink: [u8; 3] = if light {
        color.map(|c| (f32::from(c) * 0.35) as u8)
    } else {
        color.map(|c| (255.0 - (255.0 - f32::from(c)) * 0.25) as u8)
    };
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        if clear_edge && fx < 0.125 {
            return image::Rgba([0, 0, 0, 0]);
        }
        // Chevrons ("> > >") in the right half, a stripe along the bottom.
        let (px, py, ww, hh) = (x as f32, y as f32, w as f32, h as f32);
        let dy = (py - hh * 0.45).abs();
        let start = ww * 0.42;
        let rel = px - start + dy * 0.8;
        let chevron = px > start && dy < hh * 0.3 && rel.rem_euclid(hh * 0.55) < hh * 0.16;
        let stripe = fy > 0.84 && fy < 0.9 && fx > 0.3;
        let c = if chevron || stripe { ink } else { color };
        image::Rgba([c[0], c[1], c[2], 255])
    });
    let mut bytes = Vec::new();
    img.write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    )
    .context("encoding banner")?;
    Ok(bytes)
}

/// One generated song: (pack, title, artist, banner file name, banner size
/// and colour, transparent left edge, charts).
struct TestSong {
    pack: &'static str,
    title: &'static str,
    artist: &'static str,
    /// Written into `#BANNER` (empty = found by name).
    banner_tag: &'static str,
    banner_file: Option<&'static str>,
    size: (u32, u32),
    color: [u8; 3],
    clear_edge: bool,
    charts: &'static [(&'static str, &'static str, u32)],
}

const EXTRA_SONGS: &[TestSong] = &[
    TestSong {
        pack: "Test",
        title: "Wide Logo",
        artist: "Three To One",
        banner_tag: "wide.png",
        banner_file: Some("wide.png"),
        size: (480, 160),
        color: [0x1E, 0x3C, 0xB4],
        clear_edge: false,
        charts: &[
            ("dance-single", "Easy", 4),
            ("dance-single", "Medium", 7),
            ("dance-single", "Hard", 9),
            ("dance-single", "Challenge", 11),
        ],
    },
    TestSong {
        pack: "Test",
        title: "Ultra Wide Banner",
        artist: "Five To One",
        banner_tag: "ultra.png",
        banner_file: Some("ultra.png"),
        size: (800, 160),
        color: [0xFF, 0xC8, 0x1E],
        clear_edge: false,
        charts: &[
            ("dance-single", "Easy", 2),
            ("dance-single", "Medium", 6),
            ("dance-single", "Hard", 9),
            ("dance-single", "Challenge", 12),
        ],
    },
    TestSong {
        pack: "Test",
        title: "Square Jacket",
        artist: "One To One",
        banner_tag: "jacket.png",
        banner_file: Some("jacket.png"),
        size: (256, 256),
        color: [0x14, 0x9C, 0x78],
        clear_edge: false,
        charts: &[
            ("dance-single", "Medium", 5),
            ("dance-single", "Hard", 8),
            ("dance-single", "Challenge", 10),
        ],
    },
    TestSong {
        pack: "Test",
        title: "No Banner At All",
        artist: "Plain Row",
        banner_tag: "",
        banner_file: None,
        size: (0, 0),
        color: [0, 0, 0],
        clear_edge: false,
        charts: &[("dance-single", "Easy", 3), ("dance-single", "Hard", 9)],
    },
    TestSong {
        pack: "Test",
        title: "Found By Name",
        artist: "Banner Fallback",
        banner_tag: "",
        banner_file: Some("found-bn.png"),
        size: (418, 164),
        color: [0xF0, 0x6E, 0x1E],
        clear_edge: true,
        charts: &[
            ("dance-single", "Medium", 7),
            ("dance-single", "Hard", 10),
            ("dance-single", "Challenge", 13),
        ],
    },
    TestSong {
        pack: "Test",
        title: "Too Hard For Now",
        artist: "Out Of Range",
        banner_tag: "banner.png",
        banner_file: Some("banner.png"),
        size: (418, 164),
        color: [0x5A, 0x1E, 0x8C],
        clear_edge: false,
        charts: &[
            ("dance-single", "Hard", 13),
            ("dance-single", "Challenge", 15),
        ],
    },
    TestSong {
        pack: "Lab",
        title: "Afterglow",
        artist: "Light Row",
        banner_tag: "banner.png",
        banner_file: Some("banner.png"),
        size: (418, 164),
        color: [0xF4, 0xF0, 0xE6],
        clear_edge: false,
        charts: &[
            ("dance-single", "Beginner", 1),
            ("dance-single", "Easy", 2),
            ("dance-single", "Medium", 3),
            ("dance-single", "Hard", 9),
        ],
    },
];

fn write_song_files(song_dir: &Path, sm: &str, banner: Option<(&str, Vec<u8>)>) -> Result<()> {
    fs::create_dir_all(song_dir).with_context(|| format!("creating {}", song_dir.display()))?;
    fs::write(song_dir.join("song.sm"), sm)?;
    fs::write(song_dir.join("song.wav"), wav_bytes())?;
    fs::write(song_dir.join("bg.png"), background_png()?)?;
    if let Some((name, bytes)) = banner {
        fs::write(song_dir.join(name), bytes)?;
    }
    Ok(())
}

/// Writes `<dir>/Test/Stepcraft Test/{song.sm, song.wav, bg.png, banner.png}`
/// and returns the song folder.
pub fn write_test_song(dir: &Path) -> Result<PathBuf> {
    let song_dir = dir.join("Test").join("Stepcraft Test");
    write_song_files(
        &song_dir,
        &simfile(),
        Some((
            "banner.png",
            banner_png(418, 164, [0xEC, 0x00, 0x8C], false)?,
        )),
    )?;
    Ok(song_dir)
}

/// Writes the main test song plus several more with different banners
/// (2.56:1, 3:1, 5:1, square, none, found by file name, transparent edge,
/// light) and meters, for wheel screenshots. Returns every song folder.
pub fn write_test_songs(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut out = vec![write_test_song(dir)?];
    for t in EXTRA_SONGS {
        let song_dir = dir.join(t.pack).join(t.title);
        let banner = match t.banner_file {
            Some(name) => Some((name, banner_png(t.size.0, t.size.1, t.color, t.clear_edge)?)),
            None => None,
        };
        write_song_files(
            &song_dir,
            &simfile_for(t.title, t.artist, t.banner_tag, t.charts),
            banner,
        )?;
        out.push(song_dir);
    }
    Ok(out)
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
