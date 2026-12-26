//! Song and chart models and the `.sm` / `.ssc` loaders.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::hash::ChartHashes;
use crate::msd::{parse_msd, MsdValue};
use crate::notes::{parse_note_data, Note};
use crate::timing::{BeatValue, TimingData, TimingSegments};
use crate::ChartError;

/// Which simfile dialect to parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimfileFormat {
    Sm,
    Ssc,
}

impl SimfileFormat {
    /// From a file extension (case-insensitive, without the dot).
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "sm" => Some(SimfileFormat::Sm),
            "ssc" => Some(SimfileFormat::Ssc),
            _ => None,
        }
    }
}

/// The chart's game style (`#STEPSTYPE`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepsType {
    /// `dance-single`: 4 panels.
    DanceSingle,
    /// `dance-double`: 8 panels (two pads).
    DanceDouble,
    /// Anything else, kept by name (e.g. `pump-single`).
    Other(String),
}

impl StepsType {
    /// Parses a `#STEPSTYPE` / `.sm` style name.
    pub fn parse(s: &str) -> Self {
        let s = s.trim().to_ascii_lowercase();
        match s.as_str() {
            "dance-single" => StepsType::DanceSingle,
            "dance-double" => StepsType::DanceDouble,
            _ => StepsType::Other(s),
        }
    }

    /// The name as written in simfiles.
    pub fn as_str(&self) -> &str {
        match self {
            StepsType::DanceSingle => "dance-single",
            StepsType::DanceDouble => "dance-double",
            StepsType::Other(s) => s,
        }
    }

    /// Panel count for known styles.
    pub fn columns(&self) -> Option<u8> {
        Some(match self.as_str() {
            "dance-single" => 4,
            "dance-double" | "dance-couple" | "dance-routine" => 8,
            "dance-solo" => 6,
            "dance-threepanel" => 3,
            "pump-single" => 5,
            "pump-halfdouble" => 6,
            "pump-double" | "pump-couple" | "pump-routine" => 10,
            _ => return None,
        })
    }
}

impl fmt::Display for StepsType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Chart difficulty slot.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Difficulty {
    Beginner,
    Easy,
    #[default]
    Medium,
    Hard,
    Challenge,
    Edit,
}

impl Difficulty {
    /// Parses a difficulty name, including SM5's old-style aliases
    /// (basic, trick, maniac, smaniac, ...). Unknown names give `None`.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "beginner" => Difficulty::Beginner,
            "easy" | "basic" | "light" => Difficulty::Easy,
            "medium" | "another" | "trick" | "standard" | "difficult" => Difficulty::Medium,
            "hard" | "ssr" | "maniac" | "heavy" => Difficulty::Hard,
            "challenge" | "smaniac" | "expert" | "oni" => Difficulty::Challenge,
            "edit" => Difficulty::Edit,
            _ => return None,
        })
    }

    /// Canonical name as written in `.ssc` files.
    pub fn as_str(self) -> &'static str {
        match self {
            Difficulty::Beginner => "Beginner",
            Difficulty::Easy => "Easy",
            Difficulty::Medium => "Medium",
            Difficulty::Hard => "Hard",
            Difficulty::Challenge => "Challenge",
            Difficulty::Edit => "Edit",
        }
    }
}

impl fmt::Display for Difficulty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `#DISPLAYBPM`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayBpm {
    /// Not set: show the real BPM range.
    #[default]
    Actual,
    Single(f64),
    Range(f64, f64),
    /// `*`: show a random, changing number.
    Random,
}

/// One `#BGCHANGES` entry: at `beat`, show `file` (a video, an image or a
/// BGAnimation folder in the song folder, or a special name such as
/// `-nosongbg-`) played at `rate`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BgChange {
    pub beat: f64,
    /// As written, relative to the song folder.
    pub file: String,
    /// Playback rate (1 = normal speed).
    pub rate: f64,
}

