use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{json, Value};
use stepcraft_config::ConfigStore;
use stepcraft_mcp::{codes, GameControl, McpServer, LATEST_HANDSHAKE_VERSION};

struct Harness {
    _dir: tempfile::TempDir,
    server: McpServer,
    next_id: i64,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::open_with_platform(dir.path(), "windows").unwrap();
        Harness {
            _dir: dir,
            server: McpServer::new(store),
            next_id: 0,
        }
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let msg =
            json!({ "jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params });
        let line = self
            .server
            .handle_line(&msg.to_string())
            .expect("a response");
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["id"], self.next_id);
        v
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let v = self.request(method, params);
        assert!(v.get("error").is_none(), "{v}");
        v["result"].clone()
    }

    /// Call a tool; returns (structuredContent, isError).
    fn tool(&mut self, name: &str, args: Value) -> (Value, bool) {
        let r = self.result("tools/call", json!({ "name": name, "arguments": args }));
        let text = r["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            r["structuredContent"]
        );
        (
            r["structuredContent"].clone(),
            r["isError"].as_bool().unwrap(),
        )
    }

    fn ok(&mut self, name: &str, args: Value) -> Value {
        let (v, is_err) = self.tool(name, args);
        assert!(!is_err, "{name}: {v}");
        v
    }

    fn fails(&mut self, name: &str, args: Value) -> String {
        let (v, is_err) = self.tool(name, args);
        assert!(is_err, "{name} should fail: {v}");
        v["error"].as_str().unwrap().to_string()
    }
}

#[test]
fn handshake_and_lifecycle() {
    let mut h = Harness::new();
    let r = h.result(
        "initialize",
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }),
    );
    assert_eq!(r["protocolVersion"], "2025-06-18");
    assert_eq!(r["serverInfo"]["name"], "stepcraft-mcp");
    assert!(r["capabilities"]["tools"].is_object());
    assert!(h
        .server
        .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
        .is_none());
    assert_eq!(h.result("ping", json!({})), json!({}));

    // Unknown or stateless-only versions fall back to the newest handshake version.
    let r = h.result(
        "initialize",
        json!({ "protocolVersion": "2099-01-01", "capabilities": {} }),
    );
    assert_eq!(r["protocolVersion"], LATEST_HANDSHAKE_VERSION);
    let r = h.result(
        "initialize",
        json!({ "protocolVersion": "2026-07-28", "capabilities": {} }),
    );
    assert_eq!(r["protocolVersion"], LATEST_HANDSHAKE_VERSION);
}

#[test]
fn stateless_2026_lifecycle() {
    let mut h = Harness::new();
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "t", "version": "1" }
    });
    let r = h.result("server/discover", json!({ "_meta": meta }));
    assert_eq!(r["resultType"], "complete");
    assert!(r["supportedVersions"]
        .as_array()
        .unwrap()
        .contains(&json!("2026-07-28")));
    assert_eq!(
        r["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "stepcraft-mcp"
    );

    let r = h.result("tools/list", json!({ "_meta": meta }));
    assert_eq!(r["resultType"], "complete");
    assert_eq!(r["ttlMs"], 0);
    let r = h.result(
        "tools/call",
        json!({ "_meta": meta, "name": "launcher_list", "arguments": {} }),
    );
    assert_eq!(r["resultType"], "complete");
    assert_eq!(r["isError"], false);

    // Missing client capabilities.
    let v = h.request(
        "tools/list",
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "2026-07-28" } }),
    );
    assert_eq!(v["error"]["code"], codes::INVALID_PARAMS);
    // Unknown version.
    let v = h.request(
        "tools/list",
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "1999-01-01" } }),
    );
    assert_eq!(v["error"]["code"], codes::UNSUPPORTED_PROTOCOL_VERSION);
    assert!(v["error"]["data"]["supported"].is_array());
    // Legacy results don't carry resultType.
    assert!(h
        .result("tools/list", json!({}))
        .get("resultType")
        .is_none());
}

