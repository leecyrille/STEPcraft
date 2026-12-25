//! Visualizer quality: the size projectM renders at, and what happens to
//! MilkDrop presets that are too heavy for this machine.
//!
//! # Why it works this way (decided with Lee, Dec 2026)
//!
//! - **Gameplay is never degraded.** Only the visualizer gives way. Notes,
//!   judgments, input and audio timing keep their full quality and rate;
//!   the backdrop is decoration and the game is the point.
//! - **A frame budget with lots of headroom.** A projectM frame may use at
//!   most [`BUDGET_SHARE`] of one frame period at the target frame rate
//!   (Settings > Display "Target frame rate", by default the display's
//!   refresh rate): about 5.6 ms at 60 fps, 2.8 ms at 120. GPUs don't
//!   interleave work from two contexts finely, so one long projectM frame
//!   delays the game's next frame; the share is per projectM frame, not
//!   per second, and the rest of the period is the game's.
//! - **Its own resolution, up to the display's (Lee, Dec 24 2026: "I want
//!   the UI and visualizer resolutions separated so you can keep everything
//!   crisp").** The interface always draws at the display's resolution; the
//!   visualizer at the largest size this machine can afford at the target
//!   frame rate, up to the display's. (It used to stop at 1080p.)
//! - **Above 1080p only when measured here.** Frames travel from OpenGL
//!   through main memory to the game's renderer and back to the same GPU: a
//!   4K one is 33 MB each way, whatever the preset. That time grows with the
//!   pixels even where projectM's own doesn't, so the benchmark measures it
//!   per size ([`CostModel::transfer`]) and Auto goes above 1080p only where
//!   copying a frame out fits in the same budget as drawing it. Without a
//!   benchmark Auto stays at 1080p or below. Lee's RTX 2080 Ti at 144 Hz
//!   (Dec 24 2026, budget 2.3 ms): 0.8 ms at 1080p, 1.3 at 1440p, 2.8 at
//!   4K, so Auto picks 1440p. Forced to 4K a song still held 144 fps, but
//!   8 of the 20 or so presets shown went over budget and were drawn
//!   every other frame (4 at 1440p, 2 at 1080p): sharper, less smooth.
//! - **Heavy presets first, resolution second (the 30% rule).** Heavy
//!   presets are a small minority, so when only a few blow the budget it is
//!   better to treat those few than to make every preset blurrier. When more
//!   than [`MAX_HEAVY_SHARE`] (30%) of the presets are too heavy at a size,
//!   the machine is simply slow for that size: drop to the next size
//!   (from the display's down to 540p) before touching presets.
//! - **What we measured (Lee's RTX 2080 Ti, projectM 4.2, Dec 24 2026, all
//!   9,795 presets of Cream of the Crop at 540p, plus 600 of them at 720p
//!   and 1080p).** The median preset costs 0.36 ms a frame; 2.2% go over the
//!   60 fps budget (5.6 ms) and 3.2% over the 120 fps one (2.8 ms); only
//!   0.3% are over twice the 60 fps budget, and the worst take about 32 ms.
//!   (projectM 4.1.8: 9.7%, 14.6% and 1.1%.) So far below 30% at any common
//!   target: the heavy few get treated and the size stays. On a fast GPU
//!   size matters little anyway: going from 540p to 1080p (4x the pixels)
//!   costs the median preset only 1.6x (0.15 ms), and the
//!   heaviest ones nothing (their cost is per-vertex and per-shape work
//!   that doesn't grow with pixels), so a smaller size couldn't fix them. A
//!   slow, fill-rate-bound GPU gains more from a smaller size, which the
//!   calibration measures per size.
//! - **Lighten before dropping.** A heavy preset is first shown as a lite
//!   version: drawn every other frame (30 fps at 60), at one size smaller
//!   when that is cheaper here. Every other frame halves its load on the
//!   GPU; projectM's frame is many small draw calls, which the GPU can
//!   interleave with the game's, so the average load is what counts as
//!   long as one frame isn't longer than two budgets (2/3 of a frame
//!   period). It is left out only if even the lite version misses that.
//!   Nothing edits the preset files (their licences vary); lite is just
//!   how they're drawn.
//! - **Measured, not guessed.** Costs come from three places, best first:
//!   what this machine measured while showing a preset (GPU timer queries,
//!   kept in `<config>/visualizer-costs.json`), the reference table scaled by
//!   this machine's calibration (the optional benchmark, offered on the
//!   first run and again when the GPU or display changes), and the reference
//!   table as it is. A preset nobody has measured is shown normally until it
//!   has been.
//! - **Manual overrides stay.** Settings > Display can pin the resolution
//!   or keep every preset; the low frame rate warning in songs works either
//!   way, so a choice that's too heavy shows itself.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use stepcraft_config::{HeavyPresets, VisualizerResolution};

