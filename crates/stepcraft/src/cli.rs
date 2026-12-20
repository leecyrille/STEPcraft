//! Command line.

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use stepcraft_config::{ConfigStore, ExportOptions, ImportOptions};

/// STEPcraft: a 4-panel dance game.
#[derive(Debug, Parser)]
#[command(name = "stepcraft", version, about)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
    #[command(flatten)]
    pub play: PlayArgs,
}

/// Options for playing (no subcommand).
#[derive(Debug, Clone, Default, Args)]
pub struct PlayArgs {
    /// Launcher preset to boot straight into the song wheel with (e.g. C450).
    /// Repeat for each player in multiplayer modes (P1 first; missing players
    /// use P1's). Without it the main-menu preset picker is shown.
    #[arg(long, global = true)]
    pub profile: Vec<String>,
    /// Play mode with --profile: SOLO, DOUBLES, 2P, 3P, 4P or "2P DOUBLE"
    /// (default: settings.launcher.default_mode).
    #[arg(long)]
    pub mode: Option<String>,
    /// Config directory (default: $STEPCRAFT_HOME or the OS config dir).
    #[arg(long, global = true, value_name = "PATH")]
    pub config_dir: Option<PathBuf>,
    /// Extra song folder (repeatable), scanned after the configured ones.
    #[arg(long = "songs", value_name = "PATH")]
    pub songs: Vec<PathBuf>,
    /// Kiosk launcher (the default): presets and the play-mode selector
    /// only; no new / edit / delete preset and no Settings.
    #[arg(long, conflicts_with = "unlocked")]
    pub locked: bool,
    /// Full launcher: adds "+ New preset", edit / delete presets and Settings
    /// (controls, audio / video, offset tester, library, spinner mice).
    #[arg(long)]
    pub unlocked: bool,
    /// Windows: open a console window showing the log (the log is always
    /// written to <config>/logs/stepcraft.log; started from a terminal, the
    /// game prints there anyway).
    #[arg(long, global = true)]
    pub console: bool,
    /// Run in a window even if the config says fullscreen.
    #[arg(long, global = true)]
    pub windowed: bool,
    /// Play every note perfectly; the wheel starts a song by itself and the
    /// results screen returns to the wheel (attract mode, captures, tests).
    #[arg(long)]
    pub autoplay: bool,
    /// Save a screenshot this many seconds after start (repeatable; pairs
    /// with --screenshot-path in order).
    #[arg(long, value_name = "SECS")]
    pub screenshot_after: Vec<f64>,
    /// Where to save the screenshot(s) (PNG).
    #[arg(long, value_name = "PATH")]
    pub screenshot_path: Vec<PathBuf>,
    /// Synthetic input for captures and tests: `SECS:ACTION[:PLAYER[:HOLD]]`,
    /// e.g. `2.5:start`, `3:right:2`, `4:down:1:3.0` (hold Down 3 s).
    /// ACTION is left, down, up, right, start, back, prev_group, next_group,
    /// random, toggle_filter, range_down or range_up. Repeatable.
    #[arg(long, hide = true, value_name = "SPEC")]
    pub inject: Vec<String>,
    /// Synthetic pointer / typing steps for captures and tests:
    /// `SECS:move:X:Y`, `SECS:click:X:Y`, `SECS:right`, `SECS:wheel:N`,
    /// `SECS:hwheel:N`, `SECS:spin:N`, `SECS:type:TEXT`,
    /// `SECS:key:enter|backspace|escape|tab` (X/Y in 1920x1080 canvas pixels).
    #[arg(long, hide = true, value_name = "SPEC")]
    pub pointer: Vec<String>,
    /// Open the wheel with the range filter off (all songs shown).
    #[arg(long, hide = true)]
    pub show_all: bool,
    /// Showcase captures: songs start at their preview point (#SAMPLESTART)
    /// instead of the top.
    #[arg(long, hide = true)]
    pub from_sample: bool,
    /// Showcase captures: record the window to this video file at 30 fps
    /// (H.264 by FFmpeg, found like the pack optimizer finds it).
    #[arg(long, hide = true, value_name = "PATH")]
    pub record: Option<PathBuf>,
    /// Quit this many seconds after start.
    #[arg(long, global = true, value_name = "SECS")]
    pub quit_after: Option<f64>,
    /// Offline capture (`stepcraft coinops`): the song clock is stepped by
    /// hand, so video backgrounds wait for each frame instead of dropping.
    #[arg(skip)]
    pub capture: bool,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Write a portable .stepcraft bundle (settings, launchers, bindings, scores).
    Export {
        file: PathBuf,
        /// Include song folders.
        #[arg(long)]
        songs: bool,
    },
    /// Import a .stepcraft bundle.
    Import {
        file: PathBuf,
        /// Also replace this machine's offsets, resolution, quality and song folders.
        #[arg(long)]
        override_machine: bool,
    },
    /// Run the MCP server on stdin/stdout (game-control tools are unavailable).
    Mcp,
    /// Create "STEPcraft Locked" and "STEPcraft Unlocked" shortcuts (Windows:
    /// .lnk files on the desktop and in the Start menu; Linux and others:
    /// .desktop files in the applications menu and on the desktop).
    Shortcuts {
        /// Write the shortcuts into this folder only (instead of the
        /// desktop and the Start / applications menu).
        #[arg(long, value_name = "PATH")]
        dir: Option<PathBuf>,
        /// Don't put them on the desktop.
        #[arg(long)]
        no_desktop: bool,
        /// Don't put them in the Start / applications menu.
        #[arg(long)]
        no_menu: bool,
    },
    /// CoinOps export: for each launcher preset (all, or those given with
    /// --profile) write a front-end logo `STEPcraft <preset>.png` and a
    /// `STEPcraft <preset>.mp4` of the preset playing a song on autoplay
    /// (rendered offscreen at a fixed frame rate, encoded by FFmpeg with the
    /// song's audio).
    Coinops {
        /// Output folder.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        /// Video length in seconds.
        #[arg(long, default_value_t = 30.0)]
        seconds: f64,
        /// Frames per second (30 or 60).
        #[arg(long, default_value_t = 30)]
        fps: u32,
        /// Video size, 16:9 up to 1920x1080.
        #[arg(long, default_value = "1920x1080", value_name = "WxH")]
        size: String,
        /// Play this song (id `Pack/Song`, or part of a title) for every
        /// preset instead of one picked per preset.
        #[arg(long, value_name = "SONG")]
        song: Option<String>,
        /// Write the logos only (no FFmpeg or GPU needed).
        #[arg(long)]
        logos_only: bool,
        /// Extra song folder (repeatable), scanned after the configured ones.
        #[arg(long = "songs", value_name = "PATH")]
        song_dirs: Vec<PathBuf>,
        /// Print the result as JSON (for the MCP tool).
        #[arg(long)]
        json: bool,
    },
    /// Write the generated test songs (self-authored audio, charts and banners) into DIR/<Pack>/.
    #[command(hide = true)]
    GenTestSong { dir: PathBuf },
    /// The visualizer on its own, full screen, listening to the computer's
    /// sound (outputs, inputs or both). Esc closes it; move the mouse to
    /// change the sound or the visual.
    Visualizer {
        /// Ask for the sound source even when a choice is remembered.
        #[arg(long)]
        pick: bool,
        /// Open with the bar up: bar, sound or visual (screenshots).
        #[arg(long, hide = true)]
        demo: Option<String>,
    },
    /// Measure every MilkDrop preset's cost with projectM (CSV: load time,
    /// CPU and GPU milliseconds per frame).
    #[command(hide = true)]
    VisualizerBench {
        /// Render size, e.g. 960x540 or 1920x1080.
        #[arg(long, default_value = "960x540")]
        size: String,
        /// Frames rendered before measuring each preset.
        #[arg(long, default_value_t = 10)]
        warmup: u32,
        /// Frames measured per preset.
        #[arg(long, default_value_t = 30)]
        frames: u32,
        /// Measure only this many presets, spread over the list (0: all).
        #[arg(long, default_value_t = 0)]
        limit: usize,
        /// Which presets: all or curated.
        #[arg(long, default_value = "all")]
        presets: String,
        /// CSV file (default: <config>/visualizer-bench.csv).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Run the quick calibration instead (a spread of presets at 540p,
        /// 720p and 1080p) and save this machine's costs in
        /// <config>/visualizer-costs.json, as Settings > Display does.
        #[arg(long)]
        calibrate: bool,
    },
}

