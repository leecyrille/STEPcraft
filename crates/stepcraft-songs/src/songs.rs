//! The ten songs. Each is its own function, so one can be changed without
//! touching the others. See docs/SPEC.md, "StepStream Song Pack".

use crate::dsp::Adsr;
use crate::instruments::{BassTone, LeadTone, PadTone};
use crate::song::*;
use crate::synth::{Kick, Pick, Saws};
use Drum::*;

pub const ALL: [fn() -> Song; 10] = [
    undertow,
    breakwater,
    black_chrome,
    night_division,
    last_train,
    switchback,
    paper_lanterns,
    second_glance,
    overpass,
    tall_grass,
];

const FOUR: &str = "x...x...x...x...";
const BACK: &str = "....x.......x...";
const OFFS: &str = "..x...x...x...x.";
const EIGHTHS: &str = "x.o.x.o.x.o.x.o.";
const SIXTEENTHS: &str = "xgogxgogxgogxgog";

const DNB_KICK: Kick = Kick {
    low: 54.0,
    sweep: 150.0,
    fall: 38.0,
    len: 0.26,
    click: 1.0,
    drive: 1.8,
};
const ROCK_KICK: Kick = Kick {
    low: 50.0,
    sweep: 120.0,
    fall: 30.0,
    len: 0.34,
    click: 1.0,
    drive: 2.2,
};
const HOUSE_KICK: Kick = Kick {
    low: 48.0,
    sweep: 170.0,
    fall: 34.0,
    len: 0.36,
    click: 0.6,
    drive: 1.6,
};
const HARD_KICK: Kick = Kick {
    low: 51.0,
    sweep: 260.0,
    fall: 30.0,
    len: 0.36,
    click: 0.9,
    drive: 7.0,
};

const STAB: Saws = Saws {
    env: Adsr {
        a: 0.002,
        d: 0.25,
        s: 0.35,
        r: 0.08,
    },
    base: 500.0,
    sweep: 5200.0,
    fall: 11.0,
    detune: 0.009,
};
const WALL: Saws = Saws {
    env: Adsr {
        a: 0.004,
        d: 0.6,
        s: 0.85,
        r: 0.12,
    },
    base: 3800.0,
    sweep: 3500.0,
    fall: 4.0,
    detune: 0.0105,
};
const HOOVER: Saws = Saws {
    env: Adsr {
        a: 0.004,
        d: 0.3,
        s: 0.8,
        r: 0.06,
    },
    base: 2300.0,
    sweep: 2500.0,
    fall: 6.0,
    detune: 0.021,
};

// ---- drum & bass ---------------------------------------------------------------------------

/// Two-step drums for `bars` bars, with a fill in the last one.
fn two_step(s: &mut Song, bar: usize, bars: usize, ride: bool) {
    s.drum(Kick, bar, bars, &["x.........x.....", "x.........x..x.."]);
    s.drum(Snare, bar, bars, &["....x..g.g..x...", "....x..g.g..x..g"]);
    s.drum(Hat, bar, bars, &[EIGHTHS, "x.o.x.oox.o.x.oo"]);
    s.drum(Shaker, bar, bars, &["ogogogogogogogog"]);
    if ride {
        s.drum(Ride, bar, bars, &["x...x...x...x..."]);
    }
    let last = bar + bars - 1;
    s.cut_drums(last, 3.0, 1.0);
    s.roll(Snare, last, 3.0, 1.0, 4.0, (0.55, 1.0));
    s.hit(Tom2, last, 3.5, 0.9);
    s.hit(Tom3, last, 3.75, 1.0);
}

/// Drum & bass with a rock band in it. Starts with one voice and ends with
/// two leads over a chord run that keeps climbing.
fn undertow() -> Song {
    let mut s = Song::new(
        "undertow",
        "Undertow",
        "Drum & bass rock",
        174.0,
        Kit {
            kick: DNB_KICK,
            snare: SnareSound::Tight(198.0, 0.24),
        },
    );
    let bass = s.track(
        "bass",
        Inst::Reese {
            wob: 0.0,
            drive: 0.7,
        },
        Mix {
            db: -17.5,
            duck: 0.55,
            ..MIX
        },
    );
    let wob = s.track(
        "wobble bass",
        Inst::Reese {
            wob: 1.0,
            drive: 1.0,
        },
        Mix {
            db: -17.5,
            duck: 0.4,
            ..MIX
        },
    );
    let gtr = s.track(
        "guitar",
        Inst::Guitar,
        Mix {
            db: -18.5,
            duck: 0.3,
            room: 0.1,
            width: 1.2,
            ..MIX
        },
    );
    let lead = s.track(
        "lead",
        Inst::Lead(LeadTone::Neon),
        Mix {
            db: -17.5,
            duck: 0.2,
            hall: 0.16,
            echo: 0.22,
            ..MIX
        },
    );
    let two = s.track(
        "second lead",
        Inst::Lead(LeadTone::Razor),
        Mix {
            db: -21.5,
            duck: 0.2,
            hall: 0.12,
            echo: 0.12,
            pan: 0.2,
            ..MIX
        },
    );
    let arp = s.track(
        "arp",
        Inst::Arp(0.7),
        Mix {
            db: -22.5,
            duck: 0.4,
            hall: 0.12,
            echo: 0.3,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.5),
        Mix {
            db: -23.5,
            duck: 0.5,
            hall: 0.3,
            ..MIX
        },
    );

    let verse = "Em Em C C G G D D";
    // The chorus climbs: every root is above the last, then falls back home.
    let climb = "Em D/F# G A C D Em D";
    let hook_a = "B4:1.5 E5:1.5 F#5:1|G5:1.5 F#5:1.5 E5:1|E5:1.5 G5:1.5 B5:1|A5:1.5 G5:1.5 E5:1|\
        D5:1.5 G5:1.5 A5:1|B5:1.5 A5:1.5 G5:1|F#5:1.5 A5:1.5 D6:1|A5:2 F#5:1 D5:1";
    let hook_b =
        "G5:1.5 F#5:.5 E5:1 B5:1|A5:1.5 F#5:1.5 D5:1|B5:1.5 A5:.5 G5:1 D6:1|C#6:1.5 A5:1.5 E5:1|\
        E6:1.5 D6:.5 C6:1 G5:1|D6:1.5 C6:.5 A5:1 F#5:1|G5:1 B5:1 E6:2|F#6:1.5 E6:.5 D6:2";

    let i = s.section("Intro", 8, 2);
    s.hold(pad, i, 8, verse, "E4", 3);
    s.arp(
        arp,
        i,
        8,
        verse,
        &["0.2.4.2.5.4.2.1.", "0.2.4.2.6.5.4.2."],
        "E4",
    );
    s.drum(Hat, i + 4, 4, &[EIGHTHS]);
    s.drum(Kick, i + 4, 4, &["x.........x....."]);
    s.melody(lead, i + 4, 0.0, "-:4|-:4|-:2 D5':1 E5':1|F#5':2 D5':2");

    let b = s.section("Build", 8, 4);
    s.hold(pad, b, 8, "Em Em C C Am Am B B", "E4", 3);
    s.arp(
        arp,
        b,
        8,
        "Em Em C C Am Am B B",
        &["0123432101234321", "0123432102345432"],
        "E4",
    );
    s.riff(
        gtr,
        b,
        8,
        "Em Em C C Am Am B B",
        &["X---------------", "X-------..x.x.x."],
        "E2",
    );
    s.build(Snare, b, 8);
    s.drum(Kick, b, 8, &["x.......x.......", FOUR]);
    s.riser(b + 4, 4.0, 64.0);
    s.stop(b + 7, 3.0, 1.0);

    let a = s.section("Drop", 16, 8);
    s.land(a, 1.0);
    two_step(&mut s, a, 8, false);
    two_step(&mut s, a + 8, 8, true);
    s.hit(Crash, a + 8, 0.0, 0.9);
    s.bass(
        bass,
        a,
        16,
        verse,
        &["0--.0-..8-.0--7.", "0--.0-..5-.7-8-."],
        "E1",
    );
    s.melody(lead, a, 0.0, hook_a);
    s.melody(lead, a + 8, 0.0, hook_a);
    s.harmony(lead, two, a + 8, 8, verse, 0.9);
    s.riff(
        gtr,
        a + 8,
        8,
        verse,
        &["X-----X-----X---", "X-----X---x.x.x."],
        "E2",
    );
    s.arp(arp, a, 16, verse, &["0123432101234321"], "E4");

    let h = s.section("Half time", 8, 6);
    s.land(h, 0.9);
    s.drum(Kick, h, 8, &["x.....x.........", "x.....x...x....."]);
    s.drum(Snare, h, 8, &["........x.......", "........x.....gg"]);
    s.drum(Hat, h, 8, &[EIGHTHS]);
    s.bass(
        wob,
        h,
        8,
        "Em Em G A Em Em C D",
        &["0-----0-----8---", "0-----7---5---3-"],
        "E1",
    );
    s.riff(
        gtr,
        h,
        8,
        "Em Em G A Em Em C D",
        &["X-----X-----....", "X-----X-x.x.x.x."],
        "E2",
    );
    s.hold(pad, h, 8, "Em Em G A Em Em C D", "E4", 3);
    s.roll(Snare, h + 7, 2.0, 2.0, 4.0, (0.5, 1.0));

    let q = s.section("Breakdown", 8, 3);
    s.hit(Crash, q, 0.0, 0.8);
    s.hold(pad, q, 8, climb, "E4", 4);
    s.arp(arp, q, 8, climb, &["0.2.4.2.5.4.2.1."], "E4");
    s.melody(lead, q, -12.0, hook_b);
    s.filter(
        pad,
        &[
            (q as f64, 1500.0),
            (q as f64 + 8.0, 9000.0),
            (q as f64 + 8.01, 20000.0),
        ],
    );

    let b = s.section("Build", 8, 6);
    s.hold(pad, b, 8, climb, "E4", 4);
    s.arp(arp, b, 8, climb, &["0123432102345432"], "E4");
    s.riff(gtr, b, 8, climb, &["X---------------"], "E2");
    s.build(Snare, b, 8);
    s.drum(Kick, b, 8, &[FOUR]);
    s.riser(b + 4, 4.0, 64.0);
    s.stop(b + 7, 2.5, 1.5);

    let d = s.section("Final drop", 24, 10);
    s.sample = d;
    s.land(d, 1.0);
    for k in [0, 8, 16] {
        two_step(&mut s, d + k, 8, true);
        s.hit(Crash, d + k, 0.0, 0.9);
        s.melody(lead, d + k, 0.0, hook_b);
    }
    s.harmony(lead, two, d + 8, 16, climb, 0.95);
    s.bass(
        bass,
        d,
        24,
        climb,
        &["0--.0-..8-.0--7.", "0--.0-..8-.0-0-."],
        "E1",
    );
    s.riff(
        gtr,
        d,
        24,
        climb,
        &["X-----X-----X---", "X-----X-----x.x."],
        "E2",
    );
    s.arp(
        arp,
        d,
        24,
        climb,
        &["0123432101234321", "0246420224676420"],
        "E4",
    );
    s.hold(pad, d, 24, climb, "E4", 3);
    // The kick doubles for the last run.
    s.drum(Kick, d + 16, 7, &["..x...x.......x."]);

    let o = s.section("End", 1, 5);
    s.land(o, 1.0);
    s.hit(Kick, o, 0.0, 1.0);
    s.hold(pad, o, 1, "Em", "E4", 4);
    s.riff(gtr, o, 1, "Em", &["X---------------"], "E2");
    s.bass(bass, o, 1, "Em", &["0-------........"], "E1");
    s.melody(lead, o, 0.0, "E5:4");
    s
}