/// Share of one frame period a projectM frame may take.
pub const BUDGET_SHARE: f32 = 1.0 / 3.0;
/// Which measurement of the presets the shipped reference table is. Bump it
/// whenever the table is measured again for another projectM: costs and
/// factors measured with the old one no longer fit and start over.
/// 1 (or missing): projectM 4.1.8. 2: projectM 4.2 (Dec 2026).
pub const COST_TABLE: u32 = 2;
/// More presets than this too heavy at a size: use a smaller size.
pub const MAX_HEAVY_SHARE: f32 = 0.30;

/// Render sizes, largest first. `P360` is only used for lite presets at 540p.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Res {
    #[serde(rename = "2160p")]
    P2160,
    #[serde(rename = "1440p")]
    P1440,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "540p")]
    P540,
    #[serde(rename = "360p")]
    P360,
}

impl Res {
    pub const ALL: [Res; 6] = [
        Res::P2160,
        Res::P1440,
        Res::P1080,
        Res::P720,
        Res::P540,
        Res::P360,
    ];

    pub fn size(self) -> [u32; 2] {
        match self {
            Res::P2160 => [3840, 2160],
            Res::P1440 => [2560, 1440],
            Res::P1080 => [1920, 1080],
            Res::P720 => [1280, 720],
            Res::P540 => [960, 540],
            Res::P360 => [640, 360],
        }
    }

    /// The largest size worth rendering for a window `height` pixels tall
    /// (never above the window, but at least 540p).
    pub fn largest_for(height: u32) -> Res {
        [Res::P2160, Res::P1440, Res::P1080, Res::P720]
            .into_iter()
            .find(|r| r.size()[1] <= height)
            .unwrap_or(Res::P540)
    }

    /// The sizes a full preset may be drawn at, from `self` down.
    pub fn and_smaller(self) -> impl Iterator<Item = Res> {
        Res::ALL
            .into_iter()
            .filter(move |r| *r >= self && *r != Res::P360)
    }

    /// The size a setting pins, if it does.
    pub fn pinned(setting: VisualizerResolution) -> Option<Res> {
        match setting {
            VisualizerResolution::Auto => None,
            VisualizerResolution::P2160 => Some(Res::P2160),
            VisualizerResolution::P1440 => Some(Res::P1440),
            VisualizerResolution::P1080 => Some(Res::P1080),
            VisualizerResolution::P720 => Some(Res::P720),
            VisualizerResolution::P540 => Some(Res::P540),
        }
    }

    /// One size down (the lite size).
    pub fn smaller(self) -> Res {
        match self {
            Res::P2160 => Res::P1440,
            Res::P1440 => Res::P1080,
            Res::P1080 => Res::P720,
            Res::P720 => Res::P540,
            Res::P540 | Res::P360 => Res::P360,
        }
    }

    /// Pixel count relative to 540p (the reference table's size).
    fn pixels_vs_540(self) -> f32 {
        let [w, h] = self.size();
        (w * h) as f32 / (960.0 * 540.0)
    }

    pub fn label(self) -> &'static str {
        match self {
            Res::P2160 => "4K",
            Res::P1440 => "1440p",
            Res::P1080 => "1080p",
            Res::P720 => "720p",
            Res::P540 => "540p",
            Res::P360 => "360p",
        }
    }
}

/// How a preset is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Treatment {
    Full,
    /// One size smaller, every other frame.
    Lite,
    Skip,
}

/// Where the costs come from.
#[derive(Debug, Clone, Default)]
pub struct CostModel {
    /// Reference GPU ms per frame at 540p, by preset path below the preset
    /// folder (lowercase, `/`-separated).
    pub reference: HashMap<String, f32>,
    /// This machine's ms divided by the reference ms, per size (from the
    /// benchmark or from live measurements of presets in the table).
    pub factor: HashMap<Res, f32>,
    /// Measured on this machine: ms per frame by (preset, size).
    pub live: HashMap<(String, Res), f32>,
    /// ms to copy one frame out of OpenGL, per size (from the benchmark).
    pub transfer: HashMap<Res, f32>,
}

