use serde_json::{json, Map, Value};
use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, Control, DeviceKey, PlayerBinding,
};
use stepcraft_config::{
    ConfigChange, ConfigError, ConfigFile, ConfigStore, Launcher, PlayMode, Score, ScoreKey,
    SpeedMod,
};

fn open(dir: &std::path::Path) -> ConfigStore {
    ConfigStore::open_with_platform(dir, "windows").unwrap()
}

#[test]
fn open_writes_defaults_and_reloads() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    for f in ConfigFile::ALL {
        assert!(dir.path().join(f.file_name()).exists(), "{f:?}");
    }
    assert_eq!(store.launchers().launchers.len(), 3);
    let again = open(dir.path());
    assert_eq!(again.settings(), store.settings());
    assert_eq!(again.bindings(), store.bindings());
}

#[test]
fn get_and_set_settings_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert_eq!(
        store.get("settings.gameplay.most_played_n").unwrap(),
        json!(30)
    );
    assert_eq!(
        store.get("settings.audio.global_offset_ms").unwrap(),
        json!(0.0)
    );

    let v = store
        .set("settings.audio.global_offset_ms", json!(-12.5))
        .unwrap();
    assert_eq!(v, json!(-12.5));
    assert_eq!(store.machine().audio.global_offset_ms, -12.5);
    assert_eq!(
        store
            .get("settings.machine.windows.audio.global_offset_ms")
            .unwrap(),
        json!(-12.5)
    );

    // Another platform's block is independent.
    store
        .set("settings.machine.android.audio.global_offset_ms", json!(30))
        .unwrap();
    assert_eq!(
        store.settings().machine["android"].audio.global_offset_ms,
        30.0
    );
    assert_eq!(store.machine().audio.global_offset_ms, -12.5);
    assert_eq!(
        store.settings().machine["android"].video.quality,
        stepcraft_config::Quality::Low
    );

    store
        .set("settings.video.resolution", json!("1280x720"))
        .unwrap();
    store.set("settings.video.vsync", json!(false)).unwrap();
    store
        .set("settings.gameplay.judge_windows.great_ms", json!(100))
        .unwrap();
    assert_eq!(
        store.settings().gameplay.judge_windows.great_ms,
        Some(100.0)
    );
    store
        .set("settings.gameplay.judge_windows.great_ms", Value::Null)
        .unwrap();
    assert_eq!(store.settings().gameplay.judge_windows.great_ms, None);
    store
        .set("settings.audio.device", json!("Speakers"))
        .unwrap();

    // Persisted.
    let again = open(dir.path());
    assert_eq!(again.machine().video.resolution.to_string(), "1280x720");
    assert!(!again.settings().video.vsync);
    assert_eq!(again.machine().audio.device.as_deref(), Some("Speakers"));
}

#[test]
fn set_rejects_bad_values() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    let before = store.settings().clone();
    for (path, v) in [
        ("settings.gameplay.recent_n", json!(0)),
        ("settings.gameplay.recent_n", json!("ten")),
        ("settings.video.resolution", json!("huge")),
        ("settings.video.quality", json!("ultra")),
        ("settings.audio.global_offset_ms", json!(5000)),
        ("settings.video.fullscreen", json!(1)),
    ] {
        let e = store.set(path, v).unwrap_err();
        assert!(matches!(e, ConfigError::Invalid { .. }), "{path}: {e}");
    }
    assert!(matches!(
        store.set("settings.nope", json!(1)),
        Err(ConfigError::UnknownPath(_))
    ));
    assert!(matches!(
        store.set("settings.gameplay", json!({})),
        Err(ConfigError::UnknownPath(_))
    ));
    assert!(store.set("bindings.x", json!(1)).is_err());
    assert_eq!(store.settings(), &before);
}