/// Parses `#BGCHANGES` (`beat=file=rate=...` entries separated by `,`;
/// fields after the rate, such as transitions, loop flags and colours, are
/// ignored). Entries without a beat or a file are skipped.
pub fn parse_bg_changes(s: &str) -> Vec<BgChange> {
    s.split(',')
        .filter_map(|item| {
            let mut parts = item.split('=');
            let beat = parse_f64(parts.next()?)?;
            let file = parts.next()?.trim().to_string();
            if file.is_empty() {
                return None;
            }
            let rate = parts
                .next()
                .and_then(parse_f64)
                .filter(|r| *r > 0.0)
                .unwrap_or(1.0);
            Some(BgChange { beat, file, rate })
        })
        .collect()
}

/// One `#STEPSTREAMPRESETS` entry: from `beat` on, the visualizer shows
/// `preset`, or picks for itself again with None.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetCue {
    pub beat: f64,
    /// A preset's name, or its path below the preset folder.
    pub preset: Option<String>,
}

/// Parses `#STEPSTREAMPRESETS` (`beat=preset` entries separated by `,`, an
/// empty name ends one), sorted by beat. Entries without a beat are skipped.
pub fn parse_preset_cues(s: &str) -> Vec<PresetCue> {
    let mut cues: Vec<PresetCue> = s
        .split(',')
        .filter_map(|item| {
            let (beat, name) = item.split_once('=')?;
            let name = name.trim();
            Some(PresetCue {
                beat: parse_f64(beat)?,
                preset: (!name.is_empty()).then(|| name.to_string()),
            })
        })
        .collect();
    cues.sort_by(|a, b| a.beat.total_cmp(&b.beat));
    cues
}

/// One chart (steps) of a song.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub steps_type: StepsType,
    pub difficulty: Difficulty,
    /// Numeric difficulty ("feet"). Missing meters become 1, as in SM5.
    pub meter: i32,
    /// `.sm` description field / `.ssc` `#DESCRIPTION`.
    pub description: String,
    /// `.ssc` `#CHARTNAME`.
    pub chart_name: String,
    /// `.ssc` `#CREDIT` (for `.sm` edits, the description).
    pub credit: String,
    /// Panel count used to read the note data.
    pub columns: u8,
    pub notes: Vec<Note>,
    /// Chart-specific timing (`.ssc` split timing); `None` uses the song's.
    pub timing: Option<TimingData>,
}

impl Chart {
    /// The timing for this chart: its own, or the song's.
    pub fn timing<'a>(&'a self, song: &'a Song) -> &'a TimingData {
        self.timing.as_ref().unwrap_or(&song.timing)
    }
}

/// A parsed simfile.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Song {
    pub title: String,
    pub subtitle: String,
    pub artist: String,
    pub title_translit: String,
    pub subtitle_translit: String,
    pub artist_translit: String,
    pub genre: String,
    pub credit: String,
    /// StepStream's own `#STEPSTREAMLYRICS` tag: whether the music has words
    /// in it. `None`: the file doesn't say.
    #[serde(default)]
    pub lyrics: Option<bool>,
    /// Paths as written in the file, relative to the song folder.
    pub music: Option<String>,
    pub banner: Option<String>,
    pub background: Option<String>,
    /// `#BGCHANGES` (the first layer), in file order.
    #[serde(default)]
    pub bg_changes: Vec<BgChange>,
    /// `#STEPSTREAMPRESETS`, by beat (docs/SPEC.md "StepStream's own song
    /// tags").
    #[serde(default)]
    pub preset_cues: Vec<PresetCue>,
    pub sample_start: f64,
    pub sample_length: f64,
    pub display_bpm: DisplayBpm,
    pub timing: TimingData,
    pub charts: Vec<Chart>,
}

impl Song {
    /// Title for display: transliteration when `prefer_translit` and present.
    pub fn display_title(&self, prefer_translit: bool) -> &str {
        if prefer_translit && !self.title_translit.is_empty() {
            &self.title_translit
        } else {
            &self.title
        }
    }