/// Melodic drum & bass that turns to half time for its second drop, then
/// lifts a whole tone for the last.
fn breakwater() -> Song {
    let mut s = Song::new(
        "breakwater",
        "Breakwater",
        "Melodic drum & bass",
        172.0,
        Kit {
            kick: DNB_KICK,
            snare: SnareSound::Tight(186.0, 0.27),
        },
    );
    let bass = s.track(
        "bass",
        Inst::Reese {
            wob: 0.0,
            drive: 0.35,
        },
        Mix {
            db: -18.0,
            duck: 0.55,
            ..MIX
        },
    );
    let wob = s.track(
        "wobble bass",
        Inst::Reese {
            wob: 1.5,
            drive: 0.9,
        },
        Mix {
            db: -17.0,
            duck: 0.4,
            ..MIX
        },
    );
    let trip = s.track(
        "fast wobble",
        Inst::Reese {
            wob: 3.0,
            drive: 0.9,
        },
        Mix {
            db: -17.0,
            duck: 0.4,
            ..MIX
        },
    );
    let keys = s.track(
        "piano",
        Inst::Piano,
        Mix {
            db: -20.0,
            duck: 0.3,
            room: 0.1,
            hall: 0.2,
            ..MIX
        },
    );
    let saw = s.track(
        "chords",
        Inst::Saw(WALL),
        Mix {
            db: -20.0,
            duck: 0.65,
            hall: 0.15,
            ..MIX
        },
    );
    let lead = s.track(
        "lead",
        Inst::Lead(LeadTone::Neon),
        Mix {
            db: -17.5,
            duck: 0.2,
            hall: 0.2,
            echo: 0.25,
            ..MIX
        },
    );
    let arp = s.track(
        "arp",
        Inst::Pluck,
        Mix {
            db: -22.0,
            duck: 0.3,
            hall: 0.2,
            echo: 0.35,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.4),
        Mix {
            db: -23.5,
            duck: 0.5,
            hall: 0.3,
            ..MIX
        },
    );

    let one = "Bbmaj7 Bbmaj7 C C Dm Dm F/A F/A";
    let run = "Bb C Dm F Gm Dm/F Bb C";
    let up = "C D Em G Am Em/G C D";
    let theme =
        "D5:1 F5:.5 A5:1.5 G5:1|F5:1.5 G5:.5 A5:2|G5:1 E5:.5 G5:1.5 C6:1|A5:1.5 G5:.5 E5:2|\
        F5:1 D5:.5 F5:1.5 A5:1|D6:1.5 C6:.5 A5:2|C6:1 A5:.5 F5:1.5 G5:1|A5:3 G5:1";
    let chorus = "F5:.5 D5:.5 F5:1 Bb5:1 A5:1|G5:1.5 E5:.5 C5:1 G5:1|F5:.5 D5:.5 F5:1 A5:1 D6:1|C6:1.5 A5:.5 F5:2|\
        Bb5:.5 A5:.5 G5:1 Bb5:1 D6:1|A5:1.5 F5:.5 D5:1 A5:1|D6:1 C6:1 Bb5:1 F5:1|G5:1 A5:1 C6:2";

    let i = s.section("Intro", 8, 1);
    s.arp(
        keys,
        i,
        8,
        one,
        &["0-2-4-2-5-4-2---", "0-2-4-2-3-2-1---"],
        "D4",
    );
    s.hold(pad, i, 8, one, "D4", 3);
    s.filter(pad, &[(0.0, 700.0), (8.0, 5000.0), (8.01, 20000.0)]);

    let v = s.section("Theme", 8, 3);
    s.arp(
        keys,
        v,
        8,
        one,
        &["0-2-4-2-5-4-2---", "0-2-4-2-3-2-1---"],
        "D4",
    );
    s.arp(arp, v, 8, one, &["0246420224676420"], "D5");
    s.hold(pad, v, 8, one, "D4", 3);
    s.melody(lead, v, 0.0, theme);
    s.drum(Kick, v, 8, &["x.........x....."]);
    s.drum(Rim, v, 8, &[BACK]);
    s.drum(Hat, v, 8, &[EIGHTHS]);
    s.drum(Shaker, v + 4, 4, &["ogogogogogogogog"]);

    let b = s.section("Build", 8, 5);
    s.hold(saw, b, 8, "Gm Gm Dm Dm Bb Bb C C", "D4", 4);
    s.filter(
        saw,
        &[
            (b as f64, 500.0),
            (b as f64 + 7.7, 12000.0),
            (b as f64 + 8.0, 20000.0),
        ],
    );
    s.arp(
        arp,
        b,
        8,
        "Gm Gm Dm Dm Bb Bb C C",
        &["0246420224676420"],
        "D5",
    );
    s.build(Snare, b, 8);
    s.drum(Kick, b, 8, &[FOUR]);
    s.riser(b + 4, 4.0, 62.0);
    s.stop(b + 7, 3.0, 1.0);

    let d = s.section("Drop", 16, 8);
    s.sample = d;
    s.land(d, 1.0);
    two_step(&mut s, d, 8, false);
    two_step(&mut s, d + 8, 8, true);
    s.hit(Crash, d + 8, 0.0, 0.9);
    s.melody(lead, d, 0.0, chorus);
    s.melody(lead, d + 8, 0.0, chorus);
    s.chords(saw, d, 16, run, &["x-----x-----x---"], "D4", 4);
    s.bass(
        bass,
        d,
        16,
        run,
        &["0-----0---0-5-8-", "0-----0---0-0-<-"],
        "F1",
    );
    s.arp(arp, d + 8, 8, run, &["0246420224676420"], "D5");

    let q = s.section("Breakdown", 8, 2);
    s.menu_loop = Some((8, 16));
    s.hit(Crash, q, 0.0, 0.7);
    s.arp(keys, q, 8, run, &["0-2-4-2-5-4-2---"], "D4");
    s.hold(pad, q, 8, run, "D4", 4);
    s.melody(lead, q, -12.0, chorus);

    let b = s.section("Build", 4, 5);
    s.hold(saw, b, 4, "Gm Bb C C", "D4", 4);
    s.build(Snare, b, 4);
    s.riser(b, 4.0, 62.0);
    s.stop(b + 3, 2.0, 2.0);

    let h = s.section("Half time drop", 16, 8);
    s.land(h, 1.0);
    let heavy = "Dm Dm Bb C Dm Dm Gm A";
    s.drum(Kick, h, 16, &["x.........x.....", "x..x......x...x."]);
    s.drum(Snare, h, 16, &["........x......."]);
    s.drum(Hat, h, 16, &[EIGHTHS, SIXTEENTHS]);
    s.drum(Cowbell, h + 8, 8, &["......x.......x."]);
    s.bass(
        wob,
        h,
        16,
        heavy,
        &["0-----------....", "................"],
        "D1",
    );
    s.bass(
        trip,
        h,
        16,
        heavy,
        &["............8---", "0---0---5---7---"],
        "D1",
    );
    s.chords(
        saw,
        h,
        16,
        heavy,
        &["x-..........x-..", "................"],
        "D4",
        4,
    );
    s.melody(lead, h + 8, 0.0, "D5:.5 F5:.5 A5:1 -:2|-:4|D5:.5 F5:.5 Bb5:1 -:2|C6:1 G5:1 -:2|D5:.5 F5:.5 A5:1 -:2|-:4|G5:.5 Bb5:.5 D6:1 -:2|C#6:1 A5:1 E5:2");
    s.roll(Snare, h + 7, 2.0, 2.0, 4.0, (0.4, 0.9));
    s.roll(Snare, h + 15, 1.0, 3.0, 4.0, (0.4, 1.0));

    let f = s.section("Lifted final drop", 24, 10);
    s.land(f, 1.0);
    for k in [0, 8, 16] {
        two_step(&mut s, f + k, 8, true);
        s.hit(Crash, f + k, 0.0, 0.9);
        s.melody(lead, f + k, 2.0, chorus);
    }
    s.chords(
        saw,
        f,
        24,
        up,
        &["x-----x-----x---", "x-----x---x-x-x-"],
        "E4",
        4,
    );
    s.bass(
        bass,
        f,
        24,
        up,
        &["0-----0---0-5-8-", "0-0---0---0-0-<-"],
        "F1",
    );
    s.arp(arp, f, 24, up, &["0246420224676420"], "E5");
    s.double(lead, keys, f + 16, 8, -12.0, 0.9);

    let o = s.section("End", 2, 2);
    s.hit(Crash, o, 0.0, 0.9);
    s.hit(Kick, o, 0.0, 1.0);
    s.arp(
        keys,
        o,
        2,
        "Em Em",
        &["0-2-4-2-5-------", "................"],
        "E4",
    );
    s.hold(pad, o, 2, "Em", "E4", 4);
    s
}

// ---- dark synth ----------------------------------------------------------------------------

