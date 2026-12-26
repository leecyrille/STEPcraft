//! Requests to the leaderboard server, through the system's `curl` as the
//! updater does (`crate::update`): the game links no TLS library.
//!
//! The account's token is given to curl on its standard input, so it is
//! never on a command line where other programs could read it.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

/// Why a request came to nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// The HTTP status; 0 when the server wasn't reached.
    pub status: u16,
    /// For the player to read.
    pub message: String,
    /// The account needs another name before it can play on.
    pub rename: bool,
}

impl Failure {
    pub(super) fn offline(message: impl Into<String>) -> Failure {
        Failure {
            status: 0,
            message: message.into(),
            rename: false,
        }
    }

    /// Worth sending again later: no connection, or the server's trouble.
    pub fn passing(&self) -> bool {
        matches!(self.status, 0 | 408 | 429 | 500..)
    }
}

/// A string for curl's config file.
fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => out.extend(['\\', c]),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn config(url: &str, token: Option<&str>, body: &Path, seconds: u32) -> String {
    let mut c = format!(
        "url = {}\ndata-binary = {}\nheader = \"content-type: application/json\"\n",
        quoted(url),
        quoted(&format!("@{}", body.display())),
    );
    if let Some(t) = token {
        c += &format!(
            "header = {}\n",
            quoted(&format!("authorization: Bearer {t}"))
        );
    }
    // Plain http only for a test server on this PC.
    let proto = if url.starts_with("http://127.0.0.1:") {
        "=http"
    } else {
        "=https"
    };
    c += &format!("proto = \"{proto}\"\nconnect-timeout = 10\nmax-time = {seconds}\n");
    c += &format!(
        "user-agent = \"StepStream/{}\"\nsilent\nshow-error\nwrite-out = \"\\n%{{http_code}}\"\n",
        env!("CARGO_PKG_VERSION")
    );
    c
}

/// Posts `body` to `url` and returns the JSON answer. `dir`: where the body
/// waits for curl.
pub fn post(
    url: &str,
    token: Option<&str>,
    body: &Value,
    dir: &Path,
    seconds: u32,
) -> Result<Value, Failure> {
    let file = dir.join(format!("request-{}.json", std::process::id()));
    std::fs::write(&file, body.to_string()).map_err(|e| Failure::offline(e.to_string()))?;
    let out = run(&config(url, token, &file, seconds));
    let _ = std::fs::remove_file(&file);
    answer(&out?)
}

fn run(config: &str) -> Result<Vec<u8>, Failure> {
    let mut cmd = Command::new("curl");
    // -q first: not the player's own .curlrc.
    cmd.args(["-q", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashing up from the GUI game.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|e| {
        Failure::offline(if e.kind() == std::io::ErrorKind::NotFound {
            "This needs the program \"curl\", which isn't installed.".into()
        } else {
            format!("curl: {e}")
        })
    })?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(config.as_bytes());
    }
    let done = child
        .wait_with_output()
        .map_err(|e| Failure::offline(format!("curl: {e}")))?;
    if !done.status.success() {
        log::info!("online: {}", String::from_utf8_lossy(&done.stderr).trim());
        return Err(Failure::offline("Can't connect to the server."));
    }
    Ok(done.stdout)
}

/// The JSON in curl's output, whose last line is the HTTP status.
fn answer(out: &[u8]) -> Result<Value, Failure> {
    let text = String::from_utf8_lossy(out);
    let (body, status) = text.rsplit_once('\n').unwrap_or((&text, ""));
    let status: u16 = status.trim().parse().unwrap_or(0);
    let value: Option<Value> = serde_json::from_str(body).ok();
    match (status, value) {
        (200, Some(v)) => Ok(v),
        (status, v) => {
            let v = v.unwrap_or_default();
            Err(Failure {
                status,
                message: v["error"]
                    .as_str()
                    .unwrap_or("The server didn't answer as it should.")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(200)
                    .collect(),
                rename: v["rename"] == true,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_told_apart() {
        assert_eq!(answer(b"{\"a\":1}\n200").unwrap()["a"], 1);
        let e = answer(b"{\"error\":\"No.\",\"rename\":true}\n403").unwrap_err();
        assert_eq!((e.status, e.message.as_str(), e.rename), (403, "No.", true));
        assert!(!e.passing());
        // A hotel's sign-in page, or a server that broke.
        for (out, status) in [("<html>\n200", 200), ("oops\n502", 502), ("", 0)] {
            assert_eq!(answer(out.as_bytes()).unwrap_err().status, status);
        }
        assert!(answer(b"\n503").unwrap_err().passing());
    }

    #[test]
    fn the_config_cant_be_broken_out_of() {
        let c = config(
            "https://x/\"\nurl = \"https://evil",
            Some("t\"\\"),
            Path::new("b"),
            5,
        );
        assert_eq!(c.lines().filter(|l| l.starts_with("url")).count(), 1);
        assert!(c.contains(r#""authorization: Bearer t\"\\""#));
        assert!(c.contains("proto = \"=https\""));
    }
}