    /// The visualizer preset the song asks for at `beat`, if any.
    pub fn preset_at(&self, beat: f64) -> Option<&str> {
        let after = self.preset_cues.partition_point(|c| c.beat <= beat);
        self.preset_cues[..after].last()?.preset.as_deref()
    }

    /// Charts of one style.
    pub fn charts_of<'a>(&'a self, steps_type: &'a StepsType) -> impl Iterator<Item = &'a Chart> {
        self.charts
            .iter()
            .filter(move |c| &c.steps_type == steps_type)
    }
}

/// Parses simfile text. [`SimfileFormat::Ssc`] also accepts `.sm`-style
/// `#NOTES` with 6 parameters, and vice versa a `.sm` containing `#NOTEDATA`
/// is read as `.ssc`.
pub fn parse_simfile(text: &str, format: SimfileFormat) -> Result<Song, ChartError> {
    let (values, is_ssc) = read_values(text, format)?;
    Ok(load(&values, is_ssc))
}

/// The file's tags and whether they are read as `.ssc`.
fn read_values(text: &str, format: SimfileFormat) -> Result<(Vec<MsdValue>, bool), ChartError> {
    let values = parse_msd(text);
    if values.is_empty() {
        return Err(ChartError::NotSimfile);
    }
    let is_ssc = format == SimfileFormat::Ssc || values.iter().any(|v| v.tag() == "NOTEDATA");
    Ok((values, is_ssc))
}

/// Parses `.sm` text.
pub fn parse_sm(text: &str) -> Result<Song, ChartError> {
    parse_simfile(text, SimfileFormat::Sm)
}

/// Parses `.ssc` text.
pub fn parse_ssc(text: &str) -> Result<Song, ChartError> {
    parse_simfile(text, SimfileFormat::Ssc)
}

fn trimmed(v: &MsdValue) -> String {
    v.joined().trim().to_string()
}

/// `YES` or `NO` in any letter case; anything else says nothing.
fn parse_yes_no(s: &str) -> Option<bool> {
    if s.eq_ignore_ascii_case("yes") {
        Some(true)
    } else if s.eq_ignore_ascii_case("no") {
        Some(false)
    } else {
        None
    }
}

fn opt_path(v: &MsdValue) -> Option<String> {
    let s = trimmed(v);
    (!s.is_empty()).then_some(s)
}

fn parse_f64(s: &str) -> Option<f64> {
    let s = s.trim();
    s.parse::<f64>().ok().filter(|x| x.is_finite()).or_else(|| {
        // Tolerate trailing junk such as "1.000s".
        let end = s
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
            .unwrap_or(s.len());
        s[..end].parse::<f64>().ok().filter(|x| x.is_finite())
    })
}

/// Parses `beat=value,beat=value,...`, skipping malformed entries.
fn parse_beat_values(s: &str) -> Vec<BeatValue> {
    s.split(',')
        .filter_map(|item| {
            let mut parts = item.split('=');
            let beat = parse_f64(parts.next()?)?;
            let value = parse_f64(parts.next()?)?;
            Some(BeatValue::new(beat, value))
        })
        .collect()
}

fn parse_display_bpm(v: &MsdValue) -> DisplayBpm {
    let a = v.param(1).trim();
    if a == "*" {
        return DisplayBpm::Random;
    }
    match (parse_f64(a), parse_f64(v.param(2))) {
        (Some(lo), Some(hi)) if lo != hi => DisplayBpm::Range(lo, hi),
        (Some(x), _) => DisplayBpm::Single(x),
        _ => DisplayBpm::Actual,
    }
}

/// Timing tags read from either the song header or an `.ssc` chart block.
#[derive(Default)]
struct TimingTags {
    offset: Option<f64>,
    bpms: Option<Vec<BeatValue>>,
    stops: Option<Vec<BeatValue>>,
    delays: Option<Vec<BeatValue>>,
    warps: Option<Vec<BeatValue>>,
    fakes: Option<Vec<BeatValue>>,
}

