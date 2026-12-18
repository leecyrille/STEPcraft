//! The song pack optimizer tools, with a stand-in runner instead of FFmpeg.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use stepcraft_config::ConfigStore;
use stepcraft_mcp::McpServer;
use stepcraft_pack_optimizer::job::{self, Manager};

struct Harness {
    dir: tempfile::TempDir,
    server: McpServer,
    id: i64,
}

impl Harness {
    fn new(per_file: Duration) -> Self {
        let dir = tempfile::tempdir().unwrap();
        Self::open(dir, per_file)
    }

    fn open(dir: tempfile::TempDir, per_file: Duration) -> Self {
        let store = ConfigStore::open_with_platform(dir.path(), "windows").unwrap();
        let jobs = Manager::with_runner(move || job::test_runner(per_file));
        Harness {
            dir,
            server: McpServer::new(store).with_optimizer(jobs),
            id: 0,
        }
    }

    fn tool(&mut self, name: &str, args: Value) -> (Value, bool) {
        self.id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": self.id, "method": "tools/call", "params": { "name": name, "arguments": args } });
        let line = self.server.handle_line(&msg.to_string()).unwrap();
        let v: Value = serde_json::from_str(&line).unwrap();
        let r = &v["result"];
        (
            r["structuredContent"].clone(),
            r["isError"].as_bool().unwrap(),
        )
    }

    fn ok(&mut self, name: &str, args: Value) -> Value {
        let (v, e) = self.tool(name, args);
        assert!(!e, "{name}: {v}");
        v
    }

    fn fails(&mut self, name: &str, args: Value) -> String {
        let (v, e) = self.tool(name, args);
        assert!(e, "{name} should fail: {v}");
        v["error"].as_str().unwrap().to_string()
    }

