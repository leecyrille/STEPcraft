//! "Report a problem" (docs/SPEC.md "Reporting a problem").
//!
//! Puts together a short text a player can read, copy and paste into an
//! issue: the version, the system and the end of the log. Nothing is sent
//! from here (opening the form puts the version and system in its address).
//! The text is shown first, names and folders are taken out of it
//! ([`Scrubber`]), and the browser only opens when the player asks for it.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use stepcraft_config::{ConfigStore, Launchers};

use crate::update::REPO;

/// File name inside `<config>/logs`.
pub const REPORT_FILE: &str = "problem-report.txt";
/// How the log marks a crash ([`crate::console::log_panics`]).
pub const CRASH_MARK: &str = "crashed: ";
/// Warnings and errors kept from the log.
const PROBLEMS: usize = 25;
/// Last lines kept from the log, whatever they are.
const LAST: usize = 25;
/// Longest log line kept, in characters.
const LINE_MAX: usize = 300;

/// Which issue form to open (`.github/ISSUE_TEMPLATE/<name>.yml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    Problem,
    Idea,
}

/// What the report says besides the log.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub version: String,
    pub system: String,
    /// Name and value, one line each.
    pub more: Vec<(String, String)>,
}

/// A report, ready to read.
#[derive(Debug, Clone)]
pub struct Report {
    pub version: String,
    pub system: String,
    pub text: String,
}

/// Takes names and folders out of a text.
#[derive(Debug, Clone, Default)]
pub struct Scrubber {
    /// Folders and what stands in for them, longest first.
    folders: Vec<(String, String)>,
    /// Whole words and what stands in for them.
    words: Vec<(String, String)>,
}

impl Scrubber {
    /// For this machine and these settings: the home, settings, game and
    /// song folders, the account's name and the players' own profile names.
    pub fn new(store: &ConfigStore, extra_songs: &[PathBuf]) -> Self {
        let mut s = Scrubber::default();
        for r in store.song_roots().iter().chain(extra_songs) {
            s.folder(r, "[songs]");
        }
        s.folder(store.dir(), "[settings]");
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
        {
            s.folder(&dir, "[game]");
        }
        for var in ["USERPROFILE", "HOME"] {
            if let Some(home) = std::env::var_os(var) {
                s.folder(Path::new(&home), "~");
            }
        }
        for var in ["USERNAME", "USER", "COMPUTERNAME", "HOSTNAME"] {
            if let Ok(name) = std::env::var(var) {
                s.word(&name, "[name]");
            }
        }
        let stock = Launchers::default();
        for l in store.launchers_sorted() {
            if stock.get(&l.name).is_none() {
                s.word(&l.name, "[player]");
            }
        }
        s
    }

    fn folder(&mut self, path: &Path, with: &str) {
        let p = path.to_string_lossy();
        let p = p.trim_end_matches(['/', '\\']);
        // A root such as "/" or "C:" would match everywhere.
        if p.chars().count() < 4 {
            return;
        }
        // Debug-printed Windows paths have doubled backslashes.
        for form in [p.to_string(), p.replace('\\', "/"), p.replace('\\', "\\\\")] {
            if !self.folders.iter().any(|(f, _)| *f == form) {
                self.folders.push((form, with.to_string()));
            }
        }
        self.folders
            .sort_by_key(|(f, _)| std::cmp::Reverse(f.chars().count()));
    }

    fn word(&mut self, word: &str, with: &str) {
        let word = word.trim();
        // "root" is every Batocera machine's account.
        if !word.is_empty() && !word.eq_ignore_ascii_case("root") {
            self.words.push((word.to_string(), with.to_string()));
            self.words
                .sort_by_key(|(w, _)| std::cmp::Reverse(w.chars().count()));
        }
    }