/// How cost grows with pixels when nothing better is known (cost ~
/// pixels^x). Measured on an RTX 2080 Ti the median preset went 1.27x for
/// 4x the pixels (x = 0.17); a fill-rate-bound integrated GPU will be
/// closer to 1. 0.5 sits between until the calibration or live
/// measurements give this machine's own factors.
const PIXEL_EXPONENT: f32 = 0.5;

impl CostModel {
    /// Estimated ms per frame for `rel` at `res`, or None if unknown.
    pub fn cost(&self, rel: &str, res: Res) -> Option<f32> {
        let key = rel.to_lowercase();
        if let Some(ms) = self.live.get(&(key.clone(), res)) {
            return Some(*ms);
        }
        // Measured live at another size: scale by pixels.
        if let Some(((_, r), ms)) = self.live.iter().find(|((k, _), _)| *k == key) {
            return Some(ms * (res.pixels_vs_540() / r.pixels_vs_540()).powf(PIXEL_EXPONENT));
        }
        let base = *self.reference.get(&key)?;
        let factor = self
            .factor
            .get(&res)
            .copied()
            .unwrap_or_else(|| self.factor_540() * res.pixels_vs_540().powf(PIXEL_EXPONENT));
        Some(base * factor)
    }

    /// Whether frames of `res` can travel to the game within `budget` ms.
    /// Only sizes above 1080p are in question (see the module docs).
    fn transfer_fits(&self, res: Res, budget: f32) -> bool {
        res >= Res::P1080 || self.transfer.get(&res).is_some_and(|ms| *ms <= budget)
    }

    fn factor_540(&self) -> f32 {
        self.factor.get(&Res::P540).copied().unwrap_or(1.0)
    }
}

/// The frame budget for one projectM frame in the game, ms.
pub fn budget_ms(target_fps: f32) -> f32 {
    1000.0 / target_fps.max(1.0) * BUDGET_SHARE
}

/// Share of the frame period projectM may use when it runs alone (the
/// standalone visualizer): nearly all of it, with a little left for the
/// overlay and the copy to the screen.
pub const STANDALONE_SHARE: f32 = 0.8;

/// What to do with the presets.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub res: Res,
    /// Per preset, in the order given.
    pub treatment: Vec<Treatment>,
    /// Share of presets with a known cost that are over budget at `res`.
    pub heavy_share: f32,
    pub budget_ms: f32,
}

impl Plan {
    pub fn count(&self, t: Treatment) -> usize {
        self.treatment.iter().filter(|x| **x == t).count()
    }
}

/// Picks the render size and each preset's treatment (see the module docs
/// for the rules). `max_height` is the game window's height in pixels: a
/// render larger than the window would be wasted.
pub fn plan(
    rels: &[&str],
    model: &CostModel,
    budget: f32,
    setting: VisualizerResolution,
    heavy: HeavyPresets,
    max_height: u32,
) -> Plan {
    let heavy_share = |res: Res| {
        let known: Vec<f32> = rels.iter().filter_map(|r| model.cost(r, res)).collect();
        if known.is_empty() {
            return 0.0;
        }
        known.iter().filter(|c| **c > budget).count() as f32 / known.len() as f32
    };
    // Auto: largest first, never above the window (but at least 540p); the
    // first size where at most 30% of presets are heavy wins.
    let res = Res::pinned(setting).unwrap_or_else(|| {
        Res::largest_for(max_height)
            .and_smaller()
            .find(|r| model.transfer_fits(*r, budget) && heavy_share(*r) <= MAX_HEAVY_SHARE)
            .unwrap_or(Res::P540)
    });
    let treatment = rels
        .iter()
        .map(|rel| {
            let Some(cost) = model.cost(rel, res) else {
                return Treatment::Full; // unknown: show it, measure it
            };
            if cost <= budget || heavy == HeavyPresets::Keep {
                return Treatment::Full;
            }
            if heavy == HeavyPresets::Skip {
                return Treatment::Skip;
            }
            // Lite: every other frame, at the cheaper of this size and one
            // size down (see the module docs).
            let lite = model.cost(rel, res.smaller()).unwrap_or(cost).min(cost) * 0.5;
            if lite <= budget {
                Treatment::Lite
            } else {
                Treatment::Skip
            }
        })
        .collect();
    Plan {
        res,
        treatment,
        heavy_share: heavy_share(res),
        budget_ms: budget,
    }
}

