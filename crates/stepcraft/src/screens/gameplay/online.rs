//! A finished song for the online ranking (docs/ONLINE.md "Plays").

use serde_json::json;
use stepcraft_chart::{HashedChart, Note, NoteKind};

use super::{GameplayScreen, Player};
use crate::app::Ctx;
use crate::online::Play;
use crate::playlog::PressKind;

impl GameplayScreen {
    /// Sends the players' songs to be ranked, for those who are connected.
    /// One entry per player: the play's id, to follow it on Results.
    pub(super) fn send_online(
        &self,
        ctx: &mut Ctx,
        results: &[super::PlayerResult],
    ) -> Vec<Option<String>> {
        self.players
            .iter()
            .zip(results)
            .enumerate()
            .map(|(i, (p, r))| {
                ctx.online.account(&p.preset.name).filter(|a| a.ranks())?;
                if p.preset.guest()
                    || r.unsaved
                    || self.tempo.changed()
                    || !p.changes.is_empty()
                    || !p.replay.pauses.is_empty()
                {
                    return None;
                }
                let play = self.online_play(ctx, i, p)?;
                ctx.online.send_play(&p.preset.name, play)
            })
            .collect()
    }

    fn online_play(&self, ctx: &Ctx, i: usize, p: &Player) -> Option<Play> {
        let charts = &self.request.charts;
        let chart = charts.get(i).or(charts.first()).copied().unwrap_or(0);
        let texts = stepcraft_chart::song_file_texts(&self.meta.file)
            .map_err(|e| log::warn!("online: {e}"))
            .ok()?;
        let text = texts.get(chart)?;
        let hashed = HashedChart::parse(text)?;
        let columns = hashed.steps_type.columns()?;
        let back = turned_back(columns, &p.mods);
        let presses = p.replay.presses.iter().filter_map(|x| {
            let down = match x.kind {
                PressKind::Down => true,
                PressKind::Up => false,
                _ => return None,
            };
            let column = back.get(usize::from(x.column)).copied()?;
            Some((x.t + x.late, column, down))
        });
        let judged = stepcraft_online::Judged {
            rate: self.tempo.start,
            presses: stepcraft_online::presses(&p.timing, &hashed.timing, presses),
        };
        // The server will come to the same: a check of the whole path.
        match stepcraft_online::score(&hashed, &judged) {
            Ok(s) => log::info!(
                "{}: {:.2}% online, {:.2}% here",
                p.preset.name,
                f64::from(s.score) / 1e4,
                p.session.score.percent() * 100.0
            ),
            Err(e) => {
                log::warn!("online: can't be ranked: {e}");
                return None;
            }
        }
        let s = &self.meta.summary;
        let keyboard = self
            .pressed_on
            .on_keyboard(p.preset.play_style == stepcraft_config::PlayStyle::Keyboard);
        Some(Play {
            body: json!({
                "v": 1,
                "chart": { "steps": hashed.steps, "title": s.title, "artist": s.artist },
                "at": stepcraft_config::now_unix(),
                "input": if keyboard { "keyboard" } else { "pad" },
                "speed": p.preset.speed_mod.to_string(),
                "mods": p.mods.summary(),
                "rate": judged.rate,
                "timing": ctx.store.settings().gameplay.timing.key(),
                "game": stepcraft_config::version_label(),
                "presses": judged.presses,
            }),
            chart: json!({
                "steps": hashed.steps,
                "text": text,
                "title": s.title,
                "artist": s.artist,
                "difficulty": p.picked.0.as_str(),
                "meter": p.picked.1,
            }),
        })
    }
}

/// Mirror, Left and Right only turn the chart: which panel of the chart as
/// written each panel stood for.
fn turned_back(columns: u8, mods: &stepcraft_config::Modifiers) -> Vec<u8> {
    let turn = stepcraft_config::Modifiers {
        turn: mods.turn,
        ..Default::default()
    };
    let mut back: Vec<u8> = (0..columns).collect();
    for from in 0..columns {
        let mut note = vec![Note {
            row: 0,
            column: from,
            kind: NoteKind::Tap,
            end_row: None,
        }];
        stepcraft_gameplay::mods::transform_notes(&mut note, columns, &turn, 0);
        if let Some(n) = note.first() {
            back[usize::from(n.column)] = from;
        }
    }
    back
}

#[cfg(test)]
mod tests {
    use super::*;
    use stepcraft_config::mods::Turn;

    #[test]
    fn turned_charts_are_turned_back() {
        let of = |turn| {
            let m = stepcraft_config::Modifiers {
                turn,
                ..Default::default()
            };
            turned_back(4, &m)
        };
        assert_eq!(of(Turn::Off), [0, 1, 2, 3]);
        assert_eq!(of(Turn::Mirror), [3, 2, 1, 0]);
        // Left turns the chart so that the left panel shows its up notes.
        assert_eq!(of(Turn::Left), [2, 0, 3, 1]);
        assert_eq!(of(Turn::Right), [1, 3, 0, 2]);
    }
}
