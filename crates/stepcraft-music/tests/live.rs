//! The live player from the outside: timeline, mixing, and the audio
//! callback's promise not to allocate.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use stepcraft_audio::{AudioEngine, StreamSource};
use stepcraft_music::{Drum, Layer, SectionKind, Session, Stream, Track};

struct Counting;

thread_local! {
    static CALLS: Cell<Option<u32>> = const { Cell::new(None) };
}

fn count() {
    let _ = CALLS.try_with(|c| {
        if let Some(n) = c.get() {
            c.set(Some(n + 1));
        }
    });
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count();
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count();
        System.dealloc(p, l)
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Allocations and frees on this thread while `f` runs.
fn allocations(f: impl FnOnce()) -> u32 {
    CALLS.with(|c| c.set(Some(0)));
    f();
    CALLS.with(|c| c.replace(None)).unwrap()
}

/// Low, so the tests stay quick without optimisation.
const SR: u32 = 16_000;

fn track(id: &str) -> &'static Track {
    Track::by_id(id).unwrap()
}

/// Render `seconds` from `from`, in blocks like a device's.
fn play(stream: &mut Stream, from: f64, seconds: f64) -> Vec<f32> {
    let start = (from * SR as f64) as i64;
    let mut out = vec![0.0; (seconds * SR as f64) as usize * 2];
    for (i, b) in out.chunks_mut(2 * 160).enumerate() {
        stream.render(start + i as i64 * 160, b);
    }
    out
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
}

#[test]
fn segments_follow_on_exactly() {
    let (mut s, _stream) = Session::new(track("power-on"), 48_000);
    let a = s.queue(SectionKind::Intro, 93.0, 4);
    let b = s.queue(SectionKind::Verse, 101.0, 4);
    let c = s.queue(SectionKind::Drop, 111.0, 2);
    assert_eq!((a.start_time, a.start_beat, a.beats), (0.0, 0.0, 16.0));
    assert!((a.time_of(16.0) - b.start_time).abs() < 1.0 / 48_000.0);
    assert!((b.end_time() - c.start_time).abs() < 1.0 / 48_000.0);
    assert_eq!((b.start_beat, c.start_beat), (16.0, 32.0));
    assert!((s.end_time() - c.end_time()).abs() < 1.0 / 48_000.0);
    assert!(!a.hints().is_empty());
}

#[test]
fn the_same_kind_again_carries_the_phrase_on() {
    let (mut s, _stream) = Session::new(track("red-line"), SR);
    let whole = Session::new(track("red-line"), SR)
        .0
        .queue(SectionKind::Drop, 130.0, 8);
    let a = s.queue(SectionKind::Drop, 130.0, 4);
    let b = s.queue(SectionKind::Drop, 130.0, 4);
    let c = s.queue(SectionKind::Drop, 130.0, 4);
    let lead = |seg: &stepcraft_music::Segment, from: f64| -> Vec<(f64, u8)> {
        seg.score
            .notes
            .iter()
            .filter(|(l, n)| *l == Layer::Lead && n.beat >= from && n.beat < from + 16.0)
            .map(|(_, n)| (n.beat - from, n.note))
            .collect()
    };
    assert_eq!(lead(&a, 0.0), lead(&whole, 0.0));
    assert_eq!(lead(&b, 0.0), lead(&whole, 16.0));
    assert_ne!(lead(&c, 0.0), lead(&a, 0.0), "then the other melody");
}

#[test]
fn it_never_runs_dry_until_the_outro() {
    let (mut s, _stream) = Session::new(track("afterglow"), SR);
    let a = s.queue(SectionKind::Build, 120.0, 4);
    assert!(s.update(-2.0).is_none());
    assert!(
        s.update(a.end_time() - 3.5).is_none(),
        "still time to queue"
    );
    let more = s.update(a.end_time() - 1.4).expect("carries on");
    assert_eq!((more.kind, more.bars), (SectionKind::Drop, 2));
    assert!((more.start_time - a.end_time()).abs() < 1e-3);
    // What the game queues next goes after that.
    let out = s.queue(SectionKind::Outro, 120.0, 2);
    assert!((out.start_time - more.end_time()).abs() < 1e-3);
    assert!(s.update(out.end_time() - 0.1).is_none());
}