/// Reads the reference table: CSV with a header, `preset,gpu_ms_540p`
/// (more columns are ignored).
pub fn read_reference(path: &Path) -> HashMap<String, f32> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let (name, rest) = if let Some(stripped) = line.strip_prefix('"') {
                let end = stripped.find("\",")?;
                (stripped[..end].replace("\"\"", "\""), &stripped[end + 2..])
            } else {
                let (n, r) = line.split_once(',')?;
                (n.to_string(), r)
            };
            let ms: f32 = rest.split(',').next()?.trim().parse().ok()?;
            Some((name.to_lowercase(), ms))
        })
        .collect()
}

/// What this machine measured, kept between runs
/// (`<config>/visualizer-costs.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Measured {
    /// The OpenGL renderer string the numbers belong to (a new GPU starts
    /// over).
    pub gpu: String,
    /// The [`COST_TABLE`] the numbers belong to.
    #[serde(default)]
    pub table: u32,
    /// The benchmark's factors per size (measured / reference).
    #[serde(default)]
    pub factor: HashMap<Res, f32>,
    /// The benchmark's ms to copy a frame out of OpenGL, per size.
    #[serde(default)]
    pub transfer: HashMap<Res, f32>,
    /// Live ms per frame: preset -> size -> ms.
    #[serde(default)]
    pub presets: HashMap<String, HashMap<Res, f32>>,
    /// The largest render size the game window allowed when the benchmark
    /// was run or turned down (see [`Measured::offer_due`]).
    #[serde(default)]
    pub offered_for: Option<Res>,
    /// The player chose "Later" for `offered_for`.
    #[serde(default)]
    pub declined: bool,
}

impl Measured {
    /// The numbers kept for this GPU; empty ones for another GPU or an older
    /// [`COST_TABLE`] (which offers the benchmark again, unless the player
    /// turned it down).
    pub fn load(path: &Path, gpu: &str) -> Self {
        let old = std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice::<Measured>(&b).ok())
            .filter(|m| m.gpu == gpu);
        let (declined, transfer) = match old {
            Some(m) if m.table == COST_TABLE => return m,
            // Copying a frame costs the same with any projectM.
            Some(m) => (m.offered_for.filter(|_| m.declined), m.transfer),
            None => (None, HashMap::new()),
        };
        Measured {
            gpu: gpu.to_string(),
            table: COST_TABLE,
            offered_for: declined,
            declined: declined.is_some(),
            transfer,
            ..Measured::default()
        }
    }

    pub fn save(&self, path: &Path) {
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            if let Err(e) = stepcraft_config::atomic_write(path, &bytes) {
                log::warn!("visualizer: cannot save {}: {e}", path.display());
            }
        }
    }

    /// Saves only what the visualizer measured live: the benchmark's
    /// factors and the offer state may have been written by another
    /// process (the benchmark) or by the menus since this copy was loaded,
    /// and are kept as they are in the file.
    pub fn save_live(&self, path: &Path) {
        let mut on_disk = Measured::load(path, &self.gpu);
        on_disk.presets = self.presets.clone();
        on_disk.save(path);
    }

    /// Whether to offer the visualizer benchmark: never run (or turned
    /// down) on this GPU, or the window now allows a different largest
    /// render size than when it was offered (Lee: "offer to do it again if
    /// they change the resolution").
    pub fn offer_due(&self, largest: Res) -> bool {
        self.offered_for != Some(largest) || (!self.declined && self.factor.is_empty())
    }

    /// Records a live measurement (a running average with the old value).
    pub fn record(&mut self, rel: &str, res: Res, ms: f32) {
        let e = self
            .presets
            .entry(rel.to_lowercase())
            .or_default()
            .entry(res)
            .or_insert(ms);
        *e = 0.5 * *e + 0.5 * ms;
    }

    /// The live costs as the cost model wants them.
    pub fn live(&self) -> HashMap<(String, Res), f32> {
        self.presets
            .iter()
            .flat_map(|(k, m)| m.iter().map(move |(r, ms)| ((k.clone(), *r), *ms)))
            .collect()
    }
}

