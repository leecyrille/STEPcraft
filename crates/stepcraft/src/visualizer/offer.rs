//! The visualizer benchmark as the player sees it: the one-time offer
//! ("Tune the visualizer for this PC?") and the run itself, which happens in
//! a child process (`stepcraft visualizer-bench --calibrate`) so projectM
//! there has the GPU to itself and a crash can't take the game down.
//!
//! When it is offered (decided with Lee, Dec 2026): the first time projectM
//! starts on a GPU, and again when the game window allows a different
//! largest visualizer size (see [`quality::Measured::offer_due`]). "Later"
//! is remembered for that GPU and size; Settings > Display "Benchmark
//! visualizer" runs it any time. Until it has run the game still works: it
//! learns each preset's cost while showing it.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver};

use anyhow::{Context, Result};
use stepcraft_render::{Align, Color, Frame, Rect};

use super::quality::{Measured, Res};
use crate::theme::{pal, Fonts};
use crate::ui;

/// The file the costs, factors and offer state live in.
pub fn costs_path(config_dir: &Path) -> PathBuf {
    config_dir.join("visualizer-costs.json")
}

/// Whether to show the offer for this GPU and largest size.
pub fn due(config_dir: &Path, gpu: &str, largest: Res) -> bool {
    Measured::load(&costs_path(config_dir), gpu).offer_due(largest)
}

/// Remembers that the offer was answered ("Later" sets `declined`).
pub fn answer(config_dir: &Path, gpu: &str, largest: Res, declined: bool) {
    let path = costs_path(config_dir);
    let mut m = Measured::load(&path, gpu);
    m.offered_for = Some(largest);
    m.declined = declined;
    m.save(&path);
}

/// A benchmark running in a child process.
pub struct Job {
    child: Child,
    progress: Receiver<(usize, usize)>,
    pub done: usize,
    pub total: usize,
    log: PathBuf,
}

impl Job {
    /// Starts `stepcraft --config-dir <dir> visualizer-bench --calibrate`.
    pub fn spawn(
        config_dir: &Path,
        presets: stepcraft_config::VisualizerPresets,
        largest: Res,
    ) -> Result<Self> {
        let exe = std::env::current_exe().context("finding the game program")?;
        let logs = config_dir.join("logs");
        std::fs::create_dir_all(&logs).ok();
        let log = logs.join("visualizer-bench.log");
        let err = std::fs::File::create(&log).context("visualizer-bench.log")?;
        let mode = serde_json::to_value(presets)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "all".into());
        let mut child = stepcraft_pack_optimizer::ffmpeg::command(&exe)
            .arg("--config-dir")
            .arg(config_dir)
            .arg("visualizer-bench")
            .arg("--calibrate")
            .arg("--presets")
            .arg(mode)
            .arg("--max-height")
            .arg(largest.size()[1].to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(err)
            .spawn()
            .context("starting the visualizer benchmark")?;
        let out = child.stdout.take().context("benchmark output")?;
        let (tx, progress) = channel();
        std::thread::Builder::new()
            .name("vis-bench-progress".into())
            .spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    let Some(rest) = line.strip_prefix("progress ") else {
                        continue;
                    };
                    if let Some((n, t)) = rest.split_once('/') {
                        if let (Ok(n), Ok(t)) = (n.trim().parse(), t.trim().parse()) {
                            let _ = tx.send((n, t));
                        }
                    }
                }
            })
            .context("starting the progress reader")?;
        Ok(Job {
            child,
            progress,
            done: 0,
            total: 0,
            log,
        })
    }

    /// `Some(Ok)` once it finished, `Some(Err)` if it failed.
    pub fn poll(&mut self) -> Option<Result<(), String>> {
        while let Ok((n, t)) = self.progress.try_recv() {
            self.done = n;
            self.total = t;
        }
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(s)) if s.success() => Some(Ok(())),
            Ok(Some(_)) => Some(Err(format!(
                "Visualizer benchmark failed: see {}",
                self.log.display()
            ))),
            Err(e) => Some(Err(e.to_string())),
        }
    }

    /// "Benchmarking visualizer 12 / 72".
    pub fn status(&self) -> String {
        if self.total == 0 {
            "Benchmarking visualizer\u{2026}".into()
        } else {
            format!("Benchmarking visualizer {} / {}", self.done, self.total)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// The offer card's buttons: run, later.
pub fn buttons(w: f32, h: f32) -> (Rect, Rect) {
    let bw = 300.0;
    let y = h * 0.5 + 90.0;
    (
        Rect::new(w * 0.5 - bw - 15.0, y, bw, 72.0),
        Rect::new(w * 0.5 + 15.0, y, bw, 72.0),
    )
}

/// Draws the offer over the current screen. `focus`: 0 run, 1 later.
pub fn draw_offer(
    fonts: &Fonts,
    pointer: Option<[f32; 2]>,
    focus: usize,
    w: f32,
    h: f32,
    frame: &mut Frame<'_>,
) {
    frame.rect(Rect::new(0.0, 0.0, w, h), pal().background.with_alpha(0.8));
    let cw = 900.0;
    let card = Rect::new((w - cw) * 0.5, h * 0.5 - 230.0, cw, 420.0);
    ui::card(frame, card, 36.0, pal().card, pal().accent, 4.0);
    ui::label(
        frame,
        fonts.bold,
        "Tune the visualizer for this PC?",
        w * 0.5,
        card.y + 70.0,
        40.0,
        pal().text,
        Align::Center,
    );
    let body = "A test of under a minute finds the sharpest visualizer your graphics \
                card can draw without slowing the game down. You can run it \
                later from Settings > Display.";
    for (i, line) in ui::wrap(frame, fonts.body, body, 26.0, cw - 140.0)
        .iter()
        .enumerate()
    {
        ui::label(
            frame,
            fonts.body,
            line,
            w * 0.5,
            card.y + 140.0 + i as f32 * 38.0,
            26.0,
            pal().text,
            Align::Center,
        );
    }
    let (run, later) = buttons(w, h);
    ui::text_button(
        frame,
        fonts,
        run,
        "Run it now",
        28.0,
        true,
        focus == 0,
        ui::hit(pointer, run),
    );
    ui::text_button(
        frame,
        fonts,
        later,
        "Later",
        28.0,
        false,
        focus == 1,
        ui::hit(pointer, later),
    );
}

/// The small tag in the top-left corner while the benchmark runs (and
/// briefly after).
pub fn draw_tag(text: &str, color: Color, fonts: &Fonts, frame: &mut Frame<'_>) {
    let px = 17.0;
    let w = frame.measure_text(fonts.semi, text, px)[0] + 40.0;
    let r = Rect::new(18.0, 62.0, w, 36.0);
    ui::card(
        frame,
        r,
        18.0,
        pal().card.with_alpha(0.88),
        color.with_alpha(0.7),
        1.5,
    );
    ui::label(
        frame,
        fonts.semi,
        text,
        r.x + 20.0,
        r.y + r.h * 0.5,
        px,
        pal().text,
        Align::Left,
    );
}
