use std::fs;
use std::path::Path;

use serde_json::json;
use stepcraft_config::bindings::{
    Action, Binding, BindingLayer, Control, DeviceKey, PlayerBinding,
};
use stepcraft_config::bundle::{find_songs, read_manifest, song_hash};
use stepcraft_config::{ConfigStore, ExportOptions, ImportOptions, Launcher, SpeedMod};

fn song(root: &Path, rel: &str, body: &str) {
    let d = root.join(rel);
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("song.ssc"), body).unwrap();
    fs::write(d.join("song.ogg"), [1u8, 2, 3, 4]).unwrap();
}

fn hid(button: u16) -> PlayerBinding {
    PlayerBinding {
        player: 1,
        layer: BindingLayer::Game,
        action: Action::Left,
        binding: Binding {
            device: DeviceKey::Hid {
                vid: 0x1234,
                pid: 0x5678,
                instance: None,
            },
            control: Control::Button(button),
        },
    }
}

#[test]
fn songs_found_and_hashed() {
    let dir = tempfile::tempdir().unwrap();
    song(dir.path(), "Pack A/Song 1", "#TITLE:One;");
    song(dir.path(), "Pack A/Song 2", "#TITLE:Two;");
    song(dir.path(), "Loose", "#TITLE:Loose;");
    fs::create_dir_all(dir.path().join("Pack A/Empty")).unwrap();
    let found: Vec<_> = find_songs(dir.path()).into_iter().map(|(r, _)| r).collect();
    assert_eq!(found, ["Loose", "Pack A/Song 1", "Pack A/Song 2"]);
    let (h1, n, size) = song_hash(&dir.path().join("Pack A/Song 1")).unwrap();
    assert_eq!((n, size), (2, 11 + 4));
    // Same content elsewhere hashes the same.
    let other = tempfile::tempdir().unwrap();
    song(other.path(), "X", "#TITLE:One;");
    assert_eq!(song_hash(&other.path().join("X")).unwrap().0, h1);
}