#[test]
fn json_rpc_errors() {
    let mut h = Harness::new();
    let v: Value = serde_json::from_str(&h.server.handle_line("{nope").unwrap()).unwrap();
    assert_eq!(v["error"]["code"], codes::PARSE_ERROR);
    assert_eq!(v["id"], Value::Null);
    assert_eq!(
        h.request("does/not/exist", json!({}))["error"]["code"],
        codes::METHOD_NOT_FOUND
    );
    assert_eq!(
        h.request("tools/call", json!({ "name": "nope" }))["error"]["code"],
        codes::INVALID_PARAMS
    );
    let v: Value =
        serde_json::from_str(&h.server.handle_line(r#"{"jsonrpc":"2.0","id":9}"#).unwrap())
            .unwrap();
    assert_eq!(v["error"]["code"], codes::INVALID_REQUEST);
    // Responses from the client are ignored.
    assert!(h
        .server
        .handle_line(r#"{"jsonrpc":"2.0","id":3,"result":{}}"#)
        .is_none());
    assert!(h.server.handle_line("   ").is_none());
}

#[test]
fn tools_listed_with_schemas_and_annotations() {
    let mut h = Harness::new();
    let r = h.result("tools/list", json!({}));
    let tools = r["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in [
        "settings_get",
        "settings_set",
        "settings_list",
        "launcher_list",
        "launcher_create",
        "launcher_update",
        "launcher_delete",
        "launcher_duplicate",
        "profiles_join",
        "profile_split",
        "bindings_list",
        "binding_add",
        "binding_remove",
        "favorites_list",
        "favorite_add",
        "favorite_remove",
        "collections_list",
        "collection_add",
        "collection_remove",
        "scores_get",
        "bundle_export",
        "bundle_import",
        "game_launch_profile",
        "game_quit",
        "game_screenshot",
        "game_state",
        "input_devices",
        "input_live",
        "songs_list",
        "songs_rescan",
        "calibration_run",
        "theme_get",
        "theme_set",
    ] {
        assert!(names.contains(&n), "{n} missing");
    }
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        assert!(t["annotations"]["readOnlyHint"].is_boolean());
        assert!(t["annotations"]["destructiveHint"].is_boolean());
        assert!(t["description"].as_str().unwrap().len() > 10);
    }
    let find = |n: &str| tools.iter().find(|t| t["name"] == n).unwrap().clone();
    assert_eq!(find("settings_get")["annotations"]["readOnlyHint"], true);
    assert_eq!(
        find("launcher_delete")["annotations"]["destructiveHint"],
        true
    );
    assert_eq!(find("settings_set")["annotations"]["readOnlyHint"], false);
}

#[test]
fn settings_tools() {
    let mut h = Harness::new();
    let v = h.ok(
        "settings_get",
        json!({ "path": "settings.audio.global_offset_ms" }),
    );
    assert_eq!(v["value"], json!(0.0));
    let v = h.ok(
        "settings_set",
        json!({ "path": "settings.audio.global_offset_ms", "value": -15 }),
    );
    assert_eq!(v["value"], json!(-15.0));
    assert_eq!(h.server.store().machine().audio.global_offset_ms, -15.0);
    let e = h.fails(
        "settings_set",
        json!({ "path": "settings.gameplay.double_tap_ms", "value": 5 }),
    );
    assert!(e.contains("50..=1000"), "{e}");
    let e = h.fails(
        "settings_set",
        json!({ "path": "settings.bogus", "value": 5 }),
    );
    assert!(e.contains("unknown config path"), "{e}");

    let v = h.ok("settings_list", json!({ "prefix": "settings.audio" }));
    let items = v["settings"].as_array().unwrap();
    assert_eq!(items.len(), 9);
    let off = items
        .iter()
        .find(|i| i["path"] == "settings.audio.global_offset_ms")
        .unwrap();
    assert_eq!(off["type"], "number");
    assert_eq!(off["value"], json!(-15.0));
    assert_eq!(off["per_machine"], true);

    // Songs without audio: hidden by default, per machine, a bool.
    let v = h.ok(
        "settings_get",
        json!({ "path": "settings.library.hide_songs_without_audio" }),
    );
    assert_eq!(v["value"], json!(true));
    assert_eq!(
        h.ok("song_roots_list", json!({}))["hide_songs_without_audio"],
        true
    );
    h.ok(
        "settings_set",
        json!({ "path": "settings.library.hide_songs_without_audio", "value": false }),
    );
    assert!(!h.server.store().machine().library.hide_songs_without_audio);
    assert_eq!(
        h.ok("song_roots_list", json!({}))["hide_songs_without_audio"],
        false
    );
    let e = h.fails(
        "settings_set",
        json!({ "path": "settings.library.hide_songs_without_audio", "value": "yes" }),
    );
    assert!(e.contains("true/false"), "{e}");

    let all = h.ok("settings_get", json!({}));
    assert_eq!(all["platform"], "windows");
    assert!(all["settings"]["gameplay"].is_object());

    let s = h.ok("config_schema", json!({ "file": "launchers" }));
    assert!(s["schema"].is_object());
}

#[test]
fn launcher_tools() {
    let mut h = Harness::new();
    let v = h.ok("launcher_list", json!({}));
    // Hardest first: C450, 1X, Guest.
    assert_eq!(v["launchers"].as_array().unwrap().len(), 3);
    assert_eq!(v["launchers"][0]["range_label"], "7-11");
    assert_eq!(v["launchers"][0]["nominal"], 9);
    assert_eq!(v["launchers"][2]["name"], "Guest");
    assert_eq!(v["launchers"][2]["range_label"], "ALL");
    h.fails("launcher_delete", json!({ "name": "Guest" }));
    assert_eq!(v["modes"].as_array().unwrap().len(), 6);
    assert_eq!(v["default_mode"], "solo");
    assert_eq!(v["default_preset"], "1X");

    let v = h.ok(
        "launcher_create",
        json!({ "name": "Team", "speed_mod": "C400", "min": 6, "nominal": 8, "max": 9 }),
    );
    assert_eq!(v["created"]["nominal"], 8);
    assert!(v["created"].get("play_mode").is_none());
    h.fails(
        "launcher_create",
        json!({ "name": "Team", "speed_mod": "C400", "min": 6, "nominal": 8, "max": 9 }),
    );
    h.fails(
        "launcher_create",
        json!({ "name": "Bad", "speed_mod": "C400", "min": 9, "nominal": 8, "max": 10 }),
    );
    h.fails(
        "launcher_create",
        json!({ "name": "Bad", "speed_mod": "fast", "min": 6, "nominal": 8, "max": 9 }),
    );

    h.ok(
        "launcher_duplicate",
        json!({ "name": "Team", "new_name": "Duo" }),
    );
    let v = h.ok(
        "launcher_update",
        json!({ "name": "Duo", "changes": { "min": 5, "max": 11 } }),
    );
    assert_eq!(v["updated"]["range_label"], "5-11");
    h.fails(
        "launcher_update",
        json!({ "name": "Duo", "changes": { "play_mode": "2P" } }),
    );

    // Duo (5/8/11) sorts between C450 (nominal 9) and Team (6/8/9).
    let v = h.ok("launcher_list", json!({}));
    let names: Vec<_> = v["launchers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["C450", "Team", "Duo", "1X", "Guest"]);

    // Two profiles as the sides of one, and apart again.
    h.fails("profiles_join", json!({ "name": "Team", "other": "Duo" }));
    h.ok(
        "launcher_update",
        json!({ "name": "Duo", "changes": { "play_style": "keyboard", "speed_mod": "C750" } }),
    );
    let v = h.ok("profiles_join", json!({ "name": "Team", "other": "Duo" }));
    assert_eq!(v["joined"], "Team");
    h.fails("launcher_delete", json!({ "name": "Duo" }));
    h.ok(
        "profile_split",
        json!({ "name": "Team", "new_name": "Duo" }),
    );

    h.ok("launcher_delete", json!({ "name": "Duo" }));
    h.fails("launcher_delete", json!({ "name": "Duo" }));
    h.ok(
        "settings_set",
        json!({ "path": "launchers.Team.background_brightness", "value": 0.4 }),
    );
    assert_eq!(
        h.server
            .store()
            .launchers()
            .get("Team")
            .unwrap()
            .background_brightness,
        0.4
    );
}

#[test]
fn binding_tools() {
    let mut h = Harness::new();
    let args = json!({
        "player": 2, "action": "Left",
        "device": { "kind": "hid", "vid": "0x03EB", "pid": "8041", "instance": "port-2" },
        "control": { "button": 1 }
    });
    let v = h.ok("binding_add", args.clone());
    assert_eq!(v["added"], true);
    assert_eq!(v["binding"]["binding"]["device"]["vid"], 0x03EB);
    assert_eq!(h.ok("binding_add", args.clone())["added"], false);
    let v = h.ok("bindings_list", json!({ "player": 2, "action": "left" }));
    assert!(v["bindings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["binding"]["device"]["instance"] == "port-2"));
    assert_eq!(h.ok("binding_remove", args.clone())["removed"], true);
    assert_eq!(h.ok("binding_remove", args)["removed"], false);

    h.ok(
        "binding_add",
        json!({ "player": 1, "layer": "menu", "action": "prev_group", "device": { "kind": "xinput", "slot": 0 }, "control": { "pad": "left_shoulder" } }),
    );
    h.ok("binding_add", json!({ "player": 1, "action": "start", "device": { "kind": "keyboard" }, "control": { "key": "Space" } }));
    h.fails("binding_add", json!({ "player": 5, "action": "left", "device": { "kind": "keyboard" }, "control": { "key": "Q" } }));
    h.fails("binding_add", json!({ "player": 1, "action": "jump", "device": { "kind": "keyboard" }, "control": { "key": "Q" } }));
    h.fails("binding_add", json!({ "player": 1, "action": "left", "device": { "kind": "hid", "vid": "zz", "pid": 1 }, "control": { "button": 1 } }));
}

#[test]
fn profile_tools() {
    let mut h = Harness::new();
    assert_eq!(
        h.ok("favorite_add", json!({ "song": "Pack/Song" }))["added"],
        true
    );
    assert_eq!(
        h.ok("favorites_list", json!({}))["favorites"],
        json!(["Pack/Song"])
    );
    assert_eq!(
        h.ok("favorite_remove", json!({ "song": "Pack/Song" }))["removed"],
        true
    );
    h.ok(
        "collection_add",
        json!({ "collection": "Stamina", "song": "Pack/Long" }),
    );
    h.ok("collection_add", json!({ "collection": "Empty" }));
    assert_eq!(
        h.ok("collections_list", json!({ "name": "Stamina" }))["songs"],
        json!(["Pack/Long"])
    );
    h.ok(
        "collection_remove",
        json!({ "collection": "Stamina", "song": "Pack/Long" }),
    );
    h.ok("collection_remove", json!({ "collection": "Empty" }));
    assert_eq!(
        h.ok("collections_list", json!({}))["collections"],
        json!({ "Stamina": [] })
    );

    h.server
        .store()
        .record_score(
            "C450",
            stepcraft_config::ScoreKey {
                song: "Pack/Song".into(),
                style: "dance-single".into(),
                difficulty: "Hard".into(),
                rate_mod: false,
                speed: stepcraft_config::SpeedTier::Any,
                side: None,
                steps: String::new(),
            },
            stepcraft_config::Score {
                percent: 93.2,
                ..Default::default()
            },
        )
        .unwrap();
    let v = h.ok(
        "scores_get",
        json!({ "song": "Pack/Song", "difficulty": "hard" }),
    );
    assert_eq!(v["scores"][0]["score"]["percent"], 93.2);
    assert_eq!(v["scores"][0]["profile"], "C450");
    assert_eq!(v["records"][0]["profile"], "C450");
    assert_eq!(v["records"][0]["score"]["percent"], 93.2);
    assert_eq!(
        h.ok("scores_get", json!({ "profile": "1X" }))["scores"],
        json!([])
    );
    assert_eq!(
        h.ok("scores_get", json!({ "style": "dance-double" }))["scores"],
        json!([])
    );
}

#[test]
fn bundle_tools() {
    let mut h = Harness::new();
    h.ok(
        "settings_set",
        json!({ "path": "settings.gameplay.recent_n", "value": 11 }),
    );
    let v = h.ok("bundle_export", json!({ "path": "backup.stepcraft" }));
    assert_eq!(v["manifest"]["format_version"], 1);
    let path = v["path"].as_str().unwrap().to_string();
    h.fails("bundle_export", json!({ "path": path }));
    h.ok("bundle_export", json!({ "path": path, "overwrite": true }));
    assert_eq!(
        h.ok("bundle_inspect", json!({ "path": path }))["manifest"]["platform"],
        "windows"
    );

    let mut other = Harness::new();
    let r = other.ok("bundle_import", json!({ "path": path }));
    assert_eq!(r["report"]["settings_imported"], true);
    assert_eq!(other.server.store().settings().gameplay.recent_n, 11);
    other.fails(
        "bundle_import",
        json!({ "path": "/definitely/not/here.stepcraft" }),
    );
}

#[test]
fn game_tools_are_stubs_until_running() {
    let mut h = Harness::new();
    for t in [
        "game_launch_profile",
        "game_quit",
        "game_screenshot",
        "game_state",
        "input_devices",
        "input_live",
        "songs_list",
        "songs_rescan",
        "calibration_run",
    ] {
        let e = h.fails(t, json!({}));
        assert!(
            e.contains("not available until the game is running"),
            "{t}: {e}"
        );
    }

    struct FakeGame;
    impl GameControl for FakeGame {
        fn call(&mut self, tool: &str, _: &Value) -> Result<Option<Value>, String> {
            Ok((tool == "game_state").then(|| json!({ "screen": "wheel" })))
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut server =
        McpServer::new(ConfigStore::open(dir.path()).unwrap()).with_game(Box::new(FakeGame));
    let line = server
        .handle_line(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "game_state" } }).to_string())
        .unwrap();
    let v: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["result"]["structuredContent"]["screen"], "wheel");
}

#[test]
fn picks_up_external_edits() {
    let mut h = Harness::new();
    let dir = h.server.store().dir().to_path_buf();
    // The game (another process) changes a value.
    let mut game = ConfigStore::open_with_platform(&dir, "windows").unwrap();
    game.set("settings.gameplay.most_played_n", json!(44))
        .unwrap();
    let p = dir.join("settings.toml");
    let text = std::fs::read_to_string(&p).unwrap();
    std::fs::write(&p, format!("{text}\n")).unwrap();
    assert_eq!(
        h.ok(
            "settings_get",
            json!({ "path": "settings.gameplay.most_played_n" })
        )["value"],
        44
    );
}

#[test]
fn serve_over_streams() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = McpServer::new(ConfigStore::open(dir.path()).unwrap());
    let input = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "t", "version": "0" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    ]
    .iter()
    .map(|v| v.to_string() + "\n")
    .collect::<String>();
    let mut out = Vec::new();
    server.serve(input.as_bytes(), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["result"]["protocolVersion"], "2025-11-25");
    assert!(lines[1]["result"]["tools"].as_array().unwrap().len() >= 29);
}

#[test]
fn binary_speaks_stdio() {
    let dir = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_stepcraft-mcp"))
        .arg("--config-dir")
        .arg(dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-11-25","capabilities":{{}},"clientInfo":{{"name":"t","version":"0"}}}}}}"#).unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"settings_get","arguments":{{"path":"settings.gameplay.recent_n"}}}}}}"#).unwrap();
    }
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let lines: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[1]["result"]["structuredContent"]["value"], 30);
    assert!(dir.path().join("launchers.toml").exists());
}