#[test]
fn intensity_fills_the_music_out_on_the_beat() {
    let (mut s, mut stream) = Session::new(track("red-line"), SR);
    s.set_intensity(0.0);
    let seg = s.queue(SectionKind::Verse, 120.0, 4);
    s.wait_ready();
    let lead_in = play(&mut stream, -0.5, 0.5);
    assert!(lead_in.iter().all(|x| *x == 0.0));
    let sparse = play(&mut stream, 0.0, 2.2);
    let g = s.layer_gains();
    assert!(g[Layer::Kick as usize] > 0.5 && g[Layer::Lead as usize] < 0.01);
    // Asked for at 2.2 s, heard from the beat at 2.5 s.
    s.set_intensity(1.0);
    play(&mut stream, 2.2, 0.25);
    let lead = || s.layer_gains()[Layer::Lead as usize];
    assert!(lead() < 0.01, "not before the beat");
    play(&mut stream, 2.45, 0.15);
    assert!(lead() > 0.9, "in on the beat");
    let full = play(&mut stream, 2.6, 2.0);
    assert!(rms(&full) > rms(&sparse) * 1.15);
    assert!(full.iter().all(|x| x.is_finite() && x.abs() < 1.0));
    // And away again.
    s.set_intensity(0.0);
    play(&mut stream, 4.6, 1.5);
    assert!(lead() < 0.01);
    assert!(seg.end_time() > 6.1);
}

#[test]
fn a_breakthrough_opens_everything_for_eight_beats() {
    let (mut s, mut stream) = Session::new(track("power-on"), SR);
    s.set_intensity(0.2);
    s.queue(SectionKind::Verse, 120.0, 4);
    s.wait_ready();
    play(&mut stream, 0.0, 1.2);
    let lead = || s.layer_gains()[Layer::Lead as usize];
    assert!(lead() < 0.01);
    // Asked for at 1.2 s: from the beat at 1.5 s to the one at 5.5 s.
    s.breakthrough();
    let hit = play(&mut stream, 1.2, 1.0);
    assert!(lead() > 0.9);
    assert!(hit.iter().all(|x| x.is_finite() && x.abs() < 1.0));
    play(&mut stream, 2.2, 3.2);
    assert!(lead() > 0.9, "still open");
    play(&mut stream, 5.4, 1.4);
    assert!(lead() < 0.02, "back to where the player is");
}

#[test]
fn the_key_lifts_and_a_new_track_makes_an_entrance() {
    let (mut s, _stream) = Session::new(track("red-line"), SR);
    let low = Session::new(track("red-line"), SR)
        .0
        .queue(SectionKind::Verse, 120.0, 4);
    s.set_key(2);
    let up = s.queue(SectionKind::Verse, 120.0, 4);
    assert_eq!(low.score.notes.len(), up.score.notes.len());
    for ((_, a), (_, b)) in low.score.notes.iter().zip(&up.score.notes) {
        assert_eq!((a.beat, a.note + 2), (b.beat, b.note));
    }
    let impacts = |seg: &stepcraft_music::Segment| {
        let on = |h: &stepcraft_music::Hit| h.beat == 0.0 && h.drum == Drum::Impact;
        seg.score.hits.iter().filter(|(_, h)| on(h)).count()
    };
    assert_eq!(impacts(&up), 0);
    s.set_track(track("overclock"));
    let new = s.queue(SectionKind::Verse, 160.0, 4);
    assert_eq!((new.track, impacts(&new)), ("overclock", 1));
    assert_eq!(impacts(&s.queue(SectionKind::Verse, 160.0, 4)), 0);
}

#[test]
fn the_callback_never_allocates() {
    let (mut s, mut stream) = Session::new(track("overclock"), SR);
    let a = s.queue(SectionKind::Build, 180.0, 1);
    s.queue(SectionKind::Drop, 180.0, 1);
    s.wait_ready();
    let mut block = vec![0.0; 2 * 160];
    let blocks = ((a.end_time() + 7.0) * 100.0) as i64;
    for i in -20..blocks {
        if i % 40 == 0 {
            s.hit();
            s.fill();
            s.breakthrough();
            s.duck_for_voice(i % 80 == 0);
            s.set_muffle((i % 3).abs() as f32 / 2.0);
            s.set_intensity((i % 7).abs() as f32 / 6.0);
        }
        s.update(i as f64 / 100.0);
        block.fill(0.0);
        let n = allocations(|| stream.render(i * 160, &mut block));
        assert_eq!(n, 0, "block {i}");
    }
}

#[test]
fn the_engine_plays_it_on_the_song_clock() {
    let engine = AudioEngine::null(SR);
    engine.set_manual_clock(true);
    let (mut s, stream) = Session::new(track("power-on"), engine.sample_rate());
    s.queue(SectionKind::Intro, 100.0, 2);
    engine.play_stream(Box::new(stream), -2.0);
    assert_eq!(engine.song_time(), -2.0);
    let mut sections = 1;
    for _ in 0..600 {
        engine.advance(1.0 / 30.0);
        sections += s.update(engine.song_time()).is_some() as u32;
    }
    assert!((engine.song_time() - 18.0).abs() < 1e-6);
    assert!(!engine.song_ended());
    assert!(sections >= 4 && s.end_time() > engine.song_time());
}