#[test]
fn list_covers_paths() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let list = store.list();
    let find = |p: &str| {
        list.iter()
            .find(|i| i.path == p)
            .unwrap_or_else(|| panic!("{p} missing"))
    };
    assert_eq!(find("settings.audio.global_offset_ms").value, json!(0.0));
    assert!(find("settings.audio.global_offset_ms").per_machine);
    assert!(!find("settings.gameplay.double_tap_ms").per_machine);
    assert_eq!(find("settings.gameplay.double_tap_ms").value, json!(300));
    assert_eq!(find("launchers.C450.max").value, json!(11));
    assert_eq!(find("launchers.C450.nominal").value, json!(9));
    find("settings.machine.windows.video.quality");
    // Every listed path is gettable, and settable with its own value.
    let mut store = store;
    for info in &list {
        assert_eq!(
            store.get(&info.path).unwrap_or(Value::Null),
            info.value,
            "{}",
            info.path
        );
        store
            .set(&info.path, info.value.clone())
            .unwrap_or_else(|e| panic!("{}: {e}", info.path));
    }
    let j = serde_json::to_value(find("launchers.C450.min")).unwrap();
    assert_eq!(j["type"], "integer");
    assert_eq!(j["max"], json!(99));
}

#[test]
fn launcher_crud() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    store.set("launchers.C450.max", json!(12)).unwrap();
    store.set("launchers.C450.min", json!(5)).unwrap();
    assert_eq!(store.launchers().get("C450").unwrap().range(), (5, 12));
    assert_eq!(store.launchers().get("C450").unwrap().range_label(), "5-12");
    // nominal above max is rejected and nothing changes.
    assert!(store.set("launchers.C450.nominal", json!(13)).is_err());
    assert!(store.set("launchers.C450.min", json!(0)).is_err());
    assert_eq!(store.launchers().get("C450").unwrap().nominal, 9);
    // Presets no longer carry a play mode.
    assert!(store.set("launchers.C450.play_mode", json!("2P")).is_err());
    // The mode is a launcher setting; labels are accepted.
    assert_eq!(
        store
            .set("settings.launcher.default_mode", json!("2P"))
            .unwrap(),
        json!("two_player")
    );
    assert_eq!(store.settings().launcher.default_mode, PlayMode::TwoPlayer);
    assert_eq!(
        store
            .set("settings.launcher.hidden_modes", json!(["4P", "doubles"]))
            .unwrap(),
        json!(["four_player", "doubles"])
    );
    assert!(store
        .set("settings.launcher.hidden_modes", json!(["5P"]))
        .is_err());
    assert_eq!(store.default_launcher().name, "1X");
    store
        .set("settings.launcher.default_preset", json!("C450"))
        .unwrap();
    assert_eq!(store.default_launcher().name, "C450");
    assert!(store
        .list()
        .iter()
        .any(|i| i.path == "settings.launcher.hidden_modes"));
    store
        .set("launchers.C450.speed_mod", json!("c500"))
        .unwrap();
    assert_eq!(
        store.get("launchers.C450.speed_mod").unwrap(),
        json!("C500")
    );
    assert!(store
        .set("launchers.C450.speed_mod", json!("1.1X"))
        .is_err());

    let l = Launcher::new("Doubles 8", SpeedMod::C(400), 6, 8, 10);
    store.launcher_create(l.clone()).unwrap();
    assert!(matches!(
        store.launcher_create(l),
        Err(ConfigError::AlreadyExists(_))
    ));
    assert!(store
        .launcher_create(Launcher::new("c450", SpeedMod::C(1), 1, 2, 3))
        .is_err());

    let dup = store.launcher_duplicate("Doubles 8", "Doubles 9").unwrap();
    assert_eq!(dup.nominal, 8);
    let mut patch = Map::new();
    // Moving the whole range at once works even though setting nominal 13
    // alone would break min <= nominal <= max.
    patch.insert("min".into(), json!(9));
    patch.insert("nominal".into(), json!(13));
    patch.insert("max".into(), json!(14));
    patch.insert("name".into(), json!("D9"));
    let up = store.launcher_update("Doubles 9", &patch).unwrap();
    assert_eq!(
        (up.name.as_str(), up.min, up.nominal, up.max),
        ("D9", 9, 13, 14)
    );
    let mut bad = Map::new();
    bad.insert("min".into(), json!(15));
    assert!(store.launcher_update("D9", &bad).is_err());
    assert!(store.launchers().get("Doubles 9").is_none());

    let order: Vec<_> = store
        .launchers_sorted()
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(order, ["Guest", "1X", "Doubles 8", "C450", "D9"]);

    store.launcher_delete("D9").unwrap();
    assert!(matches!(
        store.launcher_delete("D9"),
        Err(ConfigError::NotFound(_))
    ));

    let again = open(dir.path());
    assert_eq!(again.launchers(), store.launchers());
}

