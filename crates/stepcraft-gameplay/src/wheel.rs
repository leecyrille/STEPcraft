//! Song wheel logic: difficulty range (min / nominal / max), chart pick, groups and selection.
//! See "Song wheel" in docs/SPEC.md.

use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};
use stepcraft_chart::{Difficulty, Song, StepsType};
use stepcraft_config::bindings::{Action, PlayMode};

/// Single (4-panel) or double (8-panel) charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChartStyle {
    Single,
    Double,
}

impl ChartStyle {
    /// The chart style a play mode uses.
    pub fn for_mode(mode: PlayMode) -> Self {
        if mode.is_double() {
            ChartStyle::Double
        } else {
            ChartStyle::Single
        }
    }

    /// The style of a simfile chart, if it is dance-single or dance-double.
    pub fn from_steps_type(t: &StepsType) -> Option<Self> {
        match t {
            StepsType::DanceSingle => Some(ChartStyle::Single),
            StepsType::DanceDouble => Some(ChartStyle::Double),
            StepsType::Other(_) => None,
        }
    }

    /// Panel count.
    pub fn columns(self) -> u8 {
        match self {
            ChartStyle::Single => 4,
            ChartStyle::Double => 8,
        }
    }
}

/// Why a difficulty range was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RangeError {
    #[error("meter {0} is out of range 1..=99")]
    Meter(i32),
    #[error("difficulty range must satisfy min <= nominal <= max, got {min}/{nominal}/{max}")]
    Order { min: i32, nominal: i32, max: i32 },
}

/// The difficulty range: songs with a chart whose level
/// ([`ChartSummary::pick_x10`]) is in `min..=max` are shown and the chart
/// closest to `nominal` is picked. `nominal` need not be centred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "RangeRaw", into = "RangeRaw")]
pub struct DifficultyRange {
    min: i32,
    nominal: i32,
    max: i32,
}

#[derive(Serialize, Deserialize)]
struct RangeRaw {
    min: i32,
    nominal: i32,
    max: i32,
}

impl TryFrom<RangeRaw> for DifficultyRange {
    type Error = RangeError;
    fn try_from(r: RangeRaw) -> Result<Self, RangeError> {
        DifficultyRange::new(r.min, r.nominal, r.max)
    }
}

impl From<DifficultyRange> for RangeRaw {
    fn from(r: DifficultyRange) -> Self {
        RangeRaw {
            min: r.min,
            nominal: r.nominal,
            max: r.max,
        }
    }
}

impl Default for DifficultyRange {
    /// The always-present "1X 3-5" preset: 3 / 4 / 5.
    fn default() -> Self {
        DifficultyRange {
            min: 3,
            nominal: 4,
            max: 5,
        }
    }
}

impl DifficultyRange {
    /// Allowed meters.
    pub const METERS: RangeInclusive<i32> = 1..=99;

    pub fn new(min: i32, nominal: i32, max: i32) -> Result<Self, RangeError> {
        for m in [min, nominal, max] {
            if !Self::METERS.contains(&m) {
                return Err(RangeError::Meter(m));
            }
        }
        if !(min <= nominal && nominal <= max) {
            return Err(RangeError::Order { min, nominal, max });
        }
        Ok(DifficultyRange { min, nominal, max })
    }

    /// Lowest meter shown.
    pub fn min(self) -> i32 {
        self.min
    }

    /// Preferred meter.
    pub fn nominal(self) -> i32 {
        self.nominal
    }

    /// Highest meter shown.
    pub fn max(self) -> i32 {
        self.max
    }

    /// Meters shown.
    pub fn range(self) -> RangeInclusive<i32> {
        self.min..=self.max
    }

    pub fn contains(self, meter: i32) -> bool {
        self.range().contains(&meter)
    }

    /// True if `c`'s level, to the nearest whole one, is in the range.
    pub fn shows(self, c: &ChartSummary) -> bool {
        self.contains(c.pick_level())
    }

    /// How far `c` is from the nominal, in tenths of a level.
    fn off_nominal(nominal: i32, c: &ChartSummary) -> i32 {
        (c.pick_x10() - nominal * 10).abs()
    }

    /// All three moved by `delta`; the move is clamped so `min` stays >= 1
    /// and `max` <= 99 (the shape never changes).
    pub fn shifted(self, delta: i32) -> Self {
        let d = delta.clamp(
            Self::METERS.start() - self.min,
            Self::METERS.end() - self.max,
        );
        DifficultyRange {
            min: self.min + d,
            nominal: self.nominal + d,
            max: self.max + d,
        }
    }

    /// "MIN-MAX", e.g. "7-11" (just "4" when min == max).
    pub fn label(self) -> String {
        if self.min == self.max {
            self.min.to_string()
        } else {
            format!("{}-{}", self.min, self.max)
        }
    }
}

/// A chart as the wheel sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartSummary {
    /// Index into the song's `charts`.
    pub index: usize,
    pub style: ChartStyle,
    pub difficulty: Difficulty,
    pub meter: i32,
    /// StepStream's Overall rating in tenths of a level (ITG scale), if the
    /// chart could be rated ([`stepcraft_chart::rating`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_x10: Option<i32>,
}

impl ChartSummary {
    /// The level fit labels use: StepStream's Overall rating, else the pack
    /// meter.
    pub fn level(&self) -> f64 {
        self.rating_x10
            .map_or(f64::from(self.meter), |r| f64::from(r) / 10.0)
    }

    /// The level that the range filter, the chart picks and the suggested
    /// songs compare, in tenths: StepStream's rating, else the pack meter.
    /// `self.meter * 10` here puts them all back on the pack meter.
    pub fn pick_x10(&self) -> i32 {
        self.rating_x10.unwrap_or(self.meter * 10)
    }

    /// [`Self::pick_x10`] to the nearest whole level (halves go up).
    pub fn pick_level(&self) -> i32 {
        (self.pick_x10() + 5).div_euclid(10)
    }
}

/// A song as the wheel sees it (what a song cache would store).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongSummary {
    /// Stable id, e.g. the song folder relative to the library root.
    pub id: String,
    pub title: String,
    pub artist: String,
    pub pack: String,
    /// The folder holding the pack when packs are grouped in a folder of
    /// their own (`<root>/<Group>/<Pack>/<Song>/`): the wheel shows such a
    /// folder as a group with the packs as its subgroups. Empty otherwise.
    #[serde(default)]
    pub parent: String,
    /// Single and double charts only.
    pub charts: Vec<ChartSummary>,
}

impl SongSummary {
    /// Summarizes a parsed song; charts other than dance-single/double are
    /// dropped. `prefer_translit` picks transliterated title/artist when set.
    pub fn from_song(
        id: impl Into<String>,
        pack: impl Into<String>,
        song: &Song,
        prefer_translit: bool,
    ) -> Self {
        let pick = |native: &str, translit: &str| {
            if prefer_translit && !translit.is_empty() {
                translit
            } else {
                native
            }
            .to_string()
        };
        SongSummary {
            id: id.into(),
            title: pick(&song.title, &song.title_translit),
            artist: pick(&song.artist, &song.artist_translit),
            pack: pack.into(),
            parent: String::new(),
            charts: song
                .charts
                .iter()
                .enumerate()
                .filter_map(|(index, c)| {
                    Some(ChartSummary {
                        index,
                        style: ChartStyle::from_steps_type(&c.steps_type)?,
                        difficulty: c.difficulty,
                        meter: c.meter,
                        rating_x10: stepcraft_chart::rating::rate(song, c)
                            .map(|r| (r.overall * 10.0).round() as i32),
                    })
                })
                .collect(),
        }
    }

    /// True if the song has any chart of `style`.
    pub fn has_style(&self, style: ChartStyle) -> bool {
        self.charts.iter().any(|c| c.style == style)
    }
}

