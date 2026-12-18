use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use stepcraft_pack_optimizer::{
    optimize, scan, AudioMode, Event, Ffmpeg, ImageMode, Kind, Mp3Reference, Options, Profile,
    VideoMode,
};

/// Makes a smaller copy of a song pack: Opus audio with sync correction,
/// stripped or re-encoded video, and WebP images. The input is never changed.
#[derive(Parser)]
#[command(name = "stepcraft-pack-optimizer", version)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show how much of a pack is audio, video, images and the rest.
    Scan {
        input: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Write an optimised copy of a pack (or a whole Songs folder).
    Optimize(OptimizeArgs),
}

#[derive(clap::Args)]
struct OptimizeArgs {
    /// Pack or Songs folder to read.
    input: PathBuf,
    /// New folder to write. Must be outside the input.
    output: PathBuf,
    /// Starting settings for the target device; the options below override it.
    #[arg(long, value_enum, default_value = "low-end")]
    profile: Profile,
    #[arg(long, value_enum)]
    audio: Option<AudioMode>,
    /// Opus bitrate in kbit/s.
    #[arg(long)]
    audio_kbps: Option<u32>,
    #[arg(long, value_enum)]
    video: Option<VideoMode>,
    /// Scale taller videos down to this height.
    #[arg(long)]
    video_max_height: Option<u32>,
    /// Video quality (CRF); lower is better and larger.
    #[arg(long)]
    video_crf: Option<u32>,
    #[arg(long, value_enum)]
    images: Option<ImageMode>,
    /// WebP quality 0-100.
    #[arg(long)]
    image_quality: Option<u32>,
    #[arg(long)]
    image_lossless: bool,
    /// Scale larger images down to fit this many pixels; 0 keeps full size.
    #[arg(long)]
    image_max_dim: Option<u32>,
    /// Do not correct #OFFSET after converting audio.
    #[arg(long)]
    no_sync_fix: bool,
    /// How the original MP3s were played when the charts were synced.
    #[arg(long, value_enum)]
    mp3_reference: Option<Mp3Reference>,
    /// Use converted files even when they are larger than the originals.
    #[arg(long)]
    always_convert: bool,
    /// Encodes to run at once (default: half the CPU cores).
    #[arg(long)]
    jobs: Option<usize>,
    /// Path to ffmpeg (default: next to this program, STEPCRAFT_FFMPEG, or PATH).
    #[arg(long)]
    ffmpeg: Option<PathBuf>,
    /// Write into an output folder that already has files.
    #[arg(long)]
    overwrite: bool,
    /// Print progress as one JSON object per line (for the GUI).
    #[arg(long)]
    json: bool,
}

fn mb(b: u64) -> String {
    format!("{:.1} MB", b as f64 / 1_048_576.0)
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Audio => "audio",
        Kind::Video => "video",
        Kind::Image => "images",
        Kind::Simfile => "charts",
        Kind::Other => "other",
    }
}

const ORDER: [Kind; 5] = [
    Kind::Audio,
    Kind::Video,
    Kind::Image,
    Kind::Simfile,
    Kind::Other,
];

fn main() -> Result<()> {
    match Cli::parse().command {
        Cmd::Scan { input, json } => {
            let totals = scan(&input)?;
            if json {
                println!("{}", serde_json::to_string(&totals)?);
            } else {
                for k in ORDER {
                    if let Some(t) = totals.get(&k) {
                        println!(
                            "{:>7}: {:>5} files {:>10}",
                            kind_name(k),
                            t.files,
                            mb(t.bytes_before)
                        );
                    }
                }
            }
        }
        Cmd::Optimize(a) => {
            let mut o = Options::for_profile(a.profile);
            if let Some(v) = a.audio {
                o.audio = v;
            }
            if let Some(v) = a.audio_kbps {
                o.audio_kbps = v;
            }
            if let Some(v) = a.video {
                o.video = v;
            }
            if let Some(v) = a.video_max_height {
                o.video_max_height = v;
            }
            o.video_crf = a.video_crf.or(o.video_crf);
            if let Some(v) = a.images {
                o.images = v;
            }
            if let Some(v) = a.image_quality {
                o.image_quality = v.min(100);
            }
            o.image_lossless |= a.image_lossless;
            if let Some(v) = a.image_max_dim {
                o.image_max_dim = (v > 0).then_some(v);
            }
            o.fix_sync = !a.no_sync_fix;
            if let Some(v) = a.mp3_reference {
                o.mp3_reference = v;
            }
            o.keep_if_larger = !a.always_convert;
            if let Some(j) = a.jobs {
                o.jobs = j.max(1);
            }
            let ff = Ffmpeg::locate(a.ffmpeg.as_deref())?;
            let json = a.json;
            let progress = move |e: &Event| {
                if json {
                    if let Ok(s) = serde_json::to_string(e) {
                        println!("{s}");
                    }
                    return;
                }
                match e {
                    Event::Started { media_files, other_files, bytes } => println!(
                        "{media_files} media files to convert, {other_files} other files, {} in total",
                        mb(*bytes)
                    ),
                    Event::Media { done, total, item } => {
                        let shift = item
                            .shift_ms
                            .map(|s| format!(", shift {s:+.1} ms"))
                            .unwrap_or_default();
                        let note = item.note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default();
                        println!(
                            "[{done}/{total}] {} {}: {} -> {}{shift}{note}",
                            item.action,
                            item.source,
                            mb(item.bytes_before),
                            mb(item.bytes_after)
                        );
                    }
                    Event::Simfile { item } => {
                        if let Some(c) = item.offset_change_ms {
                            println!("  {}: #OFFSET {c:+.1} ms", item.source);
                        }
                    }
                    Event::Finished { .. } => {}
                }
            };
            let report = optimize(&ff, &a.input, &a.output, &o, a.overwrite, &progress)?;
            if !json {
                println!();
                for k in ORDER {
                    if let Some(t) = report.totals.get(&k) {
                        println!(
                            "{:>7}: {:>10} -> {:>10}",
                            kind_name(k),
                            mb(t.bytes_before),
                            mb(t.bytes_after)
                        );
                    }
                }
                let pct =
                    100.0 * (1.0 - report.bytes_after as f64 / report.bytes_before.max(1) as f64);
                println!(
                    "  total: {:>10} -> {:>10} ({pct:.0}% smaller)",
                    mb(report.bytes_before),
                    mb(report.bytes_after)
                );
                for w in &report.warnings {
                    println!("warning: {w}");
                }
                println!(
                    "Report: {}",
                    report
                        .output
                        .join("stepcraft-optimize-report.json")
                        .display()
                );
            }
        }
    }
    Ok(())
}