#[test]
fn built_in_presets_can_be_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    // The built-ins edit like any preset.
    store.set("launchers.1X.nominal", json!(5)).unwrap();
    store.set("launchers.1X.name", json!("One")).unwrap();
    // ...and delete, down to the last one besides Guest.
    store.launcher_delete("One").unwrap();
    assert!(matches!(
        store.launcher_delete("C450"),
        Err(ConfigError::Protected(_))
    ));
    assert_eq!(store.default_launcher().name, "C450");
    let again = open(dir.path());
    let names: Vec<_> = again
        .launchers()
        .launchers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["C450", "Guest"], "deleted built-ins stay deleted");

    // A hand-edited file without 1X keeps it out.
    std::fs::write(
        dir.path().join("launchers.toml"),
        "[[launcher]]\nname = \"C900\"\nspeed_mod = \"C900\"\nmin = 11\nnominal = 12\nmax = 13\n",
    )
    .unwrap();
    let again = open(dir.path());
    let names: Vec<_> = again
        .launchers()
        .launchers
        .iter()
        .map(|l| l.name.as_str())
        .collect();
    assert_eq!(names, ["C900", "Guest"]);

    // One with no presets at all gets 1X back (the menu needs one).
    std::fs::write(dir.path().join("launchers.toml"), "").unwrap();
    let again = open(dir.path());
    assert_eq!(again.launchers().own().count(), 1);
    assert_eq!(again.default_launcher().name, "1X");
}

#[test]
fn guest_comes_with_the_game() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    let file = dir.path().join("launchers.toml");
    let saved = || std::fs::read_to_string(&file).unwrap();
    assert!(!saved().contains("Guest"));
    // Not changed, renamed or deleted.
    for r in [
        store.set("launchers.Guest.speed_mod", json!("C300")).err(),
        store.set("launchers.Guest.name", json!("Me")).err(),
        store.launcher_delete("Guest").err(),
    ] {
        assert!(matches!(r, Some(ConfigError::Protected(_))), "{r:?}");
    }
    // A copy is an ordinary profile.
    let copy = store.launcher_duplicate("Guest", "Visitor").unwrap();
    assert!(!copy.guest() && copy.range() == (1, 99));

    // Hidden: gone from the menus, not started on either.
    store
        .set("settings.launcher.default_preset", json!("Guest"))
        .unwrap();
    assert!(store.default_launcher().guest());
    store
        .set("settings.launcher.show_guest", json!(false))
        .unwrap();
    assert!(store.launchers_sorted().iter().all(|l| !l.guest()));
    assert_eq!(store.default_launcher().name, "1X");

    // The preset it used to be goes from the file; its name still works. A
    // player's own "Guest" gets another name.
    let preset = |name: &str| {
        format!(
            "[[launcher]]\nname = \"{name}\"\nspeed_mod = \"C300\"\nmin = 1\nnominal = 2\nmax = 4\n"
        )
    };
    std::fs::write(
        &file,
        preset("Lee") + &preset("Guest - Beginner") + &preset("guest"),
    )
    .unwrap();
    let store = open(dir.path());
    let names: Vec<_> = store.launchers().own().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Lee", "Guest 2"]);
    assert!(!saved().contains("Beginner") && saved().contains("Guest 2"));
    let guest = store.launchers().get("Guest - Beginner").unwrap();
    assert_eq!(*guest, stepcraft_config::Launcher::guest_default());
    assert_eq!(open(dir.path()).launchers(), store.launchers());
}