#[test]
fn theme_and_player_colours_through_settings() {
    let mut h = Harness::new();
    // Listed with a colour schema and a description.
    let v = h.ok("settings_list", json!({ "prefix": "settings.theme" }));
    let items: Vec<Value> = v["settings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| {
            let p = i["path"].as_str().unwrap();
            p.starts_with("settings.theme.colors") || p.starts_with("settings.theme.players")
        })
        .cloned()
        .collect();
    assert!(items.len() > 40, "{}", items.len());
    for i in &items {
        assert_eq!(i["type"], "color", "{i}");
        assert!(i["value"].as_str().unwrap().starts_with('#'));
        assert!(i["description"].as_str().unwrap().len() > 5);
        assert_eq!(i["per_machine"], false);
    }
    let p2 = items
        .iter()
        .find(|i| i["path"] == "settings.theme.players.p2")
        .unwrap();
    assert_eq!(p2["value"], "#3BC6F3");
    // Get / set by path; normalized; bad values refused.
    let v = h.ok(
        "settings_set",
        json!({ "path": "settings.theme.colors.accent", "value": "#0c6" }),
    );
    assert_eq!(v["value"], "#00CC66");
    let v = h.ok(
        "settings_get",
        json!({ "path": "settings.theme.colors.accent" }),
    );
    assert_eq!(v["value"], "#00CC66");
    let e = h.fails(
        "settings_set",
        json!({ "path": "settings.theme.colors.accent", "value": "green" }),
    );
    assert!(e.contains("not a colour"), "{e}");
    h.ok(
        "settings_set",
        json!({ "path": "settings.theme.players.p3", "value": "#00FF00" }),
    );
    assert_eq!(h.server.store().settings().theme.players.p3.0, 0x00FF00);
    // The schema documents the theme section.
    let s = h.ok("config_schema", json!({ "file": "settings" }));
    let text = s["schema"].to_string();
    assert!(text.contains("ThemeColors") && text.contains("PlayerColors"));
    // Noteskin and the round-3 settings are reachable too.
    let v = h.ok("settings_list", json!({}));
    let paths: Vec<&str> = v["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["path"].as_str().unwrap())
        .collect();
    for p in [
        "settings.gameplay.noteskin",
        "settings.input.spin_devices",
        "settings.input.raw_hid",
        "settings.launcher.default_mode",
        "settings.launcher.hidden_modes",
        "settings.launcher.default_preset",
    ] {
        assert!(paths.contains(&p), "{p} not listed");
    }
    h.ok(
        "settings_set",
        json!({ "path": "settings.input.spin_devices", "value": [{ "vid": "046D", "pid": "C408", "speed": 2.0 }] }),
    );
    // Raw HID: off by default, a bool MCP can toggle.
    let v = h.ok("settings_get", json!({ "path": "settings.input.raw_hid" }));
    assert_eq!(v["value"], json!(false));
    h.ok(
        "settings_set",
        json!({ "path": "settings.input.raw_hid", "value": true }),
    );
    let v = h.ok("settings_get", json!({ "path": "settings.input.raw_hid" }));
    assert_eq!(v["value"], json!(true));
    h.fails(
        "settings_set",
        json!({ "path": "settings.input.raw_hid", "value": "yes" }),
    );
    h.ok(
        "settings_set",
        json!({ "path": "settings.launcher.default_preset", "value": "C450" }),
    );
    h.ok(
        "settings_set",
        json!({ "path": "settings.gameplay.noteskin", "value": "classic" }),
    );
    h.fails(
        "settings_set",
        json!({ "path": "settings.gameplay.noteskin", "value": "metal" }),
    );
}

