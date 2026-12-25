//! Checking many songs on worker threads.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

use stepcraft_chart::load_song_file;

use crate::check::{check, Check, ALGORITHM_VERSION};
use crate::onset::Envelope;
use crate::store::{Entry, SongTiming};

/// A song to check.
#[derive(Debug, Clone)]
pub struct Item {
    /// `Pack/Song`.
    pub id: String,
    /// Simfile content hash (the key in [`SongTiming`]).
    pub hash: String,
    pub file: PathBuf,
    pub music: PathBuf,
}

/// Decodes a music file to mono samples and their rate, exactly as the game
/// plays it (another decoder may start an MP3 earlier or later).
pub type Decode = fn(&Path) -> Result<(Vec<f32>, u32), String>;

/// Songs between saves of the results.
const SAVE_EVERY: usize = 50;

#[derive(Default)]
struct Progress {
    total: AtomicUsize,
    done: AtomicUsize,
    failed: AtomicUsize,
    /// Workers still going.
    running: AtomicUsize,
    cancel: AtomicBool,
    paused: AtomicBool,
}

/// The results and the running check, shared by the game's screens.
#[derive(Clone)]
pub struct Checker {
    dir: PathBuf,
    timing: Arc<Mutex<SongTiming>>,
    /// The file's time when it was last read or written here.
    seen: Arc<Mutex<Option<SystemTime>>>,
    progress: Arc<Progress>,
}

/// How far a check is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub running: bool,
    pub done: usize,
    pub total: usize,
    /// Songs whose chart or audio couldn't be read.
    pub failed: usize,
}

impl Checker {
    /// Opens the results in `config_dir`. An unreadable file is reported and
    /// treated as empty (it is replaced on the next save).
    pub fn open(config_dir: &Path) -> (Self, Option<String>) {
        let (timing, problem) = match SongTiming::load(config_dir) {
            Ok(t) => (t, None),
            Err(e) => (SongTiming::default(), Some(e)),
        };
        let checker = Self {
            dir: config_dir.to_path_buf(),
            timing: Arc::new(Mutex::new(timing)),
            seen: Arc::new(Mutex::new(modified(config_dir))),
            progress: Arc::default(),
        };
        (checker, problem)
    }

    /// The results (hold it briefly: the workers add to it).
    pub fn timing(&self) -> MutexGuard<'_, SongTiming> {
        self.timing.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Reads the file again if something else changed it (`stepcraft
    /// check-timing` or an agent, while the game runs).
    pub fn refresh(&self) {
        if self.status().running {
            return;
        }
        let now = modified(&self.dir);
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        if *seen != now {
            if let Ok(t) = SongTiming::load(&self.dir) {
                *self.timing() = t;
                *seen = now;
            }
        }
    }

    /// Saves a copy (one save at a time), so the results aren't held while
    /// the disk works.
    fn save(&self) -> Result<(), String> {
        let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
        let copy = self.timing().clone();
        copy.save(&self.dir)?;
        *seen = modified(&self.dir);
        Ok(())
    }

    pub fn status(&self) -> Status {
        let p = &self.progress;
        Status {
            running: p.running.load(Ordering::Acquire) > 0,
            done: p.done.load(Ordering::Relaxed),
            total: p.total.load(Ordering::Relaxed),
            failed: p.failed.load(Ordering::Relaxed),
        }
    }

    /// Turns the corrections on or off, and saves.
    pub fn set_enabled(&self, on: bool) -> Result<(), String> {
        self.refresh();
        let was = std::mem::replace(&mut self.timing().enabled, on);
        self.save().inspect_err(|_| self.timing().enabled = was)
    }

    /// Holds the check between songs (while one is being played).
    pub fn set_paused(&self, paused: bool) {
        self.progress.paused.store(paused, Ordering::Relaxed);
    }

    /// Stops after the songs being checked now; what is done is kept.
    pub fn cancel(&self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }

    /// Checks the `items` that aren't checked yet. Returns how many there
    /// are; nothing starts when a check is already running.
    pub fn start(&self, items: Vec<Item>, decode: Decode) -> usize {
        let p = &self.progress;
        if self.status().running {
            return 0;
        }
        self.refresh();
        let todo: Vec<(Item, u64)> = {
            let t = self.timing();
            items
                .into_iter()
                .filter(|i| !i.hash.is_empty())
                .filter_map(|i| {
                    let bytes = std::fs::metadata(&i.music).ok()?.len();
                    t.entry(&i.hash, bytes).is_none().then_some((i, bytes))
                })
                .collect()
        };
        let n = todo.len();
        p.total.store(n, Ordering::Relaxed);
        p.done.store(0, Ordering::Relaxed);
        p.failed.store(0, Ordering::Relaxed);
        p.cancel.store(false, Ordering::Relaxed);
        // Half the processor, so menus stay smooth; each worker holds one
        // decoded song (about 100 MB).
        let threads = std::thread::available_parallelism()
            .map_or(1, |c| c.get() / 2)
            .clamp(1, 6)
            .min(n);
        p.running.store(threads, Ordering::Release);
        let todo = Arc::new(todo);
        let next = Arc::new(AtomicUsize::new(0));
        for _ in 0..threads {
            let (me, todo, next) = (self.clone(), todo.clone(), next.clone());
            let spawned = std::thread::Builder::new()
                .name("song-timing".into())
                .spawn(move || {
                    // Counts the worker out even if a song makes it panic.
                    let _out = CountOut(me.clone());
                    me.work(&todo, &next, decode);
                });
            if spawned.is_err() {
                p.running.fetch_sub(1, Ordering::AcqRel);
            }
        }
        n
    }

    /// Waits for the check to end, calling `tick` now and then.
    pub fn wait(&self, mut tick: impl FnMut(Status)) {
        loop {
            let s = self.status();
            tick(s);
            if !s.running {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn work(&self, todo: &[(Item, u64)], next: &AtomicUsize, decode: Decode) {
        let p = &self.progress;
        loop {
            while p.paused.load(Ordering::Relaxed) && !p.cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
            }
            if p.cancel.load(Ordering::Relaxed) {
                return;
            }
            let Some((item, bytes)) = todo.get(next.fetch_add(1, Ordering::Relaxed)) else {
                return;
            };
            match check_song(item, decode) {
                Ok(check) => {
                    let mut t = self.timing();
                    t.songs.insert(
                        item.hash.clone(),
                        Entry {
                            song: item.id.clone(),
                            audio_bytes: *bytes,
                            version: ALGORITHM_VERSION,
                            check,
                        },
                    );
                }
                Err(_) => {
                    p.failed.fetch_add(1, Ordering::Relaxed);
                }
            }
            if (p.done.fetch_add(1, Ordering::Relaxed) + 1).is_multiple_of(SAVE_EVERY) {
                let _ = self.save();
            }
        }
    }
}

fn modified(config_dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(SongTiming::path(config_dir))
        .and_then(|m| m.modified())
        .ok()
}

/// Marks a worker as finished when dropped; the last one saves.
struct CountOut(Checker);

impl Drop for CountOut {
    fn drop(&mut self) {
        let _ = self.0.save();
        self.0.progress.running.fetch_sub(1, Ordering::AcqRel);
    }
}

fn check_song(item: &Item, decode: Decode) -> Result<Check, String> {
    let song = load_song_file(&item.file).map_err(|e| e.to_string())?;
    let (mono, rate) = decode(&item.music)?;
    Ok(check(&Envelope::new(&mono, rate), &song))
}