#[test]
fn bad_file_is_reported_not_clobbered() {
    let dir = tempfile::tempdir().unwrap();
    open(dir.path());
    let p = dir.path().join("launchers.toml");
    std::fs::write(
        &p,
        "[[launcher]]\nname = \"X\"\nspeed_mod = \"C450\"\nmin = 9\nnominal = 8\nmax = 10\n",
    )
    .unwrap();
    let err = ConfigStore::open_with_platform(dir.path(), "windows").unwrap_err();
    assert!(matches!(err, ConfigError::Parse { .. }), "{err}");
    assert!(std::fs::read_to_string(&p).unwrap().contains("nominal = 8"));
}

#[test]
fn bindings_add_remove() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    let b = PlayerBinding {
        player: 2,
        layer: BindingLayer::Game,
        action: Action::Left,
        binding: Binding {
            device: DeviceKey::Hid {
                vid: 0x03EB,
                pid: 0x8041,
                instance: Some("2".into()),
            },
            control: Control::Button(1),
        },
    };
    assert!(store.binding_add(b.clone()).unwrap());
    assert!(!store.binding_add(b.clone()).unwrap());
    assert!(open(dir.path()).bindings().bindings.contains(&b));
    assert!(store.binding_remove(&b).unwrap());
    assert!(!store.binding_remove(&b).unwrap());
    let mut bad = b;
    bad.player = 5;
    assert!(store.binding_add(bad).is_err());
}

#[test]
fn profile_ops() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert!(store.favorite_add("Pack/Song").unwrap());
    assert!(!store.favorite_add("Pack/Song/").unwrap());
    assert!(store.favorite_add("../etc").is_err());
    assert!(store.collection_add("Warmup", "Pack/Song").unwrap());
    assert!(store.collection_add("Warmup", "Pack/Other").unwrap());
    assert!(store.collection_remove("Warmup", "Pack/Song").unwrap());
    assert!(store.collection_create("Empty").unwrap());
    store.record_play("Pack/Song").unwrap();
    let key = ScoreKey {
        song: "Pack/Song".into(),
        style: "dance-single".into(),
        difficulty: "Hard".into(),
        rate_mod: false,
        speed: stepcraft_config::SpeedTier::Any,
        side: Some(stepcraft_config::PlayStyle::Pad),
        steps: String::new(),
    };
    assert!(
        store
            .record_score(
                "C450",
                key.clone(),
                Score {
                    percent: 91.0,
                    ..Default::default()
                }
            )
            .unwrap()
            .new_best
    );
    assert!(
        !store
            .record_score(
                "C450",
                key.clone(),
                Score {
                    percent: 90.0,
                    ..Default::default()
                }
            )
            .unwrap()
            .new_best
    );

    let again = open(dir.path());
    let p = again.profile();
    assert!(p.favorites.contains("Pack/Song"));
    assert_eq!(p.collections["Warmup"], ["Pack/Other"]);
    assert!(p.collections["Empty"].is_empty());
    assert_eq!(p.songs["Pack/Song"].play_count, 1);
    assert_eq!(p.best_for("C450", &key).unwrap().percent, 91.0);
    assert_eq!(p.record(&key).unwrap().0, "C450");
    assert_eq!(
        again.get("profile.favorites").unwrap(),
        json!(["Pack/Song"])
    );

    store.collection_delete("Warmup").unwrap();
    assert!(store.collection_remove("Warmup", "x").is_err());
}

