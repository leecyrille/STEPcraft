//! Everything a player's feet did in a song, for the play log
//! (docs/SPEC.md "Replays"): enough to judge the song again later by other
//! rules.

use stepcraft_chart::ChartHashes;
use stepcraft_sync::check::Fix;

use super::{GameplayScreen, Player};
use crate::playlog::{ChartPlayed, PauseLog, PressKind, PressLog, ReplayLog};

/// What is known of the song's charts before any correction or modifier.
#[derive(Default)]
pub(super) struct Originals {
    /// One per simfile chart (empty if the file couldn't be read again).
    hashes: Vec<ChartHashes>,
    /// The song timing correction in use.
    fix: Option<Fix>,
}

impl Originals {
    pub fn new(meta: &crate::library::SongMeta, fix: Option<Fix>) -> Self {
        let hashes = stepcraft_chart::hash_song_file(&meta.file).unwrap_or_else(|e| {
            log::warn!("steps hash: {e}");
            Vec::new()
        });
        Originals { hashes, fix }
    }

    pub fn hashes(&self, chart: usize) -> ChartHashes {
        self.hashes.get(chart).cloned().unwrap_or_default()
    }
}

impl Player {
    /// Panel `column` went down or up at song time `t`, and the judge has
    /// seen it. It takes a time before the last frame's as that frame's.
    pub(super) fn log_press(&mut self, t: f64, column: u8, pressed: bool) {
        let kind = if pressed {
            PressKind::Down
        } else {
            PressKind::Up
        };
        let late = self.session.judge.now() - t;
        self.replay
            .presses
            .push(PressLog::new(t, column, kind, late));
    }

    /// The same while the song is paused at `t`: not a step.
    pub(super) fn log_paused_press(&mut self, t: f64, column: u8, pressed: bool) {
        let kind = if pressed {
            PressKind::PausedDown
        } else {
            PressKind::PausedUp
        };
        self.replay
            .presses
            .push(PressLog::new(t, column, kind, 0.0));
    }

    /// Chart `chart` is played from song time `t` on (`None`: from the
    /// start).
    pub(super) fn log_chart(&mut self, t: Option<f64>, chart: usize, seed: u64) {
        self.replay.charts.push(ChartPlayed::new(t, chart, seed));
    }

    /// The song went back from `t` to `to` after a pause of `seconds`.
    pub(super) fn log_pause(&mut self, t: f64, to: f64, seconds: f64) {
        let next = self.replay.presses.len();
        self.replay.pauses.push(PauseLog::new(next, t, to, seconds));
    }
}

impl GameplayScreen {
    /// Player `p`'s replay, with what identifies each chart filled in.
    pub(super) fn replay_log(&self, p: &Player) -> ReplayLog {
        let mut log = p.replay.clone();
        for c in &mut log.charts {
            let h = self.originals.hashes(c.chart);
            // Charts with a timing of their own aren't corrected.
            let now = self.simfile.charts.get(c.chart);
            let moved = now.is_some_and(|n| n.timing(&self.simfile).offset() != h.offset);
            c.fix = self.originals.fix.filter(|_| moved);
            c.steps = h.steps;
            c.groovestats = h.groovestats;
            c.offset = h.offset;
        }
        log
    }
}
