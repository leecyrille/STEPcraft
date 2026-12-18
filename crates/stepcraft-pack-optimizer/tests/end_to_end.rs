//! Builds a small pack with FFmpeg, optimises it, and checks the output.
//! Skipped when FFmpeg is not installed.

use std::path::Path;

use stepcraft_pack_optimizer::{optimize, Ffmpeg, Options, Profile, VideoMode};

fn ff() -> Option<Ffmpeg> {
    Ffmpeg::locate(None).ok()
}

fn gen(ff: &Ffmpeg, args: &[&str], out: &Path) {
    let mut a: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
    a.push(out.into());
    ff.run(a).unwrap();
}

/// Music with a sharp click on every beat at 120 BPM, starting at 1.0 s,
/// over a quiet tone so the correlation has something to lock on to.
const MUSIC: &str = "aevalsrc='0.1*sin(2*PI*220*t)+if(lt(mod(t-1,0.5),0.004)*gte(t,1),0.8*sin(2*PI*2000*t),0)':s=44100:d=40";

fn sm(music: &str, offset: &str, extra: &str) -> String {
    format!(
        "#TITLE:Test;\n#MUSIC:{music};\n#BANNER:bn.png;\n#BACKGROUND:bg.jpg;\n#OFFSET:{offset};\n#BPMS:0.000=120.000;\n{extra}\n#NOTES:\n     dance-single:\n     :\n     Easy:\n     3:\n     0,0,0,0,0:\n1000\n0000\n0000\n0000\n;\n"
    )
}

/// First sample above a threshold after `from` seconds, in seconds.
fn first_click(ff: &Ffmpeg, file: &Path, raw_mp3: bool, from: f64) -> f64 {
    let pcm = stepcraft_pack_optimizer::sync::decode_reference(
        ff,
        file,
        5.0,
        if raw_mp3 {
            stepcraft_pack_optimizer::Mp3Reference::Stepmania
        } else {
            stepcraft_pack_optimizer::Mp3Reference::Gapless
        },
    )
    .unwrap();
    let start = (from * 48_000.0) as usize;
    let i = pcm[start..].iter().position(|v| v.abs() > 0.5).unwrap() + start;
    i as f64 / 48_000.0
}