#[test]
fn notifications_and_external_reload() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    let rx = store.subscribe();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let s2 = seen.clone();
    store.on_change(move |c| s2.lock().unwrap().push(c.clone()));

    store.set("settings.gameplay.recent_n", json!(12)).unwrap();
    assert_eq!(
        rx.try_recv().unwrap(),
        ConfigChange {
            file: ConfigFile::Settings,
            path: Some("settings.gameplay.recent_n".into())
        }
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(store.reload_if_changed().unwrap().is_empty());

    // Another process (e.g. the MCP server) edits the files.
    let mut other = open(dir.path());
    other.set("launchers.C450.max", json!(12)).unwrap();
    // Ensure a different stamp even on coarse-mtime filesystems.
    let p = dir.path().join("launchers.toml");
    let text = std::fs::read_to_string(&p).unwrap();
    std::fs::write(&p, format!("{text}\n")).unwrap();

    assert_eq!(store.reload_if_changed().unwrap(), [ConfigFile::Launchers]);
    assert_eq!(store.launchers().get("C450").unwrap().max, 12);
    assert_eq!(
        rx.try_recv().unwrap(),
        ConfigChange {
            file: ConfigFile::Launchers,
            path: None
        }
    );
}

#[test]
fn schemas_generate() {
    for f in ConfigFile::ALL {
        let s = ConfigStore::json_schema(f);
        assert!(
            s.get("$schema").is_some() || s.get("properties").is_some(),
            "{f:?}"
        );
    }
    let s = ConfigStore::json_schema(ConfigFile::Launchers).to_string();
    assert!(s.contains("nominal"));
    assert!(!s.contains("play_mode"));
    let s = ConfigStore::json_schema(ConfigFile::Settings).to_string();
    assert!(s.contains("two_player_double"));
    assert!(s.contains("hidden_modes"));
}

#[test]
fn spin_devices_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert_eq!(store.get("settings.input.spin_devices").unwrap(), json!([]));
    let v = store
        .set(
            "settings.input.spin_devices",
            json!([{ "vid": "046d", "pid": 50184, "speed": 2.5, "axis": "x" }]),
        )
        .unwrap();
    assert_eq!(
        v,
        json!([{ "vid": "046D", "pid": "C408", "speed": 2.5, "axis": "x", "invert": false }])
    );
    let d = store.settings().input.spin_device(0x046D, 0xC408).unwrap();
    assert_eq!(d.speed, 2.5);
    assert_eq!(d.axis, stepcraft_config::SpinAxis::X);
    // Survives a reload from disk.
    let again = open(dir.path());
    assert_eq!(again.settings().input, store.settings().input);
    // Bad shapes are refused and nothing changes.
    for bad in [
        json!("x"),
        json!([1]),
        json!([{ "vid": "zz", "pid": "1" }]),
        json!([{ "pid": "1" }]),
    ] {
        assert!(
            store
                .set("settings.input.spin_devices", bad.clone())
                .is_err(),
            "{bad}"
        );
    }
    assert_eq!(store.settings().input.spin_devices.len(), 1);
    assert!(store
        .list()
        .iter()
        .any(|s| s.path == "settings.input.spin_devices"));
}

#[test]
fn new_presets_default_to_half_brightness() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    for l in &store.launchers().launchers {
        assert_eq!(l.background_brightness, 0.5, "{}", l.name);
    }
}

#[test]
fn theme_colors_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert_eq!(
        store.get("settings.theme.colors.accent").unwrap(),
        json!("#EC008C")
    );
    assert_eq!(
        store.get("settings.theme.players.p2").unwrap(),
        json!("#3BC6F3")
    );
    // Short and lower-case forms are stored normalized.
    assert_eq!(
        store
            .set("settings.theme.colors.accent", json!("0f8"))
            .unwrap(),
        json!("#00FF88")
    );
    assert_eq!(store.settings().theme.colors.accent.0, 0x00FF88);
    store
        .set("settings.theme.players.p3", json!("#123abc"))
        .unwrap();
    assert_eq!(store.settings().theme.players.p3.0, 0x123ABC);
    for bad in [json!("pink"), json!("#12345"), json!(5), json!(null)] {
        assert!(
            matches!(
                store.set("settings.theme.colors.text", bad.clone()),
                Err(ConfigError::Invalid { .. })
            ),
            "{bad}"
        );
    }
    assert!(matches!(
        store.set("settings.theme.colors.nope", json!("#000000")),
        Err(ConfigError::UnknownPath(_))
    ));
    // Saved to disk and listed with a description.
    let again = open(dir.path());
    assert_eq!(again.settings().theme.colors.accent.0, 0x00FF88);
    let list = again.list();
    let accent = list
        .iter()
        .find(|i| i.path == "settings.theme.colors.accent")
        .unwrap();
    assert_eq!(accent.value, json!("#00FF88"));
    assert!(!accent.description.is_empty());
    assert_eq!(serde_json::to_value(&accent.kind).unwrap()["type"], "color");
    for p in 1..=4 {
        assert!(list
            .iter()
            .any(|i| i.path == format!("settings.theme.players.p{p}")));
    }
    for key in [
        "background",
        "text",
        "muted",
        "border",
        "selection",
        "judgment_miss",
        "life_danger",
    ] {
        assert!(
            list.iter()
                .any(|i| i.path == format!("settings.theme.colors.{key}")),
            "{key}"
        );
    }
}