/// The chart to play for a range: a `style` chart with its level
/// ([`ChartSummary::pick_x10`]) in `min..=max`, smallest
/// `|level - nominal|`, ties to the lower level (then the easier difficulty
/// slot). `None` hides the song.
pub fn pick_chart(
    charts: &[ChartSummary],
    style: ChartStyle,
    range: DifficultyRange,
) -> Option<&ChartSummary> {
    charts
        .iter()
        .filter(|c| c.style == style && range.shows(c))
        .min_by_key(|c| {
            (
                DifficultyRange::off_nominal(range.nominal(), c),
                c.pick_x10(),
                c.difficulty,
            )
        })
}

/// The `style` chart closest to `nominal`, ignoring min / max: smallest
/// `|level - nominal|`, ties to the lower level (then the easier slot). Used
/// for each player's default chart in multiplayer and for songs outside the
/// range when the filter is off.
pub fn nearest_chart(
    charts: &[ChartSummary],
    style: ChartStyle,
    nominal: i32,
) -> Option<&ChartSummary> {
    charts.iter().filter(|c| c.style == style).min_by_key(|c| {
        (
            DifficultyRange::off_nominal(nominal, c),
            c.pick_x10(),
            c.difficulty,
        )
    })
}

/// The `style` charts of a song easiest first (meter, then slot): the order
/// a player steps through when changing difficulty.
pub fn charts_by_meter(charts: &[ChartSummary], style: ChartStyle) -> Vec<&ChartSummary> {
    let mut v: Vec<&ChartSummary> = charts.iter().filter(|c| c.style == style).collect();
    v.sort_by_key(|c| (c.meter, c.difficulty, c.index));
    v
}

/// A user collection.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    /// Song ids in display order.
    pub songs: Vec<String>,
}

/// Everything the wheel needs to know about the library and the player.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Library {
    pub songs: Vec<SongSummary>,
    pub favorites: HashSet<String>,
    pub play_counts: HashMap<String, u32>,
    /// Most recent first.
    pub recently_played: Vec<String>,
    pub collections: Vec<Collection>,
}

/// Wheel tuning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WheelConfig {
    /// Songs in MOST PLAYED (counting only songs inside MIN..MAX).
    pub most_played: usize,
    /// Songs in RECENTLY PLAYED (counting only songs inside MIN..MAX).
    pub recently_played: usize,
    /// One group per pack series (see [`pack_series`]).
    pub merge_volumes: bool,
}

impl Default for WheelConfig {
    fn default() -> Self {
        Self {
            most_played: 30,
            recently_played: 30,
            merge_volumes: true,
        }
    }
}

/// The series a pack belongs to: its name without a trailing volume
/// marker ("Volume 2", "Vol. 1.5", "Season 1", "Part 3", "Pt 2"), so the
/// volumes share one wheel group. Names without one are their own series;
/// plain trailing numbers or years ("Summer Contest 2019", "Immortals 4")
/// are left alone.
pub fn pack_series(name: &str) -> &str {
    let t = name.trim_end();
    // The number: digits with at most one decimal point.
    let num_start = t
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
        .last()
        .map(|(i, _)| i);
    let Some(n) = num_start else {
        return name;
    };
    let num = &t[n..];
    if num.starts_with('.') || num.ends_with('.') || num.matches('.').count() > 1 {
        return name;
    }
    let before = t[..n].trim_end();
    let lower = before.to_ascii_lowercase();
    for word in ["volume", "vol.", "vol", "season", "part", "pt.", "pt"] {
        let Some(head) = lower.strip_suffix(word) else {
            continue;
        };
        // A whole word: "Vol" but not "Arrival".
        if !head.is_empty() && !head.ends_with(|c: char| !c.is_alphanumeric()) {
            continue;
        }
        let series = before[..head.len()].trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, '-' | '\u{2013}' | '\u{2014}' | ':' | ',' | '(' | '[')
        });
        return if series.is_empty() { name } else { series };
    }
    name
}

/// A wheel group.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    All,
    Favorites,
    MostPlayed,
    RecentlyPlayed,
    /// Index into [`Library::collections`].
    Collection(usize),
    /// A song pack (the folder a song sits in), by name.
    Pack(String),
    /// A folder of packs, by name: every song of its packs (its "ALL"),
    /// with the packs as its subgroups (see [`SongSummary::parent`]).
    Parent(String),
}

/// One wheel row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WheelEntry {
    /// Every group starts with this (after any suggestions).
    Random,
    /// A Nonstop mode (0 Cruise, 1 Redline, 2 Intervals) playing only
    /// this group's songs, at the very top of the list (not while
    /// searching).
    Nonstop(u8),
    /// A suggested song above Random (Lee, Dec 20: go up from the top of
    /// the wheel to see songs picked like Results' Up Next). `slot` is its
    /// place among the suggestions, top first.
    Suggested {
        song: usize,
        chart: usize,
        slot: usize,
    },
    /// `song` indexes [`Library::songs`]; `chart` indexes the song's
    /// `charts` in the simfile ([`ChartSummary::index`]).
    Song { song: usize, chart: usize },
}

/// The song wheel: difficulty range filter, groups and the selected entry.
#[derive(Debug, Clone)]
pub struct Wheel {
    lib: Library,
    style: ChartStyle,
    range: DifficultyRange,
    config: WheelConfig,
    groups: Vec<GroupKind>,
    group: usize,
    entries: Vec<WheelEntry>,
    selected: usize,
    /// Songs sorted by title (indices into `lib.songs`).
    by_title: Vec<usize>,
    id_index: HashMap<String, usize>,
    /// Range filter off: every song of the style is listed; songs outside
    /// the range use [`nearest_chart`].
    show_all: bool,
    /// Search terms (folded, see [`fold`]): when set, the wheel lists every
    /// song of the style whose title, artist or pack has all of them, in
    /// title order, whatever the group or range.
    search: Option<Vec<String>>,
    /// Suggested songs (library index, chart index) listed above Random,
    /// top first. Not shown while searching.
    suggestions: Vec<(usize, usize)>,
    /// List the Nonstop modes at the top.
    nonstop: bool,
    /// Pack group name -> its parent folder, for packs inside one.
    parents: HashMap<String, String>,
    /// Pack group name -> the name it shows under inside its parent (a
    /// prefix every pack there shares, such as "ZIv - ", dropped).
    short_names: HashMap<String, String>,
}

/// Number of Nonstop rows at the top of a song list.
pub const NONSTOP_ROWS: u8 = 3;

fn song_rows(entries: &[WheelEntry]) -> usize {
    entries
        .iter()
        .filter(|e| matches!(e, WheelEntry::Song { .. }))
        .count()
}

/// Lowercase letters and digits, everything else a space, common accents
/// dropped ("Beyoncé!" -> "beyonce "), so searches ignore case and marks.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
            'ç' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
            'ý' | 'ÿ' => 'y',
            'š' => 's',
            'ž' => 'z',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

/// Display names of packs inside a folder: a "Name - " prefix that every
/// pack of the folder shares is dropped ("ZIv - Summer Contest 2019" shows
/// as "Summer Contest 2019").
fn short_names(parents: &HashMap<String, String>) -> HashMap<String, String> {
    let mut by_folder: HashMap<&str, Vec<&str>> = HashMap::new();
    for (pack, folder) in parents {
        by_folder.entry(folder).or_default().push(pack);
    }
    let mut out = HashMap::new();
    for packs in by_folder.values() {
        let prefix = |p: &str| p.find(" - ").map(|i| p[..i + 3].to_string());
        let Some(first) = prefix(packs[0]) else {
            continue;
        };
        if packs
            .iter()
            .all(|p| prefix(p).as_deref() == Some(first.as_str()) && p.len() > first.len())
        {
            for p in packs {
                out.insert(p.to_string(), p[first.len()..].trim().to_string());
            }
        }
    }
    out
}

