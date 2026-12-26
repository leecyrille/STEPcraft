//! The thread that talks to the server: one request at a time, what a screen
//! asks for before the queue.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::net::{self, Failure};
use super::Query;

pub(super) const QUEUE: &str = "queue";
/// Where plays go.
pub(super) const PLAY: &str = "/api/play";
/// Longer waits after each failure to reach the server.
const RETRY: [u64; 4] = [15, 60, 300, 900];
/// Requests for a screen give up sooner than the queue's.
const SECONDS: u32 = 15;
const QUEUE_SECONDS: u32 = 60;

pub(super) enum Job {
    /// The accounts connected now: number and token.
    Tokens(Vec<(u64, String)>),
    Call {
        key: Key,
        path: &'static str,
        token: Option<String>,
        body: Value,
    },
    /// Something was put in the queue.
    Queue,
    /// This player's plays that still wait aren't to be ranked any more;
    /// `all`: what waits of their results neither.
    Drop { user: u64, all: bool },
    /// This play of this user's was on a keyboard, not on a dance pad.
    ToKeyboard(String, u64),
    /// Finish the jobs already asked for, then end.
    Stop,
}

/// What an answer is for.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Key {
    Nothing,
    Link(String),
    Poll(String, String),
    Me(String),
    Report(String),
    Board(Query),
    Results(String),
    Settings(String),
    /// An older version of the settings.
    Version(String),
    /// What was asked ([`Account::asked`](super::Account)); answered like `Me`.
    Online(String, Value),
    /// These settings were sent.
    Put(String, Value),
}

impl Key {
    /// The profile whose account was used.
    pub fn profile(&self) -> Option<&str> {
        match self {
            Key::Me(p)
            | Key::Online(p, _)
            | Key::Results(p)
            | Key::Settings(p)
            | Key::Version(p)
            | Key::Put(p, _) => Some(p),
            Key::Board(q) => Some(&q.profile),
            _ => None,
        }
    }
}

pub(super) enum Event {
    Answer {
        key: Key,
        result: Result<Value, Failure>,
    },
    /// A queued play got its answer (or none yet).
    Sent {
        id: String,
        user: u64,
        result: Result<Value, Failure>,
    },
}

/// A request that waits for the server, one file each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Queued {
    /// The account it is for.
    pub user: u64,
    pub path: String,
    pub body: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chart: Option<Value>,
}

type Post = Box<dyn Fn(&str, Option<&str>, &Value, u32) -> Result<Value, Failure> + Send>;

pub(super) fn spawn(server: String, dir: PathBuf) -> (Sender<Job>, Receiver<Event>) {
    let queue = dir.join(QUEUE);
    let post: Post = Box::new(move |path, token, body, seconds| {
        net::post(&format!("{server}{path}"), token, body, &dir, seconds)
    });
    let (jobs, take) = channel();
    let (give, events) = channel();
    let run = move || {
        Worker {
            post,
            queue,
            give,
            tokens: Vec::new(),
            numbers: HashMap::new(),
            failures: 0,
            retry_at: Instant::now(),
        }
        .run(&take);
    };
    if let Err(e) = std::thread::Builder::new().name("online".into()).spawn(run) {
        log::warn!("online: {e}");
    }
    (jobs, events)
}

struct Worker {
    post: Post,
    queue: PathBuf,
    give: Sender<Event>,
    tokens: Vec<(u64, String)>,
    /// What the server calls the plays it got in this run.
    numbers: HashMap<String, u64>,
    /// Times in a row the server wasn't reached.
    failures: usize,
    retry_at: Instant,
}

impl Worker {
    fn run(mut self, take: &Receiver<Job>) {
        let mut stopping = false;
        loop {
            let next = self.next_queued();
            let job = match (&next, stopping) {
                // The queue waits for its next try, or there is none.
                (None, false) => match take.recv_timeout(self.wait()) {
                    Ok(j) => Some(j),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                },
                (None, true) => match take.try_recv() {
                    Ok(j) => Some(j),
                    Err(_) => return,
                },
                (Some(_), _) => match take.try_recv() {
                    Ok(j) => Some(j),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return,
                },
            };
            match job {
                Some(Job::Tokens(t)) => {
                    // A new sign-in is a reason to try at once.
                    if t != self.tokens {
                        self.failures = 0;
                        self.retry_at = Instant::now();
                    }
                    self.tokens = t;
                }
                Some(Job::Queue) => {}
                Some(Job::Drop { user, all }) => self.drop_waiting(user, all),
                Some(Job::ToKeyboard(id, user)) => self.to_keyboard(&id, user),
                Some(Job::Stop) => stopping = true,
                Some(Job::Call {
                    key,
                    path,
                    token,
                    body,
                }) => {
                    let result = (self.post)(path, token.as_deref(), &body, SECONDS);
                    if result.as_ref().is_ok_and(|_| self.failures > 0) {
                        // The connection is back.
                        self.failures = 0;
                        self.retry_at = Instant::now();
                    }
                    if self.give.send(Event::Answer { key, result }).is_err() {
                        return;
                    }
                }
                None => {
                    if let Some((file, q, token)) = next {
                        self.send(&file, &q, &token);
                    }
                }
            }
        }
    }

