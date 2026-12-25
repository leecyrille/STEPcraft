//! How a chart's load in 6-second moments goes with its rating: the numbers
//! behind `stepcraft_gameplay::moments::level_of_load`.
//!
//!     cargo run --release -p stepcraft-chart --example moment_map -- DIR...
//!
//! Prints, per style, the least-squares line rating = a + b x ln(load), with
//! the load of a chart taken at the 90th percentile of its moments, and where
//! the moments of a chart sit against its rating.

use std::path::{Path, PathBuf};

use stepcraft_chart::rating;

const SECONDS: f64 = 6.0;
const MIN_ROWS: usize = 8;
const JUMP: f64 = 0.46;

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if matches!(p.extension().and_then(|x| x.to_str()), Some("sm" | "ssc")) {
            out.push(p);
        }
    }
}

fn percentile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    let x = q * (v.len() - 1) as f64;
    let i = x as usize;
    let j = (i + 1).min(v.len() - 1);
    v[i] + (v[j] - v[i]) * (x - i as f64)
}

fn main() {
    let mut paths = Vec::new();
    for d in std::env::args().skip(1) {
        files(Path::new(&d), &mut paths);
    }
    for (style, columns) in [("dance-single", 4u8), ("dance-double", 8)] {
        // (ln load at p90, rating, ln loads of every moment)
        let mut all: Vec<(f64, f64, Vec<f64>)> = Vec::new();
        for p in &paths {
            let Ok(song) = stepcraft_chart::load_song_file(p) else {
                continue;
            };
            for c in song
                .charts
                .iter()
                .filter(|c| c.steps_type.columns() == Some(columns))
            {
                let Some(r) = rating::rate(&song, c) else {
                    continue;
                };
                let (rows, _) = rating::steps(&song, c);
                let first = rows[0].time;
                let mut moments: Vec<(usize, f64)> = Vec::new();
                for row in &rows {
                    let i = ((row.time - first) / SECONDS) as usize;
                    if moments.len() <= i {
                        moments.resize(i + 1, (0, 0.0));
                    }
                    moments[i].0 += 1;
                    moments[i].1 += if row.cols.count_ones() > 1 {
                        1.0 + JUMP
                    } else {
                        1.0
                    };
                }
                let mut v: Vec<f64> = moments
                    .iter()
                    .filter(|m| m.0 >= MIN_ROWS)
                    .map(|m| (m.1 / SECONDS).ln())
                    .collect();
                if v.len() >= 6 && r.overall >= 3.0 {
                    all.push((percentile(&mut v, 0.9), r.overall, v));
                }
            }
        }
        let n = all.len() as f64;
        if n < 10.0 {
            continue;
        }
        let mx = all.iter().map(|a| a.0).sum::<f64>() / n;
        let my = all.iter().map(|a| a.1).sum::<f64>() / n;
        let b = all.iter().map(|a| (a.0 - mx) * (a.1 - my)).sum::<f64>()
            / all.iter().map(|a| (a.0 - mx).powi(2)).sum::<f64>();
        let a = my - b * mx;
        let sd = (all.iter().map(|x| (x.1 - a - b * x.0).powi(2)).sum::<f64>() / n).sqrt();
        println!("{style}: {n} charts, level = {a:.3} + {b:.3} ln(load), sd {sd:.2}");
        for lo in [3.0, 5.0, 7.0, 9.0, 11.0] {
            let band: Vec<_> = all.iter().filter(|x| x.1 >= lo && x.1 < lo + 2.0).collect();
            let mut off: Vec<f64> = band
                .iter()
                .flat_map(|x| x.2.iter().map(|l| a + b * l - x.1))
                .collect();
            if off.is_empty() {
                continue;
            }
            let bias = band.iter().map(|x| a + b * x.0 - x.1).sum::<f64>() / band.len() as f64;
            let q: Vec<String> = [0.1, 0.3, 0.5, 0.7, 0.9]
                .iter()
                .map(|&q| format!("{:.2}", percentile(&mut off, q)))
                .collect();
            println!(
                "  rated {lo}-{}: {} charts, bias {bias:+.2}, moments at {}",
                lo + 2.0,
                band.len(),
                q.join(" ")
            );
        }
    }
}
