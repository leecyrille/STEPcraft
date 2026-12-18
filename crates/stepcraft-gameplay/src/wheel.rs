//! Song wheel logic: difficulty band, chart pick, groups and selection.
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

/// Why a band was rejected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BandError {
    #[error("band width {0} is not one of 3, 5, 7, 9, 11")]
    Width(u8),
    #[error("band centre {0} is out of range 1..=99")]
    Center(i32),
}

/// The difficulty band: centre `C` and width `W`; shows meters
/// `C - (W-1)/2 ..= C + (W-1)/2`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "BandRaw", into = "BandRaw")]
pub struct Band {
    center: i32,
    width: u8,
}

#[derive(Serialize, Deserialize)]
struct BandRaw {
    center: i32,
    width: u8,
}

impl TryFrom<BandRaw> for Band {
    type Error = BandError;
    fn try_from(r: BandRaw) -> Result<Self, BandError> {
        Band::new(r.center, r.width)
    }
}

impl From<Band> for BandRaw {
    fn from(b: Band) -> Self {
        BandRaw {
            center: b.center,
            width: b.width,
        }
    }
}

impl Default for Band {
    /// The always-present "1X 3-5" preset band: centre 4, width 3.
    fn default() -> Self {
        Band {
            center: 4,
            width: 3,
        }
    }
}

impl Band {
    /// Allowed widths.
    pub const WIDTHS: [u8; 5] = [3, 5, 7, 9, 11];
    /// Allowed centres.
    pub const CENTERS: RangeInclusive<i32> = 1..=99;

    pub fn new(center: i32, width: u8) -> Result<Self, BandError> {
        if !Self::WIDTHS.contains(&width) {
            return Err(BandError::Width(width));
        }
        if !Self::CENTERS.contains(&center) {
            return Err(BandError::Center(center));
        }
        Ok(Band { center, width })
    }

    pub fn center(self) -> i32 {
        self.center
    }

    pub fn width(self) -> u8 {
        self.width
    }

    /// Lowest meter shown.
    pub fn min(self) -> i32 {
        self.center - self.half()
    }

    /// Highest meter shown.
    pub fn max(self) -> i32 {
        self.center + self.half()
    }

    fn half(self) -> i32 {
        (i32::from(self.width) - 1) / 2
    }

    /// Meters shown.
    pub fn range(self) -> RangeInclusive<i32> {
        self.min()..=self.max()
    }

    pub fn contains(self, meter: i32) -> bool {
        self.range().contains(&meter)
    }

    /// Same width, centre moved by `delta` (clamped to 1..=99).
    pub fn shifted(self, delta: i32) -> Self {
        Band {
            center: (self.center + delta).clamp(*Self::CENTERS.start(), *Self::CENTERS.end()),
            width: self.width,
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
}

/// A song as the wheel sees it (what a song cache would store).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongSummary {
    /// Stable id, e.g. the song folder relative to the library root.
    pub id: String,
    pub title: String,
    pub artist: String,
    pub pack: String,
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

/// The chart to play for a band: a `style` chart with meter in range,
/// smallest `|meter - C|`, ties to the lower meter (then the easier
/// difficulty slot). `None` hides the song.
pub fn pick_chart(charts: &[ChartSummary], style: ChartStyle, band: Band) -> Option<&ChartSummary> {
    charts
        .iter()
        .filter(|c| c.style == style && band.contains(c.meter))
        .min_by_key(|c| ((c.meter - band.center()).abs(), c.meter, c.difficulty))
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
    /// Songs in MOST PLAYED (counting only songs inside the band).
    pub most_played: usize,
    /// Songs in RECENTLY PLAYED (counting only songs inside the band).
    pub recently_played: usize,
}

impl Default for WheelConfig {
    fn default() -> Self {
        Self {
            most_played: 30,
            recently_played: 30,
        }
    }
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
}

/// One wheel row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WheelEntry {
    /// Every group starts with this.
    Random,
    /// `song` indexes [`Library::songs`]; `chart` indexes the song's
    /// `charts` in the simfile ([`ChartSummary::index`]).
    Song { song: usize, chart: usize },
}

/// The song wheel: band filter, groups and the selected entry.
#[derive(Debug, Clone)]
pub struct Wheel {
    lib: Library,
    style: ChartStyle,
    band: Band,
    config: WheelConfig,
    groups: Vec<GroupKind>,
    group: usize,
    entries: Vec<WheelEntry>,
    selected: usize,
    /// Songs sorted by title (indices into `lib.songs`).
    by_title: Vec<usize>,
    id_index: HashMap<String, usize>,
}

impl Wheel {
    /// Opens the wheel on ALL with the first song selected (Random when no
    /// song is visible).
    pub fn new(lib: Library, style: ChartStyle, band: Band, config: WheelConfig) -> Self {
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
        let mut w = Wheel {
            lib,
            style,
            band,
            config,
            groups,
            group: 0,
            entries: Vec::new(),
            selected: 0,
            by_title,
            id_index,
        };
        w.entries = w.build(0);
        w.selected = if w.entries.len() > 1 { 1 } else { 0 };
        w
    }