impl Wheel {
    /// Opens the wheel on ALL with the first song selected (Random when no
    /// song is visible).
    pub fn new(
        lib: Library,
        style: ChartStyle,
        range: DifficultyRange,
        config: WheelConfig,
    ) -> Self {
        let mut by_title: Vec<usize> = (0..lib.songs.len()).collect();
        by_title.sort_by_cached_key(|&i| {
            let s = &lib.songs[i];
            (
                s.title.to_lowercase(),
                s.artist.to_lowercase(),
                s.id.clone(),
            )
        });
        let id_index = lib
            .songs
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id.clone(), i))
            .collect();
        let mut groups = vec![
            GroupKind::All,
            GroupKind::Favorites,
            GroupKind::MostPlayed,
            GroupKind::RecentlyPlayed,
        ];
        groups.extend((0..lib.collections.len()).map(GroupKind::Collection));
        // Packs, A-Z (case-insensitive), after the built-in groups. A
        // folder of packs sorts among them by its own name, followed by its
        // packs.
        let merge = config.merge_volumes;
        let mut parents: HashMap<String, String> = HashMap::new();
        let mut packs: Vec<&str> = Vec::new();
        for s in &lib.songs {
            if s.pack.is_empty() {
                continue;
            }
            let p = if merge { pack_series(&s.pack) } else { &s.pack };
            packs.push(p);
            if !s.parent.is_empty() {
                parents
                    .entry(p.to_string())
                    .or_insert_with(|| s.parent.clone());
            }
        }
        packs.sort_by_cached_key(|p| (p.to_lowercase(), p.to_string()));
        packs.dedup();
        let short_names = short_names(&parents);
        let key = |name: &str| (name.to_lowercase(), name.to_string());
        let mut top: Vec<(String, GroupKind)> = packs
            .iter()
            .filter(|p| !parents.contains_key(**p))
            .map(|p| (p.to_string(), GroupKind::Pack(p.to_string())))
            .collect();
        let mut folders: Vec<&String> = parents.values().collect();
        folders.sort();
        folders.dedup();
        top.extend(
            folders
                .into_iter()
                .map(|f| (f.clone(), GroupKind::Parent(f.clone()))),
        );
        top.sort_by_cached_key(|(name, _)| key(name));
        for (_, g) in top {
            if let GroupKind::Parent(f) = &g {
                let mut subs: Vec<&str> = packs
                    .iter()
                    .copied()
                    .filter(|p| parents.get(*p) == Some(f))
                    .collect();
                subs.sort_by_cached_key(|p| key(short_names.get(*p).map_or(p, |s| s)));
                groups.push(g.clone());
                groups.extend(subs.into_iter().map(|p| GroupKind::Pack(p.to_string())));
            } else {
                groups.push(g);
            }
        }
        let mut w = Wheel {
            lib,
            style,
            range,
            config,
            groups,
            group: 0,
            entries: Vec::new(),
            selected: 0,
            by_title,
            id_index,
            show_all: false,
            search: None,
            suggestions: Vec::new(),
            nonstop: true,
            parents,
            short_names,
        };
        w.entries = w.build(0);
        w.selected = w.first_index();
        w
    }

    /// The first song row (just below Random), or Random when the list
    /// has no songs.
    fn first_index(&self) -> usize {
        let r = self
            .entries
            .iter()
            .position(|e| *e == WheelEntry::Random)
            .unwrap_or(0);
        if r + 1 < self.entries.len() {
            r + 1
        } else {
            r
        }
    }

    /// The Random row.
    pub fn random_index(&self) -> usize {
        self.entries
            .iter()
            .position(|e| *e == WheelEntry::Random)
            .unwrap_or(0)
    }

    /// Song rows in the list (Random and suggestions not counted).
    pub fn song_count(&self) -> usize {
        song_rows(&self.entries)
    }

    /// Leaves out the Nonstop rows, for players whose level isn't known.
    /// Goes back to the first song: call it before anything is selected.
    pub fn without_nonstop(mut self) -> Self {
        self.nonstop = false;
        self.entries = self.build(self.group);
        self.selected = self.first_index();
        self
    }

    /// Lists `picks` (library index, chart index) above Random, top
    /// first, keeping the selected song.
    pub fn set_suggestions(&mut self, picks: Vec<(usize, usize)>) {
        if picks == self.suggestions {
            return;
        }
        let keep = self.selected_song_index();
        let was_first = self.selected == self.first_index();
        let old_order = self.base_order(self.group);
        self.suggestions = picks;
        self.entries = self.build(self.group);
        if was_first {
            self.selected = self.first_index();
        } else {
            self.reselect(keep, &old_order);
        }
    }

    pub fn library(&self) -> &Library {
        &self.lib
    }

    /// Swaps in a new library (songs found by a background scan, or a song
    /// removed because its folder is gone), keeping the style, range, filter
    /// and group. The selected song stays selected; if it is gone the cursor
    /// lands on its neighbour (the next visible song in the old order, else the one before). An
    /// empty wheel that gains songs selects the first one.
    pub fn set_library(&mut self, lib: Library) {
        let keep = self
            .selected_song_index()
            .map(|i| self.lib.songs[i].id.clone());
        let old_order: Vec<String> = self
            .base_order(self.group)
            .into_iter()
            .map(|i| self.lib.songs[i].id.clone())
            .collect();
        let was_empty = song_rows(&self.entries) == 0;
        let group = self.groups[self.group].clone();
        let show_all = self.show_all;
        *self = Wheel::new(lib, self.style, self.range, self.config);
        self.show_all = show_all;
        self.group = self.groups.iter().position(|g| *g == group).unwrap_or(0);
        self.entries = self.build(self.group);
        if self.group != 0 && song_rows(&self.entries) == 0 {
            // The group emptied (its songs were removed): back to ALL.
            self.group = 0;
            self.entries = self.build(0);
        }
        let first = self.first_index();
        let pos_of_id = |w: &Self, id: &str| w.id_index.get(id).and_then(|&i| w.position_of(i));
        self.selected = match keep {
            Some(id) => pos_of_id(self, &id)
                .or_else(|| {
                    let pos = old_order.iter().position(|s| *s == id)?;
                    old_order[pos + 1..]
                        .iter()
                        .chain(old_order[..pos].iter().rev())
                        .find_map(|s| pos_of_id(self, s))
                })
                .unwrap_or(first),
            None if was_empty => first,
            None => self.random_index(),
        };
    }

    pub fn style(&self) -> ChartStyle {
        self.style
    }

    pub fn range(&self) -> DifficultyRange {
        self.range
    }

    /// All groups, in order (some may be empty).
    pub fn groups(&self) -> &[GroupKind] {
        &self.groups
    }

    /// The group being shown.
    pub fn group(&self) -> &GroupKind {
        &self.groups[self.group]
    }

    /// Display name of a group.
    pub fn group_name(&self, g: &GroupKind) -> String {
        match g {
            GroupKind::All => "ALL".into(),
            GroupKind::Favorites => "FAVORITES".into(),
            GroupKind::MostPlayed => "MOST PLAYED".into(),
            GroupKind::RecentlyPlayed => "RECENTLY PLAYED".into(),
            GroupKind::Collection(i) => self
                .lib
                .collections
                .get(*i)
                .map(|c| c.name.clone())
                .unwrap_or_default(),
            GroupKind::Pack(p) => self.short_names.get(p).unwrap_or(p).clone(),
            GroupKind::Parent(p) => p.clone(),
        }
    }

    /// The folder of packs group `g` (a pack) sits in, as a group index.
    pub fn parent_of(&self, g: usize) -> Option<usize> {
        let GroupKind::Pack(p) = self.groups.get(g)? else {
            return None;
        };
        let parent = self.parents.get(p)?;
        self.groups
            .iter()
            .position(|x| matches!(x, GroupKind::Parent(f) if f == parent))
    }

    /// The packs inside folder group `g` (empty unless it is a
    /// [`GroupKind::Parent`]), in list order.
    pub fn subgroups(&self, g: usize) -> Vec<usize> {
        let Some(GroupKind::Parent(f)) = self.groups.get(g) else {
            return Vec::new();
        };
        (0..self.groups.len())
            .filter(|&i| matches!(&self.groups[i], GroupKind::Pack(p) if self.parents.get(p) == Some(f)))
            .collect()
    }

    /// Every song of group `g` that has charts for the style, whatever the
    /// range (what a Nonstop run in that group picks from).
    pub fn group_songs(&self, g: usize) -> Vec<usize> {
        if g >= self.groups.len() {
            return Vec::new();
        }
        self.order(g, None)
    }

    /// Rows of the current group (Random first).
    pub fn entries(&self) -> &[WheelEntry] {
        &self.entries
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn selected(&self) -> WheelEntry {
        self.entries[self.selected]
    }

    /// The selected song and its picked chart, unless Random is selected.
    pub fn selected_song(&self) -> Option<(&SongSummary, &ChartSummary)> {
        match self.selected() {
            WheelEntry::Random | WheelEntry::Nonstop(_) => None,
            WheelEntry::Song { song, chart } | WheelEntry::Suggested { song, chart, .. } => {
                let s = &self.lib.songs[song];
                let c = s.charts.iter().find(|c| c.index == chart)?;
                Some((s, c))
            }
        }
    }

    /// Picks a song for the Random entry from the current group using
    /// `roll` (any random number; reduced modulo the song count).
    /// `allowed` leaves songs out.
    pub fn random_pick(&self, roll: u64, allowed: impl Fn(usize) -> bool) -> Option<WheelEntry> {
        let songs: Vec<WheelEntry> = self
            .entries
            .iter()
            .copied()
            .filter(|e| matches!(e, WheelEntry::Song { song, .. } if allowed(*song)))
            .collect();
        let n = Some(songs.len()).filter(|&n| n > 0)?;
        Some(songs[(roll % n as u64) as usize])
    }

    /// A random song out of those group `g` shows with the current range and
    /// filter, using `roll` as [`random_pick`](Self::random_pick) does.
    /// `playable` leaves songs out; `avoid` is only picked when it is the
    /// one song left.
    pub fn random_in_group(
        &self,
        g: usize,
        roll: u64,
        avoid: Option<usize>,
        playable: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        let mut songs = self.shown_songs(g);
        songs.retain(|&s| playable(s));
        if songs.len() > 1 {
            songs.retain(|&s| Some(s) != avoid);
        }
        let n = Some(songs.len()).filter(|&n| n > 0)?;
        Some(songs[(roll % n as u64) as usize])
    }

    /// Moves the cursor by `delta` rows, wrapping.
    pub fn scroll(&mut self, delta: isize) {
        let n = self.entries.len() as isize;
        self.selected = (self.selected as isize + delta).rem_euclid(n) as usize;
    }

    /// Selects a song by id if it is visible in the current group.
    pub fn select_song(&mut self, id: &str) -> bool {
        let Some(&idx) = self.id_index.get(id) else {
            return false;
        };
        match self.position_of(idx) {
            Some(p) => {
                self.selected = p;
                true
            }
            None => false,
        }
    }

    /// Changes the range, keeping the selected song if still visible, else the
    /// nearest visible neighbour in the group's order.
    pub fn set_range(&mut self, range: DifficultyRange) {
        if range == self.range {
            return;
        }
        let keep = self.selected_song_index();
        let old_order = self.base_order(self.group);
        self.range = range;
        self.entries = self.build(self.group);
        self.reselect(keep, &old_order);
    }

    /// True when the range filter is off (every song listed).
    pub fn show_all(&self) -> bool {
        self.show_all
    }

    /// Turns the range filter off (`true`) or back on, keeping the selected
    /// song if still listed, else the nearest one.
    pub fn set_show_all(&mut self, on: bool) {
        if on == self.show_all {
            return;
        }
        let keep = self.selected_song_index();
        let old_order = self.base_order(self.group);
        self.show_all = on;
        self.entries = self.build(self.group);
        self.reselect(keep, &old_order);
    }

    /// True while a search is listing songs.
    pub fn searching(&self) -> bool {
        self.search.is_some()
    }

    /// Lists the songs matching `query` (every word must appear in the
    /// title, artist or pack), or ends the search with `None`. An empty
    /// query lists every song. Keeps the selected song if it still matches.
    pub fn set_search(&mut self, query: Option<&str>) {
        let terms = query.map(|q| fold(q).split_whitespace().map(String::from).collect());
        if terms == self.search {
            return;
        }
        let keep = self.selected_song_index();
        let old_order = self.base_order(self.group);
        self.search = terms;
        self.entries = self.build(self.group);
        self.reselect(keep, &old_order);
    }

    /// True if `song` (index into the library) is a favourite.
    pub fn is_favorite(&self, song: usize) -> bool {
        self.lib
            .songs
            .get(song)
            .is_some_and(|s| self.lib.favorites.contains(&s.id))
    }

    /// Adds the song `id` to the wheel's favourites or takes it out (the
    /// profile is saved by the caller). In the Favorites group the list
    /// follows; taking out its last song goes back to ALL.
    pub fn set_favorite(&mut self, id: &str, on: bool) {
        let keep = self.selected_song_index();
        let old_order = self.base_order(self.group);
        let changed = if on {
            self.lib.favorites.insert(id.to_string())
        } else {
            self.lib.favorites.remove(id)
        };
        if !changed || self.groups[self.group] != GroupKind::Favorites {
            return;
        }
        self.entries = self.build(self.group);
        if song_rows(&self.entries) == 0 && self.search.is_none() {
            self.group = 0;
            self.entries = self.build(0);
        }
        self.reselect(keep, &old_order);
    }

    /// True if `song` (index into the library) has a chart inside the range.
    pub fn in_range(&self, song: usize) -> bool {
        self.lib
            .songs
            .get(song)
            .is_some_and(|s| pick_chart(&s.charts, self.style, self.range).is_some())
    }

    /// Range up: min, nominal and max + 1.
    pub fn raise_range(&mut self) {
        self.set_range(self.range.shifted(1));
    }

    /// Range down: min, nominal and max - 1 (stops when min is 1).
    pub fn lower_range(&mut self) {
        self.set_range(self.range.shifted(-1));
    }

    /// Next non-empty group (ALL is never empty: it always has Random).
    pub fn next_group(&mut self) {
        self.step_group(1);
    }

    /// Previous non-empty group.
    pub fn prev_group(&mut self) {
        self.step_group(-1);
    }

    /// Index of the group being shown (into [`groups`](Self::groups)).
    pub fn group_index(&self) -> usize {
        self.group
    }

    /// Songs group `g` would show with the current range and filter.
    pub fn group_len(&self, g: usize) -> usize {
        if g >= self.groups.len() {
            return 0;
        }
        song_rows(&self.build(g))
    }

    /// The songs [`Self::group_len`] counts.
    pub fn shown_songs(&self, g: usize) -> Vec<usize> {
        if g >= self.groups.len() {
            return Vec::new();
        }
        self.build(g)
            .into_iter()
            .filter_map(|e| match e {
                WheelEntry::Song { song, .. } => Some(song),
                _ => None,
            })
            .collect()
    }

    /// Songs group `g` holds with the range filter off (the "of N" in
    /// "22 of 30").
    pub fn group_total(&self, g: usize) -> usize {
        if g >= self.groups.len() {
            return 0;
        }
        song_rows(&self.build_with(g, true))
    }

    /// Shows group `g` (ALL, or any non-empty group), keeping the selected
    /// song when it is there. Returns false if it was left unchanged.
    pub fn set_group(&mut self, g: usize) -> bool {
        if g >= self.groups.len() || g == self.group {
            return false;
        }
        let entries = self.build(g);
        if g != 0 && song_rows(&entries) == 0 {
            return false;
        }
        let keep = self.selected_song_index();
        self.group = g;
        self.entries = entries;
        self.selected = keep
            .and_then(|k| self.position_of(k))
            .unwrap_or_else(|| self.first_index());
        true
    }

    fn step_group(&mut self, dir: isize) {
        let n = self.groups.len() as isize;
        let keep = self.selected_song_index();
        let mut g = self.group as isize;
        for _ in 0..n {
            g = (g + dir).rem_euclid(n);
            let entries = self.build(g as usize);
            if g == 0 || song_rows(&entries) > 0 {
                self.group = g as usize;
                self.entries = entries;
                self.selected = keep
                    .and_then(|k| self.position_of(k))
                    .unwrap_or_else(|| self.first_index());
                return;
            }
        }
    }

    fn selected_song_index(&self) -> Option<usize> {
        match self.selected() {
            WheelEntry::Song { song, .. } | WheelEntry::Suggested { song, .. } => Some(song),
            WheelEntry::Random | WheelEntry::Nonstop(_) => None,
        }
    }

    fn position_of(&self, song_idx: usize) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| matches!(e, WheelEntry::Song { song, .. } if *song == song_idx))
    }

    fn reselect(&mut self, keep: Option<usize>, old_order: &[usize]) {
        let Some(k) = keep else {
            self.selected = self.random_index();
            return;
        };
        if let Some(p) = self.position_of(k) {
            self.selected = p;
            return;
        }
        if let Some(pos) = old_order.iter().position(|&s| s == k) {
            for d in 1..old_order.len() {
                let candidates = [pos.checked_add(d), pos.checked_sub(d)];
                for c in candidates.into_iter().flatten() {
                    if let Some(p) = old_order.get(c).and_then(|&s| self.position_of(s)) {
                        self.selected = p;
                        return;
                    }
                }
            }
        }
        self.selected = self.first_index();
    }

    /// Songs of a group before range filtering, in display order.
    fn base_order(&self, group: usize) -> Vec<usize> {
        self.order(group, self.search.as_deref())
    }

    /// [`base_order`](Self::base_order) with the search terms given.
    fn order(&self, group: usize, search: Option<&[String]>) -> Vec<usize> {
        let style = self.style;
        let has_style = |i: &usize| self.lib.songs[*i].has_style(style);
        if let Some(terms) = search {
            return self
                .by_title
                .iter()
                .copied()
                .filter(has_style)
                .filter(|&i| {
                    let s = &self.lib.songs[i];
                    let hay = fold(&format!("{} {} {}", s.title, s.artist, s.pack));
                    terms.iter().all(|t| hay.contains(t.as_str()))
                })
                .collect();
        }
        let ids_to_idx = |ids: &[String]| -> Vec<usize> {
            let mut seen = HashSet::new();
            ids.iter()
                .filter_map(|id| self.id_index.get(id).copied())
                .filter(|i| seen.insert(*i))
                .filter(has_style)
                .collect()
        };
        match &self.groups[group] {
            GroupKind::All => self.by_title.iter().copied().filter(has_style).collect(),
            GroupKind::Favorites => self
                .by_title
                .iter()
                .copied()
                .filter(|&i| self.lib.favorites.contains(&self.lib.songs[i].id))
                .filter(has_style)
                .collect(),
            GroupKind::MostPlayed => {
                let mut v: Vec<(usize, u32)> = self
                    .by_title
                    .iter()
                    .copied()
                    .filter(has_style)
                    .filter_map(|i| {
                        let n = self
                            .lib
                            .play_counts
                            .get(&self.lib.songs[i].id)
                            .copied()
                            .unwrap_or(0);
                        (n > 0).then_some((i, n))
                    })
                    .collect();
                // Stable sort keeps title order within equal counts.
                v.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
                v.into_iter().map(|(i, _)| i).collect()
            }
            GroupKind::RecentlyPlayed => ids_to_idx(&self.lib.recently_played),
            GroupKind::Collection(c) => self
                .lib
                .collections
                .get(*c)
                .map(|c| ids_to_idx(&c.songs))
                .unwrap_or_default(),
            GroupKind::Pack(p) => self
                .by_title
                .iter()
                .copied()
                .filter(|&i| self.pack_group(&self.lib.songs[i].pack) == p)
                .filter(has_style)
                .collect(),
            GroupKind::Parent(f) => self
                .by_title
                .iter()
                .copied()
                .filter(|&i| self.lib.songs[i].parent == *f)
                .filter(has_style)
                .collect(),
        }
    }

    /// The group name a song's pack shows under.
    pub fn pack_group<'a>(&self, pack: &'a str) -> &'a str {
        if self.config.merge_volumes {
            pack_series(pack)
        } else {
            pack
        }
    }

    fn build(&self, group: usize) -> Vec<WheelEntry> {
        self.build_with(group, self.show_all)
    }

    fn build_with(&self, group: usize, show_all: bool) -> Vec<WheelEntry> {
        // A search lists every match, nearest chart when out of range.
        let show_all = show_all || self.search.is_some();
        let limit = match self.groups[group] {
            _ if self.search.is_some() => usize::MAX,
            GroupKind::MostPlayed => self.config.most_played,
            GroupKind::RecentlyPlayed => self.config.recently_played,
            _ => usize::MAX,
        };
        let mut entries: Vec<WheelEntry> = if self.search.is_none() {
            (0..if self.nonstop { NONSTOP_ROWS } else { 0 })
                .map(WheelEntry::Nonstop)
                .chain(
                    self.suggestions
                        .iter()
                        .enumerate()
                        .filter(|(_, (song, _))| *song < self.lib.songs.len())
                        .map(|(slot, &(song, chart))| WheelEntry::Suggested { song, chart, slot }),
                )
                .collect()
        } else {
            Vec::new()
        };
        entries.push(WheelEntry::Random);
        entries.extend(
            self.base_order(group)
                .into_iter()
                .filter_map(|song| {
                    let charts = &self.lib.songs[song].charts;
                    let c = pick_chart(charts, self.style, self.range).or_else(|| {
                        show_all
                            .then(|| nearest_chart(charts, self.style, self.range.nominal()))
                            .flatten()
                    })?;
                    Some(WheelEntry::Song {
                        song,
                        chart: c.index,
                    })
                })
                .take(limit),
        );
        entries
    }
}