/// Dark disco with a horror-film line. After the breakdown everything drops
/// lower and turns uglier (Lee: "make the second half a little darker").
fn black_chrome() -> Song {
    let mut s = Song::new(
        "black-chrome",
        "Black Chrome",
        "Dark synth",
        124.0,
        Kit {
            kick: ROCK_KICK,
            snare: SnareSound::Gated,
        },
    );
    let bass = s.track(
        "bass",
        Inst::Bass(BassTone::Grind, 0.75),
        Mix {
            db: -17.0,
            duck: 0.8,
            ..MIX
        },
    );
    let gtr = s.track(
        "guitar",
        Inst::Guitar,
        Mix {
            db: -19.0,
            duck: 0.4,
            room: 0.1,
            width: 1.2,
            ..MIX
        },
    );
    let lead = s.track(
        "lead",
        Inst::Lead(LeadTone::Razor),
        Mix {
            db: -19.0,
            duck: 0.2,
            hall: 0.15,
            echo: 0.22,
            ..MIX
        },
    );
    let two = s.track(
        "second lead",
        Inst::Lead(LeadTone::Neon),
        Mix {
            db: -20.5,
            duck: 0.25,
            hall: 0.2,
            echo: 0.15,
            ..MIX
        },
    );
    let arp = s.track(
        "arp",
        Inst::Arp(0.6),
        Mix {
            db: -21.5,
            duck: 0.5,
            hall: 0.1,
            echo: 0.3,
            ..MIX
        },
    );
    let choir = s.track(
        "choir",
        Inst::Pad(PadTone::Choir, 0.5),
        Mix {
            db: -22.5,
            duck: 0.6,
            hall: 0.35,
            ..MIX
        },
    );
    let stab = s.track(
        "stabs",
        Inst::Saw(STAB),
        Mix {
            db: -20.0,
            duck: 0.3,
            hall: 0.18,
            room: 0.1,
            ..MIX
        },
    );
    let bells = s.track(
        "bells",
        Inst::Bells,
        Mix {
            db: -20.0,
            duck: 0.2,
            hall: 0.4,
            echo: 0.3,
            ..MIX
        },
    );
    s.drum_db.insert(Clap, -1.0);

    // Harmonic minor: the G major at the end of the line pulls everything home.
    let dark = "Cm Cm Ab Ab Fm Fm G G";
    let riff = "C5:.5 -:.5 C5:.25 Eb5:.25 D5:.5 C5:.5 G4:.5 B4:1|C5:.5 -:.5 C5:.25 Eb5:.25 G5:.5 F5:.5 Eb5:.5 D5:1|\
        Ab5:.5 -:.5 Ab5:.25 G5:.25 F5:.5 Eb5:.5 C5:.5 Eb5:1|D5:1 Eb5:.5 F5:.5 Eb5:1 C5:1|\
        F5:.5 -:.5 F5:.25 Ab5:.25 G5:.5 F5:.5 C5:.5 Eb5:1|F5:.5 G5:.5 Ab5:.5 C6:.5 Ab5:1 F5:1|\
        G5:.5 -:.5 G5:.25 Ab5:.25 G5:.5 F5:.5 D5:.5 B4:1|D5:.5 F5:.5 G5:.5 B5:.5 D6:1 B5:1";

    let i = s.section("Intro", 4, 2);
    s.arp(arp, i, 4, dark, &["0.0.2.0.3.0.2.1."], "C4");
    s.hold(choir, i, 4, dark, "C4", 3);
    s.drum(Kick, i, 4, &[FOUR]);
    s.thin_drums(&[(0.0, 300.0), (3.5, 60.0), (4.0, 20.0)]);

    let v = s.section("Riff", 8, 5);
    s.land(v, 0.9);
    s.drum(Kick, v, 8, &[FOUR]);
    s.drum(Snare, v, 8, &[BACK]);
    s.drum(Hat, v, 8, &[SIXTEENTHS]);
    s.bass(
        bass,
        v,
        8,
        dark,
        &["0.00..00..00..8.", "0.00..00..00.8.<"],
        "F1",
    );
    s.arp(arp, v, 8, dark, &["0123432101234321"], "C4");
    s.melody(
        lead,
        v + 4,
        0.0,
        "-:4|-:3 C5:.5 D5:.5|Eb5:1.5 D5:.5 B4:2|G4:2 B4:1 D5:1",
    );
    s.roll(Tom2, v + 7, 3.0, 1.0, 4.0, (0.7, 1.0));

    let d = s.section("Chorus", 8, 7);
    s.land(d, 1.0);
    s.sample = d;
    s.drum(Kick, d, 8, &[FOUR]);
    s.drum(Snare, d, 8, &[BACK]);
    s.drum(Open, d, 8, &[OFFS]);
    s.drum(Hat, d, 8, &[SIXTEENTHS]);
    s.bass(
        bass,
        d,
        8,
        dark,
        &["0.80.80.0.80.80.", "0.80.80.0.80.8.<"],
        "F1",
    );
    s.melody(lead, d, 0.0, riff);
    s.riff(
        gtr,
        d,
        8,
        dark,
        &["X-------X-------", "X-------x.x.x.x."],
        "F2",
    );
    s.roll(Snare, d + 7, 3.0, 1.0, 4.0, (0.6, 1.0));

    // From here it goes down instead of up: guitars an octave lower, a flat second
    // and a tritone in the chords, and no major chord but the one that pulls home.
    let q = s.section("Breakdown", 8, 3);
    let crypt = "Cm Cm Db Db Fm Fm F#dim G";
    s.hit(Impact, q, 0.0, 1.0);
    s.hold(choir, q, 8, crypt, "G3", 4);
    s.melody(
        bells,
        q,
        0.0,
        "C5:1 G5:1 F#5:2|C5:1 G5:1 Eb5:2|C#5:1 Ab5:1 G5:2|C#5:1 Ab5:1 F5:2|\
        C5:1 Ab5:1 G5:2|C5:1 Ab5:1 F5:2|C5:1 A5:1 F#5:2|B4:1 G5:1 F5:2",
    );
    // A heartbeat, then war drums.
    s.drum(Kick, q, 8, &["x..x............", "x..x......x....."]);
    s.drum(Tom3, q + 4, 4, &["......x.x.....x.", "......x.x...x.xx"]);
    s.drum(Tom2, q + 4, 4, &["...........x....", "..........x..x.."]);
    s.bass(bass, q, 8, crypt, &["0-------........"], "C1");
    s.filter(
        bass,
        &[
            (q as f64 - 0.01, 20000.0),
            (q as f64, 240.0),
            (q as f64 + 8.0, 700.0),
        ],
    );
    s.melody(
        two,
        q + 4,
        -12.0,
        "F5:3 Ab5:1|G5:1 F5:1 C5:2|C5:3 Eb5:1|D5:2 B4:2",
    );

    let b = s.section("Build", 4, 6);
    let edge = "Cm Db F#dim G";
    s.riff(
        gtr,
        b,
        4,
        edge,
        &[
            "x.x.x.x.x.x.x.x.",
            "x.x.x.x.x.x.x.x.",
            "xxxxxxxxxxxxxxxx",
            "xxxxxxxxxxxxxxxx",
        ],
        "C2",
    );
    s.chords(
        stab,
        b,
        4,
        edge,
        &[
            "x.....x.....x...",
            "x.....x.....x...",
            "x..x..x..x..x.x.",
            "x..x..x..x..x.x.",
        ],
        "G3",
        4,
    );
    s.bass(
        bass,
        b,
        4,
        edge,
        &[
            "0.0.0.0.0.0.0.0.",
            "0.0.0.0.0.0.0.0.",
            "0000000000000000",
            "0000000000000000",
        ],
        "C1",
    );
    s.filter(bass, &[(b as f64 + 3.4, 6000.0), (b as f64 + 4.0, 20000.0)]);
    s.build(Snare, b, 4);
    s.drum(Kick, b, 4, &[FOUR]);
    s.riser(b, 4.0, 48.0);
    s.stop(b + 3, 2.0, 2.0);

    let grim = "Cm Cm Db Cm Fm Fm Ab G";
    let theme = "C5:1.5 Eb5:.5 D5:1 C5:1|G5:1.5 F#5:.5 G5:1 Eb5:1|F5:1.5 Ab5:.5 F5:1 C#5:1|Eb5:1 D5:.5 C5:.5 B4:1 C5:1|\
        Ab5:1.5 G5:.5 F5:1 C5:1|F5:.5 G5:.5 Ab5:.5 B5:.5 C6:1 Ab5:1|Eb5:1 C5:.5 Eb5:.5 Ab5:1 F#5:1|G5:1 F5:.5 Eb5:.5 D5:1 B4:1";
    let rush = "F5:.5 C5:.5 F5:.5 Ab5:.5 C6:1 Ab5:1|F#5:.5 C5:.5 F#5:.5 A5:.5 C6:1 Eb6:1|\
        G5:.5 D5:.5 G5:.5 B5:.5 D6:1 F6:1|Eb6:.5 D6:.5 B5:.5 Ab5:.5 G5:.5 F5:.5 D5:.5 B4:.5";

    // Half the snares, twice the weight.
    let e = s.section("Slam", 8, 8);
    s.land(e, 1.0);
    s.drum(Kick, e, 8, &[FOUR, "x...x...x...x.x."]);
    s.drum(Snare, e, 8, &["........x.......", "........x.....g."]);
    s.drum(Clap, e, 8, &["........x......."]);
    s.drum(Hat, e, 8, &[EIGHTHS]);
    s.drum(Tom3, e, 8, &["..............x.", "..........x..x.."]);
    s.bass(
        bass,
        e,
        8,
        grim,
        &["0--.0-0-..0-0--.", "0--.0-0-..0-0-<-"],
        "C1",
    );
    s.riff(
        gtr,
        e,
        8,
        grim,
        &["X-----x.X-----x.", "X-----x.x.x.X---"],
        "C2",
    );
    s.melody(lead, e, 0.0, theme);
    s.hold(choir, e, 8, grim, "G3", 4);
    s.roll(Snare, e + 7, 2.0, 2.0, 4.0, (0.5, 1.0));

    // Full speed: sixteenth-note bass, both leads, then four bars that climb the tritone.
    let f = s.section("Final chorus", 12, 10);
    let end = "Cm Cm Db Cm Fm Fm Ab G Fm F#dim G G";
    s.land(f, 1.0);
    s.hit(Crash, f + 8, 0.0, 1.0);
    s.drum(Kick, f, 8, &[FOUR, "x...x...x...x.x."]);
    s.drum(Kick, f + 8, 4, &["x.x.x.x.x.x.x.x."]);
    s.drum(Snare, f, 12, &[BACK, "....x.......x..g"]);
    s.drum(Open, f, 12, &[OFFS]);
    s.drum(Hat, f, 12, &[SIXTEENTHS]);
    s.bass(
        bass,
        f,
        12,
        end,
        &["0000008000000080", "000000800000808<"],
        "C1",
    );
    s.riff(
        gtr,
        f,
        12,
        end,
        &["X.xxX.xxX.xxX---", "X.xxX.xxx.x.X---"],
        "C2",
    );
    s.hold(choir, f, 12, end, "G3", 5);
    s.melody(lead, f, 0.0, theme);
    s.melody(lead, f + 8, 0.0, rush);
    s.double(lead, two, f, 12, -12.0, 1.0);
    s.arp(arp, f, 12, end, &["0123432101234321"], "C4");
    s.chords(
        stab,
        f + 8,
        4,
        "Fm F#dim G G",
        &["x.....x.....x..."],
        "G3",
        4,
    );
    for k in [7, 11] {
        s.roll(Tom2, f + k, 2.5, 0.5, 4.0, (0.8, 1.0));
        s.roll(Snare, f + k, 3.0, 1.0, 4.0, (0.6, 1.0));
    }

    let o = s.section("End", 2, 4);
    s.land(o, 1.0);
    s.hit(Kick, o, 0.0, 1.0);
    s.hit(Snare, o, 0.0, 1.0);
    s.riff(gtr, o, 1, "Cm", &["X---------------"], "C2");
    s.hold(choir, o, 2, "Cm", "G3", 4);
    s.bass(bass, o, 1, "Cm", &["0-----------...."], "C1");
    s.melody(lead, o, 0.0, "C5:4");
    s.melody(bells, o, 0.0, "C5:1 G5:1 F#5:2|C5:4");
    s
}

