//! Writes every chart's steps in real time as JSON lines, for fitting the
//! rating model on whole step sequences (see `tools/rating/`).
//! Usage: rate_rows OUT.jsonl DIR [DIR...]   (every .sm/.ssc under each DIR)
//!
//! One line per chart: `{"src", "file", "style", "diff", "meter", "columns",
//! "bpm_changes", "stops", "warps", "mines": [t...], "rows": [[t, beat, cols,
//! [[col, tail_t]...]]...]}`. Times are seconds, `cols` a bit per column.
use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;

use stepcraft_chart::load_song_file;
use stepcraft_chart::rating::steps;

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

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut w = std::io::BufWriter::new(std::fs::File::create(&args[0]).expect("create output"));
    for dir in &args[1..] {
        let mut files = Vec::new();
        walk(Path::new(dir), &mut files);
        files.sort();
        for p in files {
            let Ok(song) = load_song_file(&p) else {
                continue;
            };
            let name = p.strip_prefix(dir).unwrap_or(&p).to_string_lossy();
            for c in &song.charts {
                let style = c.steps_type.as_str();
                if style != "dance-single" && style != "dance-double" {
                    continue;
                }
                let (rows, mines) = steps(&song, c);
                if rows.len() < 8 {
                    continue;
                }
                let seg = c.timing(&song).segments();
                let mut line = format!(
                    "{{\"src\":{},\"file\":{},\"style\":\"{style}\",\"diff\":\"{}\",\"meter\":{},\"columns\":{},\"bpm_changes\":{},\"stops\":{},\"warps\":{},\"mines\":[",
                    json_str(dir),
                    json_str(&name),
                    c.difficulty.as_str(),
                    c.meter,
                    c.columns,
                    seg.bpms.len().saturating_sub(1),
                    seg.stops.len() + seg.delays.len(),
                    seg.warps.len(),
                );
                for (i, t) in mines.iter().enumerate() {
                    let _ = write!(line, "{}{t:.4}", if i > 0 { "," } else { "" });
                }
                line.push_str("],\"rows\":[");
                for (i, r) in rows.iter().enumerate() {
                    let _ = write!(
                        line,
                        "{}[{:.4},{:.4},{},[",
                        if i > 0 { "," } else { "" },
                        r.time,
                        r.beat,
                        r.cols
                    );
                    for (k, (col, te)) in r.holds.iter().enumerate() {
                        let _ = write!(line, "{}[{col},{te:.4}]", if k > 0 { "," } else { "" });
                    }
                    line.push_str("]]");
                }
                line.push_str("]}");
                writeln!(w, "{line}").unwrap();
            }
        }
    }
}