impl TimingTags {
    /// Handles a timing tag; returns false if `tag` isn't one.
    fn apply(&mut self, tag: &str, v: &MsdValue) -> bool {
        let list = || Some(parse_beat_values(&v.joined()));
        match tag {
            "OFFSET" => self.offset = parse_f64(v.param(1)).or(self.offset),
            "BPMS" => self.bpms = list(),
            "STOPS" | "FREEZES" => self.stops = list(),
            "DELAYS" => self.delays = list(),
            "WARPS" => self.warps = list(),
            "FAKES" => self.fakes = list(),
            _ => return false,
        }
        true
    }

    fn any(&self) -> bool {
        self.offset.is_some()
            || self.bpms.is_some()
            || self.stops.is_some()
            || self.delays.is_some()
            || self.warps.is_some()
            || self.fakes.is_some()
    }

    fn into_segments(self, fallback: Option<&TimingSegments>) -> TimingSegments {
        TimingSegments {
            offset: self.offset.or(fallback.map(|f| f.offset)).unwrap_or(0.0),
            bpms: self
                .bpms
                .filter(|b| !b.is_empty())
                .or_else(|| fallback.map(|f| f.bpms.clone()))
                .unwrap_or_default(),
            stops: self.stops.unwrap_or_default(),
            delays: self.delays.unwrap_or_default(),
            warps: self.warps.unwrap_or_default(),
            fakes: self.fakes.unwrap_or_default(),
        }
    }
}

/// A chart being collected from an `.ssc` `#NOTEDATA` block.
#[derive(Default)]
struct PendingChart {
    steps_type: String,
    difficulty: String,
    meter: String,
    description: String,
    chart_name: String,
    credit: String,
    timing: TimingTags,
}

fn build_chart(p: PendingChart, notes: &str, timing: Option<TimingData>, ssc: bool) -> Chart {
    let PendingChart {
        steps_type,
        difficulty,
        meter,
        description,
        chart_name,
        credit,
        ..
    } = p;
    // .sm edits keep the author in the description field.
    let credit =
        if !ssc && credit.is_empty() && Difficulty::parse(&difficulty) == Some(Difficulty::Edit) {
            description.clone()
        } else {
            credit
        };
    let (steps_type, difficulty, meter) =
        (steps_type.as_str(), difficulty.as_str(), meter.as_str());
    let steps_type = StepsType::parse(steps_type);
    let mut difficulty_parsed = Difficulty::parse(difficulty).unwrap_or(Difficulty::Edit);
    // SM5 hack: very old files marked Challenge as Hard + a description.
    if difficulty_parsed == Difficulty::Hard
        && matches!(
            description.to_ascii_lowercase().as_str(),
            "smaniac" | "challenge"
        )
    {
        difficulty_parsed = Difficulty::Challenge;
    }
    let meter = parse_f64(meter)
        .map(|m| m as i32)
        .filter(|m| *m > 0)
        .unwrap_or(1);
    let columns = steps_type.columns().unwrap_or_else(|| {
        notes
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with(',') && !l.starts_with("//"))
            .map_or(4, |l| {
                l.chars().filter(|c| !c.is_whitespace()).count().min(16) as u8
            })
    });
    Chart {
        notes: parse_note_data(notes, columns),
        steps_type,
        difficulty: difficulty_parsed,
        meter,
        description,
        chart_name,
        credit,
        columns,
        timing,
    }
}

/// What identifies each chart's steps, in the order of [`Song::charts`]. See
/// [`ChartHashes`].
pub fn chart_hashes(text: &str, format: SimfileFormat) -> Result<Vec<ChartHashes>, ChartError> {
    of_charts(text, format, |chart, data, segments| {
        ChartHashes::new(&chart.steps_type, &chart.notes, data, segments)
    })
}

