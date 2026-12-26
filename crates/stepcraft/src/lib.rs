//! StepStream: the game binary's code (screens, flow and wiring).
//! See docs/SPEC.md.
//!
//! - [`cli`]: command line (`stepcraft [--profile NAME] ...`, `export`, `import`, `mcp`).
//! - [`app`]: SDL3 window, renderer, audio and input wiring plus the screen
//!   state machine and main loop.
//! - [`screens`]: main-menu preset picker, song wheel, gameplay, results.
//! - [`kiosk`]: `--kiosk`, a public cabinet where everyone is a Guest.
//! - [`library`]: song library scanning (StepMania folder layouts) with an
//!   on-disk cache.
//! - [`songart`]: banners, row / text colours and step counts for the wheel.
//! - [`logo_colors`]: a logo's colours, for the visualizer behind the wheel.
//! - [`images`]: off-thread image decoding and an LRU texture cache.
//! - [`notes`] / [`autoplay`]: chart data prepared for drawing and the
//!   autoplay input script (pure, tested).
//! - [`background`]: background images with computed darkening.
//! - [`video`]: song background videos decoded by an FFmpeg process.
//! - [`assets`]: font lookup next to the exe or in the repo's `brand/fonts`.
//! - [`testsong`]: generates a small self-authored test song.
//! - [`skins`]: note skins by name, textured ones baked in the background.
//! - [`lights`]: cabinet / pad lights from gameplay, menus and presses.
//! - [`coinops`] / [`launcher_logo`]: `stepcraft coinops` (front-end logo
//!   PNG and autoplay MP4 per preset).
//! - [`console`]: the log file and, on Windows, the console window.
//! - [`scan`]: song scanning in the background at start-up.
//! - [`pads`]: `--pads`, the play modes for a machine's pads.
//! - [`report`]: "Report a problem", a text to read and paste into an issue.
//! - [`shortcuts`]: `stepcraft shortcuts` (the launchers as OS shortcuts).
//! - [`online`]: the online leaderboard and what follows a player between PCs.
//! - [`update`]: automatic updates from the GitHub releases.
//! - [`ui`]: shared drawing helpers (cards, buttons, keycaps, difficulty strips).

pub mod app;
pub mod assets;
pub mod autoplay;
pub mod background;
pub mod busiest;
pub mod cli;
pub mod coinops;
pub mod console;
pub mod fps;
pub mod images;
pub mod kiosk;
pub mod launcher_logo;
pub mod library;
pub mod lights;
pub mod localtime;
pub mod logo;
pub mod logo_colors;
pub mod moments;
pub mod nonstop;
pub mod notes;
pub mod online;
pub mod pace;
pub mod pads;
pub mod playlog;
pub mod pressed;
pub mod preview;
pub mod record;
pub mod report;
pub mod rescore;
pub mod scan;
pub mod screens;
pub mod shortcuts;
pub mod sides;
pub mod skill;
pub mod skins;
pub mod songart;
pub mod speed;
pub mod standalone;
pub mod testsong;
pub mod theme;
pub mod timing;
pub mod ui;
pub mod uisound;
pub mod update;
pub mod video;
pub mod visualizer;

pub use cli::run;