/// This machine's factor (measured / reference) at `res`: the median over
/// presets measured here that are in the reference table. None until a few
/// are known.
pub fn live_factor(measured: &Measured, reference: &HashMap<String, f32>, res: Res) -> Option<f32> {
    let mut ratios: Vec<f32> = measured
        .presets
        .iter()
        .filter_map(|(k, m)| {
            let r = reference.get(k)?;
            let ms = m.get(&res)?;
            (*r > 0.05).then(|| ms / r)
        })
        .collect();
    if ratios.len() < 5 {
        return None;
    }
    ratios.sort_by(f32::total_cmp);
    Some(ratios[ratios.len() / 2])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(costs: &[(&str, f32)]) -> CostModel {
        CostModel {
            reference: costs.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            factor: HashMap::new(),
            live: HashMap::new(),
            transfer: HashMap::new(),
        }
    }

    #[test]
    fn few_heavy_presets_are_lightened_and_the_size_stays() {
        // 10 presets at 540p: 9 cheap, 1 very heavy.
        let mut c: Vec<(String, f32)> = (0..9).map(|i| (format!("p{i}"), 0.4)).collect();
        c.push(("heavy".into(), 25.0));
        c.push(("medium".into(), 3.0));
        let refs: Vec<(&str, f32)> = c.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        let m = model(&refs);
        let rels: Vec<&str> = refs.iter().map(|(k, _)| *k).collect();
        let p = plan(
            &rels,
            &m,
            budget_ms(60.0),
            VisualizerResolution::Auto,
            HeavyPresets::Auto,
            2160,
        );
        assert_eq!(p.res, Res::P1080);
        // medium: 3 ms at 540p is ~6 ms at 1080p (over 5.6), lite at 720p
        // and half rate fits; heavy doesn't even as lite.
        assert_eq!(p.treatment[10], Treatment::Lite);
        assert_eq!(p.treatment[9], Treatment::Skip);
        assert_eq!(p.count(Treatment::Full), 9);
        // Keep shows everything; Skip drops both.
        let keep = plan(
            &rels,
            &m,
            budget_ms(60.0),
            VisualizerResolution::Auto,
            HeavyPresets::Keep,
            2160,
        );
        assert_eq!(keep.count(Treatment::Full), 11);
        let skip = plan(
            &rels,
            &m,
            budget_ms(60.0),
            VisualizerResolution::Auto,
            HeavyPresets::Skip,
            2160,
        );
        assert_eq!(skip.count(Treatment::Skip), 2);
    }

    #[test]
    fn many_heavy_presets_lower_the_size_first() {
        // Half the presets cost 3 ms at 540p: fine at 720p (4 ms), too much
        // at 1080p (6 ms) for 60 fps, and too much everywhere at 120 fps.
        let c: Vec<(String, f32)> = (0..10)
            .map(|i| (format!("p{i}"), if i % 2 == 0 { 3.0 } else { 0.3 }))
            .collect();
        let refs: Vec<(&str, f32)> = c.iter().map(|(k, v)| (k.as_str(), *v)).collect();
        let m = model(&refs);
        let rels: Vec<&str> = refs.iter().map(|(k, _)| *k).collect();
        let p = plan(
            &rels,
            &m,
            budget_ms(60.0),
            VisualizerResolution::Auto,
            HeavyPresets::Auto,
            2160,
        );
        assert_eq!(p.res, Res::P720);
        assert_eq!(p.count(Treatment::Full), 10);
        let fast = plan(
            &rels,
            &m,
            budget_ms(120.0),
            VisualizerResolution::Auto,
            HeavyPresets::Auto,
            2160,
        );
        assert_eq!(fast.res, Res::P540);
        // Pinned to 1080p: the heavy half is lightened instead.
        let pinned = plan(
            &rels,
            &m,
            budget_ms(60.0),
            VisualizerResolution::P1080,
            HeavyPresets::Auto,
            2160,
        );
        assert_eq!(pinned.res, Res::P1080);
        assert_eq!(pinned.count(Treatment::Lite), 5);
        // A 720p window never gets a 1080p render.
        let small = model(&[("a", 0.1)]);
        let p = plan(
            &["a"],
            &small,
            budget_ms(60.0),
            VisualizerResolution::Auto,
            HeavyPresets::Auto,
            720,
        );
        assert_eq!(p.res, Res::P720);
    }

    #[test]
    fn above_1080p_only_where_the_benchmark_says_frames_travel_in_time() {
        let mut m = model(&[("a", 0.2), ("b", 0.3)]);
        let auto = |m: &CostModel, fps: f32, height: u32| {
            plan(
                &["a", "b"],
                m,
                budget_ms(fps),
                VisualizerResolution::Auto,
                HeavyPresets::Auto,
                height,
            )
            .res
        };
        // Never benchmarked: as before.
        assert_eq!(auto(&m, 60.0, 2160), Res::P1080);
        // Measured on an RTX 2080 Ti: 4K at 60 fps, 1440p at 144.
        m.transfer = [(Res::P2160, 2.78), (Res::P1440, 1.32), (Res::P1080, 0.77)].into();
        assert_eq!(auto(&m, 60.0, 2160), Res::P2160);
        assert_eq!(auto(&m, 144.0, 2160), Res::P1440);
        // Never above the display.
        assert_eq!(auto(&m, 60.0, 1440), Res::P1440);
        assert_eq!(auto(&m, 60.0, 1080), Res::P1080);
        // A slow bus stays at 1080p.
        m.transfer = [(Res::P2160, 20.0), (Res::P1440, 9.0)].into();
        assert_eq!(auto(&m, 60.0, 2160), Res::P1080);
        // Presets too heavy at the bigger sizes count there too.
        m.transfer = [(Res::P2160, 1.0), (Res::P1440, 1.0)].into();
        m.factor = [(Res::P2160, 40.0), (Res::P1440, 2.0)].into();
        assert_eq!(auto(&m, 60.0, 2160), Res::P1440);
        // Picked by hand: as picked.
        let p = plan(
            &["a"],
            &m,
            budget_ms(144.0),
            VisualizerResolution::P2160,
            HeavyPresets::Keep,
            2160,
        );
        assert_eq!(p.res, Res::P2160);
    }

    #[test]
    fn costs_of_an_older_table_start_over() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("visualizer-costs.json");
        // Written before the table had a number, i.e. with projectM 4.1.8.
        std::fs::write(
            &p,
            r#"{"gpu":"x","factor":{"540p":2.0},"presets":{"a":{"540p":9.0}},"transfer":{"1440p":1.3},"offered_for":"1080p"}"#,
        )
        .unwrap();
        let m = Measured::load(&p, "x");
        assert!(m.factor.is_empty() && m.presets.is_empty());
        // Copying a frame doesn't depend on projectM.
        assert_eq!(m.transfer.get(&Res::P1440), Some(&1.3));
        assert!(m.offer_due(Res::P1080));
        // "Later" still counts, but the numbers don't.
        std::fs::write(
            &p,
            r#"{"gpu":"x","presets":{"a":{"540p":9.0}},"offered_for":"1080p","declined":true}"#,
        )
        .unwrap();
        let mut m = Measured::load(&p, "x");
        assert!(m.presets.is_empty());
        assert!(!m.offer_due(Res::P1080));
        // Numbers of the current table stay.
        m.record("a", Res::P540, 1.0);
        m.save(&p);
        assert_eq!(Measured::load(&p, "x").presets.len(), 1);
        assert!(Measured::load(&p, "y").presets.is_empty());
    }

    #[test]
    fn live_measurements_win_and_set_the_factor() {
        let refs: Vec<(String, f32)> = (0..6).map(|i| (format!("p{i}"), 1.0)).collect();
        let mut m = model(
            &refs
                .iter()
                .map(|(k, v)| (k.as_str(), *v))
                .collect::<Vec<_>>(),
        );
        let mut measured = Measured {
            gpu: "x".into(),
            ..Measured::default()
        };
        for i in 0..6 {
            measured.record(&format!("P{i}"), Res::P540, 3.0);
        }
        let f = live_factor(&measured, &m.reference, Res::P540).unwrap();
        assert!((f - 3.0).abs() < 1e-4);
        m.live = measured.live();
        assert_eq!(m.cost("p0", Res::P540), Some(3.0));
        assert!(m.cost("unknown", Res::P540).is_none());
        let csv = "preset,gpu\n\"a, \"\"b\"\"\",1.5\nplain,2\n";
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.csv");
        std::fs::write(&p, csv).unwrap();
        let r = read_reference(&p);
        assert_eq!(r.get("a, \"b\""), Some(&1.5));
        assert_eq!(r.get("plain"), Some(&2.0));
    }
}