/// Fast and metallic: a galloping bass, a dirty low synth, a flat second and two leads in octaves.
fn night_division() -> Song {
    let mut s = Song::new(
        "night-division",
        "Night Division",
        "Fast dark synth",
        158.0,
        Kit {
            kick: ROCK_KICK,
            snare: SnareSound::Gated,
        },
    );
    let bass = s.track(
        "bass",
        Inst::Bass(BassTone::Grind, 0.9),
        Mix {
            db: -17.0,
            duck: 0.65,
            ..MIX
        },
    );
    let gtr = s.track(
        "guitar",
        Inst::Guitar,
        Mix {
            db: -17.0,
            duck: 0.35,
            room: 0.1,
            width: 1.2,
            ..MIX
        },
    );
    let lead = s.track(
        "lead",
        Inst::Lead(LeadTone::Razor),
        Mix {
            db: -18.5,
            duck: 0.15,
            hall: 0.14,
            echo: 0.2,
            pan: -0.15,
            ..MIX
        },
    );
    let two = s.track(
        "second lead",
        Inst::Lead(LeadTone::Razor),
        Mix {
            db: -20.5,
            duck: 0.15,
            hall: 0.14,
            echo: 0.2,
            pan: 0.25,
            ..MIX
        },
    );
    let arp = s.track(
        "arp",
        Inst::Arp(0.3),
        Mix {
            db: -22.0,
            duck: 0.4,
            hall: 0.1,
            echo: 0.2,
            ..MIX
        },
    );
    let growl = s.track(
        "low synth",
        Inst::Acid(0.3),
        Mix {
            db: -18.5,
            duck: 0.35,
            room: 0.12,
            echo: 0.12,
            ..MIX
        },
    );
    let choir = s.track(
        "choir",
        Inst::Pad(PadTone::Choir, 0.5),
        Mix {
            db: -23.0,
            duck: 0.5,
            hall: 0.35,
            ..MIX
        },
    );

    let low = "Dm Dm Eb Dm Dm Dm Bb Cm";
    // Lee: the first version was "too whimsical and light". So no bells, no major-key runs,
    // and the tunes sit lower and lean on a flat second and a tritone.
    let run = "Dm Dm Eb Cm Bb Bb Gm A";
    let gallop = ["0.000.000.000.00", "0.000.000.008.8."];
    let shred = "D5:.5 D5:.5 F5:.5 D5:.5 A5:1 G#5:1|A5:.5 F5:.5 D5:.5 F5:.5 E5:1 D5:1|\
        Eb5:.5 Eb5:.5 G5:.5 Eb5:.5 Bb5:1 G5:1|C5:.5 Eb5:.5 G5:.5 Eb5:.5 D5:1 C5:1|\
        Bb4:.5 D5:.5 F5:.5 D5:.5 Bb5:1 A5:1|F5:.5 D5:.5 Bb4:.5 D5:.5 F5:1 E5:1|\
        G5:.5 D5:.5 Bb4:.5 D5:.5 G5:1 Bb5:1|A5:.5 E5:.5 C#5:.5 E5:.5 Bb5:1 A5:1";
    let theme = "D5:3 Eb5:1|D5:2 A4:2|Bb4:1 Eb5:1 D5:1 Bb4:1|D5:3 C#5:1|\
        D5:3 F5:1|G#5:2 A5:2|F5:1 D5:1 Bb4:2|C5:1 Eb5:1 D5:1 C5:1";
    let creep = ["00.0.00.0.0.3.0.", "00.0.00.0.0.5.<."];

    let i = s.section("Intro", 8, 2);
    s.bass(growl, i, 8, low, &creep, "D2");
    s.filter(growl, &[(0.0, 350.0), (7.9, 5000.0), (8.0, 20000.0)]);
    s.hold(choir, i, 8, low, "A3", 3);
    s.bass(bass, i + 4, 4, low, &gallop, "F1");
    s.filter(bass, &[(4.0, 200.0), (7.9, 4000.0), (8.0, 20000.0)]);
    s.roll(Snare, i + 7, 2.0, 2.0, 4.0, (0.4, 1.0));

    let v = s.section("Gallop", 16, 6);
    s.land(v, 1.0);
    s.drum(Kick, v, 16, &["x.x.x.x.x.x.x.x.", "x.x.x.x.x.x.x.xx"]);
    s.drum(Snare, v, 16, &[BACK]);
    s.drum(Hat, v, 16, &[EIGHTHS]);
    s.bass(bass, v, 16, low, &gallop, "F1");
    s.riff(
        gtr,
        v,
        16,
        low,
        &["X.xxx.xxx.xxx.xx", "X.xxx.xxX---X---"],
        "D2",
    );
    s.melody(lead, v + 8, -12.0, theme);
    s.bass(growl, v, 8, low, &creep, "D2");
    s.arp(arp, v + 8, 8, low, &["0101210101012121"], "D3");
    s.roll(Tom1, v + 7, 2.0, 1.0, 4.0, (0.8, 1.0));
    s.roll(Tom3, v + 7, 3.0, 1.0, 4.0, (0.8, 1.0));
    s.roll(Snare, v + 15, 2.0, 2.0, 4.0, (0.5, 1.0));

    let c = s.section("Chorus", 16, 8);
    s.sample = c;
    s.land(c, 1.0);
    s.drum(Kick, c, 16, &[FOUR, "x...x...x...x.xx"]);
    s.drum(Snare, c, 16, &[BACK]);
    s.drum(Open, c, 16, &[OFFS]);
    s.drum(Hat, c + 8, 8, &[SIXTEENTHS]);
    s.bass(
        bass,
        c,
        16,
        run,
        &["0.8.0.8.0.8.0.8.", "0.8.0.8.0.8.0.<."],
        "F1",
    );
    s.riff(
        gtr,
        c,
        16,
        run,
        &["X-------X-------", "X-----X-----X---"],
        "D2",
    );
    s.melody(lead, c, -12.0, shred);
    s.melody(lead, c + 8, 0.0, shred);
    s.double(lead, two, c + 8, 8, -12.0, 1.0);
    s.hit(Crash, c + 8, 0.0, 0.9);
    s.hold(choir, c, 16, run, "A3", 3);
    s.roll(Snare, c + 7, 3.0, 1.0, 4.0, (0.5, 1.0));

    let q = s.section("Breakdown", 8, 3);
    s.land(q, 0.8);
    s.bass(growl, q, 8, low, &creep, "D2");
    s.filter(
        growl,
        &[
            (q as f64 - 0.01, 20000.0),
            (q as f64, 400.0),
            (q as f64 + 7.9, 6000.0),
            (q as f64 + 8.0, 20000.0),
        ],
    );
    s.melody(two, q, -12.0, theme);
    s.hold(choir, q, 8, low, "A3", 4);
    s.drum(Kick, q, 8, &["x.........x....."]);
    s.drum(Clap, q + 4, 4, &["........x......."]);

    let b = s.section("Build", 4, 6);
    s.riff(
        gtr,
        b,
        4,
        "Gm Gm A A",
        &["x.x.x.x.x.x.x.x.", "xxxxxxxxxxxxxxxx"],
        "D2",
    );
    s.bass(
        bass,
        b,
        4,
        "Gm Gm A A",
        &["0.0.0.0.0.0.0.0.", "0000000000000000"],
        "F1",
    );
    s.build(Snare, b, 4);
    s.drum(Kick, b, 4, &[FOUR]);
    s.riser(b, 4.0, 62.0);
    s.stop(b + 3, 2.0, 2.0);

    let f = s.section("Final chorus", 16, 10);
    s.land(f, 1.0);
    s.drum(Kick, f, 8, &[FOUR]);
    s.drum(Kick, f + 8, 8, &["x.x.x.x.x.x.x.x.", "x.x.x.x.x.x.xxxx"]);
    s.drum(Snare, f, 16, &[BACK]);
    s.drum(Open, f, 16, &[OFFS]);
    s.drum(Hat, f, 16, &[SIXTEENTHS]);
    s.bass(bass, f, 16, run, &gallop, "F1");
    s.riff(
        gtr,
        f,
        16,
        run,
        &["X-----X-----X---", "X.xxX.xxX.xxX---"],
        "D2",
    );
    s.melody(lead, f, 0.0, shred);
    s.melody(lead, f + 8, 0.0, shred);
    s.double(lead, two, f, 16, -12.0, 1.0);
    s.bass(growl, f, 16, run, &creep, "D2");
    s.arp(arp, f, 16, run, &["0101210101012121"], "D3");
    s.hold(choir, f, 16, run, "A3", 4);
    s.hit(Crash, f + 8, 0.0, 1.0);
    for k in [7, 15] {
        s.roll(Tom1, f + k, 3.0, 0.5, 4.0, (0.9, 1.0));
        s.roll(Tom3, f + k, 3.5, 0.5, 4.0, (0.9, 1.0));
    }

    let o = s.section("End", 2, 4);
    s.land(o, 1.0);
    s.hit(Kick, o, 0.0, 1.0);
    s.hit(Snare, o, 0.0, 1.0);
    s.riff(gtr, o, 1, "Dm", &["X---------------"], "D2");
    s.bass(bass, o, 1, "Dm", &["0-----------...."], "F1");
    s.hold(choir, o, 2, "Dm", "A3", 4);
    s.melody(lead, o, 0.0, "D5:4");
    s
}

// ---- club ----------------------------------------------------------------------------------