#[test]
fn theme_tools_set_and_reload() {
    let mut h = Harness::new();
    let v = h.ok("theme_get", json!({}));
    assert_eq!(v["noteskin"], "cyber");
    assert_eq!(v["players"]["p1"]["value"], "#EC008C");
    assert_eq!(v["players"]["p4"]["value"], "#FFB547");
    assert_eq!(v["colors"]["background"]["value"], "#07070B");
    assert!(v["colors"]["judgment_miss"]["description"].is_string());

    let v = h.ok(
        "theme_set",
        json!({ "colors": { "accent": "#00c060", "text": "#fff" }, "players": { "p2": "#123456" }, "noteskin": "classic" }),
    );
    assert_eq!(v["changed"], 4);
    assert_eq!(v["colors"]["accent"]["value"], "#00C060");
    assert_eq!(v["colors"]["text"]["value"], "#FFFFFF");
    assert_eq!(v["players"]["p2"]["value"], "#123456");
    assert_eq!(v["noteskin"], "classic");

    // A bad entry changes nothing.
    let e = h.fails(
        "theme_set",
        json!({ "colors": { "accent": "#111111", "nope": "#000000" } }),
    );
    assert!(e.contains("unknown theme colour"), "{e}");
    let e = h.fails("theme_set", json!({ "colors": { "accent": "red" } }));
    assert!(e.contains("accent"), "{e}");
    h.fails("theme_set", json!({ "players": { "p5": "#000000" } }));
    h.fails("theme_set", json!({}));
    assert_eq!(h.server.store().settings().theme.colors.accent.0, 0x00C060);

    // Saved to disk: a second store (the running game) reloads it.
    let dir = h.server.store().dir().to_path_buf();
    let mut game = ConfigStore::open_with_platform(&dir, "windows").unwrap();
    assert_eq!(game.settings().theme.colors.accent.0, 0x00C060);
    std::thread::sleep(std::time::Duration::from_millis(20));
    h.ok("theme_set", json!({ "colors": { "accent": "#ABCDEF" } }));
    let changed = game.reload_if_changed().unwrap();
    assert_eq!(changed, vec![stepcraft_config::ConfigFile::Settings]);
    assert_eq!(game.settings().theme.colors.accent.0, 0xABCDEF);
    assert_eq!(game.settings().theme.players.p2.0, 0x123456);

    // Reset restores the defaults.
    let v = h.ok("theme_set", json!({ "reset": true }));
    assert_eq!(v["colors"]["accent"]["value"], "#EC008C");
    assert_eq!(v["players"]["p2"]["value"], "#3BC6F3");
}

