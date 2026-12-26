//! Up Next on the results screen: four songs to play next, labelled by how
//! they fit the most advanced player (Lee, Dec 20): Comfy, Solid, Solid,
//! Spicy.
//!
//! A player's rating `m` is their learned skill ([`Aim`]), for profiles with
//! a fixed range too (Lee, Dec 25: songs called Solid must feel like it);
//! until 5 songs have taught it, their preset's nominal level. The fit bands are the agreed offsets from the rating
//! (docs/SPEC.md "Results"): Comfy `[m-3.5, m-1.5)`, Solid `[m-1.5, m+0.5)`,
//! Spicy `[m+0.5, m+2.5)`. A chart's level is StepStream's rating, else the
//! pack's meter ([`ChartSummary::pick_x10`]); levels here are in tenths.
//!
//! Picks aim at the most advanced player. Everyone else gets the chart in
//! their own range closest to their nominal, else the closest chart no
//! harder than their max ("a looser band that may go easier"). A song that
//! would be a Long Shot for any player (their chart 3+ levels over their
//! rating) is never suggested; Spicy is fine (Lee, Dec 20). Songs where
//! every player has a chart in range come first. A song already played
//! this session (or just now) is never suggested. When no song has a chart
//! in a band, the nearest chart outside it is used, so the top player plays
//! down (or up) a little rather than the tile staying empty.

use std::collections::HashSet;

use super::wheel::preset_range;
use stepcraft_config::Launcher;
use stepcraft_gameplay::skill::Skill;
use stepcraft_gameplay::{
    charts_by_meter, nearest_chart, pick_chart, ChartStyle, ChartSummary, DifficultyRange,
    SongSummary,
};

/// How a song fits the most advanced player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Comfy,
    Solid,
    Spicy,
}

impl Fit {
    /// The fit's colour (tile headers, wheel suggestion tags).
    pub fn color(self) -> stepcraft_render::Color {
        use stepcraft_render::Color;
        match self {
            Fit::Comfy => Color::hex(0x3FD4E8),
            Fit::Solid => Color::hex(0x5BE37A),
            Fit::Spicy => Color::hex(0xFF8A3D),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Fit::Comfy => "COMFY",
            Fit::Solid => "SOLID",
            Fit::Spicy => "SPICY",
        }
    }

    /// The band as offsets from the rating in tenths, `[lo, hi)`.
    fn band(self) -> (i32, i32) {
        match self {
            Fit::Comfy => (-35, -15),
            Fit::Solid => (-15, 5),
            Fit::Spicy => (5, 25),
        }
    }

    /// Inside the band, the offset in tenths tried first (Comfy -2, Solid 0,
    /// Spicy +1).
    fn preferred(self) -> i32 {
        match self {
            Fit::Comfy => -20,
            Fit::Solid => 0,
            Fit::Spicy => 10,
        }
    }
}

/// The four tiles, left to right.
pub const SLOTS: [Fit; 4] = [Fit::Comfy, Fit::Solid, Fit::Solid, Fit::Spicy];

/// One recommended song.
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub fit: Fit,
    /// Index into the song list.
    pub song: usize,
    /// Simfile chart index per player (P1 first).
    pub charts: Vec<usize>,
}

/// What to pick for one player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aim {
    /// Their rating, in tenths.
    pub x10: i32,
    /// The levels that suit them when the song is picked for someone else.
    pub range: DifficultyRange,
    /// A Guest: songs are picked for the others.
    pub guest: bool,
}

impl From<DifficultyRange> for Aim {
    fn from(range: DifficultyRange) -> Self {
        Aim {
            x10: range.nominal() * 10,
            range,
            guest: false,
        }
    }
}

impl Aim {
    /// For a player on preset `l`; see [`Aim::new`].
    pub fn of(l: &Launcher, skill: Option<&Skill>, shift: i32) -> Self {
        Aim {
            guest: l.guest(),
            ..Aim::new(skill, preset_range(l), shift)
        }
    }

    /// From the learned skill once it knows the player, else their preset's
    /// range; `shift` levels up (the wheel's range shift).
    pub fn new(skill: Option<&Skill>, preset: DifficultyRange, shift: i32) -> Self {
        let learned = skill.filter(|s| !s.learning()).and_then(|s| {
            let (min, nominal, max) = s.range();
            Some(Aim {
                x10: (s.overall * 10.0).round() as i32,
                range: DifficultyRange::new(min, nominal, max).ok()?,
                guest: false,
            })
        });
        let aim = learned.unwrap_or_else(|| preset.into());
        Aim {
            x10: aim.x10 + shift * 10,
            range: aim.range.shifted(shift),
            guest: false,
        }
    }
}

