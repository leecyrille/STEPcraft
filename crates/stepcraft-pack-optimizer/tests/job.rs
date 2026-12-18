//! The background job with the real FFmpeg: finish and apply, and cancel
//! in the middle of a long encode. Skipped when FFmpeg is not installed.

use std::path::Path;
use std::time::{Duration, Instant};

use stepcraft_pack_optimizer::job::{self, Choices, Manager, Phase};
use stepcraft_pack_optimizer::{Ffmpeg, VideoMode};

fn ff() -> Option<Ffmpeg> {
    Ffmpeg::locate(None).ok()
}

fn gen(ff: &Ffmpeg, args: &[&str], out: &Path) {
    let mut a: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
    a.push(out.into());
    ff.run(a).unwrap();
}

#[test]
fn optimizes_then_uses_the_copy() {
    let Some(ff) = ff() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let song = tmp.path().join("Songs/Pack/Song");
    std::fs::create_dir_all(&song).unwrap();
    gen(
        &ff,
        &["-f", "lavfi", "-i", "sine=f=440:d=8", "-c:a", "pcm_s16le"],
        &song.join("song.wav"),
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
        &song.join("bn.png"),
    );
    std::fs::write(
        song.join("song.sm"),
        "#TITLE:T;\n#MUSIC:song.wav;\n#BANNER:bn.png;\n#OFFSET:0;\n#BPMS:0=120;\n",
    )
    .unwrap();
    let pack = tmp.path().join("Songs/Pack");
    let m = Manager::new();
    m.start(
        &pack,
        Choices {
            video: VideoMode::Keep,
            images: true,
            audio: true,
        },
    )
    .unwrap();
    assert!(m.wait(Duration::from_secs(120)));
    let s = m.status().unwrap();
    assert_eq!(s.phase, Phase::Finished, "{s:?}");
    assert_eq!(s.files_done, 2);
    let o = s.outcome.unwrap();
    assert!(o.bytes_after < o.bytes_before, "{o:?}");
    let s = m.apply().unwrap();
    assert!(pack.join("Song/song.opus").is_file());
    assert!(pack.join("Song/bn.webp").is_file());
    let sm = std::fs::read_to_string(pack.join("Song/song.sm")).unwrap();
    assert!(sm.contains("#MUSIC:song.opus;"), "{sm}");
    assert!(s.backup.unwrap().join("Song/song.wav").is_file());
}

#[test]
fn cancel_kills_ffmpeg() {
    let Some(ff) = ff() else {
        eprintln!("ffmpeg not found; skipping");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let song = tmp.path().join("Songs/Pack/Song");
    std::fs::create_dir_all(&song).unwrap();
    // A noisy video takes a while to re-encode with x264 "slow".
    gen(
        &ff,
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=s=640x360:r=30:d=6",
            "-vf",
            "noise=alls=40:allf=t",
            "-c:v",
            "mpeg4",
            "-q:v",
            "2",
        ],
        &song.join("bg.avi"),
    );
    std::fs::write(
        song.join("song.sm"),
        "#TITLE:T;\n#BGCHANGES:0=bg.avi=1=0=0=1;\n",
    )
    .unwrap();
    let pack = tmp.path().join("Songs/Pack");
    let m = Manager::new();
    m.start(
        &pack,
        Choices {
            video: VideoMode::H264,
            images: false,
            audio: false,
        },
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(m.status().unwrap().phase, Phase::Running);
    let t = Instant::now();
    m.cancel().unwrap();
    assert!(m.wait(Duration::from_secs(10)));
    assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    let s = m.status().unwrap();
    assert_eq!(s.phase, Phase::Cancelled, "{s:?}");
    assert!(!s.staging.exists());
    assert!(!job::busy(&pack));
    assert!(song.join("bg.avi").is_file());
}