#[test]
fn song_root_tools() {
    let mut h = Harness::new();
    let dir = h.server.store().dir().to_path_buf();
    std::fs::create_dir_all(dir.join("Dropbox Songs")).unwrap();
    let v = h.ok("song_roots_list", json!({}));
    assert_eq!(v["roots"][0]["path"], "Songs");
    let v = h.ok("song_roots_add", json!({ "path": "Dropbox Songs" }));
    assert_eq!(v["added"], true);
    assert_eq!(v["exists"], true);
    let v = h.ok(
        "song_roots_add",
        json!({ "path": "G:/My Drive/DDR", "position": 1 }),
    );
    assert_eq!(v["exists"], false);
    let paths: Vec<&str> = v["roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["G:/My Drive/DDR", "Songs", "Dropbox Songs"]);
    // Adding again is a no-op.
    assert_eq!(
        h.ok("song_roots_add", json!({ "path": "Songs" }))["added"],
        false
    );
    assert_eq!(
        h.server.store().machine().library.song_roots,
        ["G:/My Drive/DDR", "Songs", "Dropbox Songs"]
    );
    let v = h.ok("song_roots_remove", json!({ "index": 1 }));
    assert_eq!(v["removed"], "G:/My Drive/DDR");
    let v = h.ok("song_roots_remove", json!({ "path": "Songs" }));
    assert_eq!(v["roots"].as_array().unwrap().len(), 1);
    h.fails("song_roots_remove", json!({ "path": "nope" }));
    h.fails("song_roots_remove", json!({}));
}

#[test]
fn noteskins_from_user_folders_by_name_and_per_player() {
    let mut h = Harness::new();
    let dir = h.server.store().dir().to_path_buf();
    // A skin in <config>/NoteSkins/dance and one in an "ITGmania install".
    let mine = dir.join("NoteSkins").join("dance").join("Mine");
    std::fs::create_dir_all(&mine).unwrap();
    std::fs::write(mine.join("metrics.ini"), "").unwrap();
    let itg = dir
        .join("ITGmania")
        .join("NoteSkins")
        .join("dance")
        .join("Metal");
    std::fs::create_dir_all(&itg).unwrap();
    std::fs::write(itg.join("NoteSkin.lua"), "return ...").unwrap();
    let v = h.ok("noteskins_list", json!({}));
    let names: Vec<&str> = v["noteskins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["flat", "classic", "cyber", "Mine"]);
    assert_eq!(v["selected"]["p3"], "cyber");
    h.ok(
        "settings_set",
        json!({ "path": "settings.library.noteskin_dirs", "value": ["ITGmania"] }),
    );
    let v = h.ok("noteskins_list", json!({}));
    assert_eq!(v["noteskins"][4]["name"], "Metal");
    assert_eq!(v["noteskins"][4]["source"], "folder");

    let v = h.ok("theme_set", json!({ "noteskin": "mine" }));
    assert_eq!(v["noteskin"], "Mine");
    let v = h.ok(
        "theme_set",
        json!({ "noteskin": "metal", "noteskin_player": 2 }),
    );
    assert_eq!(
        v["noteskins_per_player"],
        json!(["Mine", "Metal", "Mine", "Mine"])
    );
    let e = h.fails("theme_set", json!({ "noteskin": "nope" }));
    assert!(e.contains("available"), "{e}");
    let v = h.ok(
        "theme_set",
        json!({ "noteskin": null, "noteskin_player": 2 }),
    );
    assert_eq!(v["noteskins_per_player"][1], "Mine");
    let v = h.ok("theme_parts_list", json!({}));
    assert!(v["fonts"]["folder"].as_str().unwrap().ends_with("Fonts"));
}

#[test]
fn lights_status_and_test_without_the_game() {
    let mut h = Harness::new();
    let v = h.ok("lights_status", json!({}));
    assert_eq!(v["settings"]["enabled"], false);
    assert_eq!(v["running"], false);
    let e = h.fails("lights_test", json!({}));
    assert!(e.contains("no lights outputs"), "{e}");
    h.ok(
        "settings_set",
        json!({ "path": "settings.lights.drivers", "value": [{ "kind": "sextet_file", "path": "lights.out" }] }),
    );
    let v = h.ok("lights_status", json!({}));
    assert!(v["drivers"][0].as_str().unwrap().contains("lights.out"));
    let v = h.ok("lights_test", json!({ "seconds": 1 }));
    assert_eq!(v["status"]["outputs"][0]["connected"], true, "{v}");
    let dir = h.server.store().dir().to_path_buf();
    let text = std::fs::read_to_string(dir.join("lights.out")).unwrap();
    assert!(text.starts_with("A@@@@@@@@@@@@\nB@@@@@@@@@@@@\n"), "{text}");
}

#[test]
fn coinops_export_arguments() {
    use stepcraft_mcp::tools::coinops_args;
    let dir = std::path::Path::new("/cfg");
    let out = std::path::Path::new("/cfg/CoinOps");
    let a = coinops_args(
        dir,
        out,
        &json!({ "out": "CoinOps", "profiles": ["C450", "1X"], "seconds": 20, "fps": 60,
                 "size": "1280x720", "song": "Pack/Song", "logos_only": true }),
    )
    .unwrap();
    assert_eq!(
        a.join(" "),
        "--config-dir /cfg coinops --json --out /cfg/CoinOps --profile C450 --profile 1X \
         --seconds 20 --fps 60 --size 1280x720 --song Pack/Song --logos-only"
    );
    let a = coinops_args(dir, out, &json!({ "out": "x" })).unwrap();
    assert_eq!(a.len(), 6);
    assert!(coinops_args(dir, out, &json!({ "fps": 25 })).is_err());
    assert!(coinops_args(dir, out, &json!({ "size": "4k" })).is_err());
    assert!(coinops_args(dir, out, &json!({ "profiles": "C450" })).is_err());
    let mut h = Harness::new();
    let e = h.fails("coinops_export", json!({}));
    assert!(e.contains("out"), "{e}");
}

#[test]
fn song_timing_arguments() {
    use stepcraft_mcp::tools::song_timing_args;
    let dir = std::path::Path::new("/cfg");
    let of = |action: &str| song_timing_args(dir, &json!({ "action": action }));
    let base = "--config-dir /cfg check-timing --json";
    let plain = song_timing_args(dir, &json!({})).unwrap();
    assert_eq!(plain.join(" "), base);
    assert_eq!(of("fix").unwrap().join(" "), format!("{base} --fix"));
    assert_eq!(
        of("undo").unwrap().join(" "),
        format!("{base} --undo --no-check")
    );
    assert!(of("repair").is_err());
}

#[test]
fn clip_arguments() {
    use stepcraft_mcp::tools::clip_args;
    let dir = std::path::Path::new("cfg");
    let out = std::path::Path::new("out.mp4");
    let a = clip_args(
        dir,
        out,
        &json!({ "song": "chop", "mode": "4P", "at": 12.5, "speeds": ["1X", "3X", "C450", "M500"],
                 "chart": "9", "background": "none", "mute": true }),
    )
    .unwrap();
    let j = a.join(" ");
    assert!(
        j.starts_with("--config-dir cfg --mode 4P clip --json --out out.mp4 --song chop"),
        "{j}"
    );
    assert!(
        j.contains("--at 12.5") && j.contains("--speed M500") && j.contains("--chart 9"),
        "{j}"
    );
    assert!(
        j.contains("--background none") && j.ends_with("--mute"),
        "{j}"
    );
    assert!(clip_args(dir, out, &json!({ "song": "x", "speeds": ["fast"] })).is_err());
    assert!(clip_args(dir, out, &json!({ "song": "x", "background": "video" })).is_err());
    let m = clip_args(
        dir,
        out,
        &json!({ "song": "x", "mods": ["boost,drunk", "reverse"] }),
    )
    .unwrap()
    .join(" ");
    assert!(m.contains("--mods boost,drunk --mods reverse"), "{m}");
    assert!(clip_args(dir, out, &json!({ "song": "x", "mods": ["wobble"] })).is_err());
    assert!(clip_args(dir, out, &json!({ "out": "x" })).is_err());
}