    /// `text` without the names and folders.
    pub fn clean(&self, text: &str) -> String {
        let mut t = text.to_string();
        for (from, to) in &self.folders {
            t = replace(&t, from, to, false);
        }
        t = private_folders(&t);
        for (from, to) in &self.words {
            t = replace(&t, from, to, true);
        }
        t.split_inclusive(char::is_whitespace)
            .map(clean_token)
            .collect()
    }
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Replaces `from`, whatever its case; with `whole` only where it isn't part
/// of a longer word.
fn replace(text: &str, from: &str, to: &str, whole: bool) -> String {
    let t: Vec<char> = text.chars().collect();
    let f: Vec<char> = from.chars().collect();
    if f.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < t.len() {
        let end = i + f.len();
        let found = end <= t.len()
            && t[i..end].iter().zip(&f).all(|(a, b)| same(*a, *b))
            && (!whole
                || ((i == 0 || !t[i - 1].is_alphanumeric())
                    && (end == t.len() || !t[end].is_alphanumeric())));
        if found {
            out.push_str(to);
            i = end;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// Account folders of anyone else on the machine: `C:\Users\NAME`,
/// `/home/NAME`, `/Users/NAME`.
fn private_folders(text: &str) -> String {
    let mut t = text.to_string();
    for root in ["\\users\\", "\\\\users\\\\", "/users/", "/home/"] {
        let mut out = String::new();
        let mut rest = t.as_str();
        // ASCII lowercase keeps every byte position.
        while let Some(at) = rest.to_ascii_lowercase().find(root) {
            let (head, tail) = rest.split_at(at + root.len());
            out.push_str(head);
            let n = tail.find(['/', '\\', '"', '\n', ':']).unwrap_or(tail.len());
            out.push_str("[name]");
            rest = &tail[n..];
        }
        out.push_str(rest);
        t = out;
    }
    t
}

/// One word with the space after it: mail and network addresses, and names
/// devices are given ("Sam's headphones").
fn clean_token(token: &str) -> String {
    let word = token.trim_end();
    let space = &token[word.len()..];
    let core = word.trim_matches(|c: char| !c.is_alphanumeric());
    let swap = |with: &str| format!("{}{space}", word.replacen(core, with, 1));
    if core.is_empty() {
        return token.to_string();
    }
    if core
        .split_once('@')
        .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'))
    {
        return swap("[mail]");
    }
    let host = core.rsplit("//").next().unwrap_or(core);
    let host = host.split(['/', ':']).next().unwrap_or(host);
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return swap("[address]");
    }
    if let Some(owner) = core.strip_suffix("'s").or(core.strip_suffix("\u{2019}s")) {
        if owner.chars().next().is_some_and(char::is_uppercase) {
            return swap("[name]'s");
        }
    }
    token.to_string()
}

/// The parts of a log worth reading: its GPU and audio lines, its last
/// warnings and errors, and how it ends.
fn log_extract(log: &str) -> Vec<String> {
    // The audio decoder's info lines say nothing and crowd out the rest.
    let lines: Vec<&str> = log
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.contains(" INFO  symphonia"))
        .collect();
    let mut keep = vec![false; lines.len()];
    let mut problems = 0;
    for (i, l) in lines.iter().enumerate().rev() {
        let head: String = l.chars().take(60).collect();
        let problem = head.contains(" WARN ") || head.contains(" ERROR ");
        if problem && problems < PROBLEMS {
            problems += 1;
            keep[i] = true;
        }
        if i + LAST >= lines.len() {
            keep[i] = true;
        }
    }
    let mut out = Vec::new();
    let mut skipped = false;
    for (l, k) in lines.iter().zip(keep) {
        if !k {
            skipped = true;
            continue;
        }
        if std::mem::take(&mut skipped) {
            out.push("...".to_string());
        }
        let mut s: String = l.chars().take(LINE_MAX).collect();
        if l.chars().count() > LINE_MAX {
            s.push_str("...");
        }
        out.push(s);
    }
    out
}

/// What the log says after `mark`, first time.
fn log_value(log: &str, mark: &str) -> Option<String> {
    log.lines()
        .find_map(|l| l.split_once(mark).map(|(_, v)| v.trim().to_string()))
}

/// Puts the report together. `prev` (the run before this one) is only used
/// when it ended in a crash; `log` is None to leave the logs out.
pub fn build(facts: &Facts, log: Option<&str>, prev: Option<&str>, scrub: &Scrubber) -> Report {
    let mut text = format!("Version: {}\nSystem: {}\n", facts.version, facts.system);
    for (k, v) in &facts.more {
        text.push_str(&format!("{k}: {v}\n"));
    }
    if let Some(prev) = prev.filter(|p| p.contains(CRASH_MARK)) {
        text.push_str("\nLog of the run before, which crashed:\n");
        text.push_str(&log_extract(prev).join("\n"));
        text.push('\n');
    }
    if let Some(log) = log {
        text.push_str("\nLog:\n");
        text.push_str(&log_extract(log).join("\n"));
        text.push('\n');
    }
    Report {
        version: facts.version.clone(),
        system: scrub.clean(&facts.system),
        text: scrub.clean(&text),
    }
}

/// The report for this machine. `more` adds what only the running game knows.
pub fn collect(
    store: &ConfigStore,
    songs: &[PathBuf],
    more: Vec<(String, String)>,
    with_log: bool,
) -> Report {
    let logs = store.dir().join("logs");
    let read = |name: &str| {
        std::fs::read(logs.join(name))
            .ok()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    };
    let log = read(crate::console::LOG_FILE);
    let prev = read(crate::console::PREV_LOG_FILE);
    let mut facts = Facts {
        version: stepcraft_config::version_label().to_string(),
        system: system(),
        more: Vec::new(),
    };
    if let Some(gpu) = log.as_deref().and_then(|l| log_value(l, "] GPU: ")) {
        facts.more.push(("Graphics".into(), gpu));
    }
    facts.more.extend(more);
    let (log, prev) = if with_log { (log, prev) } else { (None, None) };
    build(
        &facts,
        log.as_deref(),
        prev.as_deref(),
        &Scrubber::new(store, songs),
    )
}

/// Writes the report to `<config>/logs/problem-report.txt`.
pub fn save(store: &ConfigStore, report: &Report) -> Result<PathBuf> {
    let dir = store.dir().join("logs");
    std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
    let path = dir.join(REPORT_FILE);
    std::fs::write(&path, &report.text).with_context(|| path.display().to_string())?;
    Ok(path)
}

/// The new-issue page, with the version and system filled in. The rest of
/// the report is pasted by the player: a long link doesn't open everywhere.
pub fn url(form: Form, report: &Report) -> String {
    match form {
        Form::Idea => format!("https://github.com/{REPO}/issues/new?template=idea.yml"),
        Form::Problem => {
            let system: String = report.system.chars().take(200).collect();
            format!(
                "https://github.com/{REPO}/issues/new?template=problem.yml&version={}&system={}",
                encode(&report.version),
                encode(&system)
            )
        }
    }
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `text` cut into lines of at most `width` characters, to show on screen.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines() {
        let c: Vec<char> = l.chars().collect();
        if c.is_empty() {
            out.push(String::new());
        }
        out.extend(c.chunks(width.max(1)).map(|p| p.iter().collect()));
    }
    out
}

/// The operating system, its version and the processor type.
fn system() -> String {
    format!("{} ({})", os_name(), std::env::consts::ARCH)
}

#[cfg(windows)]
fn os_name() -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd")
        .args(["/C", "ver"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Windows".into())
}

#[cfg(not(windows))]
fn os_name() -> String {
    if let Ok(v) = std::fs::read_to_string("/usr/share/batocera/batocera.version") {
        return format!("Batocera {}", v.trim());
    }
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        })
        .unwrap_or_else(|| std::env::consts::OS.into())
}

/// Shows `dir` in the system's file manager.
pub fn open_folder(dir: &std::path::Path) -> std::io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let dir = std::path::absolute(dir)?;
    let mut child = std::process::Command::new(program).arg(dir).spawn()?;
    // Picks up its exit without waiting for it here.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scrubber() -> Scrubber {
        let mut s = Scrubber::default();
        s.folder(Path::new("C:\\Users\\samwise"), "~");
        s.folder(Path::new("D:\\Sam's Kids\\Songs"), "[songs]");
        s.word("samwise", "[name]");
        s.word("Zo\u{eb}", "[player]");
        s
    }

    #[test]
    fn names_and_folders_are_taken_out() {
        let s = scrubber();
        for (from, to) in [
            (
                "config in C:\\Users\\Samwise\\AppData",
                "config in ~\\AppData",
            ),
            ("\"C:\\\\Users\\\\samwise\\\\x\"", "\"~\\\\x\""),
            (
                "song folder D:\\Sam's Kids\\Songs\\Pack not found",
                "song folder [songs]\\Pack not found",
            ),
            ("ZO\u{cb}: new pad best", "[player]: new pad best"),
            ("Zo\u{eb}lle stays", "Zo\u{eb}lle stays"),
            ("/home/pat/songs", "/home/[name]/songs"),
            ("E:\\Users\\Pat Lee\\x", "E:\\Users\\[name]\\x"),
            ("wled 192.168.1.40:21324 lost", "wled [address] lost"),
            ("http://10.0.0.7/json failed", "[address] failed"),
            ("from pat@example.com.", "from [mail]."),
            (
                "audio: Pat's AirPods at 48000 Hz",
                "audio: [name]'s AirPods at 48000 Hz",
            ),
            ("it's 60 fps", "it's 60 fps"),
        ] {
            assert_eq!(s.clean(from), to);
        }
    }

    #[test]
    fn a_settings_folder_gives_its_own_names() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConfigStore::open(dir.path()).unwrap();
        let mut l = store.default_launcher().clone();
        let stock = l.name.clone();
        l.name = "Frodo".into();
        store.launcher_create(l).unwrap();
        let s = Scrubber::new(&store, &[PathBuf::from("/media/disk/Dance")]);
        let line = format!(
            "FRODO and {stock}: {}/plays, /media/disk/Dance/Pack",
            dir.path().display()
        );
        assert_eq!(
            s.clean(&line),
            format!("[player] and {stock}: [settings]/plays, [songs]/Pack")
        );
    }

    #[test]
    fn the_log_keeps_problems_and_the_end() {
        let mut log = String::from("[t INFO  x] first\n[t WARN  x] early trouble\n");
        for i in 0..200 {
            log.push_str(&format!("[t INFO  x] line {i}\n"));
        }
        let l = log_extract(&log);
        assert_eq!(l[0], "...");
        assert_eq!(l[1], "[t WARN  x] early trouble");
        assert_eq!(l[2], "...");
        assert_eq!(l.len(), 3 + LAST);
        assert_eq!(l.last().unwrap(), "[t INFO  x] line 199");
    }

    #[test]
    fn the_run_before_only_counts_when_it_crashed() {
        let f = Facts {
            version: "v".into(),
            system: "s".into(),
            more: vec![("Graphics".into(), "g".into())],
        };
        let s = Scrubber::default();
        let r = build(&f, Some("now"), Some("fine"), &s);
        assert_eq!(r.text, "Version: v\nSystem: s\nGraphics: g\n\nLog:\nnow\n");
        let r = build(&f, Some("now"), Some("[t ERROR x] crashed: oh"), &s);
        assert!(r.text.contains("crashed: oh"));
        let r = build(&f, None, None, &s);
        assert!(!r.text.contains("Log"));
    }

    #[test]
    fn the_link_is_short_and_encoded() {
        let r = Report {
            version: "20270101_0900".into(),
            system: "Ubuntu 26.04 & more \u{e9}".repeat(40),
            text: String::new(),
        };
        let u = url(Form::Problem, &r);
        assert!(u.contains("version=20270101_0900&system=Ubuntu%2026.04%20%26%20more%20%C3%A9"));
        assert!(u.len() < 1500, "{}", u.len());
        // The forms the links name are in the repo, with those fields.
        let forms = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/ISSUE_TEMPLATE");
        let problem = std::fs::read_to_string(forms.join("problem.yml")).unwrap();
        assert!(problem.contains("id: version") && problem.contains("id: system"));
        assert!(forms.join("idea.yml").exists());
    }

    #[test]
    fn long_lines_wrap() {
        assert_eq!(wrap("abcde\n\nf", 2), ["ab", "cd", "e", "", "f"]);
    }
}