#[test]
fn noteskin_setting() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert_eq!(
        store.get("settings.gameplay.noteskin").unwrap(),
        json!("cyber")
    );
    store
        .set("settings.gameplay.noteskin", json!("flat"))
        .unwrap();
    assert_eq!(store.settings().gameplay.noteskin, "flat");
    store
        .set("settings.gameplay.noteskin", json!("classic"))
        .unwrap();
    assert_eq!(store.settings().gameplay.noteskin, "classic");
    assert!(store
        .set("settings.gameplay.noteskin", json!("metal"))
        .is_err());
    // A StepMania skin dropped in <config>/NoteSkins/dance, set by name in
    // any letter case; per player.
    let metal = dir.path().join("NoteSkins").join("dance").join("Metal");
    std::fs::create_dir_all(&metal).unwrap();
    std::fs::write(metal.join("metrics.ini"), "[Global]\n").unwrap();
    assert_eq!(
        store
            .set("settings.gameplay.noteskin_p2", json!("metal"))
            .unwrap(),
        json!("Metal")
    );
    assert_eq!(store.settings().gameplay.noteskin_for(2), "Metal");
    assert_eq!(store.settings().gameplay.noteskin_for(3), "classic");
    store
        .set("settings.gameplay.noteskin_p2", json!(null))
        .unwrap();
    assert_eq!(store.settings().gameplay.noteskin_for(2), "classic");
    let names: Vec<String> = store.noteskins().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["flat", "classic", "cyber", "Metal"]);
    // Fonts and judgment sheets must exist in their folders.
    assert!(store
        .set("settings.theme.fonts.body", json!("abc"))
        .is_err());
    let fonts = dir.path().join("Fonts");
    std::fs::create_dir_all(&fonts).unwrap();
    std::fs::write(fonts.join("abc.ttf"), "").unwrap();
    store
        .set("settings.theme.fonts.body", json!("ABC.ttf"))
        .unwrap();
    assert_eq!(
        store.settings().theme.fonts.body.as_deref(),
        Some("abc.ttf")
    );
    assert!(store.set("settings.theme.judgment", json!("Love")).is_err());
}

#[test]
fn old_cel_noteskin_name_loads_as_cyber() {
    // "cel" was the default before Cyber replaced it.
    let s: stepcraft_config::Settings = toml::from_str("[gameplay]\nnoteskin = \"cel\"\n").unwrap();
    assert_eq!(s.gameplay.noteskin, "cyber");
}