/// The player Up Next aims at: the highest rating, then the highest max,
/// Guests last.
pub fn most_advanced(aims: &[Aim]) -> usize {
    (0..aims.len())
        .max_by_key(|&p| {
            (
                !aims[p].guest,
                aims[p].x10,
                aims[p].range.max(),
                std::cmp::Reverse(p),
            )
        })
        .unwrap_or(0)
}

/// How far level `x10` lies outside `[lo, hi)` around rating `m`, all in tenths (0
/// inside; half a level more on the harder side).
fn band_distance(x10: i32, m: i32, (lo, hi): (i32, i32)) -> i32 {
    let d = x10 - m;
    if d < lo {
        lo - d
    } else if d >= hi {
        d - hi + 5
    } else {
        0
    }
}

/// The top player's chart for a fit on one song: how far outside the band
/// it is, how far from the band's preferred level, its index and level (all
/// levels in tenths).
fn top_chart(
    charts: &[ChartSummary],
    style: ChartStyle,
    m: i32,
    fit: Fit,
) -> Option<(i32, i32, usize, i32)> {
    charts
        .iter()
        .filter(|c| c.style == style)
        .map(|c| {
            let x10 = c.pick_x10();
            let dist = band_distance(x10, m, fit.band());
            let pref = (x10 - m - fit.preferred()).abs();
            (dist, pref, x10, c.difficulty, c.index)
        })
        .min_by_key(|&(dist, pref, x10, difficulty, _)| (dist, pref, x10, difficulty))
        .map(|(dist, pref, x10, _, index)| (dist, pref, index, x10))
}

/// The fit level `x10` has for rating `m`, both in tenths (`None` below Comfy or above Spicy:
/// Snooze and Long Shot aren't suggested).
pub fn fit_of(x10: i32, m: i32) -> Option<Fit> {
    let d = x10 - m;
    [Fit::Comfy, Fit::Solid, Fit::Spicy].into_iter().find(|f| {
        let (lo, hi) = f.band();
        d >= lo && d < hi
    })
}

/// A Long Shot: `[m+2.5, ...)`, harder than Spicy (both in tenths).
pub fn is_long_shot(x10: i32, m: i32) -> bool {
    x10 - m >= Fit::Spicy.band().1
}

/// How far outside its band (in tenths of a level) a tile's song may be when songs run
/// low. The tile is labelled with the fit its chart really has.
const MAX_OUTSIDE: i32 = 10;

/// Player chart for someone other than the top player: in their range
/// closest to their nominal (true = in range), else the closest chart no
/// harder than their max, else the closest at all.
pub fn other_chart(
    charts: &[ChartSummary],
    style: ChartStyle,
    range: DifficultyRange,
) -> Option<(usize, bool)> {
    if let Some(c) = pick_chart(charts, style, range) {
        return Some((c.index, true));
    }
    let easier = charts
        .iter()
        .filter(|c| c.style == style && c.pick_level() <= range.max())
        .min_by_key(|c| {
            let x10 = c.pick_x10();
            ((x10 - range.nominal() * 10).abs(), x10, c.difficulty)
        });
    easier
        .or_else(|| nearest_chart(charts, style, range.nominal()))
        .map(|c| (c.index, false))
}