    pub fn library(&self) -> &Library {
        &self.lib
    }

    pub fn style(&self) -> ChartStyle {
        self.style
    }

    pub fn band(&self) -> Band {
        self.band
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
        }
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
            WheelEntry::Random => None,
            WheelEntry::Song { song, chart } => {
                let s = &self.lib.songs[song];
                let c = s.charts.iter().find(|c| c.index == chart)?;
                Some((s, c))
            }
        }
    }

    /// Picks a song for the Random entry from the current group using
    /// `roll` (any random number; reduced modulo the song count).
    pub fn random_pick(&self, roll: u64) -> Option<WheelEntry> {
        let n = self.entries.len().checked_sub(1).filter(|&n| n > 0)?;
        Some(self.entries[1 + (roll % n as u64) as usize])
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

    /// Changes the band, keeping the selected song if still visible, else the
    /// nearest visible neighbour in the group's order.
    pub fn set_band(&mut self, band: Band) {
        if band == self.band {
            return;
        }
        let keep = self.selected_song_index();
        let old_order = self.base_order(self.group);
        self.band = band;
        self.entries = self.build(self.group);
        self.reselect(keep, &old_order);
    }

    /// Double-tap Up: centre + 1.
    pub fn raise_band(&mut self) {
        self.set_band(self.band.shifted(1));
    }

    /// Double-tap Down: centre - 1.
    pub fn lower_band(&mut self) {
        self.set_band(self.band.shifted(-1));
    }

    /// Next non-empty group (ALL is never empty: it always has Random).
    pub fn next_group(&mut self) {
        self.step_group(1);
    }

    /// Previous non-empty group.
    pub fn prev_group(&mut self) {
        self.step_group(-1);
    }

    fn step_group(&mut self, dir: isize) {
        let n = self.groups.len() as isize;
        let keep = self.selected_song_index();
        let mut g = self.group as isize;
        for _ in 0..n {
            g = (g + dir).rem_euclid(n);
            let entries = self.build(g as usize);
            if g == 0 || entries.len() > 1 {
                self.group = g as usize;
                self.entries = entries;
                self.selected = keep
                    .and_then(|k| self.position_of(k))
                    .unwrap_or(if self.entries.len() > 1 { 1 } else { 0 });
                return;
            }
        }
    }

    fn selected_song_index(&self) -> Option<usize> {
        match self.selected() {
            WheelEntry::Song { song, .. } => Some(song),
            WheelEntry::Random => None,
        }
    }

    fn position_of(&self, song_idx: usize) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| matches!(e, WheelEntry::Song { song, .. } if *song == song_idx))
    }

    fn reselect(&mut self, keep: Option<usize>, old_order: &[usize]) {
        let Some(k) = keep else {
            self.selected = 0;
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
        self.selected = if self.entries.len() > 1 { 1 } else { 0 };
    }

    /// Songs of a group before band filtering, in display order.
    fn base_order(&self, group: usize) -> Vec<usize> {
        let style = self.style;
        let has_style = |i: &usize| self.lib.songs[*i].has_style(style);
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
        }
    }

    fn build(&self, group: usize) -> Vec<WheelEntry> {
        let limit = match self.groups[group] {
            GroupKind::MostPlayed => self.config.most_played,
            GroupKind::RecentlyPlayed => self.config.recently_played,
            _ => usize::MAX,
        };
        let mut entries = vec![WheelEntry::Random];
        entries.extend(
            self.base_order(group)
                .into_iter()
                .filter_map(|song| {
                    let c = pick_chart(&self.lib.songs[song].charts, self.style, self.band)?;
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
    use super::*;

    fn chart(index: usize, meter: i32) -> ChartSummary {
        ChartSummary {
            index,
            style: ChartStyle::Single,
            difficulty: Difficulty::Medium,
            meter,
        }
    }

    fn song(id: &str, title: &str, meters: &[i32]) -> SongSummary {
        SongSummary {
            id: id.into(),
            title: title.into(),
            artist: String::new(),
            pack: "P".into(),
            charts: meters
                .iter()
                .enumerate()
                .map(|(i, &m)| chart(i, m))
                .collect(),
        }
    }

    fn band(c: i32, w: u8) -> Band {
        Band::new(c, w).unwrap()
    }

    #[test]
    fn band_ranges() {
        assert_eq!(band(8, 3).range(), 7..=9);
        assert_eq!(band(4, 3).range(), 3..=5);
        assert_eq!(band(6, 11).range(), 1..=11);
        assert_eq!(Band::new(5, 4), Err(BandError::Width(4)));
        assert_eq!(Band::new(0, 3), Err(BandError::Center(0)));
        assert_eq!(band(1, 3).shifted(-1).center(), 1);
        assert_eq!(Band::default(), band(4, 3));
    }

    #[test]
    fn spec_band_table() {
        let b = band(8, 3); // 7-9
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
    fn pick_respects_style_and_difficulty_tiebreak() {
        let charts = vec![
            ChartSummary {
                index: 0,
                style: ChartStyle::Double,
                difficulty: Difficulty::Hard,
                meter: 8,
            },
            ChartSummary {
                index: 1,
                style: ChartStyle::Single,
                difficulty: Difficulty::Edit,
                meter: 8,
            },
            ChartSummary {
                index: 2,
                style: ChartStyle::Single,
                difficulty: Difficulty::Hard,
                meter: 8,
            },
        ];
        assert_eq!(
            pick_chart(&charts, ChartStyle::Double, band(8, 3))
                .unwrap()
                .index,
            0
        );
        assert_eq!(
            pick_chart(&charts, ChartStyle::Single, band(8, 3))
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
            .map(|e| match e {
                WheelEntry::Random => "?".to_string(),
                WheelEntry::Song { song, .. } => w.library().songs[*song].id.clone(),
            })
            .collect()
    }

    #[test]
    fn all_group_filters_by_band_and_style() {
        let w = Wheel::new(
            library(),
            ChartStyle::Single,
            band(8, 3),
            WheelConfig::default(),
        );
        assert_eq!(titles(&w), vec!["?", "a", "b", "e"]);
        assert_eq!(w.selected_index(), 1);
        let (s, c) = w.selected_song().unwrap();
        assert_eq!((s.id.as_str(), c.meter), ("a", 8));
        let d = Wheel::new(
            library(),
            ChartStyle::Double,
            band(8, 3),
            WheelConfig::default(),
        );
        assert_eq!(titles(&d), vec!["?", "d"]);
    }

    #[test]
    fn groups_and_limits() {
        let cfg = WheelConfig {
            most_played: 2,
            recently_played: 30,
        };
        let mut w = Wheel::new(library(), ChartStyle::Single, band(8, 3), cfg);
        assert_eq!(w.group(), &GroupKind::All);
        w.next_group();
        assert_eq!(w.group(), &GroupKind::Favorites);
        assert_eq!(titles(&w), vec!["?", "b"]); // c (10) is out of band
        w.next_group();
        assert_eq!(w.group(), &GroupKind::MostPlayed);
        // c has the most plays but is out of band; N counts in-band songs only.
        assert_eq!(titles(&w), vec!["?", "b", "a"]);
        w.next_group();
        assert_eq!(w.group(), &GroupKind::RecentlyPlayed);
        assert_eq!(titles(&w), vec!["?", "e", "a"]);
        w.next_group();
        assert_eq!(w.group(), &GroupKind::Collection(0));
        assert_eq!(w.group_name(w.group()), "Mine");
        assert_eq!(titles(&w), vec!["?", "e", "a"]);
        w.next_group();
        assert_eq!(w.group(), &GroupKind::All);
        w.prev_group();
        assert_eq!(w.group(), &GroupKind::Collection(0));
    }

    #[test]
    fn empty_groups_are_skipped() {
        let mut lib = library();
        lib.favorites.clear();
        let mut w = Wheel::new(lib, ChartStyle::Single, band(8, 3), WheelConfig::default());
        w.next_group();
        assert_eq!(w.group(), &GroupKind::MostPlayed);
    }

    #[test]
    fn band_change_keeps_song_or_nearest() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            band(8, 3),
            WheelConfig::default(),
        );
        assert!(w.select_song("e"));
        w.raise_band(); // 8-10: a(8), b(9), c(10); e has 7 and 12 → hidden
        assert_eq!(titles(&w), vec!["?", "a", "b", "c"]);
        // e sat after b in title order (a, b, c, e): nearest visible is c.
        assert_eq!(w.selected_song().unwrap().0.id, "c");
        w.lower_band(); // back to 7-9
        assert_eq!(w.band().range(), 7..=9);
        // c hidden again: b and e are both one away in title order; the
        // later neighbour wins ties.
        assert_eq!(w.selected_song().unwrap().0.id, "e");
        assert!(w.select_song("b"));
        w.set_band(band(9, 3));
        assert_eq!(w.selected_song().unwrap().0.id, "b");
        // Random stays Random.
        w.scroll(-(w.selected_index() as isize));
        assert_eq!(w.selected(), WheelEntry::Random);
        w.set_band(band(4, 3));
        assert_eq!(w.selected(), WheelEntry::Random);
    }

    #[test]
    fn scroll_wraps_and_random_pick() {
        let mut w = Wheel::new(
            library(),
            ChartStyle::Single,
            band(8, 3),
            WheelConfig::default(),
        );
        w.scroll(-2);
        assert_eq!(w.selected_index(), 3);
        w.scroll(1);
        assert_eq!(w.selected(), WheelEntry::Random);
        assert!(matches!(w.random_pick(4), Some(WheelEntry::Song { .. })));
        let empty = Wheel::new(
            library(),
            ChartStyle::Single,
            band(30, 3),
            WheelConfig::default(),
        );
        assert_eq!(empty.entries().len(), 1);
        assert_eq!(empty.random_pick(1), None);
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