/// Rolling tech house. One bass line, more around it each time; the chords
/// only arrive in the middle and then stay for the last drop.
fn last_train() -> Song {
    let mut s = Song::new(
        "last-train",
        "Last Train",
        "Tech house",
        128.0,
        Kit {
            kick: HOUSE_KICK,
            snare: SnareSound::Tight(210.0, 0.2),
        },
    );
    s.swing = 0.12;
    s.drum_db.extend([(Hat, 2.5), (Open, 1.5), (Shaker, 2.0)]);
    let bass = s.track(
        "bass",
        Inst::Roll(0.6),
        Mix {
            db: -15.5,
            duck: 0.75,
            ..MIX
        },
    );
    let stab = s.track(
        "stabs",
        Inst::Saw(STAB),
        Mix {
            db: -20.5,
            duck: 0.4,
            hall: 0.12,
            echo: 0.3,
            ..MIX
        },
    );
    let hook = s.track(
        "hook",
        Inst::Lead(LeadTone::Arcade),
        Mix {
            db: -18.5,
            duck: 0.25,
            room: 0.12,
            echo: 0.2,
            ..MIX
        },
    );
    let keys = s.track(
        "piano",
        Inst::Piano,
        Mix {
            db: -18.5,
            duck: 0.5,
            room: 0.12,
            hall: 0.08,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.35),
        Mix {
            db: -24.0,
            duck: 0.7,
            hall: 0.2,
            ..MIX
        },
    );

    let line = ["..0..0.0..3.0.7.", "..0..0.0..5.3.<."];
    let home = "Am";
    let lift = "Am Am F G Am C F E";
    let phrase =
        "-:.5 E5:.25 E5:.25 G5:.5 E5:.5 -:.5 D5:.5 C5:.5 A4:.5|-:.5 E5:.25 E5:.25 G5:.5 A5:.5 -:2|\
        -:.5 E5:.25 E5:.25 G5:.5 E5:.5 -:.5 D5:.5 C5:.5 D5:.5|E5:.75 D5:.75 C5:.5 A4:1 -:1";
    let song = "A5:.75 G5:.75 E5:.5 C5:1 E5:1|A5:.75 B5:.75 C6:.5 E5:2|F5:.75 A5:.75 C6:.5 A5:1 F5:1|B5:.75 A5:.75 G5:.5 D5:2|\
        C6:.75 B5:.75 A5:.5 E5:1 A5:1|G5:.75 E5:.75 G5:.5 C6:2|A5:.75 C6:.75 F5:.5 A5:1 C6:1|B5:1 G#5:1 E5:1 D5:1";

    let groove = |s: &mut Song, at: usize, n: usize, full: bool| {
        s.drum(Kick, at, n, &[FOUR]);
        s.drum(Clap, at, n, &[BACK]);
        s.drum(Open, at, n, &[OFFS]);
        s.drum(Rim, at, n, &["...x..x....x..x.", "...x..x....x.x.."]);
        if full {
            s.drum(Shaker, at, n, &["xgogxgogxgogxgog"]);
            s.drum(Conga, at, n, &["......x..x......", "......x..x....xx"]);
            s.drum(CongaLow, at, n, &["..x.........x...", "..x........x...."]);
        }
    };

    let i = s.section("Intro", 4, 3);
    s.drum(Kick, i, 4, &[FOUR]);
    s.drum(Rim, i, 4, &["...x..x....x..x.", "...x..x....x.x.."]);
    s.drum(Shaker, i + 2, 2, &["xgogxgogxgogxgog"]);
    s.bass(bass, i, 4, home, &line, "A1");
    s.filter(bass, &[(0.0, 180.0), (3.5, 900.0), (4.0, 20000.0)]);

    let g = s.section("Groove", 8, 5);
    s.menu_loop = Some((g, g + 8));
    s.hit(Crash, g, 0.0, 0.8);
    groove(&mut s, g, 8, false);
    s.bass(bass, g, 8, home, &line, "A1");
    s.melody(hook, g + 4, 0.0, phrase);
    s.chords(
        stab,
        g,
        8,
        home,
        &["................", "......x..x......"],
        "A4",
        3,
    );

    let b = s.section("Build", 4, 5);
    s.bass(bass, b, 4, home, &["0.0.0.0.0.0.0.0."], "A1");
    s.filter(
        bass,
        &[
            (b as f64, 2500.0),
            (b as f64 + 3.5, 200.0),
            (b as f64 + 4.0, 20000.0),
        ],
    );
    s.drum(Kick, b, 2, &[FOUR]);
    s.build(Clap, b, 4);
    s.riser(b, 4.0, 57.0);
    s.melody(hook, b, 0.0, phrase);
    s.stop(b + 3, 2.0, 2.0);

    let d = s.section("Drop", 16, 8);
    s.sample = d;
    s.land(d, 0.9);
    groove(&mut s, d, 16, true);
    s.bass(bass, d, 16, home, &line, "A1");
    for k in [0, 4, 8, 12] {
        s.melody(hook, d + k, 0.0, phrase);
    }
    s.chords(
        stab,
        d + 8,
        8,
        "Am Am Am Am Am Am F G",
        &["......x..x......", "...x......x..x.."],
        "A4",
        3,
    );
    s.cut_drums(d + 7, 3.0, 1.0);
    s.roll(Clap, d + 7, 3.0, 1.0, 4.0, (0.5, 0.9));
    s.hit(Crash, d + 8, 0.0, 0.8);

    let q = s.section("Piano break", 8, 4);
    s.hit(Impact, q, 0.0, 0.7);
    s.chords(
        keys,
        q,
        8,
        lift,
        &["x--x--x---x--x--", "x--x--x---x-x-x-"],
        "A3",
        4,
    );
    s.hold(pad, q, 8, lift, "A4", 3);
    s.melody(hook, q, 0.0, song);
    s.drum(Clap, q + 4, 4, &[BACK]);
    s.drum(Shaker, q + 4, 4, &["xgogxgogxgogxgog"]);

    let b = s.section("Build", 4, 6);
    s.chords(keys, b, 4, "F G E E", &["x--x--x---x--x--"], "A3", 4);
    s.hold(pad, b, 4, "F G E E", "A4", 3);
    s.drum(Kick, b, 2, &[FOUR]);
    s.build(Clap, b, 4);
    s.riser(b, 4.0, 57.0);
    s.stop(b + 3, 2.0, 2.0);

    let f = s.section("Final drop", 16, 10);
    s.land(f, 1.0);
    groove(&mut s, f, 16, true);
    s.drum(Ride, f + 8, 8, &[FOUR]);
    s.bass(
        bass,
        f,
        16,
        lift,
        &["0.0..0.0..3.0.7.", "0.0..0.0..5.8.<."],
        "E1",
    );
    s.chords(
        keys,
        f,
        16,
        lift,
        &["x--x--x---x--x--", "x--x--x---x-x-x-"],
        "A3",
        4,
    );
    s.melody(hook, f, 0.0, song);
    s.melody(hook, f + 8, 0.0, song);
    s.chords(
        stab,
        f + 8,
        8,
        lift,
        &["......x..x......", "...x......x..x.."],
        "A4",
        3,
    );
    s.hold(pad, f + 8, 8, lift, "A4", 3);
    s.roll(Clap, f + 7, 3.0, 1.0, 4.0, (0.5, 0.9));
    s.hit(Crash, f + 8, 0.0, 0.8);

    let o = s.section("End", 1, 3);
    s.land(o, 0.9);
    s.hit(Kick, o, 0.0, 1.0);
    s.chords(keys, o, 1, "Am", &["x-----------...."], "A3", 4);
    s.bass(bass, o, 1, "Am", &["0---............"], "A1");
    s
}

/// Bass house: the bass asks, the stabs answer. Each drop changes the question.
fn switchback() -> Song {
    let mut s = Song::new(
        "switchback",
        "Switchback",
        "Bass house",
        130.0,
        Kit {
            kick: HOUSE_KICK,
            snare: SnareSound::Tight(205.0, 0.2),
        },
    );
    s.swing = 0.08;
    s.drum_db.extend([(Hat, 2.5), (Open, 1.5), (Shaker, 2.0)]);
    let growl = s.track(
        "growl bass",
        Inst::Growl(1.0),
        Mix {
            db: -15.5,
            duck: 0.6,
            ..MIX
        },
    );
    let fast = s.track(
        "fast growl",
        Inst::Growl(4.0),
        Mix {
            db: -15.5,
            duck: 0.6,
            ..MIX
        },
    );
    let roll = s.track(
        "low bass",
        Inst::Roll(0.4),
        Mix {
            db: -16.0,
            duck: 0.8,
            ..MIX
        },
    );
    let stab = s.track(
        "stabs",
        Inst::Organ(0.25),
        Mix {
            db: -19.5,
            duck: 0.3,
            room: 0.15,
            echo: 0.2,
            ..MIX
        },
    );
    let siren = s.track(
        "siren",
        Inst::Saw(HOOVER),
        Mix {
            db: -20.5,
            duck: 0.3,
            hall: 0.15,
            echo: 0.15,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.4),
        Mix {
            db: -23.5,
            duck: 0.6,
            hall: 0.3,
            ..MIX
        },
    );

    let turn = "Gm Gm Eb F Gm Gm Bb D";
    let beat = |s: &mut Song, at: usize, n: usize| {
        s.drum(Kick, at, n, &[FOUR, FOUR, FOUR, "x...x...x...x.x."]);
        s.drum(Clap, at, n, &[BACK]);
        s.drum(Open, at, n, &[OFFS]);
        s.drum(Hat, at, n, &["g.xgg.xgg.xgg.xg"]);
        s.drum(Cowbell, at, n, &["...x..x...x.....", "................"]);
    };

    let i = s.section("Intro", 4, 3);
    s.drum(Kick, i, 4, &[FOUR]);
    s.drum(Hat, i, 4, &["g.xgg.xgg.xgg.xg"]);
    s.chords(
        stab,
        i,
        4,
        "Gm",
        &["x..x..x.....x...", "x..x..x...x.x..."],
        "G4",
        3,
    );
    s.filter(stab, &[(0.0, 500.0), (3.8, 6000.0), (4.0, 20000.0)]);

    let v = s.section("Verse", 8, 5);
    s.hit(Crash, v, 0.0, 0.8);
    beat(&mut s, v, 8);
    s.bass(
        roll,
        v,
        8,
        turn,
        &["..0...0...0...0.", "..0...0..00...<."],
        "D1",
    );
    s.chords(
        stab,
        v,
        8,
        turn,
        &["x..x..x.....x...", "x..x..x...x.x..."],
        "G4",
        3,
    );

    let b = s.section("Build", 4, 6);
    s.drum(Kick, b, 2, &[FOUR]);
    s.build(Snare, b, 4);
    s.hold(siren, b, 4, "G5", "G4", 1);
    s.filter(
        siren,
        &[
            (b as f64, 400.0),
            (b as f64 + 4.0, 9000.0),
            (b as f64 + 4.01, 20000.0),
        ],
    );
    s.riser(b, 4.0, 55.0);
    s.stop(b + 3, 2.0, 2.0);

    let d = s.section("Drop", 12, 8);
    s.sample = d;
    s.land(d, 1.0);
    beat(&mut s, d, 12);
    let ask = [
        "0--.0-0-..3-0-..",
        "................",
        "0--.0-0-..5-7-..",
        "................",
    ];
    let ask_fast = [
        "................",
        "8---7---....0-0-",
        "................",
        "8---8---7-5-3-<-",
    ];
    s.bass(growl, d, 12, "Gm", &ask, "F1");
    s.bass(fast, d, 12, "Gm", &ask_fast, "F1");
    s.chords(
        stab,
        d + 4,
        8,
        "Gm Gm Gm Gm Gm Gm Eb F",
        &["...........x..x.", "........x..x...."],
        "G4",
        3,
    );
    s.roll(Snare, d + 11, 3.0, 1.0, 4.0, (0.5, 1.0));

    let q = s.section("Break", 6, 3);
    s.hit(Impact, q, 0.0, 0.7);
    s.hold(pad, q, 6, "Eb F Gm Bb Eb D", "G4", 4);
    s.chords(
        stab,
        q,
        6,
        "Eb F Gm Bb Eb D",
        &["x..x..x.....x...", "x..x..x...x.x..."],
        "G4",
        3,
    );
    s.drum(Clap, q + 2, 3, &[BACK]);
    s.roll(Snare, q + 4, 0.0, 4.0, 2.0, (0.3, 0.6));
    s.roll(Snare, q + 5, 0.0, 2.0, 4.0, (0.6, 1.0));
    s.riser(q + 2, 4.0, 55.0);
    s.stop(q + 5, 2.0, 2.0);

    let f = s.section("Final drop", 16, 10);
    s.land(f, 1.0);
    beat(&mut s, f, 16);
    s.drum(Ride, f + 8, 8, &[FOUR]);
    s.bass(
        growl,
        f,
        16,
        turn,
        &["0--.0-0-..3-0-..", "0-0-..0-........"],
        "D1",
    );
    s.bass(
        fast,
        f,
        16,
        turn,
        &["................", "........8---7-5-"],
        "D1",
    );
    s.melody(
        siren,
        f + 8,
        0.0,
        "G5:1.5 Bb5:1.5 D6:1|C6:.5 Bb5:.5 G5:1 -:2|G5:1.5 Bb5:1.5 Eb6:1|D6:.5 C6:.5 A5:1 -:2|\
        G5:1.5 Bb5:1.5 D6:1|F6:.5 D6:.5 Bb5:1 -:2|D6:1.5 F6:1.5 Bb5:1|A5:.5 C6:.5 D6:1 F#5:2",
    );
    s.chords(
        stab,
        f,
        16,
        turn,
        &["...........x..x.", "...x..x........."],
        "G4",
        3,
    );
    s.hit(Crash, f + 8, 0.0, 0.9);
    s.roll(Snare, f + 7, 3.0, 1.0, 4.0, (0.5, 1.0));

    let o = s.section("End", 1, 3);
    s.land(o, 1.0);
    s.hit(Kick, o, 0.0, 1.0);
    s.bass(growl, o, 1, "Gm", &["0-----.........."], "F1");
    s.chords(stab, o, 1, "Gm", &["x..............."], "G4", 3);
    s
}