/// A cheap stable hash for shuffling candidates (same seed, same order).
fn mix(seed: u64, song: usize) -> u64 {
    let mut x = seed ^ (song as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x
}

/// Picks the four Up Next songs (fewer when the library runs out).
/// `skip` holds song ids not to suggest; `seed` shuffles songs that fit
/// equally well.
pub fn recommend<'a, I>(
    songs: I,
    style: ChartStyle,
    aims: &[Aim],
    skip: &HashSet<&str>,
    seed: u64,
) -> Vec<Pick>
where
    I: IntoIterator<Item = &'a SongSummary> + Clone,
{
    // Only Guests: nobody's level is known, so they pick for themselves.
    if aims.iter().all(|a| a.guest) {
        return Vec::new();
    }
    let top = most_advanced(aims);
    let m = aims[top].x10;
    type Key = (i32, bool, i32, u64);
    type Cand = (Key, usize, Vec<usize>, i32);
    // Every song that could fill each slot, best first.
    let mut cands: Vec<Vec<Cand>> = SLOTS
        .iter()
        .map(|&fit| {
            let mut v: Vec<_> = songs
                .clone()
                .into_iter()
                .enumerate()
                .filter(|(_, s)| !skip.contains(s.id.as_str()))
                .filter_map(|(i, s)| {
                    let (dist, pref, chart, x10) = top_chart(&s.charts, style, m, fit)?;
                    if dist > MAX_OUTSIDE || fit_of(x10, m).is_none() {
                        return None;
                    }
                    let mut charts = Vec::with_capacity(aims.len());
                    let mut fits_all = true;
                    for (p, a) in aims.iter().enumerate() {
                        if p == top {
                            charts.push(chart);
                        } else {
                            let (c, ok) = other_chart(&s.charts, style, a.range)?;
                            // Never a Long Shot for anyone (Lee, Dec 20);
                            // Spicy is fine.
                            let other = s.charts.iter().find(|x| x.index == c)?.pick_x10();
                            // A Guest's level isn't known.
                            if !a.guest && is_long_shot(other, a.x10) {
                                return None;
                            }
                            fits_all &= ok;
                            charts.push(c);
                        }
                    }
                    // In the band first, then songs that fit everyone, then
                    // the band's preferred level, then the shuffle. Distances
                    // go in half and whole levels, so that the shuffle still
                    // has songs to choose from.
                    let key = ((dist + 4) / 5, !fits_all, (pref + 5) / 10, mix(seed, i));
                    Some((key, i, charts, x10))
                })
                .collect();
            v.sort_by_key(|c| c.0);
            v
        })
        .collect();
    // Slots with songs in their band pick first, the scarcest first, so a
    // song that is the only Spicy one isn't used up as a Comfy; slots that
    // have to reach outside their band pick last.
    let mut order: Vec<usize> = (0..SLOTS.len()).collect();
    order.sort_by_key(|&k| {
        let inside = cands[k].iter().filter(|c| c.0 .0 == 0).count();
        (inside == 0, inside)
    });
    let mut used: HashSet<usize> = HashSet::new();
    let mut out: Vec<(usize, i32, Pick)> = Vec::new();
    for k in order {
        let Some(pos) = cands[k].iter().position(|c| !used.contains(&c.1)) else {
            continue;
        };
        let (_, song, charts, x10) = cands[k].swap_remove(pos);
        used.insert(song);
        let fit = fit_of(x10, m).unwrap_or(SLOTS[k]);
        out.push((k, x10, Pick { fit, song, charts }));
    }
    // Left to right: Comfy to Spicy, easier first.
    out.sort_by_key(|(k, x10, p)| (p.fit as u8, *x10, *k));
    out.into_iter().map(|(_, _, p)| p).collect()
}

/// [`recommend`] out of the songs `from` only (indices into `songs`), such
/// as a pack's. The picks index `songs`.
pub fn recommend_from(
    songs: &[SongSummary],
    from: &[usize],
    style: ChartStyle,
    aims: &[Aim],
    skip: &HashSet<&str>,
    seed: u64,
) -> Vec<Pick> {
    let mut picks = recommend(from.iter().map(|&i| &songs[i]), style, aims, skip, seed);
    for p in &mut picks {
        p.song = from[p.song];
    }
    picks
}

