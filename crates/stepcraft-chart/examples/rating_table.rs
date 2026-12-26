//! Prints StepStream's rating for simple made-up patterns, to see what the
//! formula does with streams, jumps, crossovers and so on (docs/RATING.md).
//! Usage: rating_table
use stepcraft_chart::parse_sm;
use stepcraft_chart::rating::rate;

/// A 4-panel chart of `measures` measures of `per` rows each, cycling through
/// `pattern` (a bit per panel: 1 = Left, 2 = Down, 4 = Up, 8 = Right).
fn chart(bpm: f64, measures: usize, per: usize, pattern: &[u8]) -> String {
    let mut data = String::new();
    let mut k = 0;
    for m in 0..measures {
        if m > 0 {
            data.push_str(",\n");
        }
        for _ in 0..per {
            for c in 0..4 {
                data.push(if pattern[k % pattern.len()] & (1 << c) != 0 {
                    '1'
                } else {
                    '0'
                });
            }
            data.push('\n');
            k += 1;
        }
    }
    format!("#TITLE:t;#BPMS:0={bpm};#OFFSET:0;\n#NOTES:dance-single:x:Hard:1:0,0,0,0,0:\n{data};")
}

fn main() {
    // Patterns over about 100 s of play.
    let walk = [1, 8, 2, 4]; // L R D U: no crossovers
    let cross = [1, 2, 8, 2]; // L D R D: right foot crosses over
    let rows: Vec<(&str, f64, usize, Vec<u8>)> = vec![
        ("quarter notes, 120 BPM", 120.0, 4, walk.to_vec()),
        ("8ths, 120 BPM", 120.0, 8, walk.to_vec()),
        ("8ths, 150 BPM", 150.0, 8, walk.to_vec()),
        ("8ths, 150 BPM, a jump every 2 measures", 150.0, 8, {
            let mut v: Vec<u8> = walk.iter().copied().cycle().take(16).collect();
            v[0] = 9;
            v
        }),
        (
            "8ths, 150 BPM, a jump every beat",
            150.0,
            8,
            vec![9, 2, 6, 1],
        ),
        ("8ths, 150 BPM, every step a jump", 150.0, 8, vec![9, 6]),
        ("8ths, 150 BPM, crossovers", 150.0, 8, cross.to_vec()),
        ("16th stream, 120 BPM", 120.0, 16, walk.to_vec()),
        ("16th stream, 140 BPM", 140.0, 16, walk.to_vec()),
        ("16th stream, 160 BPM", 160.0, 16, walk.to_vec()),
        ("16th stream, 180 BPM", 180.0, 16, walk.to_vec()),
        ("16th stream, 200 BPM", 200.0, 16, walk.to_vec()),
        (
            "16th stream, 160 BPM, crossovers",
            160.0,
            16,
            cross.to_vec(),
        ),
        (
            "16th jumpstream (a jump each beat), 160 BPM",
            160.0,
            16,
            vec![9, 2, 4, 8, 3, 4, 8, 1, 12, 1, 2, 8, 6, 1, 8, 2],
        ),
        ("16th stream, 160 BPM, a hand each 2 measures", 160.0, 16, {
            let mut v: Vec<u8> = walk.iter().copied().cycle().take(32).collect();
            v[0] = 13;
            v
        }),
    ];
    println!("| Pattern | Overall | Fitness | Technical |");
    println!("|---|---|---|---|");
    for (name, bpm, per, pat) in rows {
        let measures = (100.0 * bpm / 240.0) as usize;
        let song = parse_sm(&chart(bpm, measures, per, &pat)).expect("parse");
        let r = rate(&song, &song.charts[0]).expect("rated");
        println!(
            "| {name} | {:.1} | {:.1} | {:.1} |",
            r.overall, r.fitness, r.technical
        );
    }
}
