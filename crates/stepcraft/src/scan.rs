//! Song scanning in the background, so the game opens at once.
//!
//! At start the wheel gets the library as the song cache last saw it
//! ([`SongLibrary::from_cache`], no folder access), while a worker thread
//! walks the song folders ([`SongLibrary::scan_progress`]). Songs found by
//! the scan pop into the wheel as they are read; deleted songs drop out when
//! it finishes. The scan is paused while a song is played, and a small
//! "Scanning songs" tag shows in the menus while it runs ([`draw_indicator`]).

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Instant;

use stepcraft_render::{Align, Frame, Rect};

use crate::library::{ScanControl, ScanOptions, SongLibrary};
use crate::theme::{pal, Fonts};
use crate::ui;

/// A scan running on a worker thread. Dropping it cancels the scan.
pub struct BackgroundScan {
    ctl: Arc<ScanControl>,
    rx: Receiver<Update>,
    started: Instant,
}

enum Update {
    /// Songs found so far.
    Partial(SongLibrary),
    /// The finished scan.
    Done(SongLibrary),
}

impl BackgroundScan {
    /// Starts scanning `roots` (with the cache file `cache`).
    pub fn start(roots: Vec<PathBuf>, cache: PathBuf, opts: ScanOptions) -> Self {
        let ctl = Arc::new(ScanControl::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_ctl = ctl.clone();
        let spawned = std::thread::Builder::new()
            .name("song-scan".into())
            .spawn(move || {
                let t = Instant::now();
                let mut send_partial = |lib| {
                    let _ = tx.send(Update::Partial(lib));
                };
                let Some(lib) = SongLibrary::scan_progress(
                    &roots,
                    Some(&cache),
                    opts,
                    &worker_ctl,
                    &mut send_partial,
                ) else {
                    log::info!("song scan cancelled");
                    return;
                };
                log::info!(
                    "song scan: {} songs ({} cached, {} parsed, {} failed, {} without audio) in {:.0} ms ({:.0} ms after start)",
                    lib.songs.len(),
                    lib.stats.cached,
                    lib.stats.parsed,
                    lib.stats.failed,
                    lib.stats.missing_audio,
                    t.elapsed().as_secs_f64() * 1000.0,
                    crate::console::uptime() * 1000.0
                );
                let _ = tx.send(Update::Done(lib));
            });
        if let Err(e) = spawned {
            log::error!("cannot start the song scan: {e}");
        }
        BackgroundScan {
            ctl,
            rx,
            started: Instant::now(),
        }
    }

    /// Holds the scan (while a song is played) or lets it run.
    pub fn set_paused(&self, paused: bool) {
        self.ctl.paused.store(paused, Ordering::Relaxed);
    }

    /// The newest library the scan has sent, if any, and whether the scan is
    /// over (finished, or its thread is gone).
    pub fn poll(&mut self) -> (Option<SongLibrary>, bool) {
        let mut newest = None;
        loop {
            match self.rx.try_recv() {
                Ok(Update::Partial(lib)) => newest = Some(lib),
                Ok(Update::Done(lib)) => return (Some(lib), true),
                Err(TryRecvError::Empty) => return (newest, false),
                Err(TryRecvError::Disconnected) => return (newest, true),
            }
        }
    }

    /// The indicator's text: song folders found, then simfiles read.
    fn status(&self) -> String {
        let to_parse = self.ctl.to_parse.load(Ordering::Relaxed);
        if to_parse > 0 {
            let parsed = self.ctl.parsed.load(Ordering::Relaxed).min(to_parse);
            format!("Reading new songs {parsed} / {to_parse}")
        } else {
            format!(
                "Scanning songs\u{2026} {}",
                self.ctl.found.load(Ordering::Relaxed)
            )
        }
    }
}

impl Drop for BackgroundScan {
    fn drop(&mut self) {
        self.ctl.cancel.store(true, Ordering::Relaxed);
    }
}

/// Seconds a scan must run before the indicator shows (a quick scan of an
/// unchanged library never flashes it).
const SHOW_AFTER: f64 = 0.6;

/// The small "Scanning songs" tag in the bottom-left corner of the menus.
pub fn draw_indicator(scan: &BackgroundScan, fonts: &Fonts, now: f64, frame: &mut Frame<'_>) {
    let age = scan.started.elapsed().as_secs_f64();
    if age < SHOW_AFTER {
        return;
    }
    let a = ((age - SHOW_AFTER) / 0.3).clamp(0.0, 1.0) as f32;
    let text = scan.status();
    let px = 17.0;
    let w = frame.measure_text(fonts.semi, &text, px)[0] + 58.0;
    let r = Rect::new(18.0, 18.0, w, 36.0);
    ui::card(
        frame,
        r,
        18.0,
        pal().card.with_alpha(0.88 * a),
        pal().accent.with_alpha(0.6 * a),
        1.5,
    );
    // A dot that pulses while the scan works.
    let pulse = 0.5 + 0.5 * (now * 5.0).sin() as f32;
    let d = 10.0;
    frame.round_rect(
        Rect::new(r.x + 16.0, r.y + (r.h - d) * 0.5, d, d),
        d * 0.5,
        pal().accent.with_alpha(a * (0.35 + 0.65 * pulse)),
    );
    ui::label(
        frame,
        fonts.semi,
        &text,
        r.x + 36.0,
        r.y + r.h * 0.5,
        px,
        pal().text.with_alpha(a),
        Align::Left,
    );
}