/// Opens the config store from `--config-dir` or the default location.
pub fn open_store(dir: Option<&PathBuf>) -> Result<ConfigStore> {
    Ok(match dir {
        Some(d) => {
            ConfigStore::open(d).with_context(|| format!("opening config in {}", d.display()))?
        }
        None => ConfigStore::open_default().context("opening config")?,
    })
}

/// Entry point for the binary.
pub fn run() -> Result<()> {
    crate::console::attach(std::env::args_os().any(|a| a == "--console"));
    let cli = Cli::parse();
    if cli.command.is_some() {
        crate::console::init_logging(None);
    }
    match cli.command {
        None => {
            // The game logs to <config>/logs/stepcraft.log too.
            let log_dir = cli
                .play
                .config_dir
                .clone()
                .or_else(|| stepcraft_config::default_config_dir().ok())
                .map(|d| d.join("logs"));
            let log = crate::console::init_logging(log_dir.as_deref());
            if cli.play.screenshot_path.len() < cli.play.screenshot_after.len() {
                bail!("give one --screenshot-path per --screenshot-after");
            }
            crate::app::run(cli.play).inspect_err(|e| {
                log::error!("{e:#}");
                crate::console::fatal_dialog(e, log.as_deref());
            })
        }
        Some(Command::Export { file, songs }) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            let m = store
                .export_bundle(
                    &file,
                    &ExportOptions {
                        include_songs: songs,
                    },
                )
                .context("export")?;
            println!(
                "exported {} ({} songs) to {}",
                store.dir().display(),
                m.songs.len(),
                file.display()
            );
            Ok(())
        }
        Some(Command::Import {
            file,
            override_machine,
        }) => {
            let mut store = open_store(cli.play.config_dir.as_ref())?;
            let r = store
                .import_bundle(
                    &file,
                    &ImportOptions {
                        override_machine,
                        ..ImportOptions::default()
                    },
                )
                .context("import")?;
            println!("{}", serde_json::to_string_pretty(&r)?);
            Ok(())
        }
        Some(Command::Mcp) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            eprintln!(
                "stepcraft mcp {}: config in {} (game-control tools need the running game)",
                env!("CARGO_PKG_VERSION"),
                store.dir().display()
            );
            stepcraft_mcp::McpServer::new(store)
                .serve_stdio()
                .context("stdio")?;
            Ok(())
        }
        Some(Command::Shortcuts {
            dir,
            no_desktop,
            no_menu,
        }) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            let opts = crate::shortcuts::Options {
                dir,
                desktop: !no_desktop,
                menu: !no_menu,
                config_dir: cli.play.config_dir.clone(),
            };
            for p in crate::shortcuts::create(&opts, store.dir())? {
                println!("wrote {}", p.display());
            }
            Ok(())
        }
        Some(Command::Coinops {
            out,
            seconds,
            fps,
            size,
            song,
            logos_only,
            song_dirs,
            json,
        }) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            let opts = crate::coinops::Options {
                out,
                profiles: cli.play.profile.clone(),
                seconds,
                fps,
                size: crate::coinops::parse_size(&size)?,
                song,
                logos_only,
                song_dirs,
            };
            let done = crate::coinops::export(store, &opts, |line| {
                if json {
                    eprintln!("{line}");
                } else {
                    println!("{line}");
                }
            })?;
            if json {
                println!("{}", serde_json::json!({ "exported": done }));
            }
            Ok(())
        }
        Some(Command::Visualizer { pick, demo }) => {
            crate::standalone::run(crate::standalone::Options {
                config_dir: cli.play.config_dir.clone(),
                pick,
                windowed: cli.play.windowed,
                quit_after: cli.play.quit_after,
                shots: cli
                    .play
                    .screenshot_after
                    .iter()
                    .copied()
                    .zip(cli.play.screenshot_path.iter().cloned())
                    .collect(),
                demo,
            })
        }
        Some(Command::VisualizerBench {
            size,
            warmup,
            frames,
            limit,
            presets,
            out,
            calibrate,
        }) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            let mode: stepcraft_config::VisualizerPresets =
                serde_json::from_value(serde_json::json!(presets))
                    .context("--presets: all or curated")?;
            if calibrate {
                let sdl = sdl3::init().map_err(|e| anyhow::anyhow!("SDL init: {e}"))?;
                let video = sdl.video().map_err(|e| anyhow::anyhow!("SDL video: {e}"))?;
                let dirs = crate::visualizer::presets::preset_dirs(store.dir());
                let m = crate::visualizer::bench::calibrate(
                    &video,
                    &dirs,
                    mode,
                    store.dir(),
                    |n, total| println!("progress {n}/{total}"),
                )?;
                println!("calibrated {}: {:?}", m.gpu, m.factor);
                return Ok(());
            }
            let opts = crate::visualizer::bench::Options {
                dirs: crate::visualizer::presets::preset_dirs(store.dir()),
                mode,
                size: crate::coinops::parse_size(&size)?,
                warmup,
                frames,
                limit,
                out: out.unwrap_or_else(|| crate::visualizer::bench::default_out(store.dir())),
            };
            let sdl = sdl3::init().map_err(|e| anyhow::anyhow!("SDL init: {e}"))?;
            let video = sdl.video().map_err(|e| anyhow::anyhow!("SDL video: {e}"))?;
            let t = std::time::Instant::now();
            let rows = crate::visualizer::bench::run(&video, &opts, |n, total, row| {
                if n % 100 == 0 || n == total {
                    log::info!(
                        "{n}/{total} ({:.0} s): {} gpu {:.2} ms cpu {:.2} ms",
                        t.elapsed().as_secs_f64(),
                        row.rel,
                        row.gpu_mean,
                        row.cpu_mean
                    );
                }
            })?;
            println!(
                "measured {} presets into {}",
                rows.len(),
                opts.out.display()
            );
            Ok(())
        }
        Some(Command::GenTestSong { dir }) => {
            for p in crate::testsong::write_test_songs(&dir)? {
                println!("wrote {}", p.display());
            }
            Ok(())
        }
    }
}
