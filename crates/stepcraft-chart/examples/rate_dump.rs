//! Writes chart features and meters as CSV for fitting the rating model.
//! Usage: rate_dump OUT.csv DIR [DIR...]   (every .sm/.ssc under each DIR)
use std::io::Write;
use std::path::Path;

use stepcraft_chart::load_song_file;
use stepcraft_chart::rating::{features, rate_features, transformed, FEATURE_NAMES};

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if matches!(
            p.extension()
                .and_then(|x| x.to_str())
                .map(|x| x.to_ascii_lowercase())
                .as_deref(),
            Some("sm" | "ssc")
        ) {
            out.push(p);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut w = std::io::BufWriter::new(std::fs::File::create(&args[0]).expect("create output"));
    write!(w, "src,file,style,diff,meter,overall,fitness,technical").unwrap();
    for n in FEATURE_NAMES {
        write!(w, ",{n}").unwrap();
    }
    writeln!(w).unwrap();
    for dir in &args[1..] {
        let mut files = Vec::new();
        walk(Path::new(dir), &mut files);
        files.sort();
        for p in files {
            let Ok(song) = load_song_file(&p) else {
                continue;
            };
            for c in &song.charts {
                let style = c.steps_type.as_str().to_string();
                if style != "dance-single" && style != "dance-double" {
                    continue;
                }
                let Some(f) = features(&song, c) else {
                    continue;
                };
                let r = rate_features(&f, c.columns);
                let name = p
                    .strip_prefix(dir)
                    .unwrap_or(&p)
                    .to_string_lossy()
                    .replace(',', "_");
                write!(
                    w,
                    "{},{},{},{},{},{:.3},{:.3},{:.3}",
                    dir.replace(',', "_"),
                    name,
                    style,
                    c.difficulty.as_str(),
                    c.meter,
                    r.overall,
                    r.fitness,
                    r.technical
                )
                .unwrap();
                for x in transformed(&f) {
                    write!(w, ",{x:.6}").unwrap();
                }
                writeln!(w).unwrap();
            }
        }
    }
}