/// Chopped, emotional house: the chords stutter in sixteenths and the tune
/// is carried by a small glassy pluck.
fn paper_lanterns() -> Song {
    let mut s = Song::new(
        "paper-lanterns",
        "Paper Lanterns",
        "Stutter house",
        132.0,
        Kit {
            kick: HOUSE_KICK,
            snare: SnareSound::Tight(220.0, 0.2),
        },
    );
    s.swing = 0.1;
    s.drum_db.extend([(Hat, 2.5), (Open, 1.5), (Shaker, 2.0)]);
    let bass = s.track(
        "bass",
        Inst::Roll(0.35),
        Mix {
            db: -16.0,
            duck: 0.85,
            ..MIX
        },
    );
    let saw = s.track(
        "chopped chords",
        Inst::Saw(WALL),
        Mix {
            db: -17.5,
            duck: 0.75,
            hall: 0.1,
            width: 1.15,
            ..MIX
        },
    );
    let pluck = s.track(
        "pluck",
        Inst::Pluck,
        Mix {
            db: -17.5,
            duck: 0.15,
            hall: 0.2,
            echo: 0.3,
            ..MIX
        },
    );
    let lead = s.track(
        "lead",
        Inst::Lead(LeadTone::Neon),
        Mix {
            db: -19.0,
            duck: 0.25,
            hall: 0.2,
            echo: 0.2,
            ..MIX
        },
    );
    let keys = s.track(
        "piano",
        Inst::Piano,
        Mix {
            db: -19.0,
            duck: 0.4,
            hall: 0.18,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.35),
        Mix {
            db: -23.5,
            duck: 0.6,
            hall: 0.3,
            ..MIX
        },
    );

    let prog = "Bbmaj7 C Dm7 Am7 Bbmaj7 C F F/A";
    let last = "Bbmaj7 C Dm7 F/A Gm7 Am7 Bbmaj7 C";
    let chop = ["x-x.x-.x.x-x.x-.", "x-x.x-.x.xxxx.x-"];
    let tune = "F5:.5 A5:.5 C6:1 A5:.5 G5:.5 F5:1|G5:1.5 E5:.5 C5:1 E5:1|F5:.5 A5:.5 C6:1 D6:.5 C6:.5 A5:1|G5:1.5 A5:.5 E5:2|\
        F5:.5 A5:.5 C6:1 A5:.5 G5:.5 F5:1|G5:1.5 C6:.5 E6:1 D6:1|C6:.5 A5:.5 F5:1 A5:.5 G5:.5 F5:1|G5:.5 A5:.5 C6:1 A5:2";
    let high =
        "D6:1.5 C6:.5 A5:1 F5:1|E6:1.5 D6:.5 C6:1 G5:1|F6:1.5 E6:.5 D6:1 A5:1|C6:1 A5:1 F5:1 A5:1|\
        Bb5:1.5 A5:.5 G5:1 D6:1|C6:1.5 E6:.5 G6:1 E6:1|F6:1 D6:1 Bb5:1 D6:1|E6:1.5 D6:.5 C6:2";

    let i = s.section("Intro", 8, 2);
    s.menu_loop = Some((i, i + 8));
    s.arp(
        keys,
        i,
        8,
        prog,
        &["0---2---3---2---", "0---2---4---3---"],
        "F4",
    );
    s.melody(pluck, i, 0.0, tune);
    s.hold(pad, i, 8, prog, "F4", 4);

    let g = s.section("Groove", 8, 5);
    s.hit(Crash, g, 0.0, 0.8);
    s.drum(Kick, g, 8, &[FOUR]);
    s.drum(Hat, g, 8, &["..x...x...x...x.", "..x..gx...x..gx."]);
    s.drum(Clap, g + 4, 4, &[BACK]);
    s.bass(
        bass,
        g,
        8,
        prog,
        &["0-..0-..0-.0--..", "0-..0-..0-.0-0-."],
        "F1",
    );
    s.melody(pluck, g, 0.0, tune);
    s.chords(saw, g, 8, prog, &chop, "F4", 4);
    s.filter(
        saw,
        &[
            (g as f64, 500.0),
            (g as f64 + 7.9, 3500.0),
            (g as f64 + 8.0, 3500.0),
        ],
    );

    let b = s.section("Build", 4, 5);
    s.chords(
        saw,
        b,
        4,
        "Bbmaj7 C Dm7 C",
        &[
            "x-x.x-x.x-x.x-x.",
            "x-x.x-x.x-x.x-x.",
            "xxxxxxxxxxxxxxxx",
            "xxxxxxxxxxxxxxxx",
        ],
        "F4",
        4,
    );
    s.filter(saw, &[(b as f64 + 3.5, 14000.0), (b as f64 + 4.0, 20000.0)]);
    s.build(Clap, b, 4);
    s.riser(b, 4.0, 65.0);
    s.stop(b + 3, 3.0, 1.0);

    let full = |s: &mut Song, at: usize, n: usize| {
        s.drum(Kick, at, n, &[FOUR]);
        s.drum(Clap, at, n, &[BACK]);
        s.drum(Open, at, n, &[OFFS]);
        s.drum(Shaker, at, n, &["ogxgogxgogxgogxg"]);
        s.drum(Rim, at, n, &["...x......x..x.."]);
    };
    let d = s.section("Drop", 16, 8);
    s.sample = d;
    s.land(d, 0.9);
    full(&mut s, d, 16);
    s.chords(saw, d, 16, prog, &chop, "F4", 4);
    s.bass(
        bass,
        d,
        16,
        prog,
        &["0-..0-..0-.0--..", "0-..0-..0-.0-0-."],
        "F1",
    );
    s.melody(pluck, d, 0.0, tune);
    s.melody(pluck, d + 8, 0.0, tune);
    s.double(pluck, lead, d + 8, 8, 0.0, 0.8);
    s.hit(Crash, d + 8, 0.0, 0.8);
    s.roll(Clap, d + 7, 3.0, 1.0, 4.0, (0.4, 0.8));

    let q = s.section("Breakdown", 8, 2);
    s.hit(Impact, q, 0.0, 0.6);
    s.chords(keys, q, 8, last, &["x-------x-----x-"], "F4", 4);
    s.hold(pad, q, 8, last, "F4", 4);
    s.melody(lead, q, -12.0, high);

    let b = s.section("Build", 4, 6);
    s.chords(
        saw,
        b,
        4,
        "Gm7 Am7 Bbmaj7 C",
        &[
            "x-x.x-x.x-x.x-x.",
            "x-x.x-x.x-x.x-x.",
            "xxxxxxxxxxxxxxxx",
            "xxxxxxxxxxxxxxxx",
        ],
        "F4",
        4,
    );
    s.build(Clap, b, 4);
    s.drum(Kick, b, 2, &[FOUR]);
    s.riser(b, 4.0, 65.0);
    s.stop(b + 3, 2.0, 2.0);

    let f = s.section("Final drop", 16, 10);
    s.land(f, 1.0);
    full(&mut s, f, 16);
    s.drum(Ride, f + 8, 8, &[FOUR]);
    s.chords(saw, f, 16, last, &chop, "F4", 4);
    s.bass(
        bass,
        f,
        16,
        last,
        &["0-..0-.00-.0-0..", "0-..0-.00-.0-8-."],
        "F1",
    );
    s.melody(lead, f, 0.0, high);
    s.melody(lead, f + 8, 0.0, high);
    s.arp(pluck, f, 16, last, &["0246420224676420"], "F5");
    s.chords(keys, f + 8, 8, last, &["x--x--x---x--x--"], "F4", 4);
    s.hit(Crash, f + 8, 0.0, 0.8);
    s.roll(Clap, f + 7, 3.0, 1.0, 4.0, (0.4, 0.8));

    let o = s.section("End", 2, 2);
    s.hit(Crash, o, 0.0, 0.8);
    s.hit(Kick, o, 0.0, 1.0);
    s.hold(pad, o, 2, "F", "F4", 4);
    s.chords(
        keys,
        o,
        2,
        "F",
        &["x---------------", "----------------"],
        "F4",
        4,
    );
    s.melody(pluck, o, 0.0, "F5:.5 A5:.5 C6:1 F6:2|-:4");
    s
}