#[test]
fn display_settings_accuracy_and_background() {
    use stepcraft_config::{AccuracyPosition, SongBackground};
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert_eq!(
        store.get("settings.video.accuracy_position").unwrap(),
        json!("above")
    );
    assert_eq!(
        store.get("settings.video.song_background").unwrap(),
        json!("videos_or_visualizer")
    );
    store
        .set("settings.video.accuracy_position", json!("below"))
        .unwrap();
    store
        .set("settings.video.song_background", json!("videos_or_images"))
        .unwrap();
    assert_eq!(store.get("settings.video.fast_slow").unwrap(), json!(false));
    store.set("settings.video.fast_slow", json!(true)).unwrap();
    // A profile can say otherwise, or follow the setting again.
    let name = store.launchers().launchers[0].name.clone();
    for v in [json!(false), json!(null)] {
        let patch = serde_json::Map::from_iter([("fast_slow".to_string(), v.clone())]);
        store.launcher_update(&name, &patch).unwrap();
        let l = store.launchers().get(&name).unwrap();
        assert_eq!(l.fast_slow, v.as_bool());
    }
    for (key, normal, set, bad) in [
        ("size", 100, 150, 20),
        ("height", 50, 30, 201),
        ("spread", 100, 0, 201),
    ] {
        let path = format!("settings.video.fast_slow_{key}");
        assert_eq!(store.get(&path).unwrap(), json!(normal));
        store.set(&path, json!(set)).unwrap();
        assert!(store.set(&path, json!(bad)).is_err());
    }
    let v = &store.settings().video;
    assert_eq!(v.fast_slow_size, 150);
    assert_eq!((v.fast_slow_height, v.fast_slow_spread), (30, 0));
    assert!(v.fast_slow);
    assert_eq!(v.accuracy_position, AccuracyPosition::Below);
    assert_eq!(v.song_background, SongBackground::VideosOrImages);
    assert!(store
        .set("settings.video.accuracy_position", json!("left"))
        .is_err());
    assert!(store
        .set("settings.video.song_background", json!("video"))
        .is_err());
    let list = store.list();
    assert!(list
        .iter()
        .any(|i| i.path == "settings.video.song_background"));
}

#[test]
fn visualizer_settings() {
    use stepcraft_config::{VisualizerKind, VisualizerPresets};
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert_eq!(
        store.get("settings.video.visualizer").unwrap(),
        json!("projectm")
    );
    assert_eq!(
        store.get("settings.video.visualizer_presets").unwrap(),
        json!("curated")
    );
    assert_eq!(
        store.get("settings.video.visualizer_shuffle").unwrap(),
        json!(true)
    );
    assert_eq!(
        store
            .get("settings.video.visualizer_preset_seconds")
            .unwrap(),
        json!(30)
    );
    store
        .set("settings.video.visualizer", json!("built_in"))
        .unwrap();
    store
        .set("settings.video.visualizer_presets", json!("all"))
        .unwrap();
    store
        .set("settings.video.visualizer_shuffle", json!(false))
        .unwrap();
    store
        .set("settings.video.visualizer_preset_seconds", json!(45))
        .unwrap();
    let v = &store.settings().video;
    assert_eq!(v.visualizer, VisualizerKind::BuiltIn);
    assert_eq!(v.visualizer_presets, VisualizerPresets::All);
    assert!(!v.visualizer_shuffle);
    assert_eq!(v.visualizer_preset_seconds, 45);
    assert!(store
        .set("settings.video.visualizer", json!("milkdrop"))
        .is_err());
    assert!(store
        .set("settings.video.visualizer_preset_seconds", json!(1))
        .is_err());
    let list = store.list();
    for p in [
        "settings.video.visualizer",
        "settings.video.visualizer_presets",
        "settings.video.visualizer_shuffle",
        "settings.video.visualizer_preset_seconds",
    ] {
        assert!(list.iter().any(|i| i.path == p), "{p} listed");
    }
}

#[test]
fn old_stock_player_colors_are_updated() {
    let dir = tempfile::tempdir().unwrap();
    let path = open(dir.path()).path(ConfigFile::Settings);
    let new = std::fs::read_to_string(&path).unwrap();
    let old = new
        .replace("#3BC6F3", "#3FA9FF")
        .replace("#A6E64A", "#2ED18A")
        .replace("#FFB547", "#FFB21A");
    assert_ne!(old, new);
    std::fs::write(&path, &old).unwrap();
    let players = |s: &ConfigStore| s.settings().theme.players.all().map(|c| c.0);
    let stock = [0xEC008C, 0x3BC6F3, 0xA6E64A, 0xFFB547];
    assert_eq!(players(&open(dir.path())), stock);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), new);
    // Player 4's yellow from the first builds.
    std::fs::write(&path, old.replace("#FFB21A", "#FFD21A")).unwrap();
    assert_eq!(players(&open(dir.path())), stock);
    // One changed colour means somebody picked them: all four stay.
    std::fs::write(&path, old.replace("#2ED18A", "#FFFFFF")).unwrap();
    assert_eq!(
        players(&open(dir.path())),
        [0xEC008C, 0x3FA9FF, 0xFFFFFF, 0xFFB21A]
    );
}