#[test]
fn optimizes_a_pack_and_keeps_sync() {
    let Some(ff) = ff() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let pack = tmp.path().join("in/Test Pack");
    let a = pack.join("Song A");
    let b = pack.join("Song B");
    let c = pack.join("Song C");
    for d in [&a, &b, &c] {
        std::fs::create_dir_all(d).unwrap();
    }
    // Song A: CBR MP3 (LAME Info tag), images, a background video.
    gen(
        &ff,
        &[
            "-f",
            "lavfi",
            "-i",
            MUSIC,
            "-c:a",
            "libmp3lame",
            "-b:a",
            "192k",
        ],
        &a.join("song.mp3"),
    );
    gen(
        &ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=512x160:d=1",
            "-frames:v",
            "1",
        ],
        &a.join("bn.png"),
    );
    gen(
        &ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=1280x720:d=1",
            "-frames:v",
            "1",
            "-q:v",
            "2",
        ],
        &a.join("bg.jpg"),
    );
    gen(
        &ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x480:r=30:d=4",
            "-c:v",
            "mpeg4",
            "-q:v",
            "3",
        ],
        &a.join("bgvid.avi"),
    );
    std::fs::write(
        a.join("song.sm"),
        sm(
            "song.mp3",
            "-1.000",
            "#BGCHANGES:0.000=bgvid.avi=1.000=0=0=1;",
        ),
    )
    .unwrap();
    // Song B: WAV, .ssc with a per-chart offset, no #MUSIC tag.
    gen(&ff, &["-f", "lavfi", "-i", MUSIC], &b.join("music.wav"));
    std::fs::write(
        b.join("song.ssc"),
        "#VERSION:0.83;\n#TITLE:B;\n#OFFSET:-1.000;\n#BPMS:0=120;\n#NOTEDATA:;\n#OFFSET:-1.000;\n#NOTES:\n1000\n;\n",
    )
    .unwrap();
    // Song C: has Lua, so its images must be left alone.
    gen(
        &ff,
        &["-f", "lavfi", "-i", MUSIC, "-c:a", "libvorbis"],
        &c.join("c.ogg"),
    );
    gen(
        &ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=512x160:d=1",
            "-frames:v",
            "1",
        ],
        &c.join("bn.png"),
    );
    std::fs::write(c.join("fx.lua"), "return Def.Sprite{Texture='bn.png'}").unwrap();
    std::fs::write(c.join("c.sm"), sm("c.ogg", "-1.000", "")).unwrap();

    let out = tmp.path().join("out");
    let mut opts = Options::for_profile(Profile::LowEnd);
    opts.video = VideoMode::Strip;
    let report = optimize(&ff, &tmp.path().join("in"), &out, &opts, false, &|_| {}).unwrap();
    let oa = out.join("Test Pack/Song A");

    // Files converted and renamed.
    for f in ["song.opus", "bn.webp", "bg.webp", "bgvid.webp"] {
        assert!(oa.join(f).is_file(), "missing {f}");
    }
    for f in ["song.mp3", "bn.png", "bg.jpg", "bgvid.avi"] {
        assert!(!oa.join(f).exists(), "{f} should be gone");
    }
    let text = std::fs::read_to_string(oa.join("song.sm")).unwrap();
    assert!(text.contains("#MUSIC:song.opus;"), "{text}");
    assert!(text.contains("#BANNER:bn.webp;"));
    assert!(text.contains("#BGCHANGES:0.000=bgvid.webp=1.000=0=0=1;"));

    // Sync: beat 0 sits at -OFFSET seconds. In the original (as StepMania
    // plays it) the first click is at -(-1.000) + delay; after the rewrite,
    // first click in the new file minus the new beat-0 time must match.
    let offset = |t: &str| -> f64 {
        t.split("#OFFSET:")
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    };
    let orig_click = first_click(&ff, &a.join("song.mp3"), true, 0.5);
    let new_click = first_click(&ff, &oa.join("song.opus"), false, 0.5);
    let before = orig_click - 1.0; // click relative to beat 0, original
    let after = new_click - (-offset(&text)); // click relative to beat 0, new
    assert!(
        (before - after).abs() < 0.0006,
        "click moved relative to beat 0: before {before:.5}s after {after:.5}s (orig {orig_click}, new {new_click})"
    );
    // The MP3 delay plus Info frame is about 50 ms, so an adjustment happened.
    assert!(
        (offset(&text) + 1.0).abs() > 0.03,
        "offset {}",
        offset(&text)
    );

    // Song B: no #MUSIC, the only audio file is used; both offsets move together.
    let ssc = std::fs::read_to_string(out.join("Test Pack/Song B/song.ssc")).unwrap();
    let offs: Vec<&str> = ssc
        .split("#OFFSET:")
        .skip(1)
        .map(|s| s.split(';').next().unwrap())
        .collect();
    assert_eq!(offs.len(), 2);
    assert_eq!(offs[0], offs[1]);
    assert!(out.join("Test Pack/Song B/music.opus").is_file());

    // Song C: Lua folder keeps its PNG; audio already Vorbis becomes Opus.
    let oc = out.join("Test Pack/Song C");
    assert!(oc.join("bn.png").is_file());
    assert!(!oc.join("bn.webp").exists());
    assert!(oc.join("fx.lua").is_file());

    assert!(report.bytes_after < report.bytes_before);
    assert!(out.join("stepcraft-optimize-report.json").is_file());
    let b_item = report
        .media
        .iter()
        .find(|i| i.source.ends_with("music.wav"))
        .unwrap();
    assert!(
        b_item.shift_ms.unwrap().abs() < 1.0,
        "wav shift {:?}",
        b_item.shift_ms
    );
    // Input untouched.
    assert!(a.join("song.mp3").is_file() && a.join("bgvid.avi").is_file());
}