#[test]
fn export_import_round_trip_with_merge_rules() {
    // Machine A (windows) with customized config and songs.
    let a_dir = tempfile::tempdir().unwrap();
    let mut a = ConfigStore::open_with_platform(a_dir.path(), "windows").unwrap();
    a.set("settings.audio.global_offset_ms", json!(-20))
        .unwrap();
    a.set("settings.gameplay.recent_n", json!(15)).unwrap();
    a.set("settings.machine.android.audio.global_offset_ms", json!(42))
        .unwrap();
    a.set("launchers.C450.band_center", json!(10)).unwrap();
    a.launcher_create(Launcher::new("C600", SpeedMod::C(600), 12, 3))
        .unwrap();
    a.binding_add(hid(7)).unwrap();
    a.favorite_add("Pack/Shared").unwrap();
    a.collection_add("Marathon", "Pack/New").unwrap();
    song(&a.song_roots()[0], "Pack/Shared", "#TITLE:Shared;");
    song(&a.song_roots()[0], "Pack/New", "#TITLE:New;");
    song(&a.song_roots()[0], "Pack/Clash", "#TITLE:Clash A;");

    let bundle = a_dir.path().join("out/backup.stepcraft");
    let m = a
        .export_bundle(
            &bundle,
            &ExportOptions {
                include_songs: true,
            },
        )
        .unwrap();
    assert_eq!(m.platform, "windows");
    assert_eq!(m.files.len(), 4);
    assert_eq!(m.songs.len(), 3);
    assert_eq!(read_manifest(&bundle).unwrap(), m);
    assert!(m.created.ends_with('Z'));

    // Machine B (linux) with its own offsets, a local-only launcher and
    // a local-only device binding, and some songs already present.
    let b_dir = tempfile::tempdir().unwrap();
    let mut b = ConfigStore::open_with_platform(b_dir.path(), "linux").unwrap();
    b.set("settings.audio.global_offset_ms", json!(7)).unwrap();
    b.launcher_create(Launcher::new("Mine", SpeedMod::X(2.0), 6, 5))
        .unwrap();
    let local_pad = PlayerBinding {
        binding: Binding {
            device: DeviceKey::Hid {
                vid: 0xAAAA,
                pid: 0xBBBB,
                instance: None,
            },
            control: Control::Button(1),
        },
        ..hid(1)
    };
    b.binding_add(local_pad.clone()).unwrap();
    // Same device as A, but a binding A doesn't have: the bundle wins for that device.
    b.binding_add(hid(9)).unwrap();
    b.favorite_add("Pack/Local").unwrap();
    song(
        &b.song_roots()[0],
        "Elsewhere/Shared copy",
        "#TITLE:Shared;",
    );
    song(&b.song_roots()[0], "Pack/Clash", "#TITLE:Clash B;");
    let rx = b.subscribe();

    let r = b.import_bundle(&bundle, &ImportOptions::default()).unwrap();
    assert_eq!(r.source_platform, "windows");
    assert!(r.settings_imported && r.profile_merged);
    assert!(!r.machine_overridden);
    assert_eq!(r.launchers_added, ["C600"]);
    assert_eq!(r.launchers_updated, ["C450"]);
    assert_eq!(r.songs_imported, ["Pack/New"]);
    assert_eq!(r.songs_skipped, ["Pack/Shared"]);
    assert_eq!(r.songs_conflicting, ["Pack/Clash"]);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert!(rx.try_iter().count() >= 4);

    // Shared settings from the bundle; this machine's offset kept; other platforms stored.
    assert_eq!(b.settings().gameplay.recent_n, 15);
    assert_eq!(b.machine().audio.global_offset_ms, 7.0);
    assert_eq!(
        b.settings().machine["windows"].audio.global_offset_ms,
        -20.0
    );
    assert_eq!(b.settings().machine["android"].audio.global_offset_ms, 42.0);
    // Launchers merged.
    assert!(b.launchers().get("Mine").is_some());
    assert_eq!(b.launchers().get("C450").unwrap().band_center, 10);
    // Bindings: local-only device kept, shared device replaced by the bundle's.
    let bb = &b.bindings().bindings;
    assert!(bb.contains(&local_pad));
    assert!(bb.contains(&hid(7)));
    assert!(!bb.contains(&hid(9)));
    // Profile merged.
    assert!(
        b.profile().favorites.contains("Pack/Local")
            && b.profile().favorites.contains("Pack/Shared")
    );
    assert_eq!(b.profile().collections["Marathon"], ["Pack/New"]);
    // Song files landed; the clash was not overwritten.
    let root = &b.song_roots()[0];
    assert_eq!(
        fs::read_to_string(root.join("Pack/New/song.ssc")).unwrap(),
        "#TITLE:New;"
    );
    assert_eq!(
        fs::read_to_string(root.join("Pack/Clash/song.ssc")).unwrap(),
        "#TITLE:Clash B;"
    );
    // Persisted.
    let again = ConfigStore::open_with_platform(b_dir.path(), "linux").unwrap();
    assert_eq!(again.settings(), b.settings());

    // Re-import is idempotent and skips the now-present song.
    let r2 = b.import_bundle(&bundle, &ImportOptions::default()).unwrap();
    assert!(r2.songs_imported.is_empty());
    assert!(r2.launchers_added.is_empty() && r2.launchers_updated.is_empty());

    // override_machine replaces this platform's values when the bundle has them.
    let r3 = b
        .import_bundle(
            &bundle,
            &ImportOptions {
                override_machine: true,
                import_songs: false,
            },
        )
        .unwrap();
    assert!(!r3.machine_overridden, "bundle has no linux block");
    let c_dir = tempfile::tempdir().unwrap();
    let mut c = ConfigStore::open_with_platform(c_dir.path(), "windows").unwrap();
    c.set("settings.audio.global_offset_ms", json!(99)).unwrap();
    c.import_bundle(
        &bundle,
        &ImportOptions {
            override_machine: false,
            import_songs: false,
        },
    )
    .unwrap();
    assert_eq!(c.machine().audio.global_offset_ms, 99.0);
    let r4 = c
        .import_bundle(
            &bundle,
            &ImportOptions {
                override_machine: true,
                import_songs: false,
            },
        )
        .unwrap();
    assert!(r4.machine_overridden);
    assert_eq!(c.machine().audio.global_offset_ms, -20.0);
}

#[test]
fn export_without_songs_and_bad_bundles() {
    let dir = tempfile::tempdir().unwrap();
    let store = ConfigStore::open_with_platform(dir.path(), "linux").unwrap();
    song(&store.song_roots()[0], "P/S", "x");
    let out = dir.path().join("cfg.stepcraft");
    let m = store
        .export_bundle(&out, &ExportOptions::default())
        .unwrap();
    assert!(m.songs.is_empty());

    let other_dir = tempfile::tempdir().unwrap();
    let mut other = ConfigStore::open_with_platform(other_dir.path(), "linux").unwrap();
    let junk = dir.path().join("junk.stepcraft");
    fs::write(&junk, b"not a zip").unwrap();
    assert!(other
        .import_bundle(&junk, &ImportOptions::default())
        .is_err());
    assert!(other
        .import_bundle(
            &dir.path().join("missing.stepcraft"),
            &ImportOptions::default()
        )
        .is_err());
}