#[test]
fn theme_hand_edit_is_reloaded() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    let rx = store.subscribe();
    let path = store.path(ConfigFile::Settings);
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text.replace("text = \"#FFFFFF\"", "text = \"#F0F0F0\"");
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&path, text).unwrap();
    let changed = store.reload_if_changed().unwrap();
    assert_eq!(changed, vec![ConfigFile::Settings]);
    assert_eq!(store.settings().theme.colors.text.0, 0xF0F0F0);
    assert_eq!(rx.try_recv().unwrap().file, ConfigFile::Settings);
}

#[test]
fn traditional_menu_settings() {
    use stepcraft_config::{MenuStyle, SpeedMod};
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert_eq!(
        store.get("settings.launcher.menu_style").unwrap(),
        json!("modern")
    );
    assert_eq!(
        store.get("settings.launcher.default_speed_p3").unwrap(),
        json!("1X")
    );
    store
        .set("settings.launcher.menu_style", json!("traditional"))
        .unwrap();
    store
        .set("settings.launcher.default_speed_p2", json!("c450"))
        .unwrap();
    store
        .set("settings.launcher.default_speed_p4", json!("1.50x"))
        .unwrap();
    let l = &store.settings().launcher;
    assert_eq!(l.menu_style, MenuStyle::Traditional);
    assert_eq!(l.default_speed(1), SpeedMod::X(1.0));
    assert_eq!(l.default_speed(2), SpeedMod::C(450));
    assert_eq!(l.default_speed(4), SpeedMod::X(1.5));
    assert_eq!(
        store.get("settings.launcher.default_speed_p2").unwrap(),
        json!("C450")
    );
    assert!(store
        .set("settings.launcher.menu_style", json!("classic"))
        .is_err());
    assert!(store
        .set("settings.launcher.default_speed_p1", json!("fast"))
        .is_err());
    let list = store.list();
    assert!(list
        .iter()
        .any(|i| i.path == "settings.launcher.default_speed_p4"));
}

#[test]
fn skill_moments_are_kept_beside_the_profile() {
    use stepcraft_config::{Moment, Moments, SkillPlay, Tally};
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    assert!(!store.has_moments());
    let moments = Moments {
        moments: vec![Moment(8.5, 0.75, 40)],
        tallies: vec![Tally(0, 12, 40, 2, 38, 9000.0)],
    };
    let play = |at, moments| SkillPlay {
        at,
        chart: "Pack/Song|dance-single|Hard".into(),
        overall: 8.0,
        accuracy: 0.8,
        moments,
        ..SkillPlay::default()
    };
    store
        .record_skill_play("Ann", play(10, Some(moments.clone().into())))
        .unwrap();
    store.record_skill_play("Ann", play(20, None)).unwrap();
    // The profile stays as older versions know it.
    let profile = std::fs::read_to_string(dir.path().join("profile.toml")).unwrap();
    assert!(!profile.contains("moments"), "{profile}");

    let store = open(dir.path());
    assert!(store.has_moments());
    let plays = &store.profile().players["Ann"].skill;
    assert_eq!(plays[0].moments.as_deref(), Some(&moments));
    assert_eq!(plays[1].moments, None);

    // Without the file (or with one of another version) the plays are still there.
    std::fs::write(
        dir.path().join("skill-moments.json"),
        r#"{"version":0,"players":{}}"#,
    )
    .unwrap();
    let store = open(dir.path());
    assert!(!store.has_moments());
    assert!(store.profile().players["Ann"]
        .skill
        .iter()
        .all(|s| s.moments.is_none()));
}
