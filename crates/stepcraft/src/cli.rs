//! Command line.

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use stepcraft_config::{ConfigStore, ExportOptions, ImportOptions};

/// StepStream: a 4-panel dance game.
#[derive(Debug, Parser)]
#[command(name = "stepcraft", version = stepcraft_config::version_label(), about)]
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
    #[arg(long, global = true)]
    pub mode: Option<String>,
    /// Config directory (default: $STEPCRAFT_HOME or the OS config dir).
    #[arg(long, global = true, value_name = "PATH")]
    pub config_dir: Option<PathBuf>,
    /// Extra song folder (repeatable), scanned after the configured ones.
    #[arg(long = "songs", value_name = "PATH")]
    pub songs: Vec<PathBuf>,
    /// The launcher for everyday play (the default): presets and the play-mode selector
    /// only; no new / edit / delete preset and no Settings.
    #[arg(long, conflicts_with = "unlocked")]
    pub locked: bool,
    /// Full launcher: adds "+ New preset", edit / delete presets and Settings
    /// (controls, audio / video, offset tester, library, spinner mice).
    #[arg(long)]
    pub unlocked: bool,
    /// Public cabinet: everyone plays as a fresh Guest, no profiles or
    /// Settings, and no button closes the game (Alt+F4 does). Starts over
    /// when nobody plays. With --pads 1 it opens right on the songs.
    #[arg(long, conflicts_with_all = ["unlocked", "profile"])]
    pub kiosk: bool,
    /// The machine's pads: 1 (Solo only, and no play mode screen), 2 (Solo,
    /// Doubles, 2 players) or all.
    #[arg(long, value_enum, default_value = "all", hide_possible_values = true)]
    pub pads: crate::pads::Pads,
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
    /// Modifiers for every player this run, replacing their presets'
    /// (e.g. "boost,drunk,reverse,mini=35"; names as in launchers.toml).
    #[arg(long, value_parser = parse_mods)]
    pub mods: Option<stepcraft_config::Modifiers>,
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
    /// random, toggle_filter, range_down, range_up, search or favorite.
    /// Repeatable.
    #[arg(long, hide = true, value_name = "SPEC")]
    pub inject: Vec<String>,
    /// Synthetic pointer / typing steps for captures and tests:
    /// `SECS:move:X:Y`, `SECS:click:X:Y`, `SECS:down:X:Y`,
    /// `SECS:up:X:Y`, `SECS:right`, `SECS:wheel:N`,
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
    /// Showcase captures: start a Nonstop run (cruise, redline or
    /// intervals) as soon as the wheel opens.
    #[arg(long, hide = true, value_name = "MODE")]
    pub nonstop: Option<String>,
    /// Showcase captures: record the window to this video file
    /// (H.264 by FFmpeg, found like the pack optimizer finds it).
    #[arg(long, hide = true, value_name = "PATH")]
    pub record: Option<PathBuf>,
    /// Frames per second for --record (30 or 60).
    #[arg(long, hide = true, value_name = "FPS", default_value_t = 30, value_parser = clap::value_parser!(u32).range(30..=60))]
    pub record_fps: u32,
    /// Quit this many seconds after start.
    #[arg(long, global = true, value_name = "SECS")]
    pub quit_after: Option<f64>,
    /// Offline capture (`stepcraft coinops`): the song clock is stepped by
    /// hand, so video backgrounds wait for each frame instead of dropping.
    #[arg(skip)]
    pub capture: bool,
    /// Offline clips (`stepcraft clip --background none`): no song
    /// background, plain black behind the fields.
    #[arg(skip)]
    pub no_background: bool,
}