/// Two-step garage: skipping kicks, an organ bass that slides, warm chords.
fn second_glance() -> Song {
    let mut s = Song::new(
        "second-glance",
        "Second Glance",
        "Two-step garage",
        136.0,
        Kit {
            kick: HOUSE_KICK,
            snare: SnareSound::Tight(235.0, 0.18),
        },
    );
    s.swing = 0.22;
    s.drum_db.extend([(Hat, 2.5), (Open, 1.5), (Shaker, 2.0)]);
    let bass = s.track(
        "organ bass",
        Inst::Organ(0.6),
        Mix {
            db: -15.5,
            duck: 0.5,
            ..MIX
        },
    );
    let keys = s.track(
        "keys",
        Inst::Organ(0.3),
        Mix {
            db: -20.5,
            duck: 0.35,
            room: 0.15,
            hall: 0.1,
            echo: 0.2,
            cut: 250.0,
            ..MIX
        },
    );
    let saw = s.track(
        "chords",
        Inst::Saw(WALL),
        Mix {
            db: -20.0,
            duck: 0.6,
            hall: 0.12,
            ..MIX
        },
    );
    let lead = s.track(
        "lead",
        Inst::Pluck,
        Mix {
            db: -17.5,
            duck: 0.15,
            hall: 0.18,
            echo: 0.3,
            ..MIX
        },
    );
    let top = s.track(
        "second lead",
        Inst::Lead(LeadTone::Arcade),
        Mix {
            db: -19.0,
            duck: 0.2,
            hall: 0.15,
            echo: 0.2,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.4),
        Mix {
            db: -22.5,
            duck: 0.4,
            hall: 0.3,
            ..MIX
        },
    );

    let prog = "Abmaj7 Gm7 Cm9 Bb Abmaj7 Gm7 Fm7 G7";
    let rise = "Abmaj7 Bb Cm7 Eb Fm7 Gm7 Abmaj7 Bb";
    let tune = "-:.5 C5:.5 Eb5:.5 G5:1 F5:.5 Eb5:1|D5:.5 F5:.5 Bb5:1 G5:2|-:.5 G5:.5 Bb5:.5 C6:1 Bb5:.5 G5:1|F5:1.5 D5:.5 Bb4:2|\
        -:.5 C5:.5 Eb5:.5 G5:1 Ab5:.5 G5:1|F5:.5 D5:.5 Bb5:1 G5:2|Ab5:.5 G5:.5 F5:.5 C6:1 Ab5:.5 F5:1|G5:1 B5:1 D6:2";
    let answer = "Eb6:1.5 C6:.5 G5:2|F6:1.5 D6:.5 Bb5:2|G6:1 F6:.5 Eb6:1.5 C6:1|Bb5:1 Eb6:1 G5:2|\
        C6:1.5 Ab5:.5 F5:2|D6:1.5 Bb5:.5 G5:2|Eb6:1 D6:.5 C6:1.5 Ab5:1|D6:1 F6:1 Bb5:2";
    let step = |s: &mut Song, at: usize, n: usize, full: bool| {
        s.drum(Kick, at, n, &["x.........x.....", "x.....x...x....."]);
        s.drum(Snare, at, n, &["....x.......x...", "....x..g....x..g"]);
        s.drum(Hat, at, n, &["x.xgx.xgx.xgx.xg"]);
        if full {
            s.drum(Clap, at, n, &[BACK]);
            s.drum(Open, at, n, &["..x.......x...x."]);
            s.drum(Rim, at, n, &["...x..x..x.....x", "...x.....x.x...."]);
            s.drum(Shaker, at, n, &["ogxgogxgogxgogxg"]);
        }
    };
    let skip = ["0--.....0-0-..5-", "0--...0-..0-3-<-"];

    let i = s.section("Intro", 8, 2);
    s.chords(
        keys,
        i,
        8,
        prog,
        &["x..x..x.....x...", "x..x......x..x.."],
        "G4",
        4,
    );
    s.hold(pad, i, 8, prog, "G4", 4);
    s.drum(Hat, i + 4, 4, &["x.xgx.xgx.xgx.xg"]);
    s.drum(Rim, i + 4, 4, &["...x..x..x.....x", "...x.....x.x...."]);
    s.roll(Snare, i + 7, 3.0, 1.0, 4.0, (0.4, 0.8));

    let g = s.section("Groove", 8, 5);
    s.menu_loop = Some((g, g + 8));
    s.hit(Crash, g, 0.0, 0.8);
    step(&mut s, g, 8, false);
    s.bass(bass, g, 8, prog, &skip, "F1");
    s.chords(
        keys,
        g,
        8,
        prog,
        &["x..x..x.....x...", "x..x......x..x.."],
        "G4",
        4,
    );
    s.melody(lead, g, 0.0, tune);

    let d = s.section("Chorus", 16, 7);
    s.sample = d;
    s.land(d, 0.8);
    step(&mut s, d, 16, true);
    s.bass(bass, d, 16, prog, &skip, "F1");
    s.chords(
        saw,
        d,
        16,
        prog,
        &["x--x--x-----x---", "x--x------x--x--"],
        "G4",
        4,
    );
    s.melody(lead, d, 0.0, tune);
    s.melody(lead, d + 8, 0.0, tune);
    s.double(lead, top, d + 8, 8, 0.0, 0.85);
    s.hit(Crash, d + 8, 0.0, 0.8);
    s.roll(Snare, d + 7, 3.0, 1.0, 4.0, (0.4, 0.9));

    let q = s.section("Breakdown", 8, 3);
    s.hit(Impact, q, 0.0, 0.6);
    s.hold(pad, q, 8, rise, "G4", 4);
    s.chords(
        keys,
        q,
        8,
        rise,
        &["x..x..x.....x...", "x..x......x..x.."],
        "G4",
        4,
    );
    s.melody(top, q, -12.0, answer);
    s.drum(Rim, q + 4, 4, &["...x..x..x.....x", "...x.....x.x...."]);

    let b = s.section("Build", 4, 6);
    s.chords(
        saw,
        b,
        4,
        "Fm7 Gm7 Abmaj7 Bb",
        &["x-x-x-x-x-x-x-x-"],
        "G4",
        4,
    );
    s.filter(
        saw,
        &[
            (b as f64 - 0.01, 20000.0),
            (b as f64, 600.0),
            (b as f64 + 3.9, 14000.0),
            (b as f64 + 4.0, 20000.0),
        ],
    );
    s.drum(Kick, b, 3, &[FOUR]);
    s.build(Snare, b, 4);
    s.riser(b, 4.0, 60.0);
    s.stop(b + 3, 3.0, 1.0);

    // Straight fours under the garage swing: the floor opens up.
    let f = s.section("Final chorus", 20, 9);
    s.land(f, 1.0);
    step(&mut s, f, 20, true);
    s.drum(Kick, f, 20, &["....x...x...x..."]);
    s.drum(Ride, f + 8, 12, &[FOUR]);
    s.bass(
        bass,
        f,
        20,
        rise,
        &["0--.0-0-..0-5-8-", "0--.0-0-..0-3-<-"],
        "F1",
    );
    s.chords(
        saw,
        f,
        20,
        rise,
        &["x--x--x-----x---", "x--x------x--x--"],
        "G4",
        4,
    );
    for k in [0, 8] {
        s.melody(top, f + k, 0.0, answer);
        s.hit(Crash, f + k, 0.0, 0.9);
        s.roll(Snare, f + k + 7, 3.0, 1.0, 4.0, (0.4, 0.9));
    }
    s.melody(
        top,
        f + 16,
        0.0,
        "Eb6:1.5 C6:.5 G5:2|F6:1.5 D6:.5 Bb5:2|G6:1 F6:.5 Eb6:1.5 C6:1|Bb5:1 Eb6:1 G6:2",
    );
    s.arp(lead, f + 8, 12, rise, &["0.2.4.2.5.4.2.1."], "G5");
    s.hit(Crash, f + 16, 0.0, 0.8);

    let o = s.section("End", 2, 2);
    s.hit(Crash, o, 0.0, 0.8);
    s.hit(Kick, o, 0.0, 1.0);
    s.hold(pad, o, 2, "Abmaj7", "G4", 4);
    s.chords(keys, o, 1, "Abmaj7", &["x..x..x.....x..."], "G4", 4);
    s.bass(bass, o, 1, "Abmaj7", &["0-------........"], "F1");
    s
}

/// Hard, fast club: a distorted kick, a bouncing bass and an acid line that
/// opens a little more in every section until the last.
fn overpass() -> Song {
    let mut s = Song::new(
        "overpass",
        "Overpass",
        "Hard club",
        150.0,
        Kit {
            kick: HARD_KICK,
            snare: SnareSound::Tight(200.0, 0.2),
        },
    );
    s.drum_db.extend([(Hat, 2.5), (Open, 1.5), (Shaker, 2.0)]);
    let donk = s.track(
        "bounce bass",
        Inst::Donk,
        Mix {
            db: -16.5,
            duck: 0.6,
            ..MIX
        },
    );
    let acid = s.track(
        "acid",
        Inst::Acid(0.8),
        Mix {
            db: -18.5,
            duck: 0.45,
            room: 0.08,
            echo: 0.2,
            ..MIX
        },
    );
    let hoover = s.track(
        "hoover",
        Inst::Saw(HOOVER),
        Mix {
            db: -17.5,
            duck: 0.4,
            hall: 0.15,
            ..MIX
        },
    );
    let saw = s.track(
        "chords",
        Inst::Saw(WALL),
        Mix {
            db: -19.0,
            duck: 0.8,
            hall: 0.12,
            ..MIX
        },
    );
    let lead = s.track(
        "lead",
        Inst::Lead(LeadTone::Neon),
        Mix {
            db: -17.0,
            duck: 0.25,
            hall: 0.18,
            echo: 0.2,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.4),
        Mix {
            db: -22.5,
            duck: 0.6,
            hall: 0.3,
            ..MIX
        },
    );

    let low = "Fm Fm Fm Fm Fm Fm Db Eb";
    let big = "Db Eb Fm Ab Db Eb C C";
    let line = ["0.08.0.70.08.503", "0.08.0.70.8.7.5."];
    // Triplet-feel kicks in threes against the four.
    let threes = "x..x..x...x.x...";
    let shout = "F5:.75 F5:.75 Ab5:.5 F5:.5 Eb5:.5 C5:1|F5:.75 F5:.75 Ab5:.5 Bb5:.5 Ab5:.5 F5:1|\
        F5:.75 F5:.75 Ab5:.5 F5:.5 Eb5:.5 C5:1|C6:.75 Bb5:.75 Ab5:.5 F5:2";
    let song =
        "F5:1 Ab5:1 Db6:1.5 C6:.5|Bb5:1 G5:1 Eb5:2|Ab5:1 C6:1 F6:1.5 Eb6:.5|C6:1 Ab5:1 Eb6:2|\
        F6:1 Db6:1 Ab5:1.5 F5:.5|G5:1 Bb5:1 Eb6:2|E6:1 C6:1 G5:2|C6:1 E6:1 G6:2";
    let bang = |s: &mut Song, at: usize, n: usize| {
        s.drum(Kick, at, n, &[FOUR]);
        s.drum(Clap, at, n, &[BACK]);
        s.drum(Open, at, n, &[OFFS]);
        s.drum(Hat, at, n, &["g.xgg.xgg.xgg.xg"]);
    };

    let i = s.section("Intro", 8, 3);
    s.drum(Kick, i, 8, &[FOUR]);
    s.drum(Hat, i + 4, 4, &["g.xgg.xgg.xgg.xg"]);
    s.bass(acid, i, 8, "Fm", &line, "F2");
    s.filter(
        acid,
        &[(0.0, 300.0), (7.9, 2500.0), (16.0, 6000.0), (24.0, 20000.0)],
    );
    s.thin_drums(&[(0.0, 200.0), (3.9, 90.0), (4.0, 20.0)]);
    s.roll(Snare, i + 7, 2.0, 2.0, 4.0, (0.4, 0.9));

    let v = s.section("Bounce", 8, 6);
    s.land(v, 0.8);
    bang(&mut s, v, 8);
    s.bass(
        donk,
        v,
        8,
        low,
        &["..0...0...0...0.", "..0...0...0..80."],
        "F1",
    );
    s.bass(acid, v, 8, low, &line, "F2");
    s.melody(hoover, v + 4, 0.0, shout);

    let j = s.section("Broken beat", 8, 7);
    s.hit(Crash, j, 0.0, 0.9);
    s.drum(Kick, j, 8, &[threes]);
    s.drum(Clap, j, 8, &["....x.......x..."]);
    s.drum(Hat, j, 8, &["..x...x...x...x."]);
    s.bass(
        donk,
        j,
        8,
        low,
        &["0..0..0...0.0...", "0..0..0...0.0.8."],
        "F1",
    );
    s.melody(hoover, j, 0.0, shout);
    s.melody(hoover, j + 4, 0.0, shout);
    s.roll(Snare, j + 7, 2.0, 2.0, 4.0, (0.4, 1.0));

    let q = s.section("Breakdown", 8, 3);
    s.hit(Impact, q, 0.0, 0.8);
    s.hold(pad, q, 8, big, "F4", 4);
    s.melody(lead, q, 0.0, song);
    s.drum(Clap, q + 4, 4, &[BACK]);

    let b = s.section("Build", 4, 6);
    s.chords(
        saw,
        b,
        4,
        "Db Eb C C",
        &[
            "x-x-x-x-x-x-x-x-",
            "x-x-x-x-x-x-x-x-",
            "xxxxxxxxxxxxxxxx",
            "xxxxxxxxxxxxxxxx",
        ],
        "F4",
        4,
    );
    s.drum(Kick, b, 2, &[FOUR]);
    s.roll(Kick, b + 2, 0.0, 4.0, 2.0, (0.6, 0.8));
    s.build(Snare, b, 4);
    s.riser(b, 4.0, 65.0);
    s.stop(b + 3, 2.0, 2.0);

    let f = s.section("Drop", 16, 9);
    s.sample = f;
    s.land(f, 1.0);
    bang(&mut s, f, 16);
    s.melody(lead, f, 0.0, song);
    s.melody(lead, f + 8, 0.0, song);
    s.chords(saw, f, 16, big, &["..x-..x-..x-..x-"], "F4", 4);
    s.bass(
        donk,
        f,
        16,
        big,
        &["..0...0...0...0.", "..0...0...0..80."],
        "F1",
    );
    s.bass(acid, f + 8, 8, big, &line, "F2");
    s.hit(Crash, f + 8, 0.0, 0.9);
    s.roll(Snare, f + 7, 3.0, 1.0, 4.0, (0.5, 1.0));

    let z = s.section("Broken beat finish", 12, 10);
    s.land(z, 1.0);
    let end = "Db Eb Fm Ab Db Eb Fm Ab Db Eb C C";
    s.drum(Kick, z, 12, &[threes, "x..x..x...x.x.x."]);
    s.drum(Clap, z, 12, &[BACK]);
    s.drum(Open, z, 12, &[OFFS]);
    s.drum(Ride, z, 12, &[FOUR]);
    s.bass(
        donk,
        z,
        12,
        end,
        &["0..0..0...0.0...", "0..0..0...0.0.8."],
        "F1",
    );
    s.chords(saw, z, 12, end, &["x-.x-.x---x-x---"], "F4", 4);
    s.melody(hoover, z, 0.0, shout);
    s.melody(hoover, z + 4, 0.0, shout);
    s.melody(
        lead,
        z + 8,
        0.0,
        "F6:1 Db6:1 Ab5:1.5 F5:.5|G5:1 Bb5:1 Eb6:2|E6:1 C6:1 G5:2|C6:1 E6:1 G6:2",
    );
    s.bass(acid, z, 12, end, &line, "F2");
    s.roll(Snare, z + 11, 2.0, 2.0, 4.0, (0.5, 1.0));

    let o = s.section("End", 1, 4);
    s.land(o, 1.0);
    s.hit(Kick, o, 0.0, 1.0);
    s.chords(saw, o, 1, "Fm", &["x-----------...."], "F4", 4);
    s.bass(donk, o, 1, "Fm", &["0..............."], "F1");
    s
}