/// Each chart's steps text ([`crate::steps_text`]), which its steps hash is
/// the hash of.
pub fn chart_texts(text: &str, format: SimfileFormat) -> Result<Vec<String>, ChartError> {
    of_charts(text, format, |chart, _, segments| {
        crate::steps_text(&chart.steps_type, &chart.notes, segments)
    })
}

/// `f` of every chart, its note grid as written and its timing.
fn of_charts<T>(
    text: &str,
    format: SimfileFormat,
    f: impl Fn(&Chart, &str, &TimingSegments) -> T,
) -> Result<Vec<T>, ChartError> {
    let (values, is_ssc) = read_values(text, format)?;
    let (_, timing, charts) = read(&values, is_ssc);
    Ok(charts
        .into_iter()
        .map(|(mut p, data)| {
            let own = std::mem::take(&mut p.timing);
            let segments = if own.any() {
                own.into_segments(Some(&timing))
            } else {
                timing.clone()
            };
            f(&build_chart(p, &data, None, is_ssc), &data, &segments)
        })
        .collect())
}

fn load(values: &[MsdValue], ssc: bool) -> Song {
    let (mut song, song_segments, raw_charts) = read(values, ssc);
    song.timing = TimingData::new(song_segments.clone());
    song.charts = raw_charts
        .into_iter()
        .map(|(mut p, data)| {
            let tags = std::mem::take(&mut p.timing);
            let timing = tags
                .any()
                .then(|| TimingData::new(tags.into_segments(Some(&song_segments))));
            build_chart(p, &data, timing, ssc)
        })
        .collect();
    song
}

