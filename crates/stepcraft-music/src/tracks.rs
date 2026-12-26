//! The tracks: original music, written as note data.
//!
//! Patterns are sixteen steps a bar, one string for even and one for odd bars.
//!
//! * drums: `x` hit, `g` ghost, `q` quiet (kick), `c` clap, `o` open hat, `k` kick, `s` soft
//!   snare, `1` to `3` toms
//! * bass: `0` root, `8` octave, `5` fifth, `7` seventh, `3` third, `<` a
//!   semitone under the next chord's root, `-` hold
//! * arp: digits climb the chord's tones
//! * guitar: `x` palm mute, `X` let ring, `N` next chord early, `-` hold
//! * leads: `note:beats`, bars split by `|`

use crate::instruments::{BassTone, LeadTone, PadTone};
use crate::score::SectionKind;

/// The notes and patterns of one kind of section.
#[derive(Debug)]
pub struct Part {
    /// Eight chords, one a bar, for each variation.
    pub(crate) chords: [&'static str; 2],
    pub(crate) kick: [&'static str; 2],
    pub(crate) snare: [&'static str; 2],
    pub(crate) hats: [&'static str; 2],
    pub(crate) perc: [&'static str; 2],
    pub(crate) bass: [&'static str; 2],
    pub(crate) heavy: [&'static str; 2],
    pub(crate) arp: [&'static str; 2],
    /// Play the arp on bells.
    pub(crate) bells: bool,
    pub(crate) guitar: [&'static str; 2],
    /// Eight bars, for each variation. The second is harmonised.
    pub(crate) lead: [&'static str; 2],
    pub(crate) pad: PadTone,
    /// Pad brightness, 0..1.
    pub(crate) open: f32,
}

/// A piece of music that can be played at any intensity and tempo.
#[derive(Debug)]
pub struct Track {
    /// Stable id.
    pub id: &'static str,
    pub name: &'static str,
    /// Tempos it is written for (it plays at any).
    pub bpm: (f64, f64),
    pub(crate) bass: BassTone,
    pub(crate) heavy: BassTone,
    pub(crate) drive: f32,
    pub(crate) lead: LeadTone,
    pub(crate) intro: Part,
    pub(crate) verse: Part,
    pub(crate) build: Part,
    pub(crate) drop: Part,
    pub(crate) breakdown: Part,
    pub(crate) outro: Part,
}

impl Track {
    pub(crate) fn part(&self, kind: SectionKind) -> &Part {
        match kind {
            SectionKind::Intro => &self.intro,
            SectionKind::Verse => &self.verse,
            SectionKind::Build => &self.build,
            SectionKind::Drop => &self.drop,
            SectionKind::Breakdown => &self.breakdown,
            SectionKind::Outro => &self.outro,
        }
    }

    /// Pitch class of the key: every intro opens on the home chord.
    pub(crate) fn tonic(&self) -> u8 {
        let first = self.intro.chords[0].split_whitespace().next();
        crate::score::pitch_class(first.expect("a chord")).0
    }

    /// Every track.
    pub fn all() -> &'static [&'static Track] {
        static ALL: [&Track; 4] = [&POWER_ON, &RED_LINE, &AFTERGLOW, &OVERCLOCK];
        &ALL
    }

    pub fn by_id(id: &str) -> Option<&'static Track> {
        Self::all().iter().copied().find(|t| t.id == id)
    }
}

const NONE: &str = "................";
const FOUR: &str = "x...x...x...x...";
const BACK: &str = "....x.......x...";
const OFFS: &str = "..x...x...x...x.";
const EIGHTS: &str = "x.x.x.x.x.x.x.x.";
const SIXTEENTHS: &str = "xgxgxgxgxgxgxgxg";
const RESTS: &str = "-:4|-:4|-:4|-:4|-:4|-:4|-:4|-:4";

/// Welcoming, sparse, confident. A minor, dark disco.
pub static POWER_ON: Track = Track {
    id: "power-on",
    name: "Power On",
    bpm: (84.0, 126.0),
    bass: BassTone::Disco,
    heavy: BassTone::Grind,
    drive: 0.45,
    lead: LeadTone::Neon,
    intro: Part {
        chords: ["Am Am F F Am Am F G", "Am Am F F Am Am F G"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: [OFFS; 2],
        perc: [NONE; 2],
        bass: ["0-------0-------", "0-------0---5---"],
        heavy: ["0-------........", "0-------....0-0-"],
        arp: ["0.2.4.2.5.4.2.1.", "0.2.4.2.6.5.4.2."],
        bells: true,
        guitar: [NONE; 2],
        lead: [RESTS; 2],
        pad: PadTone::Strings,
        open: 0.15,
    },
    verse: Part {
        chords: ["Am Am F G Am Am Dm E", "Am C F G Am C Dm E"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: ["..o...o...o...o.", "..o...o...o.x.o."],
        perc: [SIXTEENTHS, "xgxgxgxgxgxgk.kg"],
        bass: ["0.8.0.8.0.8.0.8.", "0.8.0.8.0.8.5.<."],
        heavy: ["0..00..00..00.8.", "0..00..00..05.<."],
        arp: ["0123432101234321", "0123432102345432"],
        bells: false,
        guitar: ["X-------........", "X-------....x.x."],
        lead: [
            "-:2 E5:.5 A5:.5 G5:1|E5:2 -:2|-:2 C5:.5 F5:.5 E5:1|D5:2 -:2|-:2 E5:.5 A5:.5 B5:1|C6:2 -:2|A5:1 F5:1 D5:2|E5:2 G#5:2",
            "A4:1.5 C5:.5 E5:2|G5:1.5 E5:.5 C5:2|A4:1.5 C5:.5 F5:2|D5:1.5 B4:.5 G4:2|A4:1.5 C5:.5 E5:2|G5:1.5 E5:.5 C6:2|A5:1.5 F5:.5 D5:2|B4:1.5 D5:.5 E5:2",
        ],
        pad: PadTone::Strings,
        open: 0.3,
    },
    build: Part {
        chords: ["F F G G Am Am E E", "Dm Dm F F G G E E"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: [EIGHTS; 2],
        perc: [SIXTEENTHS; 2],
        bass: ["0.0.0.0.0.0.0.0."; 2],
        heavy: ["0000000000000000"; 2],
        arp: ["0246024602460246", "1357135713571357"],
        bells: false,
        guitar: ["x.x.x.x.x.x.x.x.", "xxxxxxxxxxxxxxxx"],
        lead: [RESTS; 2],
        pad: PadTone::Strings,
        open: 0.7,
    },
    drop: Part {
        chords: ["Am F C G Am F Dm E", "Am F C G Am F Dm E"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: ["x.o.x.o.x.o.x.o."; 2],
        perc: [SIXTEENTHS, "xgxgxgxkxgxgxgkg"],
        bass: ["0.8.0.8.0.8.0.8.", "0.8.0.8.0.8.5.<."],
        heavy: ["0.000.000.000.88", "0.000.000.005.<."],
        arp: ["0246420602464206", "0246420613575317"],
        bells: false,
        guitar: ["X-----X-----X---", "X-----X-----N---"],
        lead: [
            "E5:1 A5:1 G5:.5 E5:1.5|C5:1 F5:1 E5:.5 C5:1.5|E5:1 G5:1 E5:.5 D5:.5 C5:1|D5:1.5 B4:.5 D5:2|E5:1 A5:1 B5:.5 C6:1.5|A5:1 C6:1 B5:.5 A5:1.5|F5:1 A5:1 D6:1 C6:.5 A5:.5|B5:1.5 G#5:.5 E5:2",
            "A4:.75 C5:.75 E5:.5 A5:1 G5:1|F5:1.5 E5:.5 F5:1 A5:1|G5:.75 E5:.75 C5:.5 E5:1 G5:1|D5:1 B4:1 G5:2|A5:.75 E5:.75 C5:.5 A5:1 B5:1|C6:1.5 B5:.5 A5:1 F5:1|D5:.75 F5:.75 A5:.5 D6:1 C6:1|B5:1 C6:.5 B5:.5 G#5:2",
        ],
        pad: PadTone::Strings,
        open: 0.8,
    },
    breakdown: Part {
        chords: ["Am Am F F Dm Dm E E", "F F Am Am Dm Dm E E"],
        kick: ["x...q...x...q..."; 2],
        snare: [NONE, "............c..."],
        hats: ["x...x...x...x..."; 2],
        perc: [NONE; 2],
        bass: ["0---------------"; 2],
        heavy: [NONE, "............0-<-"],
        arp: ["0..3..5.4..3..1.", "0..3..5.6..5..3."],
        bells: true,
        guitar: [NONE; 2],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.4,
    },
    outro: Part {
        chords: ["Am F C G Am F G Am", "Am F C G Am F G Am"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: [OFFS; 2],
        perc: [NONE; 2],
        bass: ["0.8.0.8.0.8.0.8."; 2],
        heavy: ["0-------0-------"; 2],
        arp: ["0123432101234321"; 2],
        bells: false,
        guitar: ["X---------------"; 2],
        lead: [RESTS; 2],
        pad: PadTone::Strings,
        open: 0.5,
    },
};

/// The one with its foot down. E minor, galloping and distorted.
pub static RED_LINE: Track = Track {
    id: "red-line",
    name: "Red Line",
    bpm: (108.0, 156.0),
    bass: BassTone::Grind,
    heavy: BassTone::Grind,
    drive: 1.0,
    lead: LeadTone::Razor,
    intro: Part {
        chords: ["Em Em Em Em C C B B", "Em Em Em Em C C B B"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: ["....x.......x...", "....x.......x.x."],
        perc: [NONE; 2],
        bass: ["0...0...0...0...", "0...0...0...0.0."],
        heavy: ["0.000.000.000.00"; 2],
        arp: ["0..2..4.3..2..1.", "0..2..5.4..3..2."],
        bells: true,
        guitar: ["X---------------", NONE],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.2,
    },
    verse: Part {
        chords: ["Em Em C D Em Em G B", "Em Em C D Em G Am B"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: [OFFS, "..x...x...x...o."],
        perc: [SIXTEENTHS, "xgxgxgxgxgxg1.2."],
        bass: ["0.000.000.000.00", "0.000.000.005.<."],
        heavy: ["0.008.000.008.00", "0.008.000.005.<."],
        arp: ["0204020402040204", "0305030503050305"],
        bells: false,
        guitar: ["X.xxx.xxX.xxx.xx", "X.xxx.xxX---N---"],
        lead: [
            "E5:3 -:1|-:2 B4:.5 E5:.5 F#5:1|G5:3 -:1|F#5:2 D5:2|E5:3 -:1|-:2 E5:.5 G5:.5 A5:1|B5:3 -:1|A5:1 F#5:1 D#5:2",
            "E5:.5 -:.5 E5:.5 G5:.5 F#5:1 E5:1|B4:3 -:1|C5:.5 -:.5 C5:.5 E5:.5 G5:1 E5:1|F#5:3 -:1|E5:.5 -:.5 E5:.5 G5:.5 B5:1 A5:1|G5:3 -:1|A5:1 G5:1 E5:1 C5:1|B4:1 D#5:1 F#5:2",
        ],
        pad: PadTone::Strings,
        open: 0.2,
    },
    build: Part {
        chords: ["C C D D Em Em B B", "Am Am C C D D B B"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: [EIGHTS; 2],
        perc: [SIXTEENTHS; 2],
        bass: ["0.0.0.0.0.0.0.0."; 2],
        heavy: ["0000000000000000"; 2],
        arp: ["0123012301230123", "2345234523452345"],
        bells: false,
        guitar: ["X-------X-------", "xxxxxxxxxxxxxxxx"],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.7,
    },
    drop: Part {
        chords: ["Em C Am B Em C Am B", "Em D C B Em D C B"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: ["x.o.x.o.x.o.x.o."; 2],
        perc: ["xgxkxgxkxgxkxgxk", "xgxkxgxkxgxkx1x2"],
        bass: ["0.000.000.000.00", "0.000.000.005.<."],
        heavy: ["0.880.880.880.88", "0.880.880.885.<."],
        arp: ["0246024602460246", "0357035703570357"],
        bells: false,
        guitar: ["X--X--X-X--X--x.", "X--X--X-X---N---"],
        lead: [
            "B4:.75 E5:.75 G5:.5 F#5:1 E5:.5 D5:.5|E5:1.5 C5:.5 G5:1 F#5:.5 E5:.5|A5:.75 G5:.75 E5:.5 C5:1 D5:.5 E5:.5|D#5:1.5 F#5:.5 B5:1.5 A5:.5|G5:.75 F#5:.75 E5:.5 B4:1 E5:.5 F#5:.5|G5:1.5 E5:.5 C6:1 B5:.5 G5:.5|A5:.75 B5:.75 C6:.5 B5:.5 A5:.5 G5:.5 F#5:.5|F#5:1 D#5:1 B5:2",
            "E5:.5 E5:.25 E5:.25 G5:.5 F#5:.5 E5:.5 D5:.5 E5:1|D5:.5 D5:.25 D5:.25 F#5:.5 E5:.5 D5:.5 A4:.5 D5:1|C5:.5 C5:.25 C5:.25 E5:.5 G5:.5 C6:1 B5:.5 G5:.5|F#5:1.5 D#5:.5 B4:2|G5:.5 G5:.25 G5:.25 B5:.5 A5:.5 G5:.5 F#5:.5 E5:1|F#5:.5 F#5:.25 F#5:.25 A5:.5 G5:.5 F#5:.5 E5:.5 D5:1|E5:.5 G5:.5 C6:.5 E6:.5 D6:.5 C6:.5 B5:.5 G5:.5|B5:2 D#6:1 B5:1",
        ],
        pad: PadTone::Strings,
        open: 0.6,
    },
    breakdown: Part {
        chords: ["Em Em C C Am Am B B", "C C Em Em Am Am B B"],
        kick: ["x...q...x...q..."; 2],
        snare: ["........x......."; 2],
        hats: ["x...x...x...x..."; 2],
        perc: [NONE, "............1.23"],
        bass: ["0---------------"; 2],
        heavy: ["0-------........", "0-------....0.<."],
        arp: ["0.3.5.3.6.5.3.2.", "0.3.5.3.7.6.5.3."],
        bells: true,
        guitar: ["X---------------"; 2],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.5,
    },
    outro: Part {
        chords: ["Em C Am B Em C B Em", "Em C Am B Em C B Em"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: [OFFS; 2],
        perc: [NONE; 2],
        bass: ["0.000.000.000.00"; 2],
        heavy: ["0-------0-------"; 2],
        arp: ["0204020402040204"; 2],
        bells: false,
        guitar: ["X---------------"; 2],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.5,
    },
};

/// Melodic and wide open: night driving. F sharp minor.
pub static AFTERGLOW: Track = Track {
    id: "afterglow",
    name: "Afterglow",
    bpm: (76.0, 132.0),
    bass: BassTone::Disco,
    heavy: BassTone::Reese,
    drive: 0.35,
    lead: LeadTone::Arcade,
    intro: Part {
        chords: ["F#m F#m D D A A E E", "F#m F#m D D A A E E"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: [OFFS; 2],
        perc: [NONE; 2],
        bass: ["0---------------", "0-----------8---"],
        heavy: ["0---------------"; 2],
        arp: ["0.2.3.4.5.4.3.2.", "0.2.3.4.6.4.3.2."],
        bells: true,
        guitar: [NONE; 2],
        lead: [RESTS; 2],
        pad: PadTone::Strings,
        open: 0.3,
    },
    verse: Part {
        chords: ["F#m D A E F#m D Bm C#", "D E F#m A D E C# C#"],
        kick: [FOUR, "x...x...x..xx..."],
        snare: [BACK; 2],
        hats: [EIGHTS, "x.x.x.x.x.x.x.o."],
        perc: [SIXTEENTHS; 2],
        bass: ["0..0..0.0..0..8.", "0..0..0.0..0..<."],
        heavy: ["0-----0---0-----", "0-----0---5---<-"],
        arp: ["0213243502132435", "0213243505342312"],
        bells: false,
        guitar: ["X---------------"; 2],
        lead: [
            "C#5:3 -:1|A4:1 D5:1 F#5:2|E5:3 -:1|B4:1 E5:1 G#5:2|A5:3 -:1|F#5:1 A5:1 D5:2|B4:1 D5:1 F#5:2|F5:2 G#5:2",
            "F#5:1.5 A5:.5 F#5:2|G#5:1.5 E5:.5 B4:2|A4:1.5 C#5:.5 F#5:2|E5:1.5 C#5:.5 A4:2|D5:1.5 F#5:.5 A5:2|B5:1.5 G#5:.5 E5:2|F5:2 G#5:2|C#6:3 -:1",
        ],
        pad: PadTone::Strings,
        open: 0.5,
    },
    build: Part {
        chords: ["D D E E F#m F#m C# C#", "Bm Bm D D E E C# C#"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: [EIGHTS; 2],
        perc: [SIXTEENTHS; 2],
        bass: ["0.0.0.0.0.0.0.0."; 2],
        heavy: ["0---------------"; 2],
        arp: ["0123123423453456", "1234234534564567"],
        bells: false,
        guitar: ["X---------------", "X-------X-------"],
        lead: [RESTS; 2],
        pad: PadTone::Strings,
        open: 0.9,
    },
    drop: Part {
        chords: ["F#m D A E F#m D Bm C#", "D E F#m A D E C# C#"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: ["x.o.x.o.x.o.x.o."; 2],
        perc: [SIXTEENTHS, "xgxgxgxgxgxgxg12"],
        bass: ["0.8.0.8.0.8.0.8.", "0.8.0.8.0.8.5.<."],
        heavy: ["0-----0-----0---", "0-----0-----<---"],
        arp: ["0246135724683579", "0246135797536420"],
        bells: false,
        guitar: ["X-----X---------", "X-----X-----N---"],
        lead: [
            "C#5:1 F#5:.5 A5:1.5 G#5:.5 F#5:.5|F#5:1.5 E5:.5 D5:1 F#5:1|E5:1 A5:.5 C#6:1.5 B5:.5 A5:.5|B5:1.5 G#5:.5 E5:2|C#5:1 F#5:.5 A5:1.5 B5:.5 C#6:.5|D6:1.5 C#6:.5 A5:1 F#5:1|B5:1 D6:1 C#6:.5 B5:.5 A5:1|G#5:1.5 B5:.5 C#6:2",
            "A5:1.5 F#5:.5 D5:1 F#5:1|G#5:1.5 E5:.5 B5:2|A5:.75 G#5:.75 F#5:.5 C#5:1 F#5:1|E5:1 C#5:1 E5:1 A5:1|F#5:.75 A5:.75 D6:.5 C#6:1 A5:1|B5:1.5 G#5:.5 E6:2|F5:1 G#5:1 C#6:1 B5:1|C#6:2 G#5:1 F5:1",
        ],
        pad: PadTone::Strings,
        open: 1.0,
    },
    breakdown: Part {
        chords: ["D D A A Bm Bm C# C#", "F#m F#m D D Bm Bm C# C#"],
        kick: ["x...q...x...q..."; 2],
        snare: [NONE, "............c..."],
        hats: ["x...x...x...x..."; 2],
        perc: [NONE; 2],
        bass: ["0---------------"; 2],
        heavy: ["0---------------"; 2],
        arp: ["0.2.4.5.4.2.5.4.", "0.2.4.5.6.5.4.2."],
        bells: true,
        guitar: [NONE; 2],
        lead: [RESTS; 2],
        pad: PadTone::Strings,
        open: 0.5,
    },
    outro: Part {
        chords: ["D E F#m A D E A F#m", "D E F#m A D E A F#m"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: [OFFS; 2],
        perc: [NONE; 2],
        bass: ["0.8.0.8.0.8.0.8."; 2],
        heavy: ["0---------------"; 2],
        arp: ["0213243502132435"; 2],
        bells: false,
        guitar: ["X---------------"; 2],
        lead: [RESTS; 2],
        pad: PadTone::Strings,
        open: 0.6,
    },
};

/// Fast and mean: breakbeats, a reese and metal guitars. D minor.
pub static OVERCLOCK: Track = Track {
    id: "overclock",
    name: "Overclock",
    bpm: (140.0, 190.0),
    bass: BassTone::Reese,
    heavy: BassTone::Grind,
    drive: 1.0,
    lead: LeadTone::Razor,
    intro: Part {
        chords: ["Dm Dm Dm Dm Bb Bb A A", "Dm Dm Dm Dm Bb Bb A A"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: [EIGHTS; 2],
        perc: ["............k.k.", NONE],
        bass: ["0---------------"; 2],
        heavy: ["0---....0---....", "0---....0---0.0."],
        arp: ["0.3.2.4.0.3.2.4.", "0.3.2.5.0.3.2.5."],
        bells: true,
        guitar: ["X---------------", NONE],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.2,
    },
    verse: Part {
        chords: ["Dm Dm Bb C Dm Dm Gm A", "Dm F Bb C Dm F Gm A"],
        // Breakbeat over a pulse that never leaves the quarter notes.
        kick: ["x...g...g.x.g...", "x...g.x.g.x.g..."],
        snare: ["....x..g.g..x...", "....x..g.g..x.g."],
        hats: [EIGHTS, "x.x.x.x.x.x.x.o."],
        perc: [SIXTEENTHS, "xgxgxgxgxgxg1.23"],
        bass: ["0-----0---0-----", "0-----0---5---<-"],
        heavy: ["0--0--0-0--0--8-", "0--0--0-0--05-<-"],
        arp: ["0403050304030503"; 2],
        bells: false,
        guitar: ["X--x--x-X--x--x.", "X--x--x-X---N---"],
        lead: [
            "D5:2 A5:2|G5:1 F5:1 E5:1 D5:1|F5:2 Bb5:2|A5:1 G5:1 E5:2|D5:2 A5:2|C6:1 A5:1 F5:1 A5:1|G5:2 Bb5:2|A5:2 C#6:2",
            "A5:3 F5:1|C6:3 A5:1|Bb5:3 F5:1|G5:3 E5:1|A5:3 D6:1|C6:3 A5:1|Bb5:2 D6:2|C#6:4",
        ],
        pad: PadTone::Choir,
        open: 0.3,
    },
    build: Part {
        chords: ["Bb Bb C C Dm Dm A A", "Gm Gm Bb Bb C C A A"],
        kick: [FOUR; 2],
        snare: [NONE; 2],
        hats: [EIGHTS; 2],
        perc: [SIXTEENTHS; 2],
        bass: ["0---0---0---0---"; 2],
        heavy: ["0.0.0.0.0.0.0.0.", "0000000000000000"],
        arp: ["0123012301230123", "2345234523452345"],
        bells: false,
        guitar: ["X-------X-------", "x.x.x.x.x.x.x.x."],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.7,
    },
    drop: Part {
        chords: ["Dm Dm Bb C Dm Dm Gm A", "Dm Bb F C Dm Bb Gm A"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: ["x.o.x.o.x.o.x.o."; 2],
        perc: ["xgkgxgkgxgkgxgkg", "xgkgxgkgxgkgxkxk"],
        bass: ["0---0---0---0---", "0---0---0---<---"],
        heavy: ["0.080.080.080.08", "0.080.080.085.<."],
        arp: ["0246024602460246", "0357035703570357"],
        bells: false,
        guitar: ["X.xxX.xxX.xxX.xx", "X--X--X-X---N---"],
        lead: [
            "D5:.5 F5:.5 A5:.75 G5:.25 F5:.5 E5:.5 F5:1|D5:.5 F5:.5 A5:.75 C6:.25 A5:.5 G5:.5 A5:1|Bb5:.75 A5:.25 F5:.5 D5:.5 Bb4:.5 D5:.5 F5:1|G5:.75 F5:.25 E5:.5 C5:.5 E5:.5 G5:.5 C6:1|D6:1 A5:.5 F5:.5 D5:.5 F5:.5 A5:1|D6:.75 E6:.25 F6:.5 E6:.5 D6:.5 C6:.5 A5:1|Bb5:.5 A5:.5 G5:.5 Bb5:.5 D6:1 Bb5:.5 G5:.5|A5:1 C#6:1 E6:1.5 C#6:.5",
            "A5:1.5 F5:.5 D5:1 E5:.5 F5:.5|D5:1.5 Bb4:.5 F5:2|C6:1.5 A5:.5 F5:1 G5:.5 A5:.5|G5:1.5 E5:.5 C5:1 E5:1|A5:1.5 F5:.5 D6:1 C6:.5 A5:.5|Bb5:1.5 F5:.5 D6:2|G5:1 Bb5:1 D6:1 G6:1|E6:1.5 C#6:.5 A5:2",
        ],
        pad: PadTone::Strings,
        open: 0.6,
    },
    breakdown: Part {
        chords: ["Dm Dm Bb Bb Gm Gm A A", "Bb Bb Dm Dm Gm Gm A A"],
        kick: ["x...q...x...q..."; 2],
        snare: ["........x......."; 2],
        hats: ["x...x...x...x..."; 2],
        perc: [NONE, "............1.23"],
        bass: ["0---------------"; 2],
        heavy: ["0-------........", "0-------....0.<."],
        arp: ["0.2.3.5.4.3.2.1.", "0.2.3.5.6.5.3.2."],
        bells: true,
        guitar: ["X---------------"; 2],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.5,
    },
    outro: Part {
        chords: ["Dm Bb F C Dm Bb A Dm", "Dm Bb F C Dm Bb A Dm"],
        kick: [FOUR; 2],
        snare: [BACK; 2],
        hats: [EIGHTS; 2],
        perc: [NONE; 2],
        bass: ["0---0---0---0---"; 2],
        heavy: ["0-------0-------"; 2],
        arp: ["0403050304030503"; 2],
        bells: false,
        guitar: ["X---------------"; 2],
        lead: [RESTS; 2],
        pad: PadTone::Choir,
        open: 0.5,
    },
};