    /// How long to sleep without jobs. Also looks after files that nothing
    /// announced (an account that came back).
    fn wait(&self) -> Duration {
        let minute = Duration::from_secs(60);
        if self.failures == 0 {
            return minute;
        }
        let left = self.retry_at.saturating_duration_since(Instant::now());
        left.clamp(Duration::from_millis(50), minute)
    }

    fn files(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.queue)
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect()
    }

    fn drop_waiting(&self, user: u64, all: bool) {
        for f in self.files() {
            let q = std::fs::read(&f).map(|b| serde_json::from_slice::<Queued>(&b));
            if q.is_ok_and(|q| q.is_ok_and(|q| q.user == user && (all || q.path == PLAY))) {
                let _ = std::fs::remove_file(&f);
            }
        }
    }

    /// Changes the play while it waits, or has the server move it.
    fn to_keyboard(&self, id: &str, user: u64) {
        let file = self.queue.join(format!("{id}.json"));
        let waiting = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Queued>(&b).ok());
        let q = match (waiting, self.numbers.get(id)) {
            (Some(mut q), _) if q.path == PLAY => {
                q.body["input"] = "keyboard".into();
                q
            }
            (None, Some(n)) => Queued {
                user,
                path: "/api/play/keyboard".into(),
                body: json!({ "play": n }),
                chart: None,
            },
            // Moved already, or it was never ranked.
            _ => return,
        };
        let text = serde_json::to_vec(&q).unwrap_or_default();
        if let Err(e) = stepcraft_config::atomic_write(&file, &text) {
            log::warn!("online: {e}");
        }
    }

    /// The oldest waiting file whose account is connected.
    fn next_queued(&self) -> Option<(PathBuf, Queued, String)> {
        if self.tokens.is_empty() || Instant::now() < self.retry_at {
            return None;
        }
        let mut files = self.files();
        files.sort();
        files.into_iter().find_map(|f| {
            let q: Queued = match std::fs::read(&f).map(|b| serde_json::from_slice(&b)) {
                Ok(Ok(q)) => q,
                Ok(Err(e)) => {
                    log::warn!("online: {}: {e}", f.display());
                    let _ = std::fs::remove_file(&f);
                    return None;
                }
                Err(_) => return None,
            };
            let token = self.tokens.iter().find(|t| t.0 == q.user)?.1.clone();
            Some((f, q, token))
        })
    }

    fn send(&mut self, file: &Path, q: &Queued, token: &str) {
        let mut result = (self.post)(&q.path, Some(token), &q.body, QUEUE_SECONDS);
        if result.as_ref().is_ok_and(|v| v["need_chart"] == true) {
            let chart = q.chart.clone().unwrap_or_default();
            result = (self.post)("/api/chart", Some(token), &chart, QUEUE_SECONDS)
                .and_then(|_| (self.post)(&q.path, Some(token), &q.body, QUEUE_SECONDS));
        }
        match &result {
            Err(f) if f.passing() => {
                let wait = RETRY[self.failures.min(RETRY.len() - 1)];
                self.failures += 1;
                self.retry_at = Instant::now() + Duration::from_secs(wait);
            }
            // Signed out: it waits until the account is back.
            Err(f) if f.status == 401 => self.tokens.retain(|t| t.1 != token),
            // The name was taken away: later, with a new one.
            Err(f) if f.rename => self.tokens.retain(|t| t.1 != token),
            _ => {
                self.failures = 0;
                let _ = std::fs::remove_file(file);
            }
        }
        if let Err(f) = &result {
            log::info!("online: {}: {} {}", q.path, f.status, f.message);
        }
        let id = file.file_stem().unwrap_or_default().to_string_lossy();
        if let Some(n) = result.as_ref().ok().and_then(|v| v["play"].as_u64()) {
            self.numbers.insert(id.to_string(), n);
        }
        let _ = self.give.send(Event::Sent {
            id: id.into_owned(),
            user: q.user,
            result,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_plays_can_be_dropped_or_corrected() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = Worker {
            post: Box::new(|_, _, _, _| Ok(json!({ "play": 5, "score": 1 }))),
            queue: dir.path().into(),
            give: channel().0,
            tokens: vec![(7, "t".into()), (8, "u".into())],
            numbers: HashMap::new(),
            failures: 0,
            retry_at: Instant::now(),
        };
        let put = |id: &str, user, path: &str| {
            let q = Queued {
                user,
                path: path.into(),
                body: json!({ "input": "pad" }),
                chart: None,
            };
            let file = dir.path().join(format!("{id}.json"));
            std::fs::write(file, serde_json::to_vec(&q).unwrap()).unwrap();
        };
        put("1", 7, PLAY);
        put("2", 8, PLAY);
        put("3", 8, "/api/results/add");
        w.to_keyboard("1", 7);
        let (file, q, token) = w.next_queued().unwrap();
        assert_eq!(q.body["input"], "keyboard");
        w.send(&file, &q, &token);
        assert_eq!(w.files().len(), 2);
        // Sent already: the server is asked to move it.
        w.to_keyboard("1", 7);
        let (_, q, _) = w.next_queued().unwrap();
        assert_eq!(
            (q.path.as_str(), &q.body["play"]),
            ("/api/play/keyboard", &json!(5))
        );
        w.drop_waiting(8, false);
        assert_eq!(w.files().len(), 2, "the results still go to the other PCs");
        w.drop_waiting(8, true);
        assert_eq!(w.files().len(), 1);
    }
}