impl PlayArgs {
    /// Runs that drive themselves (autoplay, captures, injected input,
    /// timed quits): no update checks or installs.
    pub fn unattended(&self) -> bool {
        self.autoplay
            || self.record.is_some()
            || !self.inject.is_empty()
            || !self.pointer.is_empty()
            || !self.screenshot_after.is_empty()
            || self.quit_after.is_some()
    }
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
    /// Create "StepStream Locked", "StepStream Unlocked", the one and two
    /// pad ones and the "StepStream Kiosk" ones as shortcuts (Windows:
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
    /// --profile) write a front-end logo `StepStream <preset>.png` and a
    /// `StepStream <preset>.mp4` of the preset playing a song on autoplay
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
    /// Print a problem report (version, system and the end of the log, with
    /// names and folders taken out) and save it as
    /// <config>/logs/problem-report.txt. For when the game doesn't start:
    /// the same report is in Settings > Report a problem. Sends nothing.
    Report {
        /// Leave the log out.
        #[arg(long)]
        no_log: bool,
    },
    /// Pictures and a film of training mode, offline, with a simulated
    /// player (for the docs, and to check how it looks and sounds).
    #[command(hide = true)]
    TrainingFilm {
        /// Folder for the pictures.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        /// hub, intro, assessment, lessons, or a lesson's id.
        #[arg(long, default_value = "intro")]
        course: String,
        /// Pictures at these seconds.
        #[arg(long, value_delimiter = ',')]
        shots: Vec<f64>,
        /// Also film from here on (seconds), for --seconds.
        #[arg(long)]
        from: Option<f64>,
        #[arg(long, default_value_t = 20.0)]
        seconds: f64,
        /// How good the player is, steps a second (default: perfect).
        #[arg(long)]
        limit: Option<f64>,
        /// On a keyboard instead of a pad.
        #[arg(long)]
        keys: bool,
        /// With projectM behind it, where it is installed. Runs in real
        /// time, so the computer has to keep up. Needs a desktop.
        #[arg(long)]
        visualizer: bool,
    },
    /// Record a clip of one song from any point, offline on autoplay:
    /// any play mode, per-player speed mods, one chart for everyone, with or
    /// without the background and music. For agents (also MCP
    /// `clip_record`): song previews for chart authors, promo and training
    /// material such as speed mod comparisons. Frames are exact, so clips
    /// of the same song and start line up.
    Clip {
        /// Output video (.mp4).
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
        /// Song id (`Pack/Song`) or part of an id or title.
        #[arg(long, value_name = "SONG")]
        song: String,
        /// Song time to start at, seconds (default: the preview point).
        #[arg(long, value_name = "SECS")]
        at: Option<f64>,
        /// Clip length, seconds.
        #[arg(long, default_value_t = 8.0)]
        seconds: f64,
        /// Frames per second (30 or 60).
        #[arg(long, default_value_t = 30)]
        fps: u32,
        /// Video size, 16:9 up to 1920x1080.
        #[arg(long, default_value = "1920x1080", value_name = "WxH")]
        size: String,
        /// Speed mod per player, P1 first (`1X`, `C450`, `M500`); one
        /// speed applies to everyone. Use --profile for presets.
        #[arg(long = "speed", value_name = "MOD")]
        speeds: Vec<String>,
        /// Modifiers per player, P1 first (e.g. `"boost,drunk"`); one list
        /// applies to everyone. Replaces the presets' modifiers.
        #[arg(long = "mods", value_name = "LIST")]
        mods: Vec<String>,
        /// Chart for every player: a meter (`9`) or a difficulty (`Hard`).
        #[arg(long, value_name = "METER|NAME")]
        chart: Option<String>,
        /// Song background: `song` (video, image or visualizer stand-in)
        /// or `none` (black).
        #[arg(long, default_value = "song", value_name = "song|none")]
        background: String,
        /// Leave the music out.
        #[arg(long)]
        mute: bool,
        /// Extra song folder (repeatable), scanned after the configured ones.
        #[arg(long = "songs", value_name = "PATH")]
        song_dirs: Vec<PathBuf>,
        /// Print the result as JSON (for the MCP tool).
        #[arg(long)]
        json: bool,
    },
    /// Find songs whose steps are early or late against the music, and
    /// correct them when they are played (song files are never changed).
    /// Checks the songs that weren't checked yet, then prints the ones that
    /// aren't on time.
    CheckTiming {
        /// Use the corrections when songs are played.
        #[arg(long, conflicts_with = "undo")]
        fix: bool,
        /// Play every song with its own timing again.
        #[arg(long)]
        undo: bool,
        /// Only report what is already known; check nothing.
        #[arg(long)]
        no_check: bool,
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
        /// Run the quick calibration instead (a spread of presets at every
        /// size from 540p to --max-height) and save this machine's costs in
        /// <config>/visualizer-costs.json, as Settings > Display does.
        #[arg(long)]
        calibrate: bool,
        /// With --calibrate: the display's height in pixels, the largest
        /// size worth measuring.
        #[arg(long, default_value_t = 1080)]
        max_height: u32,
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
            let config_dir = cli
                .play
                .config_dir
                .clone()
                .or_else(|| stepcraft_config::default_config_dir().ok());
            let log_dir = config_dir.as_ref().map(|d| d.join("logs"));
            let log = crate::console::init_logging(log_dir.as_deref());
            if cli.play.screenshot_path.len() < cli.play.screenshot_after.len() {
                bail!("give one --screenshot-path per --screenshot-after");
            }
            // A downloaded update installs now, before anything loads, and
            // the new game takes over (scripted runs never update).
            let updates = config_dir.filter(|_| !cli.play.unattended());
            if let Some(dir) = &updates {
                match crate::update::apply_staged(dir) {
                    Ok(true) => return Ok(()),
                    Ok(false) => {}
                    Err(e) => log::warn!("update: {e:#}"),
                }
            }
            crate::app::run(cli.play).inspect_err(|e| {
                log::error!("{e:#}");
                crate::console::fatal_dialog(e, log.as_deref());
            })?;
            // Settings > Updates "Restart to install".
            if let Some(dir) = updates.filter(|_| crate::update::restart_requested()) {
                if let Err(e) = crate::update::apply_staged(dir.as_path()) {
                    log::error!("update: {e:#}");
                }
            }
            Ok(())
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
        Some(Command::Report { no_log }) => {
            use crate::report;
            let store = open_store(cli.play.config_dir.as_ref())?;
            let r = report::collect(&store, &cli.play.songs, Vec::new(), !no_log);
            println!("{}", r.text);
            let path = report::save(&store, &r)?;
            println!(
                "Saved as {}\nRead it, then paste it into a report here:\n{}",
                path.display(),
                report::url(report::Form::Problem, &r)
            );
            Ok(())
        }
        Some(Command::Mcp) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            eprintln!(
                "stepcraft mcp {}: config in {} (game-control tools need the running game)",
                stepcraft_config::version_label(),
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
        Some(Command::Clip {
            out,
            song,
            at,
            seconds,
            fps,
            size,
            speeds,
            mods,
            chart,
            background,
            mute,
            song_dirs,
            json,
        }) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            let mode = match &cli.play.mode {
                Some(m) => stepcraft_config::PlayMode::parse(m).ok_or_else(|| {
                    anyhow::anyhow!(
                        "unknown mode {m:?}; use SOLO, DOUBLES, 2P, 3P, 4P or \"2P DOUBLE\""
                    )
                })?,
                None => stepcraft_config::PlayMode::Solo,
            };
            let speeds = speeds
                .iter()
                .map(|s| s.parse().map_err(|e: String| anyhow::anyhow!(e)))
                .collect::<Result<Vec<stepcraft_config::SpeedMod>>>()?;
            let mods = mods
                .iter()
                .map(|m| stepcraft_config::Modifiers::parse_list(m).map_err(|e| anyhow::anyhow!(e)))
                .collect::<Result<Vec<_>>>()?;
            let background = match background.to_ascii_lowercase().as_str() {
                "song" => true,
                "none" | "off" | "black" => false,
                b => bail!("background {b:?}: use song or none"),
            };
            let opts = crate::coinops::ClipOptions {
                out,
                song,
                at,
                seconds,
                fps,
                size: crate::coinops::parse_size(&size)?,
                mode,
                profiles: cli.play.profile.clone(),
                speeds,
                mods,
                chart,
                background,
                audio: !mute,
                song_dirs,
            };
            let report = crate::coinops::clip(store, &opts, |line| {
                if json {
                    eprintln!("{line}");
                } else {
                    println!("{line}");
                }
            })?;
            if json {
                println!("{}", serde_json::json!({ "clip": report }));
            }
            Ok(())
        }
        Some(Command::TrainingFilm {
            out,
            course,
            shots,
            from,
            seconds,
            limit,
            keys,
            visualizer,
        }) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            crate::coinops::training_film(
                store,
                &crate::coinops::TrainingFilm {
                    out,
                    course,
                    shots,
                    from,
                    seconds,
                    limit,
                    keys,
                    visualizer,
                },
            )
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
            max_height,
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
                    crate::visualizer::quality::Res::largest_for(max_height),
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
        Some(Command::CheckTiming {
            fix,
            undo,
            no_check,
            song_dirs,
            json,
        }) => {
            let store = open_store(cli.play.config_dir.as_ref())?;
            let library = crate::app::load_library(&store, &song_dirs);
            let checker = crate::timing::open(store.dir());
            if !no_check {
                let n = crate::timing::start(&checker, &library);
                eprintln!("{n} songs to check");
                let mut shown = 0;
                checker.wait(|s| {
                    if s.done >= shown + 50 {
                        shown = s.done;
                        eprintln!("{} of {}", s.done, s.total);
                    }
                });
                let failed = checker.status().failed;
                if failed > 0 {
                    eprintln!("{failed} songs couldn't be read");
                }
            }
            if fix || undo {
                checker.set_enabled(fix).map_err(anyhow::Error::msg)?;
            }
            let hits = stepcraft_sync::hits::read(store.dir());
            let report = crate::timing::report(&checker.timing(), &library, &hits);
            if json {
                println!("{}", serde_json::to_string(&report)?);
                return Ok(());
            }
            for f in &report.flagged {
                println!("{}: {}", f.song, f.describe());
            }
            let c = report.counts;
            println!(
                "{} songs: {} on time, {} off by a fixed amount, {} with the tempo slightly off, {} that change part way, {} with no clear beat, {} not checked",
                c.total() + report.unchecked,
                c.on_time,
                c.offset,
                c.tempo,
                c.varies,
                c.unclear,
                report.unchecked
            );
            println!(
                "corrections are {}",
                if report.fixing {
                    "used when songs are played"
                } else {
                    "off (--fix uses them)"
                }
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

fn parse_mods(s: &str) -> Result<stepcraft_config::Modifiers, String> {
    stepcraft_config::Modifiers::parse_list(s)
}