/// The song without its charts, its timing, and every chart as written.
fn read(values: &[MsdValue], ssc: bool) -> (Song, TimingSegments, Vec<(PendingChart, String)>) {
    let mut song = Song::default();
    let mut song_timing = TimingTags::default();
    let mut pending: Option<PendingChart> = None;
    // Charts are built after the header so they can see the song timing.
    let mut raw_charts: Vec<(PendingChart, String)> = Vec::new();

    for v in values {
        let tag = v.tag();
        if ssc {
            if tag == "NOTEDATA" {
                pending = Some(PendingChart::default());
                continue;
            }
            if let Some(p) = pending.as_mut() {
                match tag.as_str() {
                    "STEPSTYPE" => p.steps_type = trimmed(v),
                    "DIFFICULTY" => p.difficulty = trimmed(v),
                    "METER" => p.meter = trimmed(v),
                    "DESCRIPTION" => p.description = trimmed(v),
                    "CHARTNAME" => p.chart_name = trimmed(v),
                    "CREDIT" => p.credit = trimmed(v),
                    "NOTES" | "NOTES2" => {
                        let p = pending.take().unwrap_or_default();
                        raw_charts.push((p, v.param(1).to_string()));
                    }
                    t => {
                        p.timing.apply(t, v);
                    }
                }
                continue;
            }
        }

        if song_timing.apply(&tag, v) {
            continue;
        }
        match tag.as_str() {
            "TITLE" => song.title = trimmed(v),
            "SUBTITLE" => song.subtitle = trimmed(v),
            "ARTIST" => song.artist = trimmed(v),
            "TITLETRANSLIT" => song.title_translit = trimmed(v),
            "SUBTITLETRANSLIT" => song.subtitle_translit = trimmed(v),
            "ARTISTTRANSLIT" => song.artist_translit = trimmed(v),
            "GENRE" => song.genre = trimmed(v),
            "CREDIT" => song.credit = trimmed(v),
            "STEPSTREAMLYRICS" => song.lyrics = parse_yes_no(&trimmed(v)),
            "MUSIC" => song.music = opt_path(v),
            "BANNER" => song.banner = opt_path(v),
            "BACKGROUND" => song.background = opt_path(v),
            "BGCHANGES" | "BGCHANGES1" => song.bg_changes = parse_bg_changes(&v.joined()),
            "STEPSTREAMPRESETS" => song.preset_cues = parse_preset_cues(&v.joined()),
            "SAMPLESTART" => song.sample_start = parse_f64(v.param(1)).unwrap_or(0.0),
            "SAMPLELENGTH" => song.sample_length = parse_f64(v.param(1)).unwrap_or(0.0),
            "DISPLAYBPM" => song.display_bpm = parse_display_bpm(v),
            "NOTES" | "NOTES2" if !ssc => {
                // steps type : description : difficulty : meter : radar : data
                let n = v.params.len();
                let get = |i: usize| {
                    if i < n.saturating_sub(1) {
                        v.param(i).trim()
                    } else {
                        ""
                    }
                };
                let p = PendingChart {
                    steps_type: get(1).to_string(),
                    description: get(2).to_string(),
                    difficulty: get(3).to_string(),
                    meter: get(4).to_string(),
                    ..Default::default()
                };
                let data = if n >= 2 {
                    v.params[n - 1].clone()
                } else {
                    String::new()
                };
                raw_charts.push((p, data));
            }
            _ => {}
        }
    }

    (song, song_timing.into_segments(None), raw_charts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoteKind;

    const SM: &str = "\u{feff}#TITLE:Test Song;\r\n#subtitle:(Remix);\r\n#ARTIST:Someone;\r\n\
#TITLETRANSLIT:Tesuto;\r\n#MUSIC:song.ogg;\r\n#BANNER:bn.png;\r\n#BACKGROUND:;\r\n\
#OFFSET:-0.100;\r\n#SAMPLESTART:30.5;\r\n#SAMPLELENGTH:12;\r\n#DISPLAYBPM:120:240;\r\n\
#BPMS:0.000=120.000,\r\n8.000=240.000;\r\n#STOPS:4.000=0.500;\r\n\
#NOTES:\r\n     dance-single:\r\n     Someone:\r\n     Hard:\r\n     9:\r\n     0.1,0.2,0.3,0.4,0.5:\r\n\
1000\r\n0100\r\n0010\r\n0001\r\n,\r\n2000\r\n3000\r\n0000\r\nM000\r\n;\r\n\
#NOTES:\r\n     dance-double:\r\n     :\r\n     Maniac:\r\n     11:\r\n     :\r\n\
10000001\r\n,\r\n00011000\r\n// trailing comment\r\n\
#NOTES:\r\n     dance-single:\r\n     smaniac:\r\n     Hard:\r\n     :\r\n     :\r\n1000\r\n;";

    #[test]
    fn parses_sm_metadata_and_charts() {
        let s = parse_sm(SM).unwrap();
        assert_eq!(s.title, "Test Song");
        assert_eq!(s.subtitle, "(Remix)");
        assert_eq!(s.artist, "Someone");
        assert_eq!(s.display_title(true), "Tesuto");
        assert_eq!(s.music.as_deref(), Some("song.ogg"));
        assert_eq!(s.background, None);
        assert!(s.bg_changes.is_empty());
        assert_eq!(s.sample_start, 30.5);
        assert_eq!(s.sample_length, 12.0);
        assert_eq!(s.display_bpm, DisplayBpm::Range(120.0, 240.0));
        assert_eq!(s.timing.offset(), -0.1);
        assert_eq!(s.charts.len(), 3);

        let c = &s.charts[0];
        assert_eq!(c.steps_type, StepsType::DanceSingle);
        assert_eq!(c.difficulty, Difficulty::Hard);
        assert_eq!(c.meter, 9);
        assert_eq!(c.columns, 4);
        assert_eq!(c.notes.len(), 6);
        assert_eq!(c.notes[4].kind, NoteKind::Hold);
        assert_eq!(c.notes[4].end_row, Some(192 + 48));
        assert!(c.timing.is_none());

        let d = &s.charts[1];
        assert_eq!(d.steps_type, StepsType::DanceDouble);
        assert_eq!(d.difficulty, Difficulty::Hard);
        assert_eq!(d.columns, 8);
        assert_eq!(
            d.notes.iter().map(|n| n.column).collect::<Vec<_>>(),
            vec![0, 7, 3, 4]
        );

        let e = &s.charts[2];
        assert_eq!(e.difficulty, Difficulty::Challenge);
        assert_eq!(e.meter, 1);
    }

    #[test]
    fn lyrics_tag() {
        let lyrics = |tag: &str| parse_sm(&format!("{tag}{SM}")).unwrap().lyrics;
        assert_eq!(lyrics("#STEPSTREAMLYRICS:YES;\n"), Some(true));
        assert_eq!(lyrics("#stepstreamlyrics: no ;\n"), Some(false));
        assert_eq!(lyrics("#STEPSTREAMLYRICS:;\n"), None);
        assert_eq!(lyrics("#STEPSTREAMLYRICS:maybe;\n"), None);
        assert_eq!(lyrics(""), None);
    }

    #[test]
    fn sm_timing_with_bpm_change_and_stop() {
        let s = parse_sm(SM).unwrap();
        let t = &s.timing;
        // offset -0.1: beat 0 at 0.1 s; 120 BPM = 0.5 s/beat.
        assert!((t.time_at_beat(0.0) - 0.1).abs() < 1e-9);
        assert!((t.time_at_beat(4.0) - 2.1).abs() < 1e-9);
        assert!((t.time_at_beat(5.0) - 3.1).abs() < 1e-9);
        assert!((t.time_at_beat(8.0) - 4.6).abs() < 1e-9);
        assert!((t.time_at_beat(12.0) - 5.6).abs() < 1e-9);
    }

    const SSC: &str = "#VERSION:0.83;\n#TITLE:Split;\n#ARTIST:A;\n#OFFSET:0;\n#BPMS:0=60;\n\
#DELAYS:1=0.5;\n#WARPS:8=4;\n#DISPLAYBPM:*;\n\
#NOTEDATA:;\n#STEPSTYPE:dance-single;\n#DIFFICULTY:Challenge;\n#METER:12;\n#CREDIT:Author;\n\
#DESCRIPTION:desc;\n#CHARTNAME:Name;\n#NOTES:\n1000\n0000\n0000\n0000\n;\n\
#NOTEDATA:;\n#STEPSTYPE:dance-double;\n#DIFFICULTY:Medium;\n#METER:7;\n#BPMS:0=120;\n#OFFSET:0.5;\n\
#NOTES:\n00000001\n;\n\
#NOTEDATA:;\n#STEPSTYPE:pump-single;\n#DIFFICULTY:Hard;\n#METER:5;\n#NOTES:\n10000\n;";

    #[test]
    fn parses_ssc_with_split_timing() {
        let s = parse_ssc(SSC).unwrap();
        assert_eq!(s.title, "Split");
        assert_eq!(s.display_bpm, DisplayBpm::Random);
        assert_eq!(s.charts.len(), 3);
        let a = &s.charts[0];
        assert_eq!(a.difficulty, Difficulty::Challenge);
        assert_eq!(a.meter, 12);
        assert_eq!(a.credit, "Author");
        assert_eq!(a.chart_name, "Name");
        assert_eq!(a.description, "desc");
        assert!(a.timing.is_none());
        let t = a.timing(&s);
        assert!((t.time_at_beat(1.0) - 1.5).abs() < 1e-9);
        assert!(!t.is_judgable(9.0));

        let b = &s.charts[1];
        assert_eq!(b.steps_type, StepsType::DanceDouble);
        let bt = b.timing(&s);
        assert_eq!(bt.offset(), 0.5);
        // Own timing: 120 BPM, no song delays or warps.
        assert!((bt.time_at_beat(2.0) - 0.5).abs() < 1e-9);
        assert!(bt.is_judgable(9.0));

        let c = &s.charts[2];
        assert_eq!(c.steps_type, StepsType::Other("pump-single".into()));
        assert_eq!(c.columns, 5);
        assert_eq!(c.notes.len(), 1);
    }

    #[test]
    fn ssc_chart_with_only_offset_keeps_song_bpms() {
        let text = "#BPMS:0=150;\n#NOTEDATA:;\n#STEPSTYPE:dance-single;\n#OFFSET:1;\n#NOTES:1000;";
        let s = parse_ssc(text).unwrap();
        let t = s.charts[0].timing(&s);
        assert_eq!(t.bpm_at_beat(0.0), 150.0);
        assert!((t.time_at_beat(0.0) + 1.0).abs() < 1e-9);
    }

    #[test]
    fn duplicate_tags_last_wins_and_junk_tolerated() {
        let s = parse_sm("#TITLE:One;#TITLE:Two;\n#BPMS:0=abc,4=100,=5;\n#MUSIC:a.ogg").unwrap();
        assert_eq!(s.title, "Two");
        assert_eq!(s.music.as_deref(), Some("a.ogg"));
        assert_eq!(s.timing.bpm_at_beat(0.0), 100.0);
    }

    #[test]
    fn not_a_simfile() {
        assert!(matches!(
            parse_sm("hello world"),
            Err(ChartError::NotSimfile)
        ));
    }

    #[test]
    fn sm_with_notedata_is_read_as_ssc() {
        let s = parse_sm("#NOTEDATA:;#STEPSTYPE:dance-single;#METER:3;#NOTES:0001;").unwrap();
        assert_eq!(s.charts[0].meter, 3);
    }

    #[test]
    fn parses_preset_cues() {
        let head = "#TITLE:x;\n#BPMS:0=120;\n";
        let steps = "#NOTEDATA:;\n#STEPSTYPE:dance-single;\n#METER:3;\n#NOTES:\n0001\n;";
        let cues = "#STEPSTREAMPRESETS:64=,\n32.000=Train tunnel,\n96=A = B,bad,=x;\n";
        let s = parse_ssc(&format!("{head}{cues}{steps}")).unwrap();
        let cue = |beat, preset: Option<&str>| PresetCue {
            beat,
            preset: preset.map(str::to_string),
        };
        assert_eq!(
            s.preset_cues,
            vec![
                cue(32.0, Some("Train tunnel")),
                cue(64.0, None),
                cue(96.0, Some("A = B")),
            ]
        );
        for (beat, preset) in [
            (31.9, None),
            (32.0, Some("Train tunnel")),
            (63.9, Some("Train tunnel")),
            (64.0, None),
            (500.0, Some("A = B")),
        ] {
            assert_eq!(s.preset_at(beat), preset, "{beat}");
        }
        // Scores go by the steps, so the tag may come and go.
        let hashes = |t: &str| chart_hashes(t, SimfileFormat::Ssc).unwrap();
        assert_eq!(
            hashes(&format!("{head}{cues}{steps}")),
            hashes(&format!("{head}{steps}"))
        );
    }

    #[test]
    fn parses_bg_changes() {
        let s = parse_sm(
            "#TITLE:x;\n#BGCHANGES:0.000=intro.avi=1.000=0=0=1=====,\n\
             32.5=-nosongbg-=1.000=0=0=0=====,\n64=loop.mp4=0.5,\nbad,=x=1;\n",
        )
        .unwrap();
        assert_eq!(
            s.bg_changes,
            vec![
                BgChange {
                    beat: 0.0,
                    file: "intro.avi".into(),
                    rate: 1.0
                },
                BgChange {
                    beat: 32.5,
                    file: "-nosongbg-".into(),
                    rate: 1.0
                },
                BgChange {
                    beat: 64.0,
                    file: "loop.mp4".into(),
                    rate: 0.5
                },
            ]
        );
    }
}