/// Steps player chart `current` up (`dir` 1) or down (-1) through the
/// song's charts of `style`, easiest first. `None` at either end.
pub fn step_chart(
    charts: &[ChartSummary],
    style: ChartStyle,
    current: usize,
    dir: isize,
) -> Option<usize> {
    let list = charts_by_meter(charts, style);
    let i = list.iter().position(|c| c.index == current)?;
    let j = i as isize + dir;
    if j < 0 || j as usize >= list.len() {
        return None;
    }
    Some(list[j as usize].index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_chart::Difficulty;

    fn song(id: &str, meters: &[i32]) -> SongSummary {
        let slots = [
            Difficulty::Beginner,
            Difficulty::Easy,
            Difficulty::Medium,
            Difficulty::Hard,
            Difficulty::Challenge,
        ];
        SongSummary {
            id: id.into(),
            title: id.into(),
            artist: String::new(),
            pack: String::new(),
            parent: String::new(),
            charts: meters
                .iter()
                .enumerate()
                .map(|(i, &m)| ChartSummary {
                    index: i,
                    style: ChartStyle::Single,
                    difficulty: slots[i.min(4)],
                    meter: m,
                    rating_x10: None,
                })
                .collect(),
        }
    }

    fn range(min: i32, nom: i32, max: i32) -> DifficultyRange {
        DifficultyRange::new(min, nom, max).unwrap()
    }

    fn meter(s: &SongSummary, chart: usize) -> i32 {
        s.charts[chart].meter
    }

    #[test]
    fn solo_bands_follow_the_rating() {
        // Rating 9: Comfy 6-7, Solid 8-9, Spicy 10-11.
        let songs = vec![
            song("a", &[3, 7]),
            song("b", &[4, 9]),
            song("c", &[5, 8]),
            song("d", &[6, 10]),
            song("e", &[2, 13]),
        ];
        let picks = recommend(
            &songs,
            ChartStyle::Single,
            &[range(7, 9, 11).into()],
            &HashSet::new(),
            1,
        );
        assert_eq!(picks.len(), 4);
        let fits: Vec<Fit> = picks.iter().map(|p| p.fit).collect();
        assert_eq!(fits, SLOTS);
        let m: Vec<i32> = picks
            .iter()
            .map(|p| meter(&songs[p.song], p.charts[0]))
            .collect();
        assert!((6..=7).contains(&m[0]), "{m:?}");
        assert!((8..=9).contains(&m[1]) && (8..=9).contains(&m[2]), "{m:?}");
        assert_eq!(m[3], 10, "{m:?}");
        // Two different Solid songs.
        assert_ne!(picks[1].song, picks[2].song);
    }

    #[test]
    fn picks_from_some_songs_never_leave_them() {
        // Every song fits a 9, but only three are in the open pack.
        let songs: Vec<SongSummary> = (0..20).map(|i| song(&i.to_string(), &[7, 9, 10])).collect();
        let from = [17, 4, 11];
        for seed in 0..20 {
            let picks = recommend_from(
                &songs,
                &from,
                ChartStyle::Single,
                &[range(7, 9, 11).into()],
                &HashSet::new(),
                seed,
            );
            let mut got: Vec<usize> = picks.iter().map(|p| p.song).collect();
            got.sort_unstable();
            assert_eq!(got, [4, 11, 17], "seed {seed}");
        }
        // Skipped songs aren't made up for from outside.
        let skip: HashSet<&str> = ["4", "11", "17"].into_iter().collect();
        let aims = [range(7, 9, 11).into()];
        assert!(recommend_from(&songs, &from, ChartStyle::Single, &aims, &skip, 0).is_empty());
    }

    #[test]
    fn it_goes_by_the_skill_learned_whatever_the_preset_says() {
        // Set to 11, but playing like an 8.7.
        let preset = range(8, 11, 14);
        let mut skill = Skill::starting(8.7);
        assert_eq!(Aim::new(Some(&skill), preset, 0).x10, 110, "still new");
        skill.songs = 30;
        let aim = Aim::new(Some(&skill), preset, 0);
        assert_eq!(aim.x10, 87);
        assert_eq!(aim.range.nominal(), 9);
        assert_eq!(Aim::new(Some(&skill), preset, 1).x10, 97);
        assert_eq!(Aim::new(None, preset, 0), preset.into());
        let mut songs = vec![song("a", &[10]), song("b", &[9])];
        songs[0].charts[0].rating_x10 = Some(108);
        let picks = recommend(&songs, ChartStyle::Single, &[aim], &HashSet::new(), 0);
        let got: Vec<_> = picks.iter().map(|p| (p.song, p.fit)).collect();
        assert_eq!(got, [(1, Fit::Solid), (0, Fit::Spicy)]);
    }

    #[test]
    fn played_songs_are_skipped() {
        let songs = vec![song("a", &[9]), song("b", &[9]), song("c", &[9])];
        let skip: HashSet<&str> = ["a", "b"].into_iter().collect();
        let picks = recommend(
            &songs,
            ChartStyle::Single,
            &[range(7, 9, 11).into()],
            &skip,
            3,
        );
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].song, 2);
    }

    #[test]
    fn aims_at_the_most_advanced_player() {
        // P1 is the kid (nominal 3), P2 rates 9. Solid aims at P2's 8-9;
        // P1 gets their own range's chart.
        let songs = vec![song("x", &[2, 3, 9]), song("y", &[1, 12])];
        let ranges = [range(2, 3, 4).into(), range(7, 9, 11).into()];
        assert_eq!(most_advanced(&ranges), 1);
        let picks = recommend(&songs, ChartStyle::Single, &ranges, &HashSet::new(), 0);
        let solid = picks.iter().find(|p| p.fit == Fit::Solid).unwrap();
        assert_eq!(solid.song, 0);
        assert_eq!(meter(&songs[0], solid.charts[0]), 3);
        assert_eq!(meter(&songs[0], solid.charts[1]), 9);
    }

    #[test]
    fn lower_players_may_go_easier() {
        // Nothing in P1's range 5-7: they get the closest chart under 7.
        let s = song("x", &[2, 9]);
        let (c, ok) = other_chart(&s.charts, ChartStyle::Single, range(5, 6, 7)).unwrap();
        assert!(!ok);
        assert_eq!(meter(&s, c), 2);
    }

    #[test]
    fn songs_that_fit_everyone_come_first() {
        let songs = vec![song("only-top", &[1, 9]), song("both", &[3, 9])];
        let ranges = [range(2, 3, 4).into(), range(7, 9, 11).into()];
        for seed in 0..8 {
            let picks = recommend(&songs, ChartStyle::Single, &ranges, &HashSet::new(), seed);
            assert_eq!(picks[0].fit, Fit::Solid, "no Comfy song here");
            assert_eq!(picks[0].song, 1, "seed {seed}");
        }
    }

    #[test]
    fn runs_low_plays_down_a_little() {
        // Rating 9 and only 8s and 7s left: the Solid tiles get the 8 and a 7
        // (labelled Comfy, as it is), nothing is called Spicy.
        let songs = vec![song("a", &[8]), song("b", &[7]), song("c", &[7])];
        let picks = recommend(
            &songs,
            ChartStyle::Single,
            &[range(7, 9, 11).into()],
            &HashSet::new(),
            0,
        );
        assert_eq!(picks.len(), 3);
        assert!(picks.iter().all(|p| p.fit != Fit::Spicy));
        assert_eq!(picks.iter().filter(|p| p.fit == Fit::Solid).count(), 1);
        // A 12 is a Long Shot for a 9: never suggested.
        let picks = recommend(
            &[song("x", &[12])],
            ChartStyle::Single,
            &[range(7, 9, 11).into()],
            &HashSet::new(),
            0,
        );
        assert!(picks.is_empty());
    }

    #[test]
    fn never_a_long_shot_for_the_weakest() {
        // The kid rates 3. Song "hard" has only a 9 and a 7 (Long Shots for
        // them); "ok" has a 5 for them (Spicy, allowed) and a 9.
        let songs = vec![song("hard", &[7, 9]), song("ok", &[5, 9])];
        let ranges = [range(2, 3, 4).into(), range(7, 9, 11).into()];
        let picks = recommend(&songs, ChartStyle::Single, &ranges, &HashSet::new(), 0);
        assert_eq!(picks.len(), 1);
        assert_eq!(picks[0].song, 1);
        assert_eq!(meter(&songs[1], picks[0].charts[0]), 5);
    }

    #[test]
    fn picks_go_by_the_calculated_rating() {
        // The packs say 9 and 6, StepStream says 6.8 and 9.2: for a 9 the
        // first is Comfy and the second Solid. Unrated charts use the meter.
        let mut songs = vec![song("a", &[9]), song("b", &[6]), song("c", &[10])];
        songs[0].charts[0].rating_x10 = Some(68);
        songs[1].charts[0].rating_x10 = Some(92);
        let picks = recommend(
            &songs,
            ChartStyle::Single,
            &[range(7, 9, 11).into()],
            &HashSet::new(),
            0,
        );
        let got: Vec<_> = picks.iter().map(|p| (p.song, p.fit)).collect();
        assert_eq!(got, [(0, Fit::Comfy), (1, Fit::Solid), (2, Fit::Spicy)]);
        // Easy by the pack's number, a Long Shot by the rating: left out.
        songs[1].charts[0].rating_x10 = Some(115);
        let picks = recommend(
            &songs[1..2],
            ChartStyle::Single,
            &[range(7, 9, 11).into()],
            &HashSet::new(),
            0,
        );
        assert!(picks.is_empty());
    }

    #[test]
    fn stepping_charts() {
        let s = song("x", &[3, 5, 8]);
        assert_eq!(step_chart(&s.charts, ChartStyle::Single, 1, 1), Some(2));
        assert_eq!(step_chart(&s.charts, ChartStyle::Single, 1, -1), Some(0));
        assert_eq!(step_chart(&s.charts, ChartStyle::Single, 2, 1), None);
    }
}