// ---- acoustic ------------------------------------------------------------------------------

/// Two acoustic guitars played as strings and as drums. The phrase counts
/// 7 + 7 + 7 + 11 eighths, which is four plain bars, so steps stay on the grid.
fn tall_grass() -> Song {
    let mut s = Song::new(
        "tall-grass",
        "Tall Grass",
        "Acoustic math rock",
        144.0,
        Kit {
            kick: ROCK_KICK,
            snare: SnareSound::Tight(190.0, 0.2),
        },
    );
    s.drum_db
        .extend([(Thump, 3.0), (Slap, 1.5), (Conga, 3.0), (CongaLow, 3.0)]);
    let left = s.track(
        "guitar left",
        Inst::Steel(Pick::Open, 1),
        Mix {
            db: -18.0,
            duck: 0.0,
            room: 0.14,
            hall: 0.05,
            pan: -0.45,
            ..MIX
        },
    );
    let right = s.track(
        "guitar right",
        Inst::Steel(Pick::Tapped, 2),
        Mix {
            db: -18.5,
            duck: 0.0,
            room: 0.14,
            hall: 0.05,
            pan: 0.45,
            ..MIX
        },
    );
    let harm = s.track(
        "harmonics",
        Inst::Steel(Pick::Harmonic, 3),
        Mix {
            db: -21.0,
            duck: 0.0,
            room: 0.1,
            hall: 0.25,
            ..MIX
        },
    );
    let tune = s.track(
        "melody",
        Inst::Steel(Pick::Open, 4),
        Mix {
            db: -16.5,
            duck: 0.0,
            room: 0.15,
            hall: 0.1,
            ..MIX
        },
    );
    let bass = s.track(
        "bass",
        Inst::WoodBass,
        Mix {
            db: -17.5,
            duck: 0.3,
            ..MIX
        },
    );
    let pad = s.track(
        "strings",
        Inst::Pad(PadTone::Strings, 0.3),
        Mix {
            db: -25.5,
            duck: 0.2,
            hall: 0.3,
            ..MIX
        },
    );

    let one = "Dadd9 Dadd9 Bm7 Gmaj7 Dadd9 Dadd9 Em7 A";
    let two = "Gmaj7 A Bm7 D/F# Gmaj7 A D D";
    // Accents fall on 1, 8, 15 and 22 of 32 eighths.
    let odd = "0-2-4-3-2-4-2-0-2-4-3-2-4-2-0-2-4-3-2-4-2-0-2-4-5-4-3-4-2-3-1-2-";
    let taps = "4.5.7.5.4.7.5.4.5.7.5.4.7.5.4.5.7.5.4.7.5.4.5.7.8.7.5.7.5.4.2.4.";
    let thumb = "0-----0---8---0-----0---8---0-----0---8---0-----0---8---0---5---";
    let hits = "x.....g.....g.x.....g.....g.x.....g.....g.x.....g.....x...g.x.g.";
    let slaps = "....x.....x.......x.....x.......x.....x.......x.....x.....x...x.";
    let air = "F#5:1.5 A5:.5 D5:1.5 E5:.5|F#5:1 E5:.5 D5:1 A4:1.5|D5:1.5 F#5:.5 A5:1.5 F#5:.5|G5:1 F#5:.5 D5:1 B4:1.5|\
        F#5:1.5 A5:.5 D6:1.5 A5:.5|F#5:1 E5:.5 D5:1 E5:1.5|G5:1.5 B5:.5 E5:1.5 G5:.5|A5:1 G5:.5 E5:1 C#5:1.5";
    let high = "B5:1 D6:.5 B5:.5 G5:1 F#5:1|E5:1 A5:.5 C#6:.5 E6:1 C#6:1|D6:1 B5:.5 A5:.5 F#5:1 D5:1|A5:1 F#5:.5 A5:.5 D6:2|\
        B5:1 D6:.5 E6:.5 F#6:1 D6:1|E6:1 C#6:.5 A5:.5 E5:1 A5:1|D6:1 A5:.5 F#5:.5 D5:1 F#5:1|A5:1 D6:1 F#6:2";

    let strum = |s: &mut Song, at: usize, n: usize, ch: &str| {
        s.arp(left, at, n, ch, &[odd], "D3");
        s.bass(bass, at, n, ch, &[thumb], "D2");
        s.drum(Thump, at, n, &[hits]);
        s.drum(Slap, at, n, &[slaps]);
    };

    let i = s.section("One guitar", 8, 2);
    s.arp(left, i, 8, one, &[odd], "D3");
    s.drum(Thump, i + 4, 4, &[hits]);

    let v = s.section("Both guitars", 16, 5);
    s.menu_loop = Some((v, v + 16));
    strum(&mut s, v, 16, one);
    s.arp(right, v, 16, one, &[taps], "D4");
    s.melody(tune, v + 8, -12.0, air);

    let c = s.section("Chorus", 16, 7);
    s.sample = c;
    s.arp(
        left,
        c,
        16,
        two,
        &["0-2-3-2-4-3-2-3-", "0-2-3-2-4-2-3-1-"],
        "D3",
    );
    s.arp(right, c + 8, 8, two, &["4.5.7.5.4.5.7.8."], "D4");
    s.bass(
        bass,
        c,
        16,
        two,
        &["0-----0-0---5---", "0-----0-0-5-8---"],
        "D2",
    );
    s.drum(Kick, c, 16, &[FOUR]);
    s.drum(Thump, c, 16, &["..g...x...g...x.", "..g...x...g.x.x."]);
    s.drum(Slap, c, 16, &[BACK]);
    s.drum(Clap, c + 8, 8, &[BACK]);
    s.drum(Shaker, c, 16, &["ogxgogxgogxgogxg"]);
    s.melody(tune, c, -12.0, high);
    s.melody(tune, c + 8, -12.0, high);
    s.hold(pad, c + 8, 8, two, "D4", 3);

    let q = s.section("Harmonics", 8, 2);
    s.arp(
        harm,
        q,
        8,
        "Bm7 Bm7 Gmaj7 Gmaj7 Em7 Em7 A A",
        &["0--2--4--2--3---", "0--2--4--5--4---"],
        "D4",
    );
    s.drum(Thump, q, 8, &["x...........g...", "x.....g.....g..."]);
    s.hold(pad, q, 8, "Bm7 Bm7 Gmaj7 Gmaj7 Em7 Em7 A A", "D4", 3);
    s.roll(Thump, q + 7, 2.0, 2.0, 4.0, (0.4, 1.0));

    // Percussion solo: hands on wood, then everything lands together.
    let p = s.section("Hands", 8, 6);
    s.drum(Thump, p, 8, &["x..x..x...x.x...", "x..x..x...x.x.xx"]);
    s.drum(Slap, p, 8, &["....x..x....x..x", "....x..x....x.x."]);
    s.drum(Conga, p + 4, 4, &["..x..x..x..x..x."]);
    s.drum(CongaLow, p + 4, 4, &["x.....x...x....."]);
    s.arp(
        left,
        p,
        8,
        "Bm7 Bm7 Gmaj7 A",
        &["0..0..2...3.4...", "0..0..2...3.5.4."],
        "D3",
    );
    s.bass(
        bass,
        p + 4,
        4,
        "Bm7 Bm7 Gmaj7 A",
        &["0..0..0...0.5..."],
        "D2",
    );
    s.roll(Snare, p + 7, 2.0, 2.0, 4.0, (0.3, 0.9));

    let f = s.section("Final chorus", 24, 9);
    let up = "Gmaj7 A Bm7 D/F# Gmaj7 A Bm7 Bm7 Gmaj7 A Bm7 D/F# Em7 Gmaj7 A A Gmaj7 A Bm7 D/F# Gmaj7 A D D";
    s.hit(Crash, f, 0.0, 0.8);
    s.drum(Kick, f, 24, &[FOUR]);
    s.drum(Thump, f, 24, &["..g...x...g...x.", "..g...x...g.x.x."]);
    s.drum(Slap, f, 24, &[BACK]);
    s.drum(Clap, f, 24, &[BACK]);
    s.drum(Shaker, f, 24, &["ogxgogxgogxgogxg"]);
    s.drum(Open, f + 8, 16, &[OFFS]);
    s.arp(
        left,
        f,
        24,
        up,
        &["0123432101234321", "0123432102345432"],
        "D3",
    );
    s.arp(right, f, 24, up, &["4.5.7.5.4.5.7.8."], "D4");
    s.bass(
        bass,
        f,
        24,
        up,
        &["0-0---0-0---5-0-", "0-0---0-0-5-8-<-"],
        "D2",
    );
    s.hold(pad, f, 24, up, "D4", 4);
    s.melody(
        tune,
        f,
        -12.0,
        high.rsplit_once("|D6:1 A5")
            .map(|h| h.0.to_owned() + "|D6:1 B5:.5 A5:.5 F#5:1 D5:1|F#5:1 A5:1 D6:2")
            .as_deref()
            .expect("eight bars"),
    );
    s.melody(tune, f + 8, -12.0, "B5:1 D6:.5 B5:.5 G5:1 F#5:1|E5:1 A5:.5 C#6:.5 E6:1 C#6:1|D6:1 B5:.5 A5:.5 F#5:1 D5:1|A5:1 F#5:.5 A5:.5 D6:2|\
        E6:1 D6:.5 B5:.5 G5:1 B5:1|D6:1 B5:.5 G5:.5 F#5:1 G5:1|A5:1 C#6:1 E6:1 C#6:1|A5:1 C#6:.5 E6:.5 A6:2");
    s.melody(tune, f + 16, -12.0, high);
    // The second guitar takes the tune an octave up for the last time round.
    s.double(tune, harm, f + 16, 8, 0.0, 0.8);
    s.hit(Crash, f + 8, 0.0, 0.7);
    s.hit(Crash, f + 16, 0.0, 0.8);
    for k in [7, 15, 23] {
        s.roll(Snare, f + k, 3.0, 1.0, 4.0, (0.3, 0.8));
    }

    let o = s.section("End", 4, 2);
    s.arp(left, o, 3, "Dadd9", &[odd], "D3");
    s.hit(Thump, o, 0.0, 1.0);
    s.hit(Thump, o + 3, 0.0, 1.0);
    s.chords(left, o + 3, 1, "Dadd9", &["x---------------"], "D3", 6);
    s.bass(bass, o + 3, 1, "D", &["0---------------"], "D2");
    s.arp(harm, o + 3, 1, "D", &["0-2-3-4---------"], "D5");
    s
}