    fn wait_phase(&mut self, phase: &str) -> Value {
        let t = Instant::now();
        loop {
            let v = self.ok("optimizer_status", json!({}));
            if v["phase"] == phase {
                return v;
            }
            assert!(t.elapsed() < Duration::from_secs(10), "{v}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// `<config>/Songs/Pack/Song N` with a simfile and an "MP3" each.
    fn pack(&self) -> PathBuf {
        let p = self.dir.path().join("Songs/Pack");
        for n in 1..=3 {
            let d = p.join(format!("Song {n}"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("s.sm"), "#TITLE:x;\n#MUSIC:s.mp3;\n").unwrap();
            std::fs::write(d.join("s.mp3"), vec![1u8; 50_000]).unwrap();
        }
        p
    }
}

#[test]
fn optimizer_tools_listed_and_settings() {
    let mut h = Harness::new(Duration::ZERO);
    h.id += 1;
    let line = h
        .server
        .handle_line(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string())
        .unwrap();
    let v: Value = serde_json::from_str(&line).unwrap();
    let tools = v["result"]["tools"].as_array().unwrap();
    for n in stepcraft_mcp::optimizer::NAMES {
        let t = tools
            .iter()
            .find(|t| t["name"] == n)
            .unwrap_or_else(|| panic!("{n}"));
        assert_eq!(t["inputSchema"]["type"], "object");
    }
    let find = |n: &str| tools.iter().find(|t| t["name"] == n).unwrap().clone();
    assert_eq!(
        find("optimizer_status")["annotations"]["readOnlyHint"],
        true
    );
    assert_eq!(
        find("optimizer_apply")["annotations"]["destructiveHint"],
        true
    );

    let v = h.ok("settings_list", json!({ "prefix": "settings.optimizer" }));
    assert_eq!(v["settings"].as_array().unwrap().len(), 3);
    let v = h.ok(
        "settings_set",
        json!({ "path": "settings.optimizer.video", "value": "H.264" }),
    );
    assert_eq!(v["value"], "h264");
    let e = h.fails(
        "settings_set",
        json!({ "path": "settings.optimizer.video", "value": "hevc" }),
    );
    assert!(e.contains("one of"), "{e}");

    let v = h.ok("optimizer_status", json!({}));
    assert_eq!(v["phase"], "idle");
    assert!(h
        .fails("optimizer_cancel", json!({}))
        .contains("no optimization"));
    assert!(h.fails("optimizer_apply", json!({})).contains("no "));
    assert!(h
        .fails("optimizer_start", json!({ "path": "Nope" }))
        .contains("no pack"));
    // Folders outside the song roots are refused.
    let outside = tempfile::tempdir().unwrap();
    let e = h.fails(
        "optimizer_start",
        json!({ "path": outside.path().display().to_string() }),
    );
    assert!(e.contains("not inside a song folder"), "{e}");
}

fn exists(p: &Path) -> bool {
    p.exists()
}

#[test]
fn start_watch_apply_and_discard() {
    let mut h = Harness::new(Duration::from_millis(20));
    let pack = h.pack();
    let v = h.ok("optimizer_packs", json!({ "sizes": true }));
    let packs = v["packs"].as_array().unwrap();
    assert_eq!(packs.len(), 1, "{v}");
    assert_eq!(packs[0]["name"], "Pack");
    assert_eq!(packs[0]["songs"], 3);
    assert_eq!(packs[0]["by_kind"]["audio"]["files"], 3);
    assert!(
        packs[0]["estimated_bytes_after"].as_u64().unwrap() < packs[0]["bytes"].as_u64().unwrap()
    );

    let v = h.ok(
        "optimizer_start",
        json!({ "path": "Pack", "video": "keep" }),
    );
    assert_eq!(v["phase"], "running");
    assert_eq!(v["choices"]["video"], "keep");
    assert!(v["estimate"]["bytes_after_estimate"].is_u64());
    // One job at a time.
    assert!(h
        .fails("optimizer_start", json!({ "path": "Pack" }))
        .contains("cancel it first"));
    let v = h.wait_phase("finished");
    assert_eq!(v["files_done"], 3);
    assert_eq!(v["songs_total"], 3);
    assert_eq!(v["media_before"], 150_000);
    assert_eq!(v["media_after"], 60_000);
    assert!(v["summary"].as_str().unwrap().contains("saved"), "{v}");
    assert!(exists(&pack.join("Song 1/s.mp3")), "untouched until apply");
    let v = h.ok("optimizer_packs", json!({}));
    assert_eq!(v["packs"][0]["finished_copy_waiting"], true);

    let v = h.ok("optimizer_apply", json!({}));
    assert_eq!(v["phase"], "applied");
    let backup = PathBuf::from(v["backup"].as_str().unwrap());
    assert!(backup.join("Song 2/s.mp3").is_file());
    assert!(pack.join("Song 2/s.opus").is_file());
    assert!(h.dir.path().join("rescan.request").is_file());

    // Again, then discard.
    h.ok(
        "optimizer_start",
        json!({ "path": pack.display().to_string() }),
    );
    h.wait_phase("finished");
    let v = h.ok("optimizer_discard", json!({}));
    assert_eq!(v["phase"], "discarded");
    assert!(!pack.parent().unwrap().join(job::STAGING_DIR).exists());
}

#[test]
fn cancel_and_pick_up_after_a_restart() {
    let mut h = Harness::new(Duration::from_millis(300));
    let pack = h.pack();
    h.ok("optimizer_start", json!({ "path": "Pack" }));
    let v = h.ok("optimizer_cancel", json!({}));
    assert_eq!(v["phase"], "cancelling");
    h.wait_phase("cancelled");
    assert!(!pack.parent().unwrap().join(job::STAGING_DIR).exists());

    // Finish one, then "restart" the server: the copy is still there.
    let mut h = {
        let Harness { dir, server, .. } = h;
        drop(server);
        Harness::open(dir, Duration::ZERO)
    };
    h.ok("optimizer_start", json!({ "path": "Pack" }));
    h.wait_phase("finished");
    let dir = {
        let Harness { dir, server, .. } = h;
        drop(server);
        dir
    };
    let mut h = Harness::open(dir, Duration::ZERO);
    assert_eq!(h.ok("optimizer_status", json!({}))["phase"], "idle");
    assert!(h
        .fails("optimizer_start", json!({ "path": "Pack" }))
        .contains("waiting"));
    let v = h.ok("optimizer_apply", json!({ "path": "Pack" }));
    assert_eq!(v["phase"], "applied", "{v}");
    assert!(pack.join("Song 3/s.opus").is_file());
}
