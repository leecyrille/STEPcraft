//! A play judged in the game and the same one on the server.

use stepcraft_chart::{parse_ssc, steps_text, HashedChart, NoteKind};
use stepcraft_gameplay::PlayerSession;
use stepcraft_online::{presses, rules, score, Judged};

/// BPM changes, a stop, a delay, a warp, holds, a roll and mines, with more
/// decimals than the steps hash keeps, and an offset.
fn song() -> String {
    let measure =
        "1000\n0100\n0010\n0001\n,\n2001\n0M00\n3000\n0010\n,\n0400\n0000\n0300\n1001\n,\n";
    format!(
        "#VERSION:0.83;\n#OFFSET:-0.737;\n#BPMS:0=150.000427,16=174.998993,40=90.123456;\n\
         #STOPS:8=0.500317,24=0.123456;\n#DELAYS:30=0.250123;\n#WARPS:50=2.000;\n\
         #NOTEDATA:;\n#STEPSTYPE:dance-single;\n#DIFFICULTY:Hard;\n#METER:9;\n#NOTES:\n{}0000\n;\n",
        measure.repeat(8)
    )
}

/// A repeatable, sloppy player.
fn feet(song: &stepcraft_chart::Song, rate: f64, slop: f64) -> Vec<(f64, u8, bool)> {
    let mut x: u32 = 7;
    let mut rnd = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(x >> 8) / f64::from(1 << 24) - 0.5
    };
    let mut out = Vec::new();
    for n in &song.charts[0].notes {
        if !n.kind.is_scored_step() || rnd() > 0.47 {
            continue;
        }
        let t = song.timing.time_at_row(n.row) + rnd() * slop * rate;
        out.push((t, n.column, true));
        let up = n
            .end_row
            .map_or(t + 0.06, |r| song.timing.time_at_row(r) + 0.05);
        out.push((up, n.column, false));
        if n.kind == NoteKind::Roll {
            out.push((t + 0.2, n.column, true));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

#[test]
fn the_server_judges_as_the_game_does() {
    let song = parse_ssc(&song()).unwrap();
    let c = &song.charts[0];
    let text = steps_text(&c.steps_type, &c.notes, song.timing.segments());
    let hashed = HashedChart::parse(&text).unwrap();
    for (rate, slop) in [(1.0, 0.05), (1.0, 0.25), (1.3, 0.15)] {
        let feet = feet(&song, rate, slop);
        let mut config = rules();
        config.windows = config.windows.scaled(rate);
        let mut game = PlayerSession::new(&c.notes, &song.timing, 4, &config);
        for &(t, column, down) in &feet {
            // Frames come between the presses.
            game.update(t - 0.004);
            if down {
                game.press(column, t);
            } else {
                game.release(column, t);
            }
        }
        game.update(1000.0);
        let play = Judged {
            rate,
            presses: presses(&song.timing, &hashed.timing, feet),
        };
        let s = score(&hashed, &play).unwrap();
        let k = game.score.counts();
        assert_eq!(
            s.judgments,
            [k.marvelous, k.perfect, k.great, k.good, k.boo, k.miss]
        );
        assert_eq!((s.holds[0], s.mines_hit), (k.held, k.mines_hit));
        assert_eq!(s.max_combo, game.score.max_combo());
        assert_eq!(s.grade, game.grade().label());
        assert!((f64::from(s.score) / 1e6 - game.score.percent()).abs() < 2e-6);
        assert!(k.miss > 0 && k.held > 0, "{k:?}");
        let json = stepcraft_online::score_json(
            text.as_bytes(),
            serde_json::to_string(&play).unwrap().as_bytes(),
        );
        assert_eq!(json.unwrap(), serde_json::to_string(&s).unwrap());
    }
}

#[test]
fn nonsense_is_refused() {
    let chart = HashedChart::parse("dance-single\nB 0 120000\n1 48 0\n").unwrap();
    let play = |rate, presses| score(&chart, &Judged { rate, presses });
    assert_eq!(play(1.0, vec![(50_000, 0, 1)]).unwrap().score, 1_000_000);
    assert_eq!(play(1.0, vec![]).unwrap().score, 0);
    assert!(play(f64::NAN, vec![]).is_err());
    assert!(play(9.0, vec![]).is_err());
    assert!(play(1.0, vec![(5, 0, 1), (4, 0, 0)]).is_err());
    assert!(play(1.0, vec![(5, 4, 1)]).is_err());
    assert!(play(1.0, vec![(5, 0, 2)]).is_err());
}