/// Detects double taps: two presses of the same action within a window
/// (300 ms by default). Feed every press with its timestamp in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct DoubleTap {
    window: f64,
    last: Option<(Action, f64)>,
}

impl Default for DoubleTap {
    fn default() -> Self {
        Self::new(0.300)
    }
}

impl DoubleTap {
    pub fn new(window_seconds: f64) -> Self {
        Self {
            window: window_seconds,
            last: None,
        }
    }

    /// Feeds a press. Returns the action when this press completes a double
    /// tap; the pair is consumed, so a third quick press starts a new pair.
    pub fn press(&mut self, action: Action, time: f64) -> Option<Action> {
        match self.last {
            Some((a, t)) if a == action && time - t <= self.window && time >= t => {
                self.last = None;
                Some(action)
            }
            _ => {
                self.last = Some((action, time));
                None
            }
        }
    }

    /// Forgets the pending first tap.
    pub fn reset(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn favorites_change_in_place() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            rng(7, 8, 9),
            WheelConfig::default(),
        );
        let at = |w: &Wheel, id: &str| w.library().songs.iter().position(|s| s.id == id).unwrap();
        assert!(w.is_favorite(at(&w, "b")));
        assert!(!w.is_favorite(at(&w, "a")));
        assert!(!w.is_favorite(99));
        // On ALL the list and the selection stay put.
        let before = (w.entries().to_vec(), w.selected_index());
        w.set_favorite("a", true);
        assert!(w.is_favorite(at(&w, "a")));
        assert_eq!((w.entries().to_vec(), w.selected_index()), before);
        // In Favorites a song leaves the list; its neighbour is selected.
        let g = w
            .groups()
            .iter()
            .position(|g| *g == GroupKind::Favorites)
            .unwrap();
        assert!(w.set_group(g));
        assert_eq!(titles(&w), ["?", "a", "b"]);
        assert!(w.select_song("a"));
        w.set_favorite("a", false);
        assert_eq!(titles(&w), ["?", "b"]);
        assert_eq!(w.selected_song().map(|(s, _)| s.id.as_str()), Some("b"));
        // The last one (in range) takes the wheel back to ALL.
        w.set_favorite("b", false);
        assert_eq!(*w.group(), GroupKind::All);
        assert_eq!(w.selected_song().map(|(s, _)| s.id.as_str()), Some("b"));
    }

    #[test]
    fn random_in_group_stays_in_the_group_and_its_filter() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            rng(7, 8, 9),
            WheelConfig::default(),
        );
        for show_all in [false, true] {
            w.set_show_all(show_all);
            for g in 0..w.groups().len() {
                let shown = w.group_len(g);
                let picks: HashSet<usize> = (0..60)
                    .filter_map(|roll| w.random_in_group(g, roll, None, |_| true))
                    .collect();
                // Every song the group shows comes up, and no other.
                assert_eq!(picks.len(), shown);
                let songs = w.group_songs(g);
                assert!(picks.iter().all(|s| songs.contains(s)));
                for &s in &picks {
                    let next = w.random_in_group(g, 0, Some(s), |_| true);
                    // Never the same song twice in a row, unless it's alone.
                    assert_eq!(next == Some(s), shown == 1);
                    assert_ne!(w.random_in_group(g, 0, None, |x| x != s), Some(s));
                }
            }
        }
        assert_eq!(w.random_in_group(99, 0, None, |_| true), None);
    }

    #[test]
    fn suggestions_sit_above_random_and_the_wheel_opens_below_them() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            rng(7, 8, 9),
            WheelConfig::default(),
        );
        let first = w.selected();
        w.set_suggestions(vec![(2, 0), (0, 1)]);
        assert_eq!(titles(&w)[..4], ["+c", "+a", "?", "a"]);
        // Still on the first song, not on a suggestion.
        assert_eq!(w.selected(), first);
        assert_eq!(w.song_count(), 3);
        assert_eq!(w.group_len(0), 3);
        // Up from the first song: Random, then the suggestions.
        w.scroll(-2);
        assert!(matches!(
            w.selected(),
            WheelEntry::Suggested {
                song: 0,
                slot: 1,
                ..
            }
        ));
        assert_eq!(w.selected_song().map(|(s, _)| s.id.as_str()), Some("a"));
        // Random never lands on a suggestion; a search hides them.
        for roll in 0..10 {
            assert!(matches!(
                w.random_pick(roll, |_| true),
                Some(WheelEntry::Song { .. })
            ));
        }
        w.set_search(Some("echo"));
        assert_eq!(titles(&w), ["?", "e"]);
    }

    #[test]
    fn search_lists_every_matching_song_whatever_the_range() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            rng(7, 8, 9),
            WheelConfig::default(),
        );
        let titles = |w: &Wheel| -> Vec<String> {
            w.entries()
                .iter()
                .filter_map(|e| match e {
                    WheelEntry::Song { song, .. } => Some(w.library().songs[*song].title.clone()),
                    WheelEntry::Random | WheelEntry::Suggested { .. } | WheelEntry::Nonstop(_) => {
                        None
                    }
                })
                .collect()
        };
        // Charlie (10 only) is out of range, but a search still finds it.
        w.set_search(Some("CHAR"));
        assert!(w.searching());
        assert_eq!(titles(&w), ["Charlie"]);
        // Every word must match; case and accents don't matter.
        w.set_search(Some("bravó p"));
        assert_eq!(titles(&w), ["bravo"]);
        w.set_search(Some("zzz"));
        assert!(titles(&w).is_empty());
        // Doubles-only songs stay out of a singles search.
        w.set_search(Some(""));
        assert_eq!(titles(&w).len(), 4);
        w.set_search(None);
        assert!(!w.searching());
        assert_eq!(titles(&w), ["Alpha", "bravo", "Echo"]);
        assert_eq!(fold("Beyoncé! (Remix)"), "beyonce   remix ");
    }

    #[test]
    fn a_folder_of_packs_is_a_group_with_subgroups() {
        let mut songs = Vec::new();
        for (id, pack, parent) in [
            ("z1", "ZIv - Summer 2019", "Contests"),
            ("z2", "ZIv - Summer 2019", "Contests"),
            ("z3", "ZIv - Battle 2020", "Contests"),
            ("m", "Middle", ""),
            ("x", "Alpha", ""),
        ] {
            let mut s = song(id, id, &[8]);
            s.pack = pack.into();
            s.parent = parent.into();
            songs.push(s);
        }
        let lib = Library {
            songs,
            ..Library::default()
        };
        let w = Wheel::new(lib, ChartStyle::Single, sym(8), WheelConfig::default());
        let names: Vec<String> = w.groups()[4..].iter().map(|g| w.group_name(g)).collect();
        // A-Z with the folder among the packs, its packs right after it,
        // their shared "ZIv - " dropped.
        assert_eq!(
            names,
            ["Alpha", "Contests", "Battle 2020", "Summer 2019", "Middle"]
        );
        let folder = 5;
        assert_eq!(w.groups()[folder], GroupKind::Parent("Contests".into()));
        assert_eq!(w.subgroups(folder), [6, 7]);
        assert_eq!(w.parent_of(7), Some(folder));
        assert_eq!(w.parent_of(4), None);
        // The folder's own list is every song of its packs.
        let ids = |v: Vec<usize>| -> Vec<String> {
            v.into_iter()
                .map(|i| w.library().songs[i].id.clone())
                .collect()
        };
        assert_eq!(ids(w.group_songs(folder)), ["z1", "z2", "z3"]);
        assert_eq!(ids(w.group_songs(7)), ["z1", "z2"]);
    }

    #[test]
    fn pack_volumes_share_a_series() {
        assert_eq!(pack_series("OutFox Serenity Volume 1"), "OutFox Serenity");
        assert_eq!(pack_series("OutFox Serenity Volume 2.5"), "OutFox Serenity");
        assert_eq!(pack_series("Club Fantastic Season 2"), "Club Fantastic");
        assert_eq!(pack_series("Some Pack - Vol. 3"), "Some Pack");
        assert_eq!(pack_series("Some Pack (Vol 3"), "Some Pack");
        assert_eq!(pack_series("Pack Pt2"), "Pack");
        // Years, plain numbers and words ending in "vol" stay as they are.
        assert_eq!(
            pack_series("ZIv - Z-I-v Summer Contest 2019"),
            "ZIv - Z-I-v Summer Contest 2019"
        );
        assert_eq!(
            pack_series("Tournament of Immortals 4"),
            "Tournament of Immortals 4"
        );
        assert_eq!(pack_series("Arrival 2"), "Arrival 2");
        assert_eq!(pack_series("Volume 1"), "Volume 1");
        assert_eq!(pack_series("Plain Pack"), "Plain Pack");
        assert_eq!(pack_series("Pack Volume 1.2.3"), "Pack Volume 1.2.3");
    }

    use super::*;

    fn chart(index: usize, meter: i32) -> ChartSummary {
        ChartSummary {
            index,
            style: ChartStyle::Single,
            difficulty: Difficulty::Medium,
            meter,
            rating_x10: None,
        }
    }

    fn song(id: &str, title: &str, meters: &[i32]) -> SongSummary {
        SongSummary {
            id: id.into(),
            title: title.into(),
            artist: String::new(),
            pack: "P".into(),
            parent: String::new(),
            charts: meters
                .iter()
                .enumerate()
                .map(|(i, &m)| chart(i, m))
                .collect(),
        }
    }

    fn rng(min: i32, nominal: i32, max: i32) -> DifficultyRange {
        DifficultyRange::new(min, nominal, max).unwrap()
    }

    /// Symmetric 3-wide range around `n`.
    fn sym(n: i32) -> DifficultyRange {
        rng(n - 1, n, n + 1)
    }

    #[test]
    fn range_validation_and_shift() {
        assert_eq!(sym(8).range(), 7..=9);
        assert_eq!(rng(5, 9, 11).range(), 5..=11);
        assert_eq!(
            DifficultyRange::new(5, 4, 6),
            Err(RangeError::Order {
                min: 5,
                nominal: 4,
                max: 6
            })
        );
        assert_eq!(DifficultyRange::new(0, 3, 4), Err(RangeError::Meter(0)));
        assert_eq!(DifficultyRange::new(3, 4, 100), Err(RangeError::Meter(100)));
        assert!(DifficultyRange::new(4, 4, 4).is_ok());
        assert_eq!(DifficultyRange::default(), rng(3, 4, 5));
        // Shifts move all three; clamped so min stays >= 1.
        assert_eq!(rng(5, 9, 11).shifted(1), rng(6, 10, 12));
        assert_eq!(rng(1, 2, 3).shifted(-1), rng(1, 2, 3));
        assert_eq!(rng(2, 4, 5).shifted(-3), rng(1, 3, 4));
        assert_eq!(rng(97, 98, 99).shifted(1), rng(97, 98, 99));
        assert_eq!(rng(7, 9, 11).label(), "7-11");
        assert_eq!(rng(4, 4, 4).label(), "4");
        // serde validates
        let j = serde_json::json!({"min": 5, "nominal": 9, "max": 11});
        let r: DifficultyRange = serde_json::from_value(j).unwrap();
        assert_eq!(r, rng(5, 9, 11));
        let bad = serde_json::json!({"min": 9, "nominal": 5, "max": 11});
        assert!(serde_json::from_value::<DifficultyRange>(bad).is_err());
    }

    #[test]
    fn spec_range_table() {
        let b = rng(7, 8, 9);
        let pick = |m: &[i32]| {
            let s = song("x", "x", m);
            pick_chart(&s.charts, ChartStyle::Single, b).map(|c| c.meter)
        };
        assert_eq!(pick(&[7, 9]), Some(7));
        assert_eq!(pick(&[7, 8]), Some(8));
        assert_eq!(pick(&[8, 9]), Some(8));
        assert_eq!(pick(&[10]), None);
        assert_eq!(pick(&[3, 6, 10, 12]), None);
        assert_eq!(pick(&[9, 12]), Some(9));
    }

    #[test]
    fn range_and_picks_use_the_calculated_rating() {
        // Pack meters 3, 5 and 7, rated 4.4, 5.5 and 3.9.
        let mut s = song("x", "x", &[3, 5, 7]);
        for (c, r) in s.charts.iter_mut().zip([44, 55, 39]) {
            c.rating_x10 = Some(r);
        }
        let pick =
            |s: &SongSummary, b| pick_chart(&s.charts, ChartStyle::Single, b).map(|c| c.meter);
        assert_eq!(pick(&s, rng(2, 4, 5)), Some(7));
        // 5.5 counts as a 6, 4.4 as a 4.
        assert_eq!(pick(&s, rng(5, 5, 5)), None);
        assert_eq!(pick(&s, rng(6, 6, 6)), Some(5));
        // Not rated: the pack's meter.
        s.charts[1].rating_x10 = None;
        assert_eq!(pick(&s, rng(5, 5, 5)), Some(5));
    }

    #[test]
    fn skewed_range() {
        let b = rng(5, 9, 11);
        let pick = |m: &[i32]| {
            let s = song("x", "x", m);
            pick_chart(&s.charts, ChartStyle::Single, b).map(|c| c.meter)
        };
        assert_eq!(pick(&[5]), Some(5));
        assert_eq!(pick(&[12]), None);
        assert_eq!(pick(&[8, 10]), Some(8));
        assert_eq!(pick(&[5, 11]), Some(11));
        assert_eq!(pick(&[4, 6, 13]), Some(6));
        let lib = Library {
            songs: vec![
                song("five", "Five", &[5]),
                song("twelve", "Twelve", &[12]),
                song("both", "Both", &[8, 10]),
            ],
            ..Library::default()
        };
        let w = Wheel::new(lib, ChartStyle::Single, b, WheelConfig::default());
        assert_eq!(titles(&w), vec!["?", "both", "five"]);
    }

    #[test]
    fn pick_respects_style_and_difficulty_tiebreak() {
        let charts = vec![
            ChartSummary {
                index: 0,
                style: ChartStyle::Double,
                difficulty: Difficulty::Hard,
                meter: 8,
                rating_x10: None,
            },
            ChartSummary {
                index: 1,
                style: ChartStyle::Single,
                difficulty: Difficulty::Edit,
                meter: 8,
                rating_x10: None,
            },
            ChartSummary {
                index: 2,
                style: ChartStyle::Single,
                difficulty: Difficulty::Hard,
                meter: 8,
                rating_x10: None,
            },
        ];
        assert_eq!(
            pick_chart(&charts, ChartStyle::Double, sym(8))
                .unwrap()
                .index,
            0
        );
        assert_eq!(
            pick_chart(&charts, ChartStyle::Single, sym(8))
                .unwrap()
                .index,
            2
        );
        assert_eq!(
            ChartStyle::for_mode(PlayMode::TwoPlayerDouble),
            ChartStyle::Double
        );
        assert_eq!(
            ChartStyle::for_mode(PlayMode::ThreePlayer),
            ChartStyle::Single
        );
    }

    fn library() -> Library {
        let mut double = song("d", "Doubles Only", &[]);
        double.charts.push(ChartSummary {
            index: 0,
            style: ChartStyle::Double,
            difficulty: Difficulty::Hard,
            meter: 8,
            rating_x10: None,
        });
        Library {
            songs: vec![
                song("a", "Alpha", &[3, 8]),
                song("b", "bravo", &[9]),
                song("c", "Charlie", &[10]),
                song("e", "Echo", &[7, 12]),
                double,
            ],
            favorites: ["b".to_string(), "c".to_string()].into_iter().collect(),
            play_counts: [
                ("a".to_string(), 5),
                ("b".to_string(), 9),
                ("e".to_string(), 5),
                ("c".to_string(), 50),
            ]
            .into_iter()
            .collect(),
            recently_played: vec!["e".into(), "c".into(), "a".into(), "e".into()],
            collections: vec![Collection {
                name: "Mine".into(),
                songs: vec!["e".into(), "a".into()],
            }],
        }
    }

    fn titles(w: &Wheel) -> Vec<String> {
        w.entries()
            .iter()
            .filter_map(|e| match e {
                WheelEntry::Nonstop(_) => None,
                WheelEntry::Random => Some("?".to_string()),
                WheelEntry::Song { song, .. } => Some(w.library().songs[*song].id.clone()),
                WheelEntry::Suggested { song, .. } => {
                    Some(format!("+{}", w.library().songs[*song].id))
                }
            })
            .collect()
    }

    #[test]
    fn all_group_filters_by_range_and_style() {
        let w = Wheel::new(
            library(),
            ChartStyle::Single,
            sym(8),
            WheelConfig::default(),
        );
        assert_eq!(titles(&w), vec!["?", "a", "b", "e"]);
        // Nonstop rows, Random, then the first song.
        assert_eq!(w.selected_index(), NONSTOP_ROWS as usize + 1);
        let (s, c) = w.selected_song().unwrap();
        assert_eq!((s.id.as_str(), c.meter), ("a", 8));
        let d = Wheel::new(
            library(),
            ChartStyle::Double,
            sym(8),
            WheelConfig::default(),
        );
        assert_eq!(titles(&d), vec!["?", "d"]);
    }

    #[test]
    fn set_library_keeps_selection_and_steps_past_removed_songs() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            sym(8),
            WheelConfig::default(),
        );
        assert!(w.select_song("b"));
        // A song pops in ahead of the selection: still on "b".
        let mut more = library();
        more.songs.insert(0, song("aa", "Aardvark", &[8]));
        w.set_library(more.clone());
        assert_eq!(titles(&w), vec!["?", "aa", "a", "b", "e"]);
        assert_eq!(w.selected_song().unwrap().0.id, "b");
        // "b" is deleted: the cursor moves on to the next song, "e".
        more.songs.retain(|s| s.id != "b");
        w.set_library(more);
        assert_eq!(w.selected_song().unwrap().0.id, "e");
        // An empty wheel that gains songs selects the first one.
        let mut empty = Wheel::new(
            Library::default(),
            ChartStyle::Single,
            sym(8),
            WheelConfig::default(),
        );
        assert_eq!(empty.selected(), WheelEntry::Random);
        empty.set_library(library());
        assert_eq!(empty.selected_song().unwrap().0.id, "a");
        // The group survives a swap.
        w.set_library(library());
        assert!(w.set_group(1));
        w.set_library(library());
        assert_eq!(w.group(), &GroupKind::Favorites);
    }

    #[test]
    fn set_group_jumps_and_skips_empty() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            sym(8),
            WheelConfig::default(),
        );
        assert_eq!(w.group_len(1), 1); // favorites: b only (c out of range)
        assert!(w.set_group(1));
        assert_eq!(w.group(), &GroupKind::Favorites);
        assert_eq!(w.group_index(), 1);
        assert!(!w.set_group(1)); // already there
        assert!(!w.set_group(99));
        assert!(w.set_group(0));
        assert_eq!(w.group(), &GroupKind::All);
    }

    #[test]
    fn groups_and_limits() {
        let cfg = WheelConfig {
            most_played: 2,
            recently_played: 30,
            ..WheelConfig::default()
        };
        let mut w = Wheel::new(library(), ChartStyle::Single, sym(8), cfg);
        assert_eq!(w.group(), &GroupKind::All);
        w.next_group();
        assert_eq!(w.group(), &GroupKind::Favorites);
        assert_eq!(titles(&w), vec!["?", "b"]); // c (10) is out of range
        w.next_group();
        assert_eq!(w.group(), &GroupKind::MostPlayed);
        // c has the most plays but is out of range; N counts in-range songs only.
        assert_eq!(titles(&w), vec!["?", "b", "a"]);
        w.next_group();
        assert_eq!(w.group(), &GroupKind::RecentlyPlayed);
        assert_eq!(titles(&w), vec!["?", "e", "a"]);
        w.next_group();
        assert_eq!(w.group(), &GroupKind::Collection(0));
        assert_eq!(w.group_name(w.group()), "Mine");
        assert_eq!(titles(&w), vec!["?", "e", "a"]);
        w.next_group();
        // Then the packs, A-Z (every test song is in pack "P").
        assert_eq!(w.group(), &GroupKind::Pack("P".into()));
        assert_eq!(w.group_name(w.group()), "P");
        w.next_group();
        assert_eq!(w.group(), &GroupKind::All);
        w.prev_group();
        assert_eq!(w.group(), &GroupKind::Pack("P".into()));
    }

    #[test]
    fn empty_groups_are_skipped() {
        let mut lib = library();
        lib.favorites.clear();
        let mut w = Wheel::new(lib, ChartStyle::Single, sym(8), WheelConfig::default());
        w.next_group();
        assert_eq!(w.group(), &GroupKind::MostPlayed);
    }

    #[test]
    fn range_change_keeps_song_or_nearest() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            sym(8),
            WheelConfig::default(),
        );
        assert!(w.select_song("e"));
        w.raise_range(); // 8-10: a(8), b(9), c(10); e has 7 and 12 → hidden
        assert_eq!(titles(&w), vec!["?", "a", "b", "c"]);
        // e sat after b in title order (a, b, c, e): nearest visible is c.
        assert_eq!(w.selected_song().unwrap().0.id, "c");
        w.lower_range(); // back to 7-9
        assert_eq!(w.range().range(), 7..=9);
        // c hidden again: b and e are both one away in title order; the
        // later neighbour wins ties.
        assert_eq!(w.selected_song().unwrap().0.id, "e");
        assert!(w.select_song("b"));
        w.set_range(sym(9));
        assert_eq!(w.selected_song().unwrap().0.id, "b");
        // Random stays Random.
        w.scroll(w.random_index() as isize - w.selected_index() as isize);
        assert_eq!(w.selected(), WheelEntry::Random);
        w.set_range(sym(4));
        assert_eq!(w.selected(), WheelEntry::Random);
    }

    #[test]
    fn nearest_chart_ignores_range_and_ties_low() {
        let s = song("x", "X", &[3, 5, 7, 12]);
        let near = |n| {
            nearest_chart(&s.charts, ChartStyle::Single, n)
                .unwrap()
                .meter
        };
        assert_eq!(near(4), 3); // 3 and 5 tie: lower wins
        assert_eq!(near(6), 5);
        assert_eq!(near(9), 7);
        assert_eq!(near(11), 12);
        assert!(nearest_chart(&s.charts, ChartStyle::Double, 4).is_none());
        let order: Vec<i32> = charts_by_meter(&s.charts, ChartStyle::Single)
            .iter()
            .map(|c| c.meter)
            .collect();
        assert_eq!(order, [3, 5, 7, 12]);
    }

    #[test]
    fn show_all_lists_everything_and_keeps_selection() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            sym(8),
            WheelConfig::default(),
        );
        assert!(w.select_song("b"));
        w.set_show_all(true);
        assert!(w.show_all());
        assert_eq!(titles(&w), vec!["?", "a", "b", "c", "e"]);
        assert_eq!(w.selected_song().unwrap().0.id, "b");
        assert!(w.select_song("c"));
        // c only has a 10: out of range, picked as the nearest chart.
        assert_eq!(w.selected_song().unwrap().1.meter, 10);
        assert!(!w.in_range(2));
        assert!(w.in_range(0));
        w.set_show_all(false);
        assert_eq!(titles(&w), vec!["?", "a", "b", "e"]);
        // c is hidden again: nearest neighbour in title order.
        assert_eq!(w.selected_song().unwrap().0.id, "e");
    }

    #[test]
    fn scroll_wraps_and_random_pick() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            sym(8),
            WheelConfig::default(),
        );
        // Nonstop x3, Random, a (selected), b, e.
        w.scroll(-5);
        assert_eq!(w.selected_index(), 6);
        w.scroll(1);
        assert_eq!(w.selected(), WheelEntry::Nonstop(0));
        w.scroll(3);
        assert_eq!(w.selected(), WheelEntry::Random);
        assert!(matches!(
            w.random_pick(4, |_| true),
            Some(WheelEntry::Song { .. })
        ));
        let empty = Wheel::new(
            library(),
            ChartStyle::Single,
            sym(30),
            WheelConfig::default(),
        );
        assert_eq!(empty.song_count(), 0);
        assert_eq!(empty.random_pick(1, |_| true), None);
        assert_eq!(w.random_pick(4, |_| false), None);
    }

    #[test]
    fn summary_from_song() {
        let text = "#TITLE:T;#TITLETRANSLIT:TT;#ARTIST:A;\
            #NOTES:dance-single::Hard:9::1000;\
            #NOTES:pump-single::Hard:9::10000;\
            #NOTES:dance-double::Easy:4::10000000;";
        let song = stepcraft_chart::parse_sm(text).unwrap();
        let s = SongSummary::from_song("P/S", "P", &song, true);
        assert_eq!(s.title, "TT");
        assert_eq!(s.charts.len(), 2);
        assert_eq!(s.charts[1].index, 2);
        assert_eq!(s.charts[1].style, ChartStyle::Double);
    }

    #[test]
    fn double_tap_detector() {
        let mut d = DoubleTap::default();
        assert_eq!(d.press(Action::Up, 0.0), None);
        assert_eq!(d.press(Action::Up, 0.25), Some(Action::Up));
        // Consumed: third tap starts over.
        assert_eq!(d.press(Action::Up, 0.4), None);
        assert_eq!(d.press(Action::Up, 0.8), None); // 0.4 s later: too slow
        assert_eq!(d.press(Action::Down, 0.9), None); // different action
        assert_eq!(d.press(Action::Up, 1.0), None);
        assert_eq!(d.press(Action::Up, 1.25), Some(Action::Up));
        let mut custom = DoubleTap::new(0.1);
        custom.press(Action::Down, 0.0);
        assert_eq!(custom.press(Action::Down, 0.2), None);
    }
}
