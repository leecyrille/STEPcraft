//! The song wheel: groups, MIN / NOMINAL / MAX difficulty range, chart pick,
//! preview audio and the pause/quit rules of docs/SPEC.md, drawn flat and
//! sharp ("Song wheel look").
//!
//! Controls (pad, keyboard and XInput alike): Left/Right change song, holding
//! repeats; Up/Down change that player's difficulty (Up easier, Down harder);
//! Up+Down together jumps to the next group; Left+Right together toggles
//! "show all"; RangeDown/RangeUp (PageDown/PageUp, XInput LT/RT) shift the
//! MIN / NOMINAL / MAX range by one; PrevGroup/NextGroup (LB/RB) change
//! group; Random (R3) jumps to a random song; ToggleFilter (Tab / L3) shows
//! every song (out-of-range ones dimmed); Start plays; Back returns to the
//! launcher (holding it 1 s quits when started with `--profile`); Back + Start quits. Mouse: scroll / spinner moves the wheel,
//! horizontal scroll changes group, click a row to select it and again to
//! play, click the group tabs, chart rows and the filter button; right
//! click goes back.
//!
//! Groups are folder rows: a fresh session opens on the group list (ALL,
//! the Nonstop modes Cruise / Redline / Intervals, Favorites, Most Played,
//! Recently Played, collections, then every pack A-Z; groups with no song
//! in range are left out). Left/Right (or Up/Down, LB/RB) move, Start opens
//! a group, Back on a song list returns to the groups and Back on the groups
//! goes to the launcher. Coming back from a song reopens the same group.
//!
//! Start pressed twice within `gameplay.double_tap_ms` opens the Modifiers
//! screen instead of starting the song (one press starts it once that time
//! is up).
//!
//! Holding Start opens a menu with everything the keyboard and gamepad
//! shortcuts do (favorite, filter, range, search...), so a dance pad reaches
//! it all (see [`menu`]).
//!
//! Traditional menu (`settings.launcher.menu_style = "traditional"`): no
//! range filter (every song shows, the range shift is off) and Up/Down set
//! the meter later songs start on for that player.
//!
//! Multiplayer: player 1 drives the wheel (song, group, range, filter) and
//! starts the song; the wheel filters by the easiest player's range and every
//! player's Up/Down changes their own chart (each defaults to the chart
//! closest to their own nominal).

mod menu;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use stepcraft_gameplay::skill::{self, Fit, Skill};

use stepcraft_audio::{PreviewConfig, PreviewLoad, PreviewStatus};
use stepcraft_config::bindings::Action;
use stepcraft_config::{Launcher, ScoreKey, SpeedTier};
use stepcraft_gameplay::{
    charts_by_meter, nearest_chart, pick_chart, ChartStyle, DifficultyRange, FlowCommand,
    FlowConfig, FlowController, GroupKind, Screen as FlowScreen, Wheel, WheelConfig, WheelEntry,
};
use stepcraft_render::{
    srgb_to_linear, Align, Color, Frame, Rect, Renderer, Sprite, TextureId, ToneMap, UvRect,
};

use super::menu::look;
use super::{Next, PlayRequest, PracticeRequest};
use crate::app::{Ctx, Input, Session, TextKey};
use crate::images::{Decode, ImageLoader, Job, TextureCache};
use crate::library::{MenuPick, SongMeta};
use crate::logo_colors::{LogoColors, LogoFade};
use crate::songart;
use crate::theme::{self, pal, player_color, rgb8, H, W};
use crate::ui::{self, hit, Cap};
use crate::visualizer;

pub(crate) use menu::shortcut;

/// Rows drawn on each side of the selection (plus one for the scroll).
const HALF_ROWS: i32 = 5;
/// Longest search query, in characters.
const SEARCH_MAX: usize = 40;
const ROW_H: f32 = 80.0;
const SEL_H: f32 = 112.0;
const ROW_GAP: f32 = 10.0;
/// The selection pokes out this far left and right of the other rows.
const POKE_L: f32 = 42.0;
const POKE_R: f32 = 6.0;
const LIST_X: f32 = 848.0;
const LIST_R: f32 = W - 64.0;
const LIST_CY: f32 = 558.0;
const LIST_TOP: f32 = 128.0;
const LIST_BOTTOM: f32 = 988.0;
/// Row banners show at full row height up to this aspect (standard 3.2:1
/// banners fill the box); wider logos scale down to fit it.
const BANNER_ASPECT: f32 = 3.2;
/// Left info panel.
const PANEL_X: f32 = 64.0;
const PANEL_W: f32 = 720.0;
/// The selected song's background, darkened (before the preset's brightness).
const BG_BRIGHTNESS: f32 = 0.13;
/// The projectM visualizer behind the wheel (before the preset's
/// brightness): darker than in a song, so the list reads.
const VIZ_BRIGHTNESS: f32 = 0.75;
/// Hold-to-scroll: first repeat after, then every.
const REPEAT_DELAY: f64 = 0.40;
const REPEAT_EVERY: f64 = 0.07;
/// Autoplay starts the selected song after this long on the wheel with no
/// input (scripted scrolling in a capture finishes first).
const AUTOPLAY_START: f64 = 3.0;
/// A chord (Up+Down, Left+Right) undoes the first press's step when the
/// second press follows within this long.
const CHORD_UNDO: f64 = 0.6;
/// Most of a song the wheel decodes for its preview (and the longest a
/// jukebox song plays): longer songs loop their first five minutes.
const PREVIEW_MAX: f64 = 300.0;
/// The selection rests this long before its preview loads (scrolling past
/// a song doesn't start it).
const PREVIEW_REST: f64 = 0.2;
/// How soon the jukebox looks again when it found no song it may play.
const JUKEBOX_RETRY: f64 = 30.0;
/// With no input for this long the wheel turns into a jukebox.
const JUKEBOX_IDLE: f64 = 300.0;
/// Banner textures kept around (rows scrolled past recently).
const BANNER_CACHE: usize = 48;
/// Textures uploaded per frame at most (keeps frames even while scrolling).
const UPLOADS_PER_FRAME: usize = 4;

/// Converts a preset's min / nominal / max to the wheel's range.
pub fn preset_range(l: &Launcher) -> DifficultyRange {
    DifficultyRange::new(i32::from(l.min), i32::from(l.nominal), i32::from(l.max))
        .unwrap_or_default()
}

/// Wheel images by file (not by song index, so a new song list from the
/// background scan keeps the textures already loaded).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ImgKey {
    Banner(PathBuf),
    Background(PathBuf),
    /// A background image standing in for a missing banner (decoded at
    /// full brightness, cropped to banner shape when drawn).
    Art(PathBuf),
    /// Square cover art, the last stand-in (fitted in a black banner box).
    Jacket(PathBuf),
}

impl ImgKey {
    fn banner(ctx: &Ctx, song: usize) -> Option<Self> {
        ctx.library
            .songs
            .get(song)?
            .banner
            .clone()
            .map(ImgKey::Banner)
    }

    /// The row's art: the banner, else the background image, else the
    /// jacket.
    fn row_art(ctx: &Ctx, song: usize) -> Option<Self> {
        let m = ctx.library.songs.get(song)?;
        Self::banner(ctx, song)
            .or_else(|| m.background.clone().map(ImgKey::Art))
            .or_else(|| m.jacket.clone().map(ImgKey::Jacket))
    }

    fn background(ctx: &Ctx, song: usize) -> Option<Self> {
        ctx.library
            .songs
            .get(song)?
            .background
            .clone()
            .map(ImgKey::Background)
    }

    fn path(&self) -> &PathBuf {
        match self {
            ImgKey::Banner(p) | ImgKey::Background(p) | ImgKey::Art(p) | ImgKey::Jacket(p) => p,
        }
    }
}

/// A pack's art for the group list: its own banner, and up to four of its
/// songs for a collage when it has none.
#[derive(Debug, Clone, Default)]
struct PackArt {
    banner: Option<PathBuf>,
    songs: Vec<usize>,
}

impl PackArt {
    /// Looks in the pack folder (beside the first song of the pack) and
    /// picks collage songs: ones with a real banner first, then ones with
    /// any stand-in art.
    /// A merged series ("OutFox Serenity" from its volumes) uses the first
    /// volume with a banner, else one in the folder holding the volumes.
    fn find(ctx: &Ctx, wheel: &Wheel, name: &str) -> Self {
        Self::find_in(ctx, |i| {
            wheel.pack_group(&ctx.library.songs[i].summary.pack) == name
        })
    }

    /// The same for a folder of packs: a banner in the folder, else a
    /// collage of its songs.
    fn find_parent(ctx: &Ctx, name: &str) -> Self {
        let songs: Vec<usize> = (0..ctx.library.songs.len())
            .filter(|&i| ctx.library.songs[i].summary.parent == name)
            .collect();
        // The folder holding the packs.
        let banner = songs
            .first()
            .and_then(|&i| ctx.library.songs[i].dir.parent()?.parent())
            .and_then(songart::find_pack_banner);
        // One song with a banner from each of the first packs.
        let mut pick: Vec<usize> = Vec::new();
        let mut packs: Vec<&str> = Vec::new();
        for &i in &songs {
            let m = &ctx.library.songs[i];
            if pick.len() < COLLAGE
                && m.banner.is_some()
                && !packs.contains(&m.summary.pack.as_str())
            {
                packs.push(&m.summary.pack);
                pick.push(i);
            }
        }
        for &i in &songs {
            if pick.len() >= COLLAGE {
                break;
            }
            if !pick.contains(&i) && ImgKey::row_art(ctx, i).is_some() {
                pick.push(i);
            }
        }
        PackArt {
            banner,
            songs: pick,
        }
    }

    fn find_in(ctx: &Ctx, member: impl Fn(usize) -> bool) -> Self {
        let songs: Vec<usize> = (0..ctx.library.songs.len())
            .filter(|&i| member(i))
            .collect();
        let mut dirs: Vec<&std::path::Path> = songs
            .iter()
            .filter_map(|&i| ctx.library.songs[i].dir.parent())
            .collect();
        dirs.sort_by_cached_key(|d| d.to_string_lossy().to_lowercase());
        dirs.dedup();
        let mut banner = dirs.iter().find_map(|d| songart::find_pack_banner(d));
        if banner.is_none() && dirs.len() > 1 {
            let parent = dirs[0].parent();
            if parent.is_some() && dirs.iter().all(|d| d.parent() == parent) {
                banner = parent.and_then(songart::find_pack_banner);
            }
        }
        let mut pick: Vec<usize> = songs
            .iter()
            .copied()
            .filter(|&i| ctx.library.songs[i].banner.is_some())
            .take(COLLAGE)
            .collect();
        for &i in &songs {
            if pick.len() >= COLLAGE {
                break;
            }
            if !pick.contains(&i) && ImgKey::row_art(ctx, i).is_some() {
                pick.push(i);
            }
        }
        PackArt {
            banner,
            songs: pick,
        }
    }
}

/// Songs in a pack collage.
const COLLAGE: usize = 4;

/// Smallest library with suggestions, and smallest group: with four songs or
/// fewer they would only repeat the list.
const SUGGEST_LIBRARY: usize = 8;
const SUGGEST_GROUP: usize = 5;

/// [`WheelScreen::pack_art`] key of a folder of packs (kept apart from a
/// pack of the same name).
fn parent_art_key(name: &str) -> String {
    format!("\u{1}{name}")
}

/// What a group row shows in its banner box.
enum FolderArt {
    /// The pack's own banner.
    Banner(ImgKey),
    /// Slices of a few of the pack's song banners.
    Collage(Vec<ImgKey>),
    /// A drawn StepStream card (ALL, Nonstop, Favorites..., or a pack with
    /// no art at all).
    Card,
}

/// Nonstop pattern bars on the group cards (relative song difficulty).
const NONSTOP_BARS: [&[f32]; 3] = [
    &[0.55, 0.6, 0.55, 0.6, 0.55, 0.6, 0.55, 0.6],
    &[0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0],
    &[0.35, 0.6, 0.35, 0.95, 0.35, 0.6, 0.35, 0.95],
];

#[derive(Default)]
struct Preview {
    song: Option<usize>,
    since: f64,
    /// Loading (and handing over to the engine) until the whole window plays.
    load: Option<PreviewLoad>,
    /// Loading has been asked for (or there is nothing to play).
    started: bool,
    /// When playback was asked for (the jukebox waits for its end).
    played_at: Option<f64>,
}

/// The random song playing for the highlighted row of the group list.
#[derive(Clone, Copy)]
struct GroupPick {
    row: Folder,
    /// The group it comes from (a Nonstop row: the one its run plays).
    group: usize,
    /// Range and "show all" it was picked for.
    filter: (DifficultyRange, bool),
    /// `None`: the group has nothing to play.
    song: Option<usize>,
}

/// The last single-arrow step, undone when it turns out to start a chord.
#[derive(Clone, Copy)]
struct LastStep {
    player: u8,
    /// Wheel rows scrolled, or difficulty steps taken (0 = nothing moved).
    delta: isize,
    time: f64,
}

#[derive(Clone, Copy)]
struct Repeat {
    player: u8,
    action: Action,
    next: f64,
}

/// The dark song background behind the wheel, cross-faded on song change.
#[derive(Default)]
struct Backdrop {
    /// Background wanted / shown (None: the song has none), and when it
    /// appeared.
    shown: Option<(Option<ImgKey>, f64)>,
    /// The previous one, fading out.
    prev: Option<ImgKey>,
}

/// A cleared chart's grade on the song rows.
#[derive(Debug, Clone, PartialEq)]
struct Badge {
    grade: String,
    /// The best was a full combo.
    full_combo: bool,
}

impl Badge {
    /// `None` for a best that failed, or one saved without a grade.
    fn of(best: &stepcraft_config::Score) -> Option<Badge> {
        if best.failed || best.grade.is_empty() {
            return None;
        }
        let counts = stepcraft_gameplay::JudgmentCounts {
            marvelous: best.marvelous,
            perfect: best.perfect,
            great: best.great,
            good: best.good,
            boo: best.boo,
            miss: best.miss,
            let_go: best.ng,
            ..Default::default()
        };
        Some(Badge {
            grade: best.grade.clone(),
            full_combo: counts.full_combo().is_some(),
        })
    }
}

/// One player's badges: by song id, then by difficulty. Looked up once per
/// visit, so scrolling never searches the scores.
type Badges = HashMap<String, Vec<(String, Badge)>>;

/// The badges of everyone in `session`, for the steps `ctx.library` has now.
fn all_badges(ctx: &Ctx, session: &Session, style: ChartStyle) -> Vec<Badges> {
    let songs: HashMap<&str, &SongMeta> = ctx
        .library
        .songs
        .iter()
        .map(|m| (m.summary.id.as_str(), m))
        .collect();
    let current = |k: &ScoreKey| {
        k.steps.is_empty()
            || songs
                .get(k.song.as_str())
                .is_some_and(|m| m.steps_on(&k.style, &k.difficulty).any(|s| s == k.steps))
    };
    let of = |p| badges_of(ctx.store.profile(), p, style_name(style), current);
    session.presets.iter().map(of).collect()
}

/// `player`'s badges in `style`, from the bests of the side in use at any scroll speed and
/// the normal song speed. `current`: whether a best is of the steps as they are now.
fn badges_of(
    profile: &stepcraft_config::Profile,
    player: &Launcher,
    style: &str,
    current: impl Fn(&ScoreKey) -> bool,
) -> Badges {
    let mut all = Badges::new();
    for e in profile.bests() {
        let k = &e.key;
        let mine = e.profile == player.name && k.side == Some(player.play_style);
        if !mine || k.style != style || k.rate_mod || !k.speed.is_any() || !current(k) {
            continue;
        }
        if let Some(b) = Badge::of(&e.score) {
            all.entry(k.song.clone())
                .or_default()
                .push((k.difficulty.clone(), b));
        }
    }
    all
}

pub struct WheelScreen {
    wheel: Wheel,
    session: Session,
    /// Each player's learned Overall skill (their nominal until they have
    /// played): the fit faces compare chart levels with it.
    skill_levels: Vec<f64>,
    /// Each player's learned skill for the profile strip (`None` in
    /// traditional mode, which has no profiles).
    skills: Vec<Option<(Skill, bool)>>,
    /// Each player's cleared charts, for the grades on the rows.
    badges: Vec<Badges>,
    style: ChartStyle,
    /// Player charts changed with Left/Right for the selected song (simfile
    /// chart index per player; `None` = default pick).
    overrides: Vec<Option<usize>>,
    overrides_song: Option<usize>,
    flow: FlowController,
    last_scroll: Option<LastStep>,
    last_diff: Option<LastStep>,
    /// Up / Down / Left / Right held, per player (index 0 unused).
    held: [[bool; 4]; 5],
    repeat: Option<Repeat>,
    preview: Preview,
    /// What the group list previews; `None` in a song list.
    group_pick: Option<GroupPick>,
    entered: f64,
    /// Last input of any kind (pad, keyboard, mouse, spinner).
    last_input: f64,
    /// A public cabinet: no favorites and no profiles.
    kiosk: bool,
    /// Jukebox: idle for [`JUKEBOX_IDLE`], playing random whole songs.
    jukebox: bool,
    /// Song search: the query while the search lists songs (Some even
    /// when empty), and whether the box is taking typing.
    search: Option<String>,
    typing: bool,
    /// Up Next-style picks listed above RANDOM (Comfy, Solid, Solid,
    /// Spicy), and the seed that shuffles equal fits for this visit.
    suggest: Vec<super::upnext::Pick>,
    suggest_seed: u64,
    /// The group they were picked from.
    suggest_group: usize,
    /// Visual scroll offset in rows, eases to 0.
    anim: f32,
    /// Its speed in rows per second (see [`WheelScreen::ease_anim`]).
    anim_v: f32,
    loader: ImageLoader<ImgKey>,
    textures: TextureCache<ImgKey>,
    backdrop: Backdrop,
    /// The highlighted logo's colours, on the visualizer.
    logo: LogoFade,
    /// The highlighted row they are from: the group list's, or the song's
    /// place in the wheel.
    logo_row: Option<(Option<Folder>, usize)>,
    /// Colours of every image loaded so far (`None`: it has none).
    logo_colors: HashMap<ImgKey, Option<LogoColors>>,
    now: f64,
    hits: RefCell<Hits>,
    /// Songs per group, keyed by the range and filter they were counted for.
    counts: RefCell<Option<GroupCounts>>,
    /// Pack banners and collage songs for the group list (found lazily).
    pack_art: HashMap<String, PackArt>,
    /// Songs per group with the filter off.
    totals: RefCell<Vec<Option<usize>>>,
    /// When Start was tapped once on a song; a second press within
    /// `double_tap` opens the Modifiers screen, else it plays.
    pending: Option<f64>,
    /// The double-tap window, seconds (0 = Start always plays at once).
    double_tap: f64,
    /// Traditional menu: a player's difficulty changed (copy the meters
    /// back to the session and the player options).
    nominal_changed: bool,
    /// [`Ctx::library_gen`] the wheel was built from.
    lib_gen: u64,
    /// The song whose simfile was last checked to still exist.
    checked: Option<usize>,
    /// A check running on a worker thread: the song's id and the answer
    /// (true: the simfile is still there).
    checking: Option<(String, std::sync::mpsc::Receiver<bool>)>,
    /// The group list is showing (instead of a group's songs), with this
    /// row selected.
    folders: Option<Folder>,
    /// The group list shows the inside of this folder group (its ALL row,
    /// Nonstop rows and subgroups) instead of the top level.
    folder_parent: Option<usize>,
    /// The Start menu is open, with this row selected.
    menu: Option<menu::Item>,
    /// The on-screen keyboard is up (searching from the Start menu).
    keys: Option<menu::KeyGrid>,
}

/// A row of the group list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Folder {
    /// A wheel group (index into [`Wheel::groups`]).
    Group(usize),
    /// A Nonstop mode (index into [`NONSTOP`]).
    Nonstop(usize),
    /// Training mode.
    Training,
}

/// The Nonstop modes, listed as groups under ALL: name and one line.
const NONSTOP: [(&str, &str); 3] = [
    ("CRUISE", "Nonstop \u{b7} steady songs near Solid"),
    ("REDLINE", "Nonstop \u{b7} every song near your best"),
    ("INTERVALS", "Nonstop \u{b7} Comfy, Solid, Comfy, Spicy"),
];

/// TRAINING's picture: a small neon city.
fn draw_training_card(frame: &mut Frame<'_>, b: Rect, al: f32) {
    let stops = ui::ring_hot();
    let tops: [f32; 9] = [0.3, 0.5, 0.42, 0.72, 0.95, 0.6, 0.8, 0.45, 0.34];
    let n = tops.len() as f32;
    let (left, span) = (b.x + b.w * 0.08, b.w * 0.84);
    let floor = b.y + b.h * 0.86;
    let w = span / n * 0.72;
    let line = (b.h * 0.02).max(1.0);
    for (i, t) in tops.iter().enumerate() {
        let c = ui::gradient_at(&stops, i as f32 / (n - 1.0)).with_alpha(al);
        let h = b.h * 0.72 * t;
        let r = Rect::new(
            left + span * (i as f32 + 0.5) / n - w * 0.5,
            floor - h,
            w,
            h,
        );
        frame.rect(r, c.with_alpha(0.22 * al));
        frame.rect(Rect::new(r.x, r.y, r.w, line), c);
        frame.rect(Rect::new(r.x, r.y, line, r.h), c);
        frame.rect(Rect::new(r.x + r.w - line, r.y, line, r.h), c);
    }
    let end = Color::WHITE.with_alpha(0.6 * al);
    frame.rect(Rect::new(left, floor, span, line), end);
}

impl WheelScreen {
    pub fn new(ctx: &mut Ctx) -> Self {
        let mut session = ctx.session.clone().unwrap_or_else(|| {
            Session::new(
                stepcraft_config::PlayMode::Solo,
                vec![stepcraft_config::Launchers::fallback_default()],
            )
        });
        // Opening the wheel ends any Nonstop run.
        ctx.nonstop = None;
        // Adaptive profiles: the range follows the skill learned so far
        // (from the saved profile, so it moves after every song).
        let mut adaptive = false;
        if !session.traditional {
            for p in session.presets.iter_mut() {
                if p.adaptive() {
                    let base = ctx.store.saved(p).unwrap_or_else(|| p.clone());
                    let eff = crate::skill::effective(ctx.store.profile(), &base);
                    p.min = eff.min;
                    p.nominal = eff.nominal;
                    p.max = eff.max;
                }
            }
            adaptive = session.presets[session.lowest()].adaptive();
            if let Some(s) = ctx.session.as_mut() {
                s.presets.clone_from(&session.presets);
            }
        }
        let skills: Vec<Option<(Skill, bool)>> = session
            .presets
            .iter()
            .map(|p| {
                if session.traditional || p.guest() {
                    return None;
                }
                let base = ctx.store.saved(p).unwrap_or_else(|| p.clone());
                let keyboard = crate::skill::on_keyboard(&base);
                Some((crate::skill::skill_of(ctx.store.profile(), &base), keyboard))
            })
            .collect();
        let skill_levels: Vec<f64> = session
            .presets
            .iter()
            .zip(&skills)
            .map(|(p, s)| s.map_or(f64::from(p.nominal), |(s, _)| s.overall))
            .collect();
        let style = ChartStyle::for_mode(session.mode);
        let badges = all_badges(ctx, &session, style);
        let range = ctx
            .wheel_memory
            .range
            .filter(|_| !adaptive)
            .unwrap_or_else(|| session.wheel_range());
        let g = &ctx.store.settings().gameplay;
        let cfg = WheelConfig {
            most_played: g.most_played_n as usize,
            recently_played: g.recent_n as usize,
            merge_volumes: ctx.store.machine().library.merge_pack_volumes,
        };
        let flow = FlowController::new(FlowConfig {
            hold_to_exit_seconds: f64::from(g.hold_start_exit_ms) / 1000.0,
            hold_menu_seconds: menu::HOLD,
            ..FlowConfig::default()
        });
        let lib = ctx
            .library
            .wheel_library(ctx.store.profile(), ctx.song_speed);
        let mut wheel = Wheel::new(lib, style, range, cfg);
        if session.all_guests() {
            // Nonstop picks songs by a level that isn't known.
            wheel = wheel.without_nonstop();
        }
        // Guest: charts without a sensible level too.
        wheel.set_show_all(ctx.wheel_memory.show_all || session.has_guest());
        let mut folders = Some(Folder::Group(0));
        if let Some(g) = &ctx.wheel_memory.group {
            if let Some(i) = wheel.groups().iter().position(|x| x == g) {
                wheel.set_group(i);
                folders = None;
            }
        }
        if let Some(id) = &ctx.wheel_memory.song_id {
            // Not in the remembered group (an Up Next pick from another
            // pack): show it in ALL.
            if !wheel.select_song(id) && wheel.group_index() != 0 {
                wheel.set_group(0);
                wheel.select_song(id);
            }
            folders = None;
        }
        if ctx.args.autoplay {
            folders = None;
        }
        let players = session.players();
        let double_tap = f64::from(g.double_tap_ms) / 1000.0;
        let mut w = WheelScreen {
            wheel,
            session,
            skill_levels,
            skills,
            badges,
            style,
            overrides: vec![None; players],
            overrides_song: None,
            flow,
            last_scroll: None,
            last_diff: None,
            held: [[false; 4]; 5],
            repeat: None,
            preview: Preview::default(),
            group_pick: None,
            entered: ctx.now,
            last_input: ctx.now,
            jukebox: false,
            kiosk: ctx.kiosk,
            search: None,
            typing: false,
            suggest: Vec::new(),
            suggest_seed: ctx.random(),
            suggest_group: 0,
            anim: 0.0,
            anim_v: 0.0,
            loader: ImageLoader::new(2),
            textures: TextureCache::new(BANNER_CACHE),
            backdrop: Backdrop::default(),
            logo: LogoFade::default(),
            logo_row: None,
            logo_colors: HashMap::new(),
            now: ctx.now,
            hits: RefCell::default(),
            counts: RefCell::default(),
            pack_art: HashMap::new(),
            totals: RefCell::default(),
            pending: None,
            double_tap,
            nominal_changed: false,
            lib_gen: ctx.library_gen,
            checked: None,
            checking: None,
            folders,
            folder_parent: None,
            menu: None,
            keys: None,
        };
        w.refresh_suggestions(ctx);
        w
    }

    /// Picks the songs listed above RANDOM like Results' Up Next: Comfy,
    /// Solid, Solid and Spicy for the most advanced player, never a song
    /// played this session (Lee, Dec 20), out of the open group's songs
    /// (Lee, Dec 26).
    fn refresh_suggestions(&mut self, ctx: &Ctx) {
        let n = self.session.players();
        let shift = self.range_shift();
        let aims: Vec<super::upnext::Aim> = (0..n)
            .map(|p| {
                let skill = self.skills.get(p).and_then(|s| s.as_ref()).map(|s| &s.0);
                super::upnext::Aim::of(&self.session.presets[p], skill, shift)
            })
            .collect();
        let skip: std::collections::HashSet<&str> = ctx.played.iter().map(String::as_str).collect();
        let lib = self.wheel.library();
        self.suggest_group = self.wheel.group_index();
        let from = self.wheel.group_songs(self.suggest_group);
        let picks = if self.session.traditional
            || lib.songs.len() < SUGGEST_LIBRARY
            || from.len() < SUGGEST_GROUP
        {
            Vec::new()
        } else {
            super::upnext::recommend_from(
                &lib.songs,
                &from,
                self.style,
                &aims,
                &skip,
                self.suggest_seed,
            )
        };
        let rows = picks
            .iter()
            .filter_map(|p| Some((p.song, *p.charts.first()?)))
            .collect();
        self.suggest = picks;
        self.wheel.set_suggestions(rows);
    }

    /// Picks again when another group has been opened.
    fn follow_group(&mut self, ctx: &Ctx) {
        if self.wheel.group_index() != self.suggest_group {
            self.refresh_suggestions(ctx);
        }
    }

    /// Traditional menu and Guest: player `p`'s chart for the selected song
    /// becomes their preferred meter, so later songs start near it.
    fn note_nominal(&mut self, p: usize) {
        let guest = self.session.presets.get(p).is_some_and(Launcher::guest);
        if !self.session.traditional && !guest {
            return;
        }
        let Some(song) = self.selected_song() else {
            return;
        };
        let Some(index) = self.player_chart(p, song) else {
            return;
        };
        let Some(meter) = self.wheel.library().songs[song]
            .charts
            .iter()
            .find(|c| c.index == index)
            .map(|c| c.pick_level())
        else {
            return;
        };
        let Some(preset) = self.session.presets.get_mut(p) else {
            return;
        };
        preset.nominal = meter.clamp(1, 99) as u8;
        let s = &self.session;
        self.wheel.set_range(s.wheel_range());
        self.nominal_changed = true;
    }

    /// Traditional menu and Guest: copy the players' meters to the session
    /// (traditional: and their options for this run).
    fn save_nominals(&mut self, ctx: &mut Ctx) {
        if !std::mem::take(&mut self.nominal_changed) {
            return;
        }
        let traditional = self.session.traditional;
        for (p, l) in self.session.presets.iter().enumerate().take(4) {
            if !traditional {
                break;
            }
            ctx.player_options[p].nominal = Some(l.nominal);
        }
        ctx.session = Some(self.session.clone());
        ctx.wheel_memory.range = Some(self.wheel.range());
    }

    /// The song and every player's chart, for gameplay (or the player
    /// options first). Picks a song on the Random entry.
    fn request(&mut self, ctx: &mut Ctx) -> Option<PlayRequest> {
        if self.wheel.selected() == WheelEntry::Random {
            self.select_random(ctx);
        }
        let song = self.selected_song()?;
        let charts: Option<Vec<usize>> = (0..self.session.players())
            .map(|p| self.player_chart(p, song))
            .collect();
        charts.map(|charts| PlayRequest { song, charts })
    }

    fn multi(&self) -> bool {
        self.session.players() > 1
    }

    /// Player `p`'s (0-based) range, moved by the range shift.
    fn player_range(&self, p: usize) -> DifficultyRange {
        preset_range(&self.session.presets[p]).shifted(self.range_shift())
    }

    /// How many levels the filter has been moved up.
    fn range_shift(&self) -> i32 {
        let lowest = preset_range(&self.session.presets[self.session.lowest()]);
        self.wheel.range().nominal() - lowest.nominal()
    }

    fn selected_song(&self) -> Option<usize> {
        match self.wheel.selected() {
            WheelEntry::Song { song, .. } | WheelEntry::Suggested { song, .. } => Some(song),
            WheelEntry::Random | WheelEntry::Nonstop(_) => None,
        }
    }

    /// The song to preview: the selected one, or on the group list the
    /// random one from the highlighted group.
    fn preview_song(&self) -> Option<usize> {
        if self.folders.is_some() {
            self.group_pick.and_then(|p| p.song)
        } else {
            self.selected_song()
        }
    }

    /// Keeps [`Self::group_pick`] on the highlighted group: a new random
    /// song each time the highlight moves to another row, or when a filter
    /// change hides the one playing.
    fn update_group_pick(&mut self, ctx: &mut Ctx) {
        let Some(row) = self.folders else {
            self.group_pick = None;
            return;
        };
        let group = match row {
            Folder::Group(g) => g,
            Folder::Nonstop(_) | Folder::Training => self.folder_parent.unwrap_or(0),
        };
        let filter = (self.wheel.range(), self.wheel.show_all());
        if let Some(p) = self.group_pick.as_mut() {
            if p.row == row && p.group == group {
                let shown = |s| filter.1 || self.wheel.in_range(s);
                if p.filter == filter || p.song.is_some_and(shown) {
                    p.filter = filter;
                    return;
                }
            }
        }
        self.roll_group_pick(ctx, row, group);
    }

    /// Picks another random song of `group` that has music.
    fn roll_group_pick(&mut self, ctx: &mut Ctx, row: Folder, group: usize) {
        let roll = ctx.random();
        let last = self.group_pick.and_then(|p| p.song);
        // The game picks this one, so no song with lyrics.
        let playable = |s: usize| {
            let m = &ctx.library.songs[s];
            m.music.is_some() && !ctx.broken_audio.contains(&m.summary.id)
        };
        let lyrics = |s: usize| ctx.library.songs[s].lyrics;
        let shown = self.wheel.shown_songs(group);
        let pick = MenuPick::among(shown.into_iter().filter(|&s| playable(s)).map(lyrics));
        let song = self
            .wheel
            .random_in_group(group, roll, last, |s| playable(s) && pick.allows(lyrics(s)));
        self.group_pick = Some(GroupPick {
            row,
            group,
            filter: (self.wheel.range(), self.wheel.show_all()),
            song,
        });
        if let Some(s) = song {
            log::debug!("group preview: {}", ctx.library.songs[s].summary.id);
        }
    }

    /// How chart `c` fits player `p` (from StepStream's rating, else the
    /// pack meter, against their learned Overall). Nobody knows for Guest.
    fn fit(&self, p: usize, c: &stepcraft_gameplay::ChartSummary) -> Option<Fit> {
        if self.is_guest(p) {
            return None;
        }
        let skill = self
            .skill_levels
            .get(p)
            .copied()
            .unwrap_or_else(|| f64::from(c.meter));
        Some(Fit::of(c.level() - skill))
    }

    /// Whether player `p` (0-based) plays as Guest.
    fn is_guest(&self, p: usize) -> bool {
        self.session.presets.get(p).is_some_and(Launcher::guest)
    }

    /// The Nonstop modes to list: none when everyone is a Guest.
    fn nonstop_rows(&self) -> std::ops::Range<usize> {
        0..if self.session.all_guests() {
            0
        } else {
            NONSTOP.len()
        }
    }

    /// Player `p`'s chart for library song `song`: their Up/Down choice,
    /// else (SOLO) the wheel's pick, else the chart in their own range
    /// closest to their nominal, else the closest overall.
    fn player_chart(&self, p: usize, song: usize) -> Option<usize> {
        if self.overrides_song == Some(song) {
            if let Some(c) = self.overrides.get(p).copied().flatten() {
                return Some(c);
            }
        }
        let charts = &self.wheel.library().songs[song].charts;
        match self.wheel.selected() {
            // A suggestion plays each player's picked chart.
            WheelEntry::Suggested { song: s, slot, .. } if s == song => {
                if let Some(&c) = self.suggest.get(slot).and_then(|k| k.charts.get(p)) {
                    return Some(c);
                }
            }
            WheelEntry::Song { song: s, chart } if s == song && !self.multi() => {
                return Some(chart);
            }
            _ => {}
        }
        let r = self.player_range(p);
        pick_chart(charts, self.style, r)
            .or_else(|| nearest_chart(charts, self.style, r.nominal()))
            .map(|c| c.index)
    }

    /// Up/Down: step player `p` through the song's charts. Returns whether
    /// the chart changed.
    fn change_difficulty(&mut self, p: usize, dir: isize) -> bool {
        let Some(song) = self.selected_song() else {
            return false;
        };
        if self.overrides_song != Some(song) {
            self.overrides = vec![None; self.session.players()];
            self.overrides_song = Some(song);
        }
        let cur = self.player_chart(p, song);
        let charts = charts_by_meter(&self.wheel.library().songs[song].charts, self.style);
        let Some(i) = charts.iter().position(|c| Some(c.index) == cur) else {
            return false;
        };
        let j = (i as isize + dir).clamp(0, charts.len() as isize - 1) as usize;
        let pick = charts[j].index;
        let moved = match self.overrides.get_mut(p) {
            Some(o) if j != i => {
                *o = Some(pick);
                true
            }
            _ => false,
        };
        if moved {
            self.note_nominal(p);
        }
        moved
    }

    /// Settles the scroll offset with a critically damped spring (exact
    /// step): a move starts and ends gently, never with a jump in speed,
    /// and fast repeats keep gliding.
    fn ease_anim(&mut self, dt: f32) {
        const W: f32 = 26.0;
        if self.anim == 0.0 {
            self.anim_v = 0.0;
            return;
        }
        let (x, v) = (self.anim, self.anim_v);
        let e = (-W * dt).exp();
        let c = v + W * x;
        self.anim = (x + c * dt) * e;
        self.anim_v = (v - W * c * dt) * e;
        if self.anim.abs() < 0.0005 && self.anim_v.abs() < 0.01 {
            self.anim = 0.0;
            self.anim_v = 0.0;
        }
    }

    /// Which visible row (offset from the selection) is under `c`.
    fn row_under(&self, c: [f32; 2], rows: impl Iterator<Item = i32>) -> Option<i32> {
        rows.into_iter().find(|&k| {
            let (r, _, al) = Self::row_rect(k as f32 + self.anim);
            al > 0.5 && r.contains(c)
        })
    }

    fn scroll(&mut self, delta: isize) {
        if self.wheel.entries().len() > 1 {
            self.wheel.scroll(delta);
            self.anim = (self.anim + delta as f32).clamp(-3.0, 3.0);
        }
    }

    fn remember(&self, ctx: &mut Ctx) {
        ctx.wheel_memory.range = Some(self.wheel.range());
        ctx.wheel_memory.show_all = self.wheel.show_all();
        if self.folders.is_some() {
            // Left from the group list: the next session starts there too.
            ctx.wheel_memory.song_id = None;
            ctx.wheel_memory.group = None;
        } else {
            ctx.wheel_memory.song_id = self.wheel.selected_song().map(|(s, _)| s.id.clone());
            ctx.wheel_memory.group = Some(self.wheel.group().clone());
        }
    }

    /// Group list rows: ALL, TRAINING, the Nonstop modes, then every other group
    /// with songs in range (in [`Wheel::groups`] order: Favorites, Most
    /// and Recently Played, collections, packs A-Z).
    /// Inside a folder group: its ALL row, the Nonstop modes (in that
    /// folder) and its subgroups.
    fn folder_rows(&self) -> Vec<Folder> {
        let counts = self.group_counts();
        let has = |g: usize| counts.get(g).copied().unwrap_or(0) > 0;
        if let Some(p) = self.folder_parent {
            let mut v = vec![Folder::Group(p)];
            v.extend(self.nonstop_rows().map(Folder::Nonstop));
            v.extend(
                self.wheel
                    .subgroups(p)
                    .into_iter()
                    .filter(|&g| has(g))
                    .map(Folder::Group),
            );
            return v;
        }
        let mut v = vec![Folder::Group(0), Folder::Training];
        v.extend(self.nonstop_rows().map(Folder::Nonstop));
        v.extend(
            (1..self.wheel.groups().len())
                .filter(|&g| has(g) && self.wheel.parent_of(g).is_none())
                .map(Folder::Group),
        );
        v
    }

    fn is_folder_group(&self, g: usize) -> bool {
        matches!(self.wheel.groups().get(g), Some(GroupKind::Parent(_)))
    }

    /// Shows the group list with the current group selected (inside its
    /// folder when it is a subgroup or a folder's ALL).
    fn open_folders(&mut self) {
        let g = self.wheel.group_index();
        self.folder_parent = if self.is_folder_group(g) {
            Some(g)
        } else {
            self.wheel.parent_of(g)
        };
        self.folders = Some(Folder::Group(g));
        self.pending = None;
        self.repeat = None;
        self.anim = 0.0;
    }

    /// Moves the group list cursor by `delta` rows, wrapping.
    fn scroll_folders(&mut self, delta: isize) {
        let Some(cur) = self.folders else {
            return;
        };
        let rows = self.folder_rows();
        let i = rows.iter().position(|f| *f == cur).unwrap_or(0) as isize;
        let n = rows.len() as isize;
        self.folders = Some(rows[(i + delta).rem_euclid(n) as usize]);
        self.anim = (self.anim + delta as f32).clamp(-3.0, 3.0);
    }

    /// Opens the selected group; a Nonstop mode starts its run.
    fn open_folder(&mut self, ctx: &mut Ctx) -> Next {
        match self.folders {
            // A folder of packs opens to its own list.
            Some(Folder::Group(g)) if self.folder_parent.is_none() && self.is_folder_group(g) => {
                self.folder_parent = Some(g);
                self.folders = Some(Folder::Group(g));
                self.anim = 0.0;
                Next::Stay
            }
            Some(Folder::Group(g)) => {
                if g != self.wheel.group_index() && !self.wheel.set_group(g) {
                    return Next::Stay;
                }
                self.folders = None;
                self.anim = 0.0;
                Next::Stay
            }
            Some(Folder::Training) => Next::Training,
            Some(Folder::Nonstop(i)) => self.start_nonstop(ctx, i, self.folder_parent),
            None => Next::Stay,
        }
    }

    /// Back on the group list: out of a folder to the top level (on the
    /// folder's row). False at the top level.
    fn folder_back(&mut self) -> bool {
        match self.folder_parent.take() {
            Some(p) => {
                self.folders = Some(Folder::Group(p));
                self.anim = 0.0;
                true
            }
            None => false,
        }
    }

    /// Starts a Nonstop run (see [`crate::nonstop`]) with its first song,
    /// playing only group `scope`'s songs when given (not ALL).
    fn start_nonstop(&mut self, ctx: &mut Ctx, i: usize, scope: Option<usize>) -> Next {
        let mode = crate::nonstop::Mode::ALL[i.min(2)];
        let now = stepcraft_config::now_unix() as f64;
        let mut run =
            crate::nonstop::Run::new(mode, ctx.store.profile(), &self.session.presets, now);
        run.scope = scope.filter(|&g| g != 0).map(|g| crate::nonstop::Scope {
            name: self.wheel.group_name(&self.wheel.groups()[g]),
            songs: self
                .wheel
                .group_songs(g)
                .into_iter()
                .map(|s| self.wheel.library().songs[s].id.clone())
                .collect(),
        });
        let seed = ctx.random();
        let planned = {
            let rated = ctx.library.summaries_at(ctx.song_speed);
            let songs = || {
                let all = ctx.library.songs.iter().zip(&rated).enumerate();
                all.filter(|(_, (m, _))| m.music.is_some())
                    .map(|(i, (_, s))| (i, s))
            };
            let skip: std::collections::HashSet<&str> =
                ctx.played.iter().map(String::as_str).collect();
            run.plan(songs(), self.style, &skip, seed, now)
                .or_else(|| run.plan(songs(), self.style, &Default::default(), seed, now))
        };
        let Some(p) = planned else {
            ctx.notice = Some(crate::app::Notice {
                title: format!("No songs for {}", run.title()),
                detail: "Nonstop needs songs with charts for this play mode.".into(),
                until: ctx.now + 3.0,
            });
            return Next::Stay;
        };
        let id = ctx.library.songs[p.song].summary.id.clone();
        run.start(&id);
        log::info!("nonstop {}: first song {id}", run.title());
        ctx.nonstop = Some(run);
        self.remember(ctx);
        Next::Play(PlayRequest {
            song: p.song,
            charts: p.charts,
        })
    }

    /// Input on the group list. Returns where to go.
    fn folder_input(&mut self, ctx: &mut Ctx, i: &Input) -> Next {
        if i.player == 1 || !self.multi() {
            if let Some(cmd) =
                self.flow
                    .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
            {
                match cmd {
                    FlowCommand::Back if self.folder_back() => {}
                    FlowCommand::Back if ctx.has_launcher => {
                        self.remember(ctx);
                        return Next::Menu;
                    }
                    FlowCommand::QuitGame => return Next::Quit,
                    FlowCommand::PlaySong => return self.open_folder(ctx),
                    _ => {}
                }
            }
        }
        if !i.pressed || (self.multi() && i.player != 1) {
            return Next::Stay;
        }
        match i.action {
            Action::Left | Action::Up | Action::PrevGroup => self.scroll_folders(-1),
            Action::Right | Action::Down | Action::NextGroup => self.scroll_folders(1),
            Action::Search => self.open_search(ctx),
            Action::ToggleFilter => self.toggle_show_all(),
            Action::RangeDown | Action::RangeUp => {
                self.shift_range(ctx, i.action == Action::RangeUp);
            }
            _ => {}
        }
        Next::Stay
    }

    /// Opens the search box (or goes back to typing in it). From the group
    /// list it searches every song.
    fn open_search(&mut self, ctx: &mut Ctx) {
        self.folders = None;
        if self.search.is_none() {
            self.search = Some(String::new());
            self.apply_search();
        }
        self.typing = true;
        self.pending = None;
        ctx.set_text_input(true);
    }

    /// Ends the search: the wheel goes back to its group and filter.
    fn end_search(&mut self, ctx: &mut Ctx) {
        self.search = None;
        self.typing = false;
        self.keys = None;
        ctx.set_text_input(false);
        self.apply_search();
    }

    /// Stops typing but keeps the results (an empty query ends the search).
    fn stop_typing(&mut self, ctx: &mut Ctx) {
        if self.search.as_deref().is_some_and(str::is_empty) {
            self.end_search(ctx);
        } else {
            self.typing = false;
            self.keys = None;
            ctx.set_text_input(false);
        }
    }

    fn apply_search(&mut self) {
        self.wheel.set_search(self.search.as_deref());
        self.totals.borrow_mut().clear();
        self.anim = 0.0;
        self.last_scroll = None;
    }

    /// Keys typed into the search box: letters edit the query, Left/Right
    /// change song, Up/Down the difficulty, Enter keeps the results, Esc
    /// ends the search.
    fn update_search_text(&mut self, ctx: &mut Ctx) {
        if !self.typing {
            return;
        }
        let mut changed = false;
        for k in std::mem::take(&mut ctx.text) {
            let Some(q) = self.search.as_mut() else { break };
            match k {
                TextKey::Char(t) => {
                    // Someone is at a keyboard: no need for the letter grid.
                    self.keys = None;
                    for c in t.chars().filter(|c| !c.is_control()) {
                        if q.chars().count() < SEARCH_MAX {
                            q.push(c);
                            changed = true;
                        }
                    }
                }
                TextKey::Backspace => changed |= q.pop().is_some(),
                TextKey::Left => self.scroll(-1),
                TextKey::Right => self.scroll(1),
                TextKey::Up | TextKey::Down => {
                    let d = if matches!(k, TextKey::Up) { -1 } else { 1 };
                    if self.change_difficulty(0, d) {
                        self.anim = 0.0;
                    }
                }
                // The Enter that opened the letter grid may still repeat.
                TextKey::Enter if self.keys.is_some() && q.is_empty() => {}
                TextKey::Enter | TextKey::Tab => {
                    self.stop_typing(ctx);
                    break;
                }
                TextKey::Escape => {
                    self.end_search(ctx);
                    break;
                }
                _ => {}
            }
        }
        if changed {
            self.apply_search();
        }
    }

    fn select_random(&mut self, ctx: &mut Ctx) {
        let roll = ctx.random();
        self.select_rolled(roll, |_| true);
    }

    /// The jukebox's next song: a random one without lyrics. False: none.
    fn select_jukebox(&mut self, ctx: &mut Ctx) -> bool {
        let roll = ctx.random();
        let playable = |s: usize| {
            let m = &ctx.library.songs[s];
            m.music.is_some() && !ctx.broken_audio.contains(&m.summary.id)
        };
        let lyrics = |s: usize| ctx.library.songs[s].lyrics;
        let listed = self.wheel.entries().iter().filter_map(|e| match e {
            WheelEntry::Song { song, .. } if playable(*song) => Some(lyrics(*song)),
            _ => None,
        });
        let pick = MenuPick::among(listed);
        self.select_rolled(roll, |s| playable(s) && pick.allows(lyrics(s)))
    }

    /// Goes to a random listed song that `allowed` lets through, if any.
    fn select_rolled(&mut self, roll: u64, allowed: impl Fn(usize) -> bool) -> bool {
        let Some(WheelEntry::Song { song, .. }) = self.wheel.random_pick(roll, allowed) else {
            return false;
        };
        let id = self.wheel.library().songs[song].id.clone();
        self.wheel.select_song(&id)
    }

    /// Songs found by the background scan (or one removed): rebuild the
    /// wheel from the new list, keeping the selection, preview and chart
    /// choices where the songs are still there.
    fn reload_library(&mut self, ctx: &Ctx) {
        let id_of = |w: &Wheel, i: Option<usize>| -> Option<String> {
            Some(w.library().songs.get(i?)?.id.clone())
        };
        let preview = id_of(&self.wheel, self.preview.song);
        let group_song = id_of(&self.wheel, self.group_pick.and_then(|p| p.song));
        let overrides = id_of(&self.wheel, self.overrides_song);
        self.wheel.set_library(
            ctx.library
                .wheel_library(ctx.store.profile(), ctx.song_speed),
        );
        self.badges = all_badges(ctx, &self.session, self.style);
        let index_of = |w: &Wheel, id: Option<String>| -> Option<usize> {
            let id = id?;
            w.library().songs.iter().position(|s| s.id == id)
        };
        self.preview.song = index_of(&self.wheel, preview);
        // A group song that is gone (or never was) gets picked again.
        let group_song = index_of(&self.wheel, group_song);
        self.group_pick = self.group_pick.filter(|_| group_song.is_some());
        if let Some(p) = self.group_pick.as_mut() {
            p.song = group_song;
        }
        self.overrides_song = index_of(&self.wheel, overrides);
        *self.counts.borrow_mut() = None;
        self.totals.borrow_mut().clear();
        self.pack_art.clear();
        self.checked = None;
        self.lib_gen = ctx.library_gen;
        self.refresh_suggestions(ctx);
    }

    /// Checks that the selected song's simfile is still on disk (the list
    /// may come from the cache while the background scan runs). While
    /// browsing the check runs on a worker thread once the wheel has
    /// settled on a song, so scrolling never waits for the disk; at launch
    /// (`now`) it runs right away. A deleted song drops off the wheel with
    /// a "Song removed" note and the cursor moves on to the next song.
    /// Returns false if it was removed.
    fn check_selected(&mut self, ctx: &mut Ctx, settled: bool, now: bool) -> bool {
        // An answer from the worker.
        if let Some((id, rx)) = &self.checking {
            match rx.try_recv() {
                Ok(exists) => {
                    let id = id.clone();
                    self.checking = None;
                    if !exists {
                        let gone = ctx.library.songs.iter().position(|m| m.summary.id == id);
                        if let Some(i) = gone {
                            ctx.remove_missing_song(i);
                            self.reload_library(ctx);
                            return false;
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.checking = None,
            }
        }
        let cur = self.selected_song();
        if now {
            self.checked = cur;
            if let Some(song) = cur {
                if !ctx.library.songs[song].file.is_file() {
                    ctx.remove_missing_song(song);
                    self.reload_library(ctx);
                    return false;
                }
            }
            return true;
        }
        if cur == self.checked || !settled || self.checking.is_some() {
            return true;
        }
        self.checked = cur;
        if let Some(song) = cur {
            let m = &ctx.library.songs[song];
            let (file, id) = (m.file.clone(), m.summary.id.clone());
            let (tx, rx) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new()
                .name("song-check".into())
                .spawn(move || {
                    let _ = tx.send(file.is_file());
                });
            if spawned.is_ok() {
                self.checking = Some((id, rx));
            }
        }
        true
    }

    fn play(&mut self, ctx: &mut Ctx) -> Next {
        self.pending = None;
        if self.typing {
            self.typing = false;
            ctx.set_text_input(false);
        }
        if let WheelEntry::Nonstop(m) = self.wheel.selected() {
            // Nonstop in this group.
            self.save_nominals(ctx);
            return self.start_nonstop(ctx, usize::from(m), Some(self.wheel.group_index()));
        }
        if !self.check_selected(ctx, true, true) {
            return Next::Stay;
        }
        self.save_nominals(ctx);
        match self.request(ctx) {
            Some(req) => {
                self.remember(ctx);
                Next::Play(req)
            }
            None => Next::Stay, // nothing to play
        }
    }

    /// The selected song, a section of it on a loop.
    fn practice(&mut self, ctx: &mut Ctx) -> Next {
        match self.play(ctx) {
            Next::Play(play) => Next::Practice(PracticeRequest {
                play,
                upto: None,
                speed: ctx.song_speed,
            }),
            other => other,
        }
    }

    /// The second Start press of a double tap: Modifiers.
    fn options(&mut self, ctx: &mut Ctx) -> Next {
        self.pending = None;
        if !self.check_selected(ctx, true, true) {
            return Next::Stay;
        }
        self.save_nominals(ctx);
        match self.request(ctx) {
            Some(req) => {
                self.remember(ctx);
                Next::PlayerOptions(req)
            }
            None => Next::Stay,
        }
    }

    /// Arrow presses: Left/Right scroll the wheel (player 1 only in
    /// multiplayer), Up/Down change the pressing player's difficulty, and
    /// the two chords (Up+Down: next group, Left+Right: show all) undo the
    /// first press of the pair.
    fn arrow(&mut self, i: &Input) {
        let k = match i.action {
            Action::Up => 0,
            Action::Down => 1,
            Action::Left => 2,
            Action::Right => 3,
            _ => return,
        };
        let p = usize::from(i.player.min(4));
        self.held[p][k] = i.pressed;
        if !i.pressed {
            if self
                .repeat
                .is_some_and(|r| r.player == i.player && r.action == i.action)
            {
                self.repeat = None;
            }
            return;
        }
        let drives_wheel = !self.multi() || i.player == 1;
        let other = k ^ 1; // Up<->Down, Left<->Right
        let dir: isize = if k.is_multiple_of(2) { -1 } else { 1 };
        if k < 2 {
            if self.held[p][other] && drives_wheel {
                // Up + Down together: next group (undo the first press's
                // difficulty step).
                if let Some(l) = self.last_diff.take() {
                    if l.player == i.player && i.time - l.time <= CHORD_UNDO && l.delta != 0 {
                        self.change_difficulty(p.saturating_sub(1), -l.delta);
                    }
                }
                self.repeat = None;
                self.wheel.next_group();
                self.anim = 0.0;
                return;
            }
            let moved = self.change_difficulty(p.saturating_sub(1), dir);
            self.last_diff = Some(LastStep {
                player: i.player,
                delta: if moved { dir } else { 0 },
                time: i.time,
            });
            return;
        }
        if !drives_wheel {
            return;
        }
        if self.held[p][other] {
            // Left + Right together: toggle "show all" (undo the first
            // press's scroll).
            if let Some(l) = self.last_scroll.take() {
                if l.player == i.player && i.time - l.time <= CHORD_UNDO {
                    self.scroll(-l.delta);
                }
            }
            self.repeat = None;
            self.toggle_show_all();
            return;
        }
        self.scroll(dir);
        self.last_scroll = Some(LastStep {
            player: i.player,
            delta: dir,
            time: i.time,
        });
        self.repeat = Some(Repeat {
            player: i.player,
            action: i.action,
            next: i.time + REPEAT_DELAY,
        });
    }

    pub fn update(&mut self, ctx: &mut Ctx, inputs: &[Input], renderer: &mut Renderer) -> Next {
        self.now = ctx.now;
        if self.lib_gen != ctx.library_gen {
            self.reload_library(ctx);
        }
        if ctx.launchers_changed {
            if let Some(s) = &ctx.session {
                if *s != self.session {
                    self.session = s.clone();
                    self.wheel.set_range(s.wheel_range());
                    self.refresh_suggestions(ctx);
                }
            }
        }
        // Any input ends the jukebox and restarts the idle clock.
        let p = &ctx.pointer;
        let touched = inputs.iter().any(|i| i.pressed)
            || p.moved
            || p.down
            || p.click.is_some()
            || p.right_click
            || p.wheel_rows != 0
            || p.wheel_x != 0
            || p.spin_rows != 0;
        if touched {
            self.last_input = ctx.now;
            if self.jukebox {
                self.jukebox = false;
                if self.preview.since > ctx.now {
                    // It had found nothing to play: back to the song here.
                    self.preview.song = None;
                }
                log::info!("wheel: jukebox off");
            }
        }
        self.update_search_text(ctx);
        let multi = self.multi();
        for i in inputs {
            self.follow_group(ctx);
            if self.menu.is_some() || self.keys.is_some() {
                let n = if self.menu.is_some() {
                    self.menu_input(ctx, i)
                } else {
                    self.grid_input(ctx, i)
                };
                if !matches!(n, Next::Stay) {
                    return n;
                }
                continue;
            }
            if self.folders.is_some() {
                let n = self.folder_input(ctx, i);
                if !matches!(n, Next::Stay) {
                    return n;
                }
                continue;
            }
            if let Some(t) = self.pending {
                // Between the two taps of a double tap: a second Start opens
                // the Modifiers screen, Back cancels, the rest waits.
                if i.player == 1 && i.pressed {
                    match i.action {
                        Action::Start if i.time - t <= self.double_tap => {
                            return self.options(ctx);
                        }
                        Action::Back => {
                            self.pending = None;
                            continue;
                        }
                        _ => {}
                    }
                }
                if i.pressed {
                    continue;
                }
            }
            // Player 1 starts the song and quits; in SOLO any device is P1.
            if i.player == 1 {
                if let Some(cmd) =
                    self.flow
                        .input(FlowScreen::Wheel, i.player, i.action, i.pressed, i.time)
                {
                    match cmd {
                        // Back alone goes back to the group list; holding
                        // it (or Back + Start) quits.
                        FlowCommand::Back => {
                            if self.search.is_some() {
                                self.end_search(ctx);
                            } else {
                                self.open_folders();
                            }
                            continue;
                        }
                        FlowCommand::QuitGame => return Next::Quit,
                        FlowCommand::PlaySong if self.double_tap > 0.0 => {
                            // A Nonstop row starts at once.
                            if matches!(self.wheel.selected(), WheelEntry::Nonstop(_)) {
                                return self.play(ctx);
                            }
                            // Wait for a possible second tap (modifiers).
                            if self.wheel.selected() == WheelEntry::Random {
                                self.select_random(ctx);
                            }
                            if self.selected_song().is_some() {
                                self.pending = Some(i.time);
                            }
                        }
                        FlowCommand::PlaySong => {
                            let n = self.play(ctx);
                            if !matches!(n, Next::Stay) {
                                return n;
                            }
                        }
                        _ => {}
                    }
                }
            }
            match i.action {
                Action::Up | Action::Down | Action::Left | Action::Right => self.arrow(i),
                Action::RangeDown | Action::RangeUp if i.pressed && (!multi || i.player == 1) => {
                    self.shift_range(ctx, i.action == Action::RangeUp);
                }
                Action::PrevGroup if i.pressed => {
                    self.wheel.prev_group();
                    self.anim = 0.0;
                }
                Action::NextGroup if i.pressed => {
                    self.wheel.next_group();
                    self.anim = 0.0;
                }
                Action::Random if i.pressed => self.select_random(ctx),
                Action::Search if i.pressed && !self.typing => self.open_search(ctx),
                Action::ToggleFilter if i.pressed => self.toggle_show_all(),
                Action::Favorite if i.pressed => self.toggle_favorite(ctx),
                _ => {}
            }
        }
        match self.flow.update(FlowScreen::Wheel, ctx.now) {
            Some(FlowCommand::QuitGame) => return Next::Quit,
            Some(FlowCommand::OpenMenu) => self.open_menu(ctx),
            _ => {}
        }
        if self.pending.is_some_and(|t| ctx.now - t > self.double_tap) {
            let n = self.play(ctx);
            if !matches!(n, Next::Stay) {
                return n;
            }
        }
        self.save_nominals(ctx);
        let n = self.update_mouse(ctx);
        if !matches!(n, Next::Stay) {
            return n;
        }
        self.follow_group(ctx);
        if let Some(r) = self.repeat {
            if ctx.now >= r.next {
                let d = if matches!(r.action, Action::Up | Action::Left) {
                    -1
                } else {
                    1
                };
                self.scroll(d);
                self.repeat = Some(Repeat {
                    next: r.next + REPEAT_EVERY,
                    ..r
                });
                self.last_scroll = None;
            }
        }
        self.ease_anim(ctx.dt as f32);
        self.update_jukebox(ctx);
        // Settled: the same song for 150 ms (fast scrolling never checks).
        let settled =
            self.selected_song() == self.preview.song && ctx.now - self.preview.since > 0.15;
        self.check_selected(ctx, settled, false);
        self.update_preview(ctx);
        self.update_images(ctx, renderer);
        self.update_logo(ctx);
        ctx.update_visualizer(renderer);
        if ctx.args.autoplay && self.folders.is_some() {
            self.folders = None;
        }
        if let Some(mode) = ctx.args.nonstop.take() {
            let i = crate::nonstop::Mode::ALL
                .iter()
                .position(|m| m.name().eq_ignore_ascii_case(&mode))
                .unwrap_or(0);
            self.folders = None;
            return self.start_nonstop(ctx, i, None);
        }
        if ctx.args.autoplay && ctx.now - self.entered.max(self.last_input) >= AUTOPLAY_START {
            // Don't keep retrying a song whose audio failed.
            let broken = |w: &Self| {
                w.selected_song()
                    .is_some_and(|s| ctx.broken_audio.contains(&w.wheel.library().songs[s].id))
            };
            let mut tries = self.wheel.entries().len();
            while broken(self) && tries > 0 {
                self.wheel.scroll(1);
                tries -= 1;
            }
            if !broken(self) {
                let n = self.play(ctx);
                if !matches!(n, Next::Stay) {
                    return n;
                }
            }
        }
        Next::Stay
    }

    /// Rows on screen now (with a little margin), as (offset from the
    /// selection, entry index).
    fn visible_rows(&self) -> Vec<(i32, usize)> {
        let entries = self.wheel.entries();
        let n = entries.len() as i32;
        let sel = self.wheel.selected_index() as i32;
        let wrap = n > 2 * HALF_ROWS + 3;
        let mut out = Vec::new();
        for k in -HALF_ROWS - 1..=HALF_ROWS + 1 {
            let idx = sel + k;
            let idx = if wrap {
                idx.rem_euclid(n)
            } else if (0..n).contains(&idx) {
                idx
            } else {
                continue;
            };
            out.push((k, idx as usize));
        }
        out
    }

    /// Queues banners for visible rows (selection last = first decoded) and
    /// the selected song's background; uploads finished images.
    fn update_images(&mut self, ctx: &Ctx, renderer: &mut Renderer) {
        self.textures.next_frame();
        let mut jobs = Vec::new();
        let mut want = Vec::new();
        let mut rows = self.visible_rows();
        // Farther rows first so the nearest end up on top of the stack.
        rows.sort_by_key(|(k, _)| std::cmp::Reverse(k.abs()));
        let mut row_keys = Vec::new();
        if self.folders.is_some() {
            let mut folders = self.folder_visible();
            folders.sort_by_key(|(k, _)| std::cmp::Reverse(k.abs()));
            for (_, row) in folders {
                if let Folder::Group(g) = row {
                    match &self.wheel.groups()[g] {
                        GroupKind::Pack(name) if !self.pack_art.contains_key(name) => {
                            let art = PackArt::find(ctx, &self.wheel, name);
                            self.pack_art.insert(name.clone(), art);
                        }
                        GroupKind::Parent(name) => {
                            self.pack_art
                                .entry(parent_art_key(name))
                                .or_insert_with(|| PackArt::find_parent(ctx, name));
                        }
                        _ => {}
                    }
                }
                match self.folder_art(ctx, row) {
                    FolderArt::Banner(k) => row_keys.push(k),
                    FolderArt::Collage(ks) => row_keys.extend(ks),
                    FolderArt::Card => {}
                }
            }
        } else {
            for (_, idx) in rows {
                if let WheelEntry::Song { song, .. } | WheelEntry::Suggested { song, .. } =
                    self.wheel.entries()[idx]
                {
                    row_keys.extend(ImgKey::row_art(ctx, song));
                }
            }
        }
        for key in row_keys {
            want.push(key.clone());
            if !self.textures.settled(&key) {
                let max_h = if matches!(key, ImgKey::Art(_)) {
                    576
                } else {
                    300
                };
                jobs.push(Job {
                    path: key.path().clone(),
                    key,
                    decode: Decode::Fit { max_w: 1024, max_h },
                });
            }
        }
        // Background of the song previewed, once the selection settles a bit.
        if let Some(song) = self.preview_song() {
            let key = ImgKey::background(ctx, song);
            if self.backdrop.shown.as_ref().map(|s| &s.0) != Some(&key) {
                if let Some((old, _)) = self.backdrop.shown.take() {
                    self.backdrop.prev = old;
                }
                self.backdrop.shown = Some((key.clone(), f64::INFINITY));
            }
            if let Some(key) = key {
                want.push(key.clone());
                if !self.textures.settled(&key) && self.preview.since + 0.15 < ctx.now {
                    let b = self.session.p1().background_brightness;
                    jobs.push(Job {
                        path: key.path().clone(),
                        key,
                        decode: Decode::Background {
                            max_side: 960,
                            brightness: (BG_BRIGHTNESS * b.max(0.15)).min(1.0),
                        },
                    });
                }
            }
        }
        if let Some(prev) = &self.backdrop.prev {
            want.push(prev.clone());
        }
        for k in &want {
            self.textures.get(k);
        }
        self.loader.set_jobs(jobs);
        for (key, res) in self.loader.finished().into_iter().take(UPLOADS_PER_FRAME) {
            match res {
                Ok(img) => {
                    if !matches!(key, ImgKey::Background(_)) {
                        self.logo_colors
                            .entry(key.clone())
                            .or_insert_with(|| LogoColors::of(&img));
                    }
                    self.textures.insert(renderer, key, &img);
                }
                Err(e) => {
                    log::debug!("image {key:?}: {e:#}");
                    self.textures.mark_failed(key);
                }
            }
        }
        // Start the fade once the wanted background is there (or missing).
        if let Some((key, since)) = &mut self.backdrop.shown {
            let ready = key.as_ref().is_none_or(|k| self.textures.settled(k));
            if since.is_infinite() && ready {
                *since = ctx.now;
            }
        }
    }

    /// Turns the visualizer to the highlighted row's logo as soon as its
    /// colours are known (the last logo's stay until then).
    fn update_logo(&mut self, ctx: &Ctx) {
        let row = (self.folders, self.wheel.selected_index());
        if self.logo_row == Some(row) {
            return;
        }
        let keys = match self.folders {
            Some(f) => match self.folder_art(ctx, f) {
                FolderArt::Banner(k) => vec![k],
                FolderArt::Collage(ks) => ks,
                FolderArt::Card => Vec::new(),
            },
            None => self
                .selected_song()
                .and_then(|s| ImgKey::row_art(ctx, s))
                .into_iter()
                .collect(),
        };
        if !keys.iter().all(|k| self.textures.settled(k)) {
            return;
        }
        self.logo_row = Some(row);
        let known: Vec<&LogoColors> = keys
            .iter()
            .filter_map(|k| self.logo_colors.get(k)?.as_ref())
            .collect();
        let logo = match (keys.len(), known.as_slice()) {
            // A drawn StepStream card, or a song without art: our own colours.
            (0, _) => Some(LogoColors::plain(
                &ui::hot_colors().map(|c| [c.r, c.g, c.b].map(srgb_to_linear)),
            )),
            (_, []) => None,
            (_, [one]) => Some((*one).clone()),
            (_, many) => Some(LogoColors::main_of(many.iter().copied())),
        };
        self.logo.show(logo.as_ref(), ctx.now);
    }

    /// Jukebox (docs/SPEC.md "Song wheel"): after [`JUKEBOX_IDLE`] with no
    /// input, jump to a random song and play it whole (at most
    /// [`PREVIEW_MAX`]), then the next, until any input.
    fn update_jukebox(&mut self, ctx: &mut Ctx) {
        if ctx.args.autoplay || self.pending.is_some() {
            return;
        }
        let next = if self.jukebox {
            // This song is over (or had nothing to play).
            self.preview.started
                && self.preview.load.is_none()
                && self
                    .preview
                    .played_at
                    .is_none_or(|t| ctx.now - t > 1.0 && !ctx.audio.preview_playing())
                && ctx.now - self.preview.since > 1.0
        } else if ctx.now - self.last_input >= JUKEBOX_IDLE {
            self.jukebox = true;
            log::info!("wheel: idle, jukebox on");
            true
        } else {
            false
        };
        if next {
            // On the group list: another song from the highlighted group.
            match (self.folders, self.group_pick) {
                (Some(_), Some(p)) => self.roll_group_pick(ctx, p.row, p.group),
                (Some(_), None) => {}
                (None, _) => {
                    if !self.select_jukebox(ctx) {
                        // Every song here has lyrics: quiet, and look again
                        // in a while (songs may still be loading).
                        ctx.audio.stop_preview(1.0);
                        self.preview = Preview {
                            song: self.preview_song(),
                            since: ctx.now + JUKEBOX_RETRY,
                            started: true,
                            ..Preview::default()
                        };
                        return;
                    }
                    self.anim = 0.0;
                }
            }
            // Restart the preview even if the roll picked the same song.
            self.preview.song = None;
        }
    }

    /// The preview of [`Self::preview_song`]: decoded on a worker (up to
    /// [`PREVIEW_MAX`]), it starts at the song's sample start, plays to the
    /// end and then loops the whole song. In the jukebox it plays from the
    /// top, once. A short clip from the start point plays first so the music
    /// comes in within a tenth of a second ([`PreviewLoad`]).
    fn update_preview(&mut self, ctx: &mut Ctx) {
        self.update_group_pick(ctx);
        let cur = self.preview_song();
        if cur != self.preview.song {
            if self.preview.started {
                ctx.audio.stop_preview(0.25);
            }
            self.preview = Preview {
                song: cur,
                since: ctx.now,
                ..Preview::default()
            };
        }
        let Some(song) = cur else { return };
        if !self.preview.started && ctx.now - self.preview.since > PREVIEW_REST {
            self.preview.started = true;
            let m = &ctx.library.songs[song];
            // The decoded window: the song's first five minutes, or five
            // minutes from a sample start that lies later than that.
            let sample = m.sample_start.max(0.0);
            let window_start = if self.jukebox || sample < PREVIEW_MAX - 30.0 {
                0.0
            } else {
                sample
            };
            let config = if self.jukebox {
                PreviewConfig {
                    start: 0.0,
                    fade_in: 0.5,
                    fade_out: 2.0,
                    looping: false,
                    ..PreviewConfig::default()
                }
            } else {
                PreviewConfig {
                    start: sample - window_start,
                    fade_in: 0.3,
                    fade_out: 1.0,
                    looping: true,
                    loop_start: Some(0.0),
                    ..PreviewConfig::default()
                }
            };
            if let Some(music) = &m.music {
                self.preview.load =
                    Some(
                        ctx.audio
                            .start_preview(music, window_start, PREVIEW_MAX, config),
                    );
            }
        }
        if let Some(load) = self.preview.load.as_mut() {
            let status = load.poll(&ctx.audio);
            if status != PreviewStatus::Loading && self.preview.played_at.is_none() {
                self.preview.played_at = Some(ctx.now);
            }
            if status == PreviewStatus::Done {
                self.preview.load = None;
            }
        }
    }

    pub fn leave(&mut self, ctx: &mut Ctx, renderer: &mut Renderer) {
        self.remember(ctx);
        if self.typing {
            self.typing = false;
            ctx.set_text_input(false);
        }
        ctx.audio.stop_preview(0.2);
        self.loader.set_jobs(Vec::new());
        self.textures.clear(renderer);
    }

    // ---- drawing --------------------------------------------------------------------

    pub fn draw(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        self.draw_backdrop(ctx, frame);
        let mut hits = Hits::default();
        if self.folders.is_some() {
            self.draw_folder_info(ctx, frame);
            self.draw_folders(ctx, frame);
        } else {
            self.draw_info(ctx, frame, &mut hits);
            self.draw_list(ctx, frame);
        }
        self.draw_header(ctx, frame, &mut hits);
        self.draw_grid(ctx, frame, &mut hits);
        self.draw_menu(ctx, frame, &mut hits);
        self.draw_footer(ctx, frame, &mut hits);
        self.draw_notice(ctx, frame);
        self.draw_double_tap(ctx, frame);
        ui::quit_hold(frame, ctx, self.flow.quit_progress(ctx.now));
        // Not for a tap: it shows once Start has been down a moment.
        let hold = self.flow.menu_progress(ctx.now);
        if hold > 0.4 {
            ui::hold_bar(frame, &ctx.fonts, hold, "KEEP HOLDING FOR THE MENU");
        }
        *self.hits.borrow_mut() = hits;
    }

    /// Between the two taps of a double tap.
    fn draw_double_tap(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        if self.pending.is_none() {
            return;
        }
        let f = &ctx.fonts;
        let w = 640.0;
        let r = Rect::new((W - w) * 0.5, H - 200.0, w, 72.0);
        ui::card(
            frame,
            r,
            18.0,
            pal().card.with_alpha(0.97),
            pal().accent,
            3.0,
        );
        ui::label(
            frame,
            f.bold,
            "Press START again for modifiers",
            W * 0.5,
            r.y + r.h * 0.5,
            26.0,
            pal().text,
            Align::Center,
        );
    }

    /// A song that couldn't be played: what went wrong, over the wheel.
    fn draw_notice(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let Some(n) = ctx.notice.as_ref().filter(|n| n.until > ctx.now) else {
            return;
        };
        let f = &ctx.fonts;
        // Fade out over the last half second.
        let a = ((n.until - ctx.now) / 0.5).clamp(0.0, 1.0) as f32;
        let w = 1100.0;
        let r = Rect::new((W - w) * 0.5, H - 260.0, w, 132.0);
        ui::card(
            frame,
            r,
            18.0,
            pal().card.with_alpha(0.97 * a),
            pal().judgment_miss.with_alpha(a),
            3.0,
        );
        ui::label(
            frame,
            f.bold,
            &n.title,
            W * 0.5,
            r.y + 44.0,
            32.0,
            pal().text.with_alpha(a),
            Align::Center,
        );
        let detail = theme::fit_text(frame, f.body, &n.detail, 21.0, w - 60.0);
        ui::label(
            frame,
            f.body,
            &detail,
            W * 0.5,
            r.y + 94.0,
            21.0,
            pal().muted.with_alpha(a),
            Align::Center,
        );
    }

    /// Key hints along the bottom, the in-song hint and the logo on the right.
    fn draw_footer(&self, ctx: &Ctx, frame: &mut Frame<'_>, hits: &mut Hits) {
        let f = &ctx.fonts;
        let cy = H - 45.0;
        let mut x = PANEL_X;
        for (cap, filled, text) in self.footer_items(ctx) {
            let left = x;
            x += ui::keycap(frame, f, x, cy, cap, filled, 68.0) + 10.0;
            ui::label(frame, f.body, text, x, cy, 19.0, pal().muted, Align::Left);
            x += frame.measure_text(f.body, text, 19.0)[0];
            if matches!(cap, Cap::Text("HOLD START")) {
                hits.more = Some(Rect::new(left, cy - 20.0, x - left, 40.0));
            }
            x += 36.0;
        }
        // The small logo in the bottom-right corner, the hint left of it.
        let lw = ui::brand_logo(
            frame,
            ctx.logo,
            W - 64.0,
            cy,
            ui::BRAND_LOGO_H,
            Align::Right,
            1.0,
        );
        let right = if lw > 0.0 {
            W - 64.0 - lw - 28.0
        } else {
            W - 64.0
        };
        let secs = f64::from(ctx.store.settings().gameplay.hold_back_exit_ms) / 1000.0;
        let hint = format!(
            "In a song: tap Start to pause \u{b7} hold Back (Esc) {} s to exit",
            (secs * 10.0).round() / 10.0
        );
        // Whole or not at all: half a hint helps nobody.
        if frame.measure_text(f.body, &hint, 19.0)[0] > right - x {
            return;
        }
        ui::label(
            frame,
            f.body,
            &hint,
            right,
            cy,
            19.0,
            pal().faint,
            Align::Right,
        );
    }

    /// Dark background: the projectM visualizer reacting to the preview
    /// (High tier, when installed), else the selected song's background
    /// tone-mapped dark under the line stand-in. Both go through the tone
    /// layer, driven by the preset's background brightness, and turn to the
    /// highlighted logo's colours (see [`crate::logo_colors`]).
    fn draw_backdrop(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        theme::backdrop(frame);
        let logo = self.logo.tint(ctx.now);
        let b = self.session.p1().background_brightness;
        if let Some((tex, size)) = ctx.visualizer.texture(ctx.now) {
            frame.begin_tone_layer(ToneMap {
                logo,
                ..visualizer::projectm_tone(VIZ_BRIGHTNESS * b)
            });
            visualizer::draw_frame(frame, tex, size, 1.0);
            frame.end_tone_layer();
            return;
        }
        let fade = |since: f64| ((self.now - since) / 0.35).clamp(0.0, 1.0) as f32;
        let alpha_now =
            self.backdrop
                .shown
                .as_ref()
                .map_or(0.0, |(_, t)| if t.is_finite() { fade(*t) } else { 0.0 });
        if alpha_now < 1.0 {
            if let Some(prev) = &self.backdrop.prev {
                self.draw_cover(frame, prev, 1.0);
            }
        }
        if let Some((Some(key), _)) = &self.backdrop.shown {
            self.draw_cover(frame, key, alpha_now);
        }
        frame.begin_tone_layer(ToneMap {
            logo,
            ..visualizer::stand_in_tone(b)
        });
        ui::visualizer_lines(frame, [560.0, 560.0], 1.0, [820.0, 870.0]);
        frame.end_tone_layer();
    }

    fn draw_cover(&self, frame: &mut Frame<'_>, key: &ImgKey, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        if let Some((tex, size)) = self.textures.peek(key) {
            let mut s = Sprite::new(tex, [W * 0.5, H * 0.5], [W, H]);
            s.uv = UvRect::cover(size, [W, H]);
            s.color = Color::WHITE.with_alpha(alpha);
            frame.sprite(&s);
        }
    }

    /// A banner texture fitted to `h` pixels high, right-aligned at `right`,
    /// at most `max_aspect * h` wide (wider ones scale down, centred
    /// vertically). Returns the drawn width.
    fn draw_banner(
        frame: &mut Frame<'_>,
        tex: (TextureId, [u32; 2]),
        right: f32,
        top: f32,
        h: f32,
        max_aspect: f32,
        alpha: f32,
    ) -> f32 {
        let (id, size) = tex;
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        let (w, bh) = if aspect > max_aspect {
            (h * max_aspect, h * max_aspect / aspect)
        } else {
            (h * aspect, h)
        };
        let mut s = Sprite::new(id, [right - w * 0.5, top + h * 0.5], [w, bh]);
        s.color = Color::WHITE.with_alpha(alpha);
        frame.sprite(&s);
        w
    }

    /// Songs per group for the current range and filter (cached).
    fn group_counts(&self) -> Vec<usize> {
        let key = (self.wheel.range(), self.wheel.show_all());
        let mut cache = self.counts.borrow_mut();
        if cache.as_ref().map(|c| c.0) != Some(key) {
            let v = (0..self.wheel.groups().len())
                .map(|g| self.wheel.group_len(g))
                .collect();
            *cache = Some((key, v));
        }
        cache.as_ref().map(|c| c.1.clone()).unwrap_or_default()
    }

    /// Top bar: LB, the group tabs, RB; the filter pill on the right.
    fn draw_header(&self, ctx: &Ctx, frame: &mut Frame<'_>, hits: &mut Hits) {
        let f = &ctx.fonts;
        let ptr = ctx.pointer.pos;
        let cy = 72.0;

        // Filter pill first (fixed width), so the tabs know their room.
        let r = self.wheel.range();
        let shown = self.wheel.song_count();
        let all = self.wheel.show_all();
        let guest = self.session.has_guest();
        let label = if self.search.is_some() {
            "FOUND".to_string()
        } else if guest || (self.session.traditional && !all) {
            "ALL SONGS".to_string()
        } else if all {
            "SHOWING ALL".to_string()
        } else {
            format!("FILTERED {}-{}", r.min(), r.max())
        };
        let total = self.group_total();
        let count = if self.search.is_some() {
            format!("{shown} song{}", if shown == 1 { "" } else { "s" })
        } else if all || guest {
            format!("{total} song{}", if total == 1 { "" } else { "s" })
        } else {
            let mut c = format!("{shown} of {total}");
            if self.multi() {
                c.push_str(&format!(
                    " \u{b7} lowest player (P{})",
                    self.session.lowest() + 1
                ));
            }
            c
        };
        let lw = ui::spaced_width(frame, f.xbold, &label, 19.0, 2.0);
        let cw = frame.measure_text(f.body, &count, 19.0)[0];
        let kw = frame.measure_text(f.xbold, "L3", 15.0)[0] + 20.0;
        // Nothing to switch with a Guest in play, so no key either.
        let key_w = if guest { 0.0 } else { 14.0 + kw };
        let pw = 22.0 + lw + 14.0 + cw + key_w + 22.0;
        let pill = Rect::new(W - 64.0 - pw, cy - 25.0, pw, 50.0);
        let hot = !guest && hit(ptr, pill);
        let accent = if all { pal().text } else { pal().accent };
        frame.round_rect(
            pill,
            14.0,
            if hot { pal().card_selected } else { pal().tile },
        );
        frame.round_border(pill, 14.0, 2.0, accent);
        let mut px = pill.x + 22.0;
        ui::spaced(
            frame,
            f.xbold,
            &label,
            px,
            cy,
            19.0,
            2.0,
            accent,
            Align::Left,
        );
        px += lw + 14.0;
        ui::label(frame, f.body, &count, px, cy, 19.0, pal().text, Align::Left);
        if !guest {
            px += cw + 14.0;
            let kr = Rect::new(px, cy - 15.0, kw, 30.0);
            frame.round_border(kr, 8.0, 2.0, pal().keycap);
            ui::label(
                frame,
                f.xbold,
                "L3",
                kr.x + kw * 0.5,
                cy,
                15.0,
                pal().label,
                Align::Center,
            );
            hits.filter = Some(pill);
        }
        if self.search.is_some() {
            self.draw_search_box(ctx, frame, hits, pill.x - 24.0);
            return;
        }
        // SEARCH button left of the filter pill.
        let sb = self.draw_search_button(ctx, frame, pill.x - 18.0, cy);
        hits.search = Some(sb);
        let pill = Rect::new(sb.x - 6.0, pill.y, pill.w, pill.h);
        if self.folders.is_some() {
            let title = match self.folder_parent {
                Some(p) => format!(
                    "GROUPS \u{203a} {}",
                    self.wheel
                        .group_name(&self.wheel.groups()[p])
                        .to_uppercase()
                ),
                None => "GROUPS".to_string(),
            };
            ui::spaced(
                frame,
                f.xbold,
                &title,
                PANEL_X,
                cy,
                22.0,
                4.0,
                pal().text,
                Align::Left,
            );
            return;
        }

        // LB, tabs, RB.
        let limit = pill.x - 24.0;
        let cap = |frame: &mut Frame<'_>, x: f32, t: &str, hot: bool| -> Rect {
            let w = frame.measure_text(f.xbold, t, 16.0)[0] + 24.0;
            let r = Rect::new(x, cy - 17.0, w, 34.0);
            if hot {
                frame.round_rect(r, 9.0, pal().card_selected);
            }
            frame.round_border(r, 9.0, 2.0, if hot { pal().text } else { pal().keycap });
            ui::label(
                frame,
                f.xbold,
                t,
                r.x + w * 0.5,
                cy,
                16.0,
                pal().label,
                Align::Center,
            );
            r
        };
        let mut x = PANEL_X;
        let lb_w = frame.measure_text(f.xbold, "LB", 16.0)[0] + 24.0;
        let prev = cap(
            frame,
            x,
            "LB",
            hit(ptr, Rect::new(x, cy - 17.0, lb_w, 34.0)),
        );
        x += prev.w + 12.0;
        let rb_w = frame.measure_text(f.xbold, "RB", 16.0)[0] + 24.0;
        let counts = self.group_counts();
        let cur = self.wheel.group_index();
        let groups = self.wheel.groups();
        let tab_w = |frame: &Frame<'_>, g: usize| {
            ui::spaced_width(frame, f.semi, &self.wheel.group_name(&groups[g]), 20.0, 2.0) + 36.0
        };
        // Start at the first group, or late enough that the current one fits.
        let room = limit - rb_w - 12.0 - x;
        let mut start = 0;
        loop {
            let used: f32 = (start..=cur).map(|g| tab_w(frame, g) + 12.0).sum();
            if used <= room || start >= cur {
                break;
            }
            start += 1;
        }
        for (g, group) in groups.iter().enumerate().skip(start) {
            let w = tab_w(frame, g);
            if x + w > limit - rb_w - 12.0 {
                break;
            }
            let tr = Rect::new(x, cy - 22.0, w, 44.0);
            let sel = g == cur;
            let empty = g != 0 && counts.get(g).copied().unwrap_or(0) == 0;
            let hot = hit(ptr, tr) && !empty;
            if sel {
                frame.round_rect(tr, 12.0, pal().accent);
            } else if hot {
                frame.round_rect(tr, 12.0, pal().card_selected);
            }
            let col = if sel || hot {
                pal().text
            } else if empty {
                pal().faint
            } else {
                pal().muted
            };
            ui::spaced(
                frame,
                f.semi,
                &self.wheel.group_name(group),
                tr.x + 18.0,
                cy,
                20.0,
                2.0,
                col,
                Align::Left,
            );
            if !empty {
                hits.tabs.push((tr, g));
            }
            x += w + 12.0;
        }
        let next = cap(
            frame,
            x,
            "RB",
            hit(ptr, Rect::new(x, cy - 17.0, rb_w, 34.0)),
        );
        hits.prev = Some(prev);
        hits.next = Some(next);
    }

    /// "/ SEARCH" button, right-aligned at `right`. Returns its rect.
    fn draw_search_button(&self, ctx: &Ctx, frame: &mut Frame<'_>, right: f32, cy: f32) -> Rect {
        let f = &ctx.fonts;
        let key = "/";
        let kw = frame.measure_text(f.xbold, key, 15.0)[0] + 20.0;
        let lw = ui::spaced_width(frame, f.xbold, "SEARCH", 17.0, 2.0);
        let w = 16.0 + kw + 10.0 + lw + 18.0;
        let r = Rect::new(right - w, cy - 22.0, w, 44.0);
        let hot = hit(ctx.pointer.pos, r);
        frame.round_rect(r, 12.0, if hot { pal().card_selected } else { pal().tile });
        frame.round_border(r, 12.0, 1.5, pal().keycap);
        let kr = Rect::new(r.x + 16.0, cy - 14.0, kw, 28.0);
        frame.round_border(kr, 8.0, 2.0, pal().keycap);
        ui::label(
            frame,
            f.xbold,
            key,
            kr.x + kw * 0.5,
            cy,
            15.0,
            pal().label,
            Align::Center,
        );
        ui::spaced(
            frame,
            f.xbold,
            "SEARCH",
            kr.x + kw + 10.0,
            cy,
            17.0,
            2.0,
            pal().text,
            Align::Left,
        );
        r
    }

    /// The search box across the header (in place of the group tabs).
    fn draw_search_box(&self, ctx: &Ctx, frame: &mut Frame<'_>, hits: &mut Hits, right: f32) {
        let f = &ctx.fonts;
        let cy = 72.0;
        let r = Rect::new(PANEL_X, cy - 25.0, right - PANEL_X, 50.0);
        frame.round_rect(r, 14.0, pal().tile);
        frame.round_border(
            r,
            14.0,
            if self.typing { 2.5 } else { 1.5 },
            if self.typing {
                pal().accent
            } else {
                pal().keycap
            },
        );
        let mut x = r.x + 20.0;
        ui::spaced(
            frame,
            f.xbold,
            "SEARCH",
            x,
            cy,
            17.0,
            3.0,
            pal().accent,
            Align::Left,
        );
        x += ui::spaced_width(frame, f.xbold, "SEARCH", 17.0, 3.0) + 18.0;
        // ESC cap on the right ends the search.
        let esc = "ESC";
        let ew = frame.measure_text(f.xbold, esc, 15.0)[0] + 20.0;
        let hint = if self.keys.is_some() {
            "DONE keeps the list"
        } else if self.typing {
            "Enter keeps the list"
        } else {
            "/ to type \u{b7} BACK ends"
        };
        let hw = frame.measure_text(f.body, hint, 17.0)[0];
        let er = Rect::new(r.x + r.w - 16.0 - ew, cy - 15.0, ew, 30.0);
        let eh = hit(ctx.pointer.pos, er);
        if eh {
            frame.round_rect(er, 8.0, pal().card_selected);
        }
        frame.round_border(er, 8.0, 2.0, if eh { pal().text } else { pal().keycap });
        ui::label(
            frame,
            f.xbold,
            esc,
            er.x + ew * 0.5,
            cy,
            15.0,
            pal().label,
            Align::Center,
        );
        ui::label(
            frame,
            f.body,
            hint,
            er.x - 12.0,
            cy,
            17.0,
            pal().faint,
            Align::Right,
        );
        let q = self.search.as_deref().unwrap_or("");
        let room = er.x - 12.0 - hw - 24.0 - x;
        let shown = if q.is_empty() && !self.typing {
            String::new()
        } else {
            theme::fit_text(frame, f.body, q, 24.0, room - 14.0)
        };
        if q.is_empty() {
            ui::label(
                frame,
                f.body,
                "Type a title, artist or pack",
                x,
                cy,
                22.0,
                pal().faint,
                Align::Left,
            );
        } else {
            ui::label(frame, f.body, &shown, x, cy, 24.0, pal().text, Align::Left);
        }
        if self.typing && (self.now * 2.0).fract() < 0.6 {
            let cx = if q.is_empty() {
                x
            } else {
                x + frame.measure_text(f.body, &shown, 24.0)[0] + 3.0
            };
            frame.rect(Rect::new(cx, cy - 14.0, 2.5, 28.0), pal().text);
        }
        hits.search = Some(r);
        hits.search_clear = Some(er);
    }

    /// Songs in the current group with the range filter off (cached per group).
    fn group_total(&self) -> usize {
        let g = self.wheel.group_index();
        let mut cache = self.totals.borrow_mut();
        if cache.len() <= g {
            cache.resize(g + 1, None);
        }
        *cache[g].get_or_insert_with(|| self.wheel.group_total(g))
    }

    /// Left column: banner, song facts, the chart list and step counts.
    fn draw_info(&self, ctx: &Ctx, frame: &mut Frame<'_>, hits: &mut Hits) {
        self.draw_profile_strip(ctx, frame);
        let f = &ctx.fonts;
        let (x, w) = (PANEL_X, PANEL_W);
        let y = 136.0;
        // 3-4 players have two rows of stats boxes: a lower banner makes
        // room for them above the footer.
        let bh = if self.session.players() > 2 {
            166.0
        } else {
            200.0
        };
        let Some(song) = self.selected_song() else {
            let nonstop = match self.wheel.selected() {
                WheelEntry::Nonstop(m) => Some(NONSTOP[usize::from(m).min(NONSTOP.len() - 1)]),
                _ => None,
            };
            let empty = nonstop.is_none() && self.wheel.song_count() == 0;
            let br = Rect::new(x, y, w, bh);
            frame.round_rect(br, 20.0, pal().tile.with_alpha(0.92));
            frame.round_border(br, 20.0, 1.5, pal().outline.with_alpha(0.6));
            ui::label(
                frame,
                f.heavy,
                match nonstop {
                    Some((name, _)) => name,
                    None if empty => "NO SONGS",
                    None => "RANDOM",
                },
                x + w * 0.5,
                y + bh * 0.5,
                72.0,
                if empty {
                    pal().muted
                } else {
                    pal().highlight_end
                },
                Align::Center,
            );
            let r = self.wheel.range();
            let msg = if ctx.library.songs.is_empty() {
                "Add a folder with song packs in StepStream Unlocked, under Settings > Songs. The \"Find more songs\" button there lists places to download packs.".to_string()
            } else if empty && self.search.is_some() {
                "No song, artist or pack matches your search.".to_string()
            } else if empty {
                format!(
                    "Nothing between {} and {} in this group. Hold START to show every song or move the range.",
                    r.min(),
                    r.max()
                )
            } else if let Some((_, line)) = nonstop {
                format!(
                    "{line}. Start plays songs from {} back to back, picked for you, until you press Back on a result.",
                    self.wheel.group_name(self.wheel.group())
                )
            } else {
                "Start plays a random song from this group.".to_string()
            };
            let mut ty = y + bh + 50.0;
            for line in ui::wrap(frame, f.medium, &msg, 28.0, w) {
                ui::label(frame, f.medium, &line, x, ty, 28.0, pal().text, Align::Left);
                ty += 42.0;
            }
            return;
        };
        let m = &ctx.library.songs[song];
        // Banner on the row colour: the whole banner (or jacket), fitted and
        // centred, never cropped (Lee, Dec 20: logos were cut off); a
        // background standing in for one fills the box.
        let br = Rect::new(x, y, w, bh);
        frame.round_rect(br, 20.0, m.row_color.map_or(pal().card, rgb8));
        let art = ImgKey::row_art(ctx, song);
        let fill = matches!(art, Some(ImgKey::Art(_)));
        match art.and_then(|k| self.textures.peek(&k)) {
            Some((tex, size)) if fill => {
                let mut s = Sprite::new(tex, [x + w * 0.5, y + bh * 0.5], [w, bh]);
                s.uv = UvRect::cover(size, [w, bh]);
                frame.sprite(&s);
            }
            Some((tex, size)) => {
                let k = (w / size[0].max(1) as f32).min(bh / size[1].max(1) as f32);
                let (sw, sh) = (size[0] as f32 * k, size[1] as f32 * k);
                let s = Sprite::new(tex, [x + w * 0.5, y + bh * 0.5], [sw, sh]);
                frame.sprite(&s);
            }
            None => {
                let fg = m.text_color.map_or(pal().text, rgb8);
                let t = theme::fit_text(frame, f.heavy, &m.summary.title, 56.0, w - 80.0);
                ui::label(
                    frame,
                    f.heavy,
                    &t,
                    x + w * 0.5,
                    y + bh * 0.5,
                    56.0,
                    fg,
                    Align::Center,
                );
            }
        }

        // SONG / ARTIST / BPM · PACK grid (96 px label column, 18 gap).
        let vx = x + 96.0 + 18.0;
        let vw = w - 114.0;
        let key = |frame: &mut Frame<'_>, s: &str, x: f32, cy: f32| {
            ui::spaced(
                frame,
                f.xbold,
                s,
                x,
                cy,
                14.0,
                3.0,
                pal().muted,
                Align::Left,
            )
        };
        let mut ty = y + bh + 18.0 + 24.0;
        let title = theme::fit_text(frame, f.semi, &m.summary.title, 44.0, vw);
        ui::label(frame, f.semi, &title, vx, ty, 44.0, pal().text, Align::Left);
        key(frame, "SONG", x, ty + 9.0);
        ty += 24.0 + 6.0 + 16.0;
        let mut artist = m.summary.artist.clone();
        if !m.subtitle.is_empty() {
            artist = format!("{artist}   {}", m.subtitle);
        }
        let artist = theme::fit_text(frame, f.medium, &artist, 26.0, vw);
        ui::label(
            frame,
            f.medium,
            &artist,
            vx,
            ty,
            26.0,
            pal().text,
            Align::Left,
        );
        key(frame, "ARTIST", x, ty + 3.0);
        ty += 16.0 + 6.0 + 13.0;
        key(frame, "BPM", x, ty + 2.0);
        let mut cx = vx;
        let bpm = m.bpm_label_at(ctx.song_speed);
        ui::label(frame, f.bold, &bpm, cx, ty, 22.0, pal().text, Align::Left);
        cx += frame.measure_text(f.bold, &bpm, 22.0)[0] + 28.0;
        cx += key(frame, "LENGTH", cx, ty + 2.0) + 14.0;
        let len = m.length_label();
        ui::label(frame, f.semi, &len, cx, ty, 22.0, pal().text, Align::Left);
        cx += frame.measure_text(f.semi, &len, 22.0)[0] + 28.0;
        cx += key(frame, "PACK", cx, ty + 2.0) + 14.0;
        let pack = theme::fit_text(frame, f.semi, &m.summary.pack, 22.0, (x + w - cx).max(40.0));
        ui::label(frame, f.semi, &pack, cx, ty, 22.0, pal().text, Align::Left);
        ty += 13.0 + 18.0;

        let picks: Vec<Option<usize>> = (0..self.session.players())
            .map(|p| self.player_chart(p, song))
            .collect();
        let ty = self.draw_difficulties(ctx, frame, hits, song, &picks, ty);
        self.draw_stats(ctx, frame, song, m, &picks, ty + 18.0 - 6.0);
    }

    /// Each player's learned skill in a slim strip between the header and
    /// the banner (Lee, Dec 20: "show your profile's most basic stats in the
    /// song wheel"): name, SKILL (Overall), Fitness, Technical and songs
    /// learned from, shorter wording as players share the width. Not in
    /// traditional mode (no profiles).
    fn draw_profile_strip(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        const STRIP_H: f32 = 30.0;
        let y = 101.0;
        if self.session.traditional {
            return;
        }
        let f = &ctx.fonts;
        let n = self.skills.len().max(1);
        let gap = 14.0;
        let cw = (PANEL_W - gap * (n as f32 - 1.0)) / n as f32;
        let cy = y + STRIP_H * 0.5;
        for (p, s) in self.skills.iter().enumerate() {
            let r = Rect::new(PANEL_X + p as f32 * (cw + gap), y, cw, STRIP_H);
            let pc = player_color(p + 1);
            frame.round_rect(r, 9.0, pal().tile.with_alpha(0.85));
            frame.round_border(r, 9.0, 1.5, pc.with_alpha(0.7));
            let right = r.x + r.w - 12.0;
            let mut x = r.x + 12.0;
            let Some((sk, keyboard)) = s else {
                // Guest: who and how fast.
                let l = &self.session.presets[p];
                let speed = l.speed_mod.to_string();
                let name = l.name.to_uppercase();
                ui::spaced(frame, f.xbold, &name, x, cy, 14.0, 2.0, pc, Align::Left);
                ui::label(
                    frame,
                    f.xbold,
                    &speed,
                    right,
                    cy,
                    18.0,
                    pal().text,
                    Align::Right,
                );
                x = right - frame.measure_text(f.xbold, &speed, 18.0)[0] - 8.0;
                let label = pal().label;
                ui::spaced(
                    frame,
                    f.bold,
                    "SPEED",
                    x,
                    cy,
                    12.0,
                    2.0,
                    label,
                    Align::Right,
                );
                continue;
            };
            // Which side of the profile these are, where there is room.
            let l = &self.session.presets[p];
            if n <= 2 && l.other_side.is_some() {
                let on = look::plays_on(l);
                look::play_icons(frame, on, x, cy, 18.0, pc);
                x += look::play_icons_w(on, 18.0) + 10.0;
                let side = look::side_name(l.play_style).to_uppercase();
                x += ui::spaced(frame, f.xbold, &side, x, cy, 14.0, 2.0, pc, Align::Left) + 18.0;
            }
            let fit = |v: f64| format!("{v:.1}");
            let songs = if sk.learning() {
                format!("LEARNING {}/{}", sk.songs, skill::LEARNING_SONGS)
            } else {
                format!("{} SONGS", sk.songs)
            };
            let fitness = if *keyboard {
                "\u{2014}".to_string()
            } else {
                fit(sk.fitness)
            };
            // Widest layout that fits: full words, then short.
            let parts_full = [
                ("SKILL", fit(sk.overall)),
                ("FITNESS", fitness.clone()),
                ("TECHNICAL", fit(sk.technical)),
            ];
            let parts_short = [
                ("SKILL", fit(sk.overall)),
                ("F", fitness),
                ("T", fit(sk.technical)),
            ];
            // Four players: just the number, so the name still fits.
            let parts_bare = [("", fit(sk.overall))];
            let name = self.session.presets[p].name.to_uppercase();
            let key_w = |frame: &mut Frame<'_>, k: &str| {
                if k.is_empty() {
                    0.0
                } else {
                    ui::spaced_width(frame, f.bold, k, 12.0, 2.0) + 8.0
                }
            };
            let measure = |frame: &mut Frame<'_>, parts: &[(&str, String)], with_songs: bool| {
                let mut w = 0.0;
                for (k, v) in parts {
                    w += key_w(frame, k) + frame.measure_text(f.xbold, v, 18.0)[0] + 18.0;
                }
                if with_songs {
                    w += ui::spaced_width(frame, f.bold, &songs, 12.0, 2.0);
                }
                w
            };
            let name_room = |frame: &mut Frame<'_>, parts: &[(&str, String)], with_songs: bool| {
                right - x - measure(frame, parts, with_songs) - 18.0
            };
            let (parts, with_songs) = [
                (&parts_full[..], true),
                (&parts_short[..], true),
                (&parts_short[..], false),
                (&parts_short[..1], false),
            ]
            .into_iter()
            .find(|(parts, ws)| name_room(frame, parts, *ws) >= 80.0)
            .unwrap_or((&parts_bare[..], false));
            let room = name_room(frame, parts, with_songs);
            let name = theme::fit_text(frame, f.xbold, &name, 17.0, room);
            x += ui::spaced(frame, f.xbold, &name, x, cy, 14.0, 2.0, pc, Align::Left) + 18.0;
            for (k, v) in parts {
                ui::spaced(frame, f.bold, k, x, cy, 12.0, 2.0, pal().label, Align::Left);
                x += key_w(frame, k);
                ui::label(frame, f.xbold, v, x, cy, 18.0, pal().text, Align::Left);
                x += frame.measure_text(f.xbold, v, 18.0)[0] + 18.0;
            }
            if with_songs {
                ui::spaced(
                    frame,
                    f.bold,
                    &songs,
                    right,
                    cy,
                    15.0,
                    2.0,
                    pal().muted,
                    Align::Right,
                );
            }
        }
    }

    /// Every chart of the style, easiest first, with each player's tag.
    fn draw_difficulties(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        hits: &mut Hits,
        song: usize,
        picks: &[Option<usize>],
        y: f32,
    ) -> f32 {
        let f = &ctx.fonts;
        let (x, w) = (PANEL_X, PANEL_W);
        let s = &self.wheel.library().songs[song];
        let charts = charts_by_meter(&s.charts, self.style);
        let r = self.wheel.range();
        let max_rows = if picks.len() > 2 { 5 } else { 6 };
        // Keep everyone's picked chart in view when a song has many.
        let picked: Vec<usize> = (0..charts.len())
            .filter(|i| picks.contains(&Some(charts[*i].index)))
            .collect();
        let shown = shown_charts(charts.len(), max_rows, &picked);
        let n = picks.len();
        let slot_w = ((300.0 - 8.0 * (n as f32 - 1.0)) / n as f32).floor();
        // A full list in 1P and 3-4P sits closer, so the stats boxes stay off
        // the footer.
        let (row_h, gap) = if n == 1 && charts.len() > max_rows {
            // And room for "6 of 8 charts".
            (37.0, 4.0)
        } else if n != 2 && charts.len() >= max_rows {
            (39.0, 5.0)
        } else {
            (44.0, 6.0)
        };
        let mut ry = y;
        for c in shown.iter().map(|i| charts[*i]) {
            let rr = Rect::new(x, ry, w, row_h);
            let any = picks.contains(&Some(c.index));
            let hot = hit(ctx.pointer.pos, rr);
            let fill = if any {
                pal().tile_active
            } else if hot {
                pal().card_selected
            } else {
                pal().tile
            };
            frame.round_rect(rr, 12.0, fill.with_alpha(0.94));
            if any {
                frame.round_border(rr, 12.0, 2.0, pal().border_active);
            } else if hot {
                frame.round_border(rr, 12.0, 2.0, pal().border_strong);
            }
            let on = r.shows(c) || self.wheel.show_all();
            let text = if on { pal().text } else { pal().muted };
            let cy = ry + row_h * 0.5;
            ui::spaced(
                frame,
                f.semi,
                &c.difficulty.as_str().to_uppercase(),
                x + 22.0,
                cy,
                20.0,
                2.0,
                text,
                Align::Left,
            );
            // [name 1fr][level 60][slots 300], 16 apart, 8 px right padding.
            let slots_x = x + w - 2.0 - 8.0 - 300.0;
            let level_r = slots_x - 16.0;
            // StepStream's own rating, bright, then how it fits the first
            // player and the pack's meter, dimmer (Lee, Dec 24). A chart
            // with no rating has only its meter, bright.
            let calculated = rating_text(c);
            if let Some(r) = &calculated {
                ui::label(
                    frame,
                    f.heavy,
                    r,
                    level_r - 104.0,
                    cy,
                    24.0,
                    text,
                    Align::Right,
                );
            }
            let (meter_px, meter_color) = if calculated.is_some() {
                (18.0, pal().muted)
            } else {
                (24.0, text)
            };
            ui::label(
                frame,
                f.heavy,
                &c.meter.to_string(),
                level_r - 26.0,
                cy,
                meter_px,
                meter_color,
                Align::Center,
            );
            if let Some(fit) = self.fit(0, c) {
                ui::fit_face(
                    frame,
                    &ctx.fit_faces,
                    fit,
                    level_r - 76.0,
                    cy,
                    30.0,
                    if on { 1.0 } else { 0.55 },
                );
            }
            for (p, pick) in picks.iter().enumerate() {
                if *pick != Some(c.index) {
                    continue;
                }
                let sr = Rect::new(slots_x + p as f32 * (slot_w + 8.0), cy - 17.0, slot_w, 34.0);
                let pc = player_color(p + 1);
                frame.round_rect(sr, 8.0, pc);
                let px = if n <= 2 { 22.0 } else { 18.0 };
                ui::spaced(
                    frame,
                    f.heavy,
                    &format!("P{}", p + 1),
                    sr.x + slot_w * 0.5,
                    cy,
                    px,
                    1.0,
                    pal().menu_background,
                    Align::Center,
                );
            }
            hits.charts.push((rr, c.index));
            ry += row_h + gap;
        }
        if charts.len() > max_rows {
            let more = format!("{} of {} charts", max_rows, charts.len());
            ui::label(
                frame,
                f.body,
                &more,
                x + w,
                ry + 4.0,
                16.0,
                pal().faint,
                Align::Right,
            );
            ry += 16.0;
        }
        ry
    }

    /// Per player: step counts, their BEST on the chart (grade, percent and
    /// score) and the machine RECORD with the preset that set it.
    fn draw_stats(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        song: usize,
        m: &SongMeta,
        picks: &[Option<usize>],
        y: f32,
    ) -> f32 {
        let f = &ctx.fonts;
        let (x, w) = (PANEL_X, PANEL_W);
        let n = picks.len();
        let cols = if n == 1 { 1 } else { 2 };
        let (ls, vs) = match n {
            1 => (20.0, 36.0),
            2 => (17.0, 28.0),
            _ => (15.0, 24.0),
        };
        // 1P shows its three speed-tier bests side by side (label over
        // value); 2-4P, with less room, only their own tier's on one line.
        let tiers_row = n == 1;
        // A Guest has no bests; the room goes when nobody has any.
        let best_h = if self.session.all_guests() {
            0.0
        } else if tiers_row {
            ls * 0.8 * 1.3 + vs * 1.15 + ls * 1.2 + 6.0
        } else {
            vs * 1.25
        };
        // 12 padding, label + value, 8 + 1 + 8 rule, BEST(s), RECORD, 12.
        let ch = 12.0 + ls * 1.25 + vs * 1.2 + 17.0 + best_h + ls * 1.5 + 12.0;
        let cw = (w - 14.0 * (cols as f32 - 1.0)) / cols as f32;
        let s = &self.wheel.library().songs[song];
        let profile = ctx.store.profile();
        for (p, pick) in picks.iter().enumerate() {
            let Some(c) = pick else { continue };
            let cr = Rect::new(
                x + (p % cols) as f32 * (cw + 14.0),
                y + (p / cols) as f32 * (ch + 14.0),
                cw,
                ch,
            );
            let pc = player_color(p + 1);
            // Rounded box with a 4 px top border in the player's colour.
            frame.round_rect(cr, 14.0, pc);
            frame.round_rect(
                Rect::new(cr.x, cr.y + 4.0, cr.w, cr.h - 4.0),
                12.0,
                pal().tile,
            );
            frame.rect(
                Rect::new(cr.x + 12.0, cr.y + 4.0, cr.w - 24.0, 12.0),
                pal().tile,
            );
            let st = m.chart_stats(*c);
            let items = [
                ("Steps", st.taps.to_string()),
                ("Jumps", st.jumps.to_string()),
                ("Holds", st.holds.to_string()),
                ("Mines", st.mines.to_string()),
            ];
            let iw = (cw - 36.0) / 4.0;
            let ly = cr.y + 4.0 + 12.0 + ls * 0.62;
            let vy = ly + ls * 0.62 + vs * 0.62;
            for (i, (k, v)) in items.iter().enumerate() {
                let ix = cr.x + 18.0 + i as f32 * iw;
                ui::label(frame, f.body, k, ix, ly, ls, pal().label, Align::Left);
                ui::label(frame, f.bold, v, ix, vy, vs, pal().text, Align::Left);
            }
            let rule_y = vy + vs * 0.6 + 8.0;
            frame.rect(
                Rect::new(cr.x + 18.0, rule_y, cr.w - 36.0, 1.0),
                pal().outline.with_alpha(0.3),
            );
            let key = s.charts.iter().find(|k| k.index == *c).map(|k| ScoreKey {
                song: s.id.clone(),
                style: style_name(self.style).into(),
                difficulty: k.difficulty.as_str().into(),
                rate_mod: false,
                speed: SpeedTier::Any,
                side: Some(self.session.presets[p].play_style),
                steps: m.chart_steps(*c).into(),
            });
            let preset = &self.session.presets[p].name;
            // The tier this player's speed counts in most narrowly is
            // outlined; RECORD follows it.
            let speed_mod = self.session.presets[p].speed_mod.to_string();
            let mine = SpeedTier::for_speed_mod(&speed_mod)[0];
            let at = |t: SpeedTier, rate_mod: bool| {
                key.as_ref().map(|k| ScoreKey {
                    speed: t,
                    rate_mod,
                    ..k.clone()
                })
            };
            // Three bests side by side (1X, X, ANY) in 1P, else this
            // player's tier only, inline.
            let top = rule_y + 8.0;
            let colw = (cr.w - 36.0) / 3.0;
            let lpx = ls * 0.8;
            let shown: Vec<SpeedTier> = if self.is_guest(p) {
                Vec::new()
            } else if tiers_row {
                SpeedTier::ALL.to_vec()
            } else {
                vec![mine]
            };
            for (i, t) in shown.iter().enumerate() {
                let bx = cr.x + 18.0 + i as f32 * colw;
                let label = format!("{} BEST", t.label());
                let best = at(*t, false).and_then(|k| profile.best_for(preset, &k).cloned());
                let (mut x, vy, gpx, right) = if tiers_row {
                    if *t == mine {
                        let box_ = Rect::new(bx - 8.0, top - 2.0, colw - 6.0, best_h);
                        ui::card(frame, box_, 8.0, pc.with_alpha(0.14), pc, 1.5);
                    }
                    let ly = top + lpx * 0.7;
                    ui::spaced(
                        frame,
                        f.bold,
                        &label,
                        bx,
                        ly,
                        lpx,
                        2.0,
                        if *t == mine { pal().text } else { pal().label },
                        Align::Left,
                    );
                    (bx, ly + lpx * 0.6 + vs * 0.55, vs * 0.8, bx + colw - 14.0)
                } else {
                    let by = top + vs * 0.55;
                    let w = ui::spaced(
                        frame,
                        f.bold,
                        &label,
                        bx,
                        by,
                        ls,
                        2.0,
                        pal().text,
                        Align::Left,
                    );
                    (bx + w + 10.0, by, vs, cr.x + cr.w - 18.0)
                };
                match best {
                    Some(b) => {
                        let grade = if b.failed { "F" } else { b.grade.as_str() };
                        let v = pct(b.percent);
                        let score = points(b.percent);
                        let gw = if grade.is_empty() {
                            0.0
                        } else {
                            ui::spaced_width(frame, f.heavy, grade, gpx, 0.0) + 8.0
                        };
                        // The score goes under the percent in 1P, else at the
                        // right end of the line. A line too long for its
                        // space is drawn smaller, never cut.
                        let mut need = gw + frame.measure_text(f.bold, &v, gpx)[0];
                        if !tiers_row {
                            need += 10.0 + frame.measure_text(f.bold, &score, ls)[0];
                        }
                        let k = ((right - x) / need.max(1.0)).min(1.0);
                        if !grade.is_empty() {
                            ui::gradient_label(
                                frame,
                                f.heavy,
                                grade,
                                x,
                                vy,
                                gpx * k,
                                0.0,
                                &ui::ring_hot(),
                            );
                            x += gw * k;
                        }
                        ui::label(frame, f.bold, &v, x, vy, gpx * k, pal().text, Align::Left);
                        let (sx, sy, spx, al) = if tiers_row {
                            (bx, vy + vs * 0.5 + ls * 0.55, ls, Align::Left)
                        } else {
                            (right, vy, ls * k, Align::Right)
                        };
                        ui::label(frame, f.bold, &score, sx, sy, spx, pal().text, al);
                    }
                    None => {
                        ui::label(
                            frame,
                            f.bold,
                            "\u{2014}",
                            x,
                            vy,
                            gpx,
                            pal().muted,
                            Align::Left,
                        );
                    }
                }
            }
            // RECORD for this player's tier, then the rate-mod best (one
            // slot for any rate but 1.0x) at the right.
            let ry = top + best_h + ls * 0.75;
            let mut rx = cr.x + 18.0;
            let label = if mine.is_any() {
                "RECORD".to_string()
            } else {
                format!("{} RECORD", mine.label())
            };
            rx += ui::spaced(
                frame,
                f.bold,
                &label,
                rx,
                ry,
                ls,
                2.0,
                pal().text,
                Align::Left,
            ) + 10.0;
            let record = at(mine, false)
                .and_then(|k| profile.record(&k).map(|(w, s)| (w.to_string(), s.clone())));
            // The best at another song speed, in the longest wording that fits
            // after the record; none fits: left out.
            let rate_px = ls * 0.85;
            let rate_best: Vec<String> = at(mine, true)
                .and_then(|k| profile.best_for(preset, &k))
                .map(|b| {
                    let rate = b
                        .music_rate
                        .map_or_else(|| "?".into(), |r| crate::speed::label(f64::from(r)));
                    let v = pct(b.percent);
                    vec![
                        format!("BEST AT {rate} SPEED {v}  {}", points(b.percent)),
                        format!("BEST AT {rate} SPEED {v}"),
                        format!("AT {rate} SPEED {v}"),
                        format!("AT {rate} {v}"),
                    ]
                })
                .unwrap_or_default();
            let rate_min = rate_best
                .last()
                .map_or(0.0, |t| frame.measure_text(f.body, t, rate_px)[0] + 16.0);
            match record {
                Some((who, r)) => {
                    let who = if who == preset.as_str() {
                        "(you)".to_string()
                    } else {
                        who
                    };
                    // Percent and score; the score only where the name (and
                    // the best at another speed) still fits after it.
                    let mut v = pct(r.percent);
                    let both = format!("{v}  {}", points(r.percent));
                    let need = frame.measure_text(f.bold, &both, ls)[0]
                        + 10.0
                        + frame.measure_text(f.body, &who, ls)[0];
                    let space = cr.x + cr.w - 18.0 - rx;
                    let short = need - frame.measure_text(f.bold, &both, ls)[0]
                        + frame.measure_text(f.bold, &v, ls)[0];
                    let makes_room = short + rate_min <= space;
                    if need <= space && (need + rate_min <= space || !makes_room) {
                        v = both;
                    }
                    ui::label(frame, f.bold, &v, rx, ry, ls, pal().text, Align::Left);
                    rx += frame.measure_text(f.bold, &v, ls)[0] + 10.0;
                    let who = theme::fit_text(frame, f.body, &who, ls, cr.x + cr.w - 18.0 - rx);
                    ui::label(frame, f.body, &who, rx, ry, ls, pal().text, Align::Left);
                    rx += frame.measure_text(f.body, &who, ls)[0] + 16.0;
                }
                None => {
                    ui::label(
                        frame,
                        f.bold,
                        "\u{2014}",
                        rx,
                        ry,
                        ls,
                        pal().muted,
                        Align::Left,
                    );
                    rx += 30.0;
                }
            }
            let room = cr.x + cr.w - 18.0 - rx;
            if let Some(t) = rate_best
                .iter()
                .find(|t| frame.measure_text(f.body, t, rate_px)[0] <= room)
            {
                ui::label(
                    frame,
                    f.body,
                    t,
                    cr.x + cr.w - 18.0,
                    ry,
                    rate_px,
                    pal().muted,
                    Align::Right,
                );
            }
        }
        let rows = picks.len().div_ceil(cols);
        y + rows as f32 * (ch + 14.0) - 14.0
    }

    /// Where row `t` (rows from the selection; fractional while animating)
    /// sits, how selected it looks (0..1) and its fade at the list's ends.
    /// The selection pokes out 42 px left (and 6 px right).
    fn row_rect(t: f32) -> (Rect, f32, f32) {
        let a = t.abs().min(1.0);
        // Eased so a row starts and finishes growing gently.
        let s = 1.0 - a;
        let s = s * s * (3.0 - 2.0 * s);
        let h = ROW_H + (SEL_H - ROW_H) * s;
        let cy = LIST_CY + t * (ROW_H + ROW_GAP) + t.clamp(-1.0, 1.0) * (SEL_H - ROW_H) * 0.5;
        let x = LIST_X - POKE_L * s;
        let r = Rect::new(x, cy - h * 0.5, LIST_R + POKE_R * s - x, h);
        let fade = ((r.y - LIST_TOP) / 24.0 + 1.0)
            .min((LIST_BOTTOM - r.y - r.h) / 24.0 + 1.0)
            .clamp(0.0, 1.0);
        (r, s, fade)
    }

    /// A row's glow: `neon`'s first colour low-left and its last high-right
    /// (the visualizer's, or pink and cyan) on the selection, a faint lavender halo on the others, cross-faded by `s` (how selected
    /// the row looks) so nothing pops while a row grows or shrinks.
    fn row_glow(frame: &mut Frame<'_>, r: Rect, radius: f32, s: f32, al: f32, neon: [Color; 3]) {
        if s > 0.01 {
            let a = al * s;
            ui::glow(frame, r, radius, [-6.0, 6.0], 18.0, neon[0], 0.5 * a);
            ui::glow(frame, r, radius, [6.0, -6.0], 18.0, neon[2], 0.4 * a);
        }
        if s < 0.99 {
            let a = 0.3 * al * (1.0 - s);
            ui::glow(frame, r, radius, [0.0, 0.0], 7.0, pal().outline, a);
        }
    }

    /// A row's border: a gradient ring of `neon` on the selection, the quiet
    /// one (white under the pointer) on the others, blended by `s`.
    fn row_border(
        frame: &mut Frame<'_>,
        r: Rect,
        radius: f32,
        s: f32,
        al: f32,
        hot: bool,
        neon: [Color; 3],
    ) {
        let quiet = if hot {
            [(0.0, pal().text); 3]
        } else {
            ui::ring_quiet()
        };
        let ring = ui::ring_of(neon);
        let stops: [(f32, Color); 3] = std::array::from_fn(|i| {
            let (qp, qc) = quiet[i];
            let (hp, hc) = ring[i];
            (qp + (hp - qp) * s, qc.lerp(hc, s).with_alpha(al))
        });
        ui::gradient_border(frame, r, radius, 1.5 + 1.5 * s, &stops);
    }

    fn draw_list(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let entries = self.wheel.entries();
        let mut rows = self.visible_rows();
        // Selected last so its ring and glow sit on top.
        rows.sort_by_key(|(k, _)| std::cmp::Reverse(k.abs()));
        let neon = ctx
            .visualizer
            .tinted(ui::hot_colors(), self.logo.tint(ctx.now).as_ref());
        for (k, idx) in rows {
            let (r, s, al) = Self::row_rect(k as f32 + self.anim);
            if al <= 0.0 {
                continue;
            }
            let radius = 12.0;
            let hot = hit(ctx.pointer.pos, r);
            Self::row_glow(frame, r, radius, s, al, neon);
            let fill = pal().row.lerp(pal().accent, 0.03 * s);
            frame.round_rect(r, radius, fill.with_alpha(0.8 * al));
            match entries[idx] {
                WheelEntry::Random => {
                    let cy = r.y + r.h * 0.5;
                    let tp = 27.0 + 5.0 * s;
                    let col = pal().highlight_end.with_alpha(al);
                    ui::label(
                        frame,
                        f.heavy,
                        "?",
                        r.x + 22.0,
                        cy,
                        tp + 4.0,
                        col,
                        Align::Left,
                    );
                    ui::spaced(
                        frame,
                        f.xbold,
                        "RANDOM",
                        r.x + 56.0,
                        cy,
                        tp,
                        3.0,
                        col,
                        Align::Left,
                    );
                }
                WheelEntry::Song { song, .. } => self.draw_row(ctx, frame, r, s, al, song, None),
                WheelEntry::Suggested { song, slot, .. } => {
                    self.draw_row(ctx, frame, r, s, al, song, Some(slot))
                }
                WheelEntry::Nonstop(m) => self.draw_nonstop_row(ctx, frame, r, s, al, m),
            }
            Self::row_border(frame, r, radius, s, al, hot, neon);
            if let WheelEntry::Suggested { slot, .. } = entries[idx] {
                self.draw_suggest_tag(ctx, frame, r, al, slot);
            }
        }
    }

    /// A Nonstop row at the top of a song list: the mode, what it plays,
    /// and that it stays in this group.
    fn draw_nonstop_row(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, s: f32, al: f32, m: u8) {
        let f = &ctx.fonts;
        let (name, line) = NONSTOP[usize::from(m).min(NONSTOP.len() - 1)];
        let cy = r.y + r.h * 0.5;
        let tp = 25.0 + 5.0 * s;
        let col = pal().highlight_end.with_alpha(al);
        ui::label(
            frame,
            f.heavy,
            "\u{bb}",
            r.x + 20.0,
            cy,
            tp + 6.0,
            col,
            Align::Left,
        );
        ui::spaced(
            frame,
            f.xbold,
            name,
            r.x + 56.0,
            cy - 9.0,
            tp,
            3.0,
            col,
            Align::Left,
        );
        let group = self.wheel.group_name(self.wheel.group());
        let sub = format!("{line} \u{b7} only {group}");
        ui::label(
            frame,
            f.semi,
            &sub,
            r.x + 56.0,
            cy + 15.0,
            15.0 + 2.0 * s,
            pal().muted.with_alpha(al),
            Align::Left,
        );
    }

    /// "SUGGESTED · SOLID" straddling a suggestion row's top edge.
    fn draw_suggest_tag(&self, ctx: &Ctx, frame: &mut Frame<'_>, r: Rect, al: f32, slot: usize) {
        let Some(fit) = self.suggest.get(slot).map(|p| p.fit) else {
            return;
        };
        let f = &ctx.fonts;
        let text = format!("SUGGESTED \u{b7} {}", fit.label());
        let tw = ui::spaced_width(frame, f.xbold, &text, 13.0, 2.0);
        let tag = Rect::new(r.x + 18.0, r.y - 9.0, tw + 20.0, 20.0);
        frame.round_rect(tag, 6.0, fit.color().with_alpha(al));
        ui::spaced(
            frame,
            f.xbold,
            &text,
            tag.x + 10.0,
            tag.y + 10.0,
            13.0,
            2.0,
            Color::hex(0x0E0B16).with_alpha(al),
            Align::Left,
        );
    }

    /// One song row: title (with a star when it's a favourite) and artist on the left; each player's level as
    /// a chip in their colour; the banner flush right, fitted to the row
    /// height (up to 3.2:1; wider logos scale down to fit that box).
    /// `slot`: a suggestion's place in [`Self::suggest`].
    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        &self,
        ctx: &Ctx,
        frame: &mut Frame<'_>,
        r: Rect,
        s: f32,
        al: f32,
        song: usize,
        slot: Option<usize>,
    ) {
        let f = &ctx.fonts;
        let sum = &self.wheel.library().songs[song];
        let bw = 1.5 + 1.5 * s;
        let inner = r.h - 2.0 * bw;
        let right = r.x + r.w - bw;
        let art = ImgKey::row_art(ctx, song);
        let cropped = matches!(art, Some(ImgKey::Art(_)));
        let jacket = matches!(art, Some(ImgKey::Jacket(_)));
        let banner_w = match art.and_then(|k| self.textures.peek(&k)) {
            // Square cover art: fitted at the right of a black banner box.
            Some(tex) if jacket => {
                let w = inner * BANNER_ASPECT;
                frame.rect(
                    Rect::new(right - w, r.y + bw, w, inner),
                    Color::BLACK.with_alpha(al),
                );
                Self::draw_banner(frame, tex, right, r.y + bw, inner, BANNER_ASPECT, al);
                w
            }
            // A background standing in for the banner: cropped to fill a
            // standard banner's box.
            Some((id, size)) if cropped => {
                let w = inner * BANNER_ASPECT;
                let mut sp = Sprite::new(id, [right - w * 0.5, r.y + bw + inner * 0.5], [w, inner]);
                sp.uv = UvRect::cover(size, [w, inner]);
                sp.color = Color::WHITE.with_alpha(al);
                frame.sprite(&sp);
                w
            }
            Some(tex) => Self::draw_banner(frame, tex, right, r.y + bw, inner, BANNER_ASPECT, al),
            // No art (or not loaded yet): a black box of a standard banner's
            // size, so the level chips stay in line with the other rows.
            None => {
                let w = inner * BANNER_ASPECT;
                frame.rect(
                    Rect::new(right - w, r.y + bw, w, inner),
                    Color::BLACK.with_alpha(al),
                );
                w
            }
        };
        // Level chips, one per player, left of the banner: the player's
        // fit face over a dark strip, then on their colour StepStream's
        // rating and (1-2 players) the pack's meter, smaller and dimmer.
        let face = if ctx.fit_faces.is_empty() {
            0.0
        } else {
            (inner * 0.52).min(30.0 + 8.0 * s)
        };
        let n = self.session.players();
        // No face, and no room for one, for a Guest.
        let face_w = |p: usize| {
            if face > 0.0 && !self.is_guest(p) {
                face + 12.0
            } else {
                0.0
            }
        };
        let both = n <= 2;
        let (cfs, calc_w) = if both {
            (28.0 + 6.0 * s, 76.0 + 14.0 * s)
        } else {
            (24.0 + 6.0 * s, 62.0 + 14.0 * s)
        };
        let pack_w = if both { 34.0 + 6.0 * s } else { 0.0 };
        let chip_w = |p: usize| face_w(p) + calc_w + pack_w;
        let chips_x = right - banner_w - (0..n).map(chip_w).sum::<f32>();
        // A suggestion shows the charts it was picked for, not each
        // player's usual one (highlighted, `player_chart` knows them).
        let suggested = slot
            .filter(|k| {
                !matches!(self.wheel.selected(),
                    WheelEntry::Suggested { slot, .. } if slot == *k)
            })
            .and_then(|k| self.suggest.get(k));
        for p in 0..n {
            let chart = suggested
                .and_then(|k| k.charts.get(p).copied())
                .or_else(|| self.player_chart(p, song));
            let Some(c) = chart else {
                continue;
            };
            let Some(chart) = sum.charts.iter().find(|k| k.index == c) else {
                continue;
            };
            let pc = player_color(p + 1);
            let left = chips_x + (0..p).map(chip_w).sum::<f32>();
            let cr = Rect::new(left, r.y + bw, chip_w(p), inner);
            let face_w = face_w(p);
            frame.rect(cr, pc.with_alpha(al));
            if let Some(fit) = self.fit(p, chart).filter(|_| face > 0.0) {
                frame.rect(
                    Rect::new(cr.x, cr.y, face_w, cr.h),
                    Color::BLACK.with_alpha(0.55 * al),
                );
                ui::fit_face(
                    frame,
                    &ctx.fit_faces,
                    fit,
                    cr.x + face_w * 0.5,
                    r.y + r.h * 0.5,
                    face,
                    al,
                );
            }
            let cy = r.y + r.h * 0.5;
            let on_pc = ui::text_on(pc, 0.5);
            let calculated = rating_text(chart);
            let (main, main_w) = match &calculated {
                Some(r) => (r.clone(), calc_w),
                None => (chart.meter.to_string(), calc_w + pack_w),
            };
            ui::label(
                frame,
                f.heavy,
                &main,
                cr.x + face_w + main_w * 0.5,
                cy,
                cfs,
                on_pc.with_alpha(al),
                Align::Center,
            );
            if both && calculated.is_some() {
                ui::label(
                    frame,
                    f.bold,
                    &chart.meter.to_string(),
                    cr.x + face_w + calc_w + pack_w * 0.5 - 5.0,
                    cy,
                    18.0 + 4.0 * s,
                    on_pc.with_alpha(0.65 * al),
                    Align::Center,
                );
            }
            // The grade of their best, once they have cleared the chart.
            let badge = self.badges.get(p).and_then(|b| {
                let song = b.get(&sum.id)?;
                let d = chart.difficulty.as_str();
                song.iter().find(|(k, _)| k == d).map(|(_, b)| b)
            });
            if let Some(b) = badge {
                let x = cr.x + face_w;
                draw_badge(
                    ctx,
                    frame,
                    b,
                    Rect::new(x, cr.y, cr.w - face_w, cr.h),
                    s,
                    al,
                );
            }
        }
        // Title (27 / 32 px) over artist (20 / 22 px), centred as a block.
        let tx = r.x + 22.0;
        let max_w = (chips_x - 14.0 - tx).clamp(60.0, 400.0 + 42.0 * s);
        let tp = 27.0 + 5.0 * s;
        let ap = 20.0 + 2.0 * s;
        let block = tp * 1.15 + 2.0 + ap * 1.21;
        let top = r.y + (r.h - block) * 0.5;
        // Favourites carry a star right after the title.
        let fav = self.wheel.is_favorite(song);
        let star = tp * 0.95;
        let star_gap = 10.0;
        let title_w = if fav { max_w - star - star_gap } else { max_w };
        let title = theme::fit_text(frame, f.semi, &sum.title, tp, title_w);
        if fav {
            let x = tx + frame.measure_text(f.semi, &title, tp)[0] + star_gap + star * 0.5;
            let c = [x, top + tp * 0.575];
            ui::star(frame, f.semi, c, star, ui::STAR.with_alpha(al), true);
        }
        ui::label(
            frame,
            f.semi,
            &title,
            tx,
            top + tp * 0.575,
            tp,
            pal().text.with_alpha(al),
            Align::Left,
        );
        let artist = theme::fit_text(frame, f.semi, &sum.artist, ap, max_w);
        ui::label(
            frame,
            f.semi,
            &artist,
            tx,
            top + tp * 1.15 + 2.0 + ap * 0.6,
            ap,
            pal().text.lerp(pal().label, 0.15).with_alpha(al),
            Align::Left,
        );
        // Outside the range (filter off): dimmed.
        if self.wheel.show_all() && !self.wheel.in_range(song) {
            frame.round_rect(r, 12.0, pal().background.with_alpha(0.62 * al));
        }
    }

    /// Mouse: scroll / spin moves the wheel (one notch = one song, no wait),
    /// horizontal scroll changes group, clicks select / play, right click
    /// goes back to the launcher.
    fn update_mouse(&mut self, ctx: &mut Ctx) -> Next {
        if let Some(n) = self.menu_mouse(ctx) {
            return n;
        }
        if self.folders.is_some() {
            return self.folder_mouse(ctx);
        }
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 && self.wheel.entries().len() > 1 {
            self.wheel.scroll(scroll as isize);
            self.anim = 0.0;
            self.last_scroll = None;
        }
        let hx = std::mem::take(&mut ctx.pointer.wheel_x);
        for _ in 0..hx.unsigned_abs() {
            if hx > 0 {
                self.wheel.next_group();
            } else {
                self.wheel.prev_group();
            }
            self.anim = 0.0;
        }
        if ctx.pointer.take_right_click() && ctx.has_launcher {
            self.remember(ctx);
            return Next::Menu;
        }
        let Some((c, held)) = ctx.pointer.take_press() else {
            return Next::Stay;
        };
        let hits = self.hits.borrow().clone();
        let inside = |r: Option<Rect>| r.is_some_and(|r| r.contains(c));
        if held {
            // Holding keeps going: the group arrows step groups, a row above
            // or below the selection keeps scrolling that way.
            if inside(hits.prev) {
                self.wheel.prev_group();
                self.anim = 0.0;
            } else if inside(hits.next) {
                self.wheel.next_group();
                self.anim = 0.0;
            } else if let Some(k) =
                self.row_under(c, self.visible_rows().into_iter().map(|(k, _)| k))
            {
                if k != 0 {
                    self.scroll(k.signum() as isize);
                }
            }
            return Next::Stay;
        }
        if inside(hits.back) {
            self.remember(ctx);
            return Next::Menu;
        }
        if inside(hits.prev) {
            self.wheel.prev_group();
            self.anim = 0.0;
            return Next::Stay;
        }
        if inside(hits.next) {
            self.wheel.next_group();
            self.anim = 0.0;
            return Next::Stay;
        }
        if inside(hits.search_clear) {
            self.end_search(ctx);
            return Next::Stay;
        }
        if inside(hits.search) {
            self.open_search(ctx);
            return Next::Stay;
        }
        if inside(hits.filter) {
            self.toggle_show_all();
            return Next::Stay;
        }
        if let Some((_, g)) = hits.tabs.iter().find(|(r, _)| r.contains(c)) {
            self.wheel.set_group(*g);
            self.anim = 0.0;
            return Next::Stay;
        }
        if let Some((_, chart)) = hits.charts.iter().find(|(r, _)| r.contains(c)) {
            if let Some(song) = self.selected_song() {
                if self.overrides_song != Some(song) {
                    self.overrides = vec![None; self.session.players()];
                    self.overrides_song = Some(song);
                }
                self.overrides[0] = Some(*chart);
                self.note_nominal(0);
                self.save_nominals(ctx);
                if ctx.pointer.double {
                    return self.play(ctx);
                }
            }
            return Next::Stay;
        }
        for (k, _) in self.visible_rows() {
            let (r, _, al) = Self::row_rect(k as f32 + self.anim);
            if al > 0.5 && r.contains(c) {
                if k == 0 {
                    return self.play(ctx);
                }
                self.scroll(k as isize);
                return Next::Stay;
            }
        }
        Next::Stay
    }
}

impl WheelScreen {
    /// Mouse on the group list: scroll moves, click a row to select it
    /// and again to open it, right click goes back to the launcher.
    fn folder_mouse(&mut self, ctx: &mut Ctx) -> Next {
        let scroll = ctx.pointer.take_scroll();
        if scroll != 0 {
            self.scroll_folders(scroll as isize);
        }
        ctx.pointer.wheel_x = 0;
        if ctx.pointer.take_right_click() && ctx.has_launcher {
            self.remember(ctx);
            return Next::Menu;
        }
        let Some((c, held)) = ctx.pointer.take_press() else {
            return Next::Stay;
        };
        if held {
            // Holding on a row above or below keeps scrolling that way.
            let rows = self.folder_visible().into_iter().map(|(k, _)| k);
            if let Some(k) = self.row_under(c, rows) {
                if k != 0 {
                    self.scroll_folders(k.signum() as isize);
                }
            }
            return Next::Stay;
        }
        let hits = self.hits.borrow().clone();
        if hits.search.is_some_and(|r| r.contains(c)) {
            self.open_search(ctx);
            return Next::Stay;
        }
        if hits.filter.is_some_and(|r| r.contains(c)) {
            self.toggle_show_all();
            return Next::Stay;
        }
        if hits.back.is_some_and(|r| r.contains(c)) && ctx.has_launcher {
            self.remember(ctx);
            return Next::Menu;
        }
        for (k, _) in self.folder_visible() {
            let (r, _, al) = Self::row_rect(k as f32 + self.anim);
            if al > 0.5 && r.contains(c) {
                if k == 0 {
                    return self.open_folder(ctx);
                } else {
                    self.scroll_folders(k as isize);
                }
                return Next::Stay;
            }
        }
        Next::Stay
    }

    /// Group list rows on screen: (offset from the selection, row).
    fn folder_visible(&self) -> Vec<(i32, Folder)> {
        let rows = self.folder_rows();
        let n = rows.len() as i32;
        let sel = self
            .folders
            .and_then(|f| rows.iter().position(|x| *x == f))
            .unwrap_or(0) as i32;
        let wrap = n > 2 * HALF_ROWS + 3;
        let mut out = Vec::new();
        for k in -HALF_ROWS - 1..=HALF_ROWS + 1 {
            let idx = sel + k;
            let idx = if wrap {
                idx.rem_euclid(n)
            } else if (0..n).contains(&idx) {
                idx
            } else {
                continue;
            };
            out.push((k, rows[idx as usize]));
        }
        out
    }

    /// The art a group row shows: a pack's banner, else a collage of its
    /// songs' banners; a drawn card for everything else.
    fn folder_art(&self, ctx: &Ctx, row: Folder) -> FolderArt {
        let Folder::Group(g) = row else {
            return FolderArt::Card;
        };
        let key = match &self.wheel.groups()[g] {
            GroupKind::Pack(name) => name.clone(),
            GroupKind::Parent(name) => parent_art_key(name),
            _ => return FolderArt::Card,
        };
        match self.pack_art.get(&key) {
            Some(PackArt {
                banner: Some(p), ..
            }) => FolderArt::Banner(ImgKey::Banner(p.clone())),
            Some(a) if !a.songs.is_empty() => FolderArt::Collage(
                a.songs
                    .iter()
                    .filter_map(|&i| ImgKey::row_art(ctx, i))
                    .collect(),
            ),
            _ => FolderArt::Card,
        }
    }

    /// Draws a group row's art in its banner box `b`.
    fn draw_folder_art(&self, ctx: &Ctx, frame: &mut Frame<'_>, b: Rect, row: Folder, al: f32) {
        frame.rect(b, Color::BLACK.with_alpha(al));
        match self.folder_art(ctx, row) {
            FolderArt::Banner(k) => {
                if let Some(tex) = self.textures.peek(&k) {
                    let w = Self::draw_banner(frame, tex, b.x + b.w, b.y, b.h, BANNER_ASPECT, al);
                    // A narrow pack image sits centred, not at the edge.
                    if w < b.w - 1.0 {
                        frame.rect(b, Color::BLACK.with_alpha(al));
                        Self::draw_banner(
                            frame,
                            tex,
                            b.x + (b.w + w) * 0.5,
                            b.y,
                            b.h,
                            BANNER_ASPECT,
                            al,
                        );
                    }
                }
            }
            FolderArt::Collage(keys) => {
                let n = keys.len().max(1) as f32;
                let sw = b.w / n;
                for (i, k) in keys.iter().enumerate() {
                    let Some((id, size)) = self.textures.peek(k) else {
                        continue;
                    };
                    let x = b.x + i as f32 * sw;
                    let mut sp = Sprite::new(id, [x + sw * 0.5, b.y + b.h * 0.5], [sw, b.h]);
                    sp.uv = UvRect::cover(size, [sw, b.h]);
                    sp.color = Color::WHITE.with_alpha(al);
                    frame.sprite(&sp);
                    if i > 0 {
                        frame.rect(
                            Rect::new(x - 1.5, b.y, 3.0, b.h),
                            Color::BLACK.with_alpha(al),
                        );
                    }
                }
            }
            FolderArt::Card => self.draw_folder_card(ctx, frame, b, row, al),
        }
    }

    /// A drawn banner for groups with no art: a dark neon gradient with an
    /// icon and the group's name (Nonstop modes show their pattern).
    fn draw_folder_card(&self, ctx: &Ctx, frame: &mut Frame<'_>, b: Rect, row: Folder, al: f32) {
        let f = &ctx.fonts;
        let kind = match row {
            Folder::Group(g) => Some(&self.wheel.groups()[g]),
            Folder::Nonstop(_) | Folder::Training => None,
        };
        let pack = matches!(kind, Some(GroupKind::Pack(_)));
        let (c0, c1) = if pack {
            (
                pal().row.lerp(pal().outline, 0.25),
                pal().row.lerp(pal().outline, 0.08),
            )
        } else {
            (
                pal().accent.scale_rgb(0.32),
                pal().highlight_end.scale_rgb(0.28),
            )
        };
        let strips = 32;
        let sw = b.w / strips as f32;
        for i in 0..strips {
            let t = i as f32 / (strips - 1) as f32;
            frame.rect(
                Rect::new(b.x + i as f32 * sw, b.y, sw + 0.5, b.h),
                c0.lerp(c1, t).with_alpha(al),
            );
        }
        // A neon line along the bottom edge.
        let stops = ui::ring_hot();
        for i in 0..strips {
            let t = i as f32 / (strips - 1) as f32;
            let c = if pack {
                pal().outline
            } else {
                ui::gradient_at(&stops, 0.45 + 0.55 * t)
            };
            frame.rect(
                Rect::new(b.x + i as f32 * sw, b.y + b.h - 3.0, sw + 0.5, 3.0),
                c.with_alpha(al),
            );
        }
        let cx = b.x + b.w * 0.5;
        let cy = b.y + b.h * 0.5;
        let px = (b.h * 0.3).min(34.0);
        let white = pal().text.with_alpha(al);
        let name = |s: &str, frame: &mut Frame<'_>, x: f32, max_w: f32| {
            let t = theme::fit_text(frame, f.heavy, s, px, max_w);
            ui::spaced(frame, f.heavy, &t, x, cy, px, 2.0, white, Align::Left);
        };
        match (row, kind) {
            (Folder::Nonstop(i), _) => {
                let bars = NONSTOP_BARS[i];
                let n = bars.len() as f32;
                let left = b.x + b.w * 0.08;
                let span = b.w * 0.84;
                let bw = span / n * 0.62;
                for (j, h) in bars.iter().enumerate() {
                    let bh = (b.h - 22.0) * h;
                    let x = left + span * (j as f32 + 0.5) / n - bw * 0.5;
                    let c = ui::gradient_at(&stops, 0.45 + 0.55 * h);
                    frame.round_rect(
                        Rect::new(x, b.y + b.h - 8.0 - bh, bw, bh),
                        3.0,
                        c.with_alpha(0.85 * al),
                    );
                }
            }
            (Folder::Training, _) => draw_training_card(frame, b, al),
            (_, Some(GroupKind::All)) => {
                let lw =
                    ui::brand_logo(frame, ctx.logo, cx, cy - 1.5, b.h * 0.72, Align::Center, al);
                if lw <= 0.0 {
                    let w = ui::spaced_width(frame, f.heavy, "ALL SONGS", px, 2.0);
                    name("ALL SONGS", frame, cx - w * 0.5, b.w);
                }
            }
            (_, Some(GroupKind::Pack(p) | GroupKind::Parent(p))) => {
                let t = theme::fit_text(frame, f.heavy, p, px, b.w - 28.0);
                let w = frame.measure_text(f.heavy, &t, px)[0];
                ui::label(frame, f.heavy, &t, cx - w * 0.5, cy, px, white, Align::Left);
            }
            (_, Some(k)) => {
                let label = match k {
                    GroupKind::Favorites => "FAVORITES".to_string(),
                    GroupKind::MostPlayed => "MOST PLAYED".to_string(),
                    GroupKind::RecentlyPlayed => "RECENT".to_string(),
                    k => self.wheel.group_name(k).to_uppercase(),
                };
                let icon = px * 1.3;
                let tw = ui::spaced_width(frame, f.heavy, &label, px, 2.0).min(b.w - icon - 48.0);
                let x0 = cx - (icon + 14.0 + tw) * 0.5;
                let ic = [x0 + icon * 0.5, cy];
                let accent = pal().accent.with_alpha(al);
                match k {
                    GroupKind::Favorites => {
                        ui::star(frame, f.semi, ic, icon, ui::STAR.with_alpha(al), true)
                    }
                    GroupKind::MostPlayed => ui::tri(frame, ic, icon * 0.8, ui::Dir::Right, accent),
                    GroupKind::RecentlyPlayed => {
                        let r = icon * 0.45;
                        frame.round_border(
                            Rect::new(ic[0] - r, ic[1] - r, 2.0 * r, 2.0 * r),
                            r,
                            3.0,
                            accent,
                        );
                        frame.rect(
                            Rect::new(ic[0] - 1.5, ic[1] - r * 0.65, 3.0, r * 0.65),
                            accent,
                        );
                        frame.rect(Rect::new(ic[0] - 1.5, ic[1] - 1.5, r * 0.5, 3.0), accent);
                    }
                    _ => {
                        for d in [-0.3f32, 0.0, 0.3] {
                            let w = icon * 0.8;
                            frame.round_rect(
                                Rect::new(ic[0] - w * 0.5, ic[1] + d * icon - 3.0, w, 6.0),
                                3.0,
                                accent,
                            );
                        }
                    }
                }
                name(&label, frame, x0 + icon + 14.0, tw);
            }
            (_, None) => {}
        }
    }

    /// Name and one-line description of a group list row.
    fn folder_text(&self, row: Folder) -> (String, String) {
        match row {
            Folder::Training => (
                "TRAINING".to_string(),
                "Learn to play, or get better at it".to_string(),
            ),
            Folder::Nonstop(i) => match self.folder_parent {
                Some(p) => (
                    NONSTOP[i].0.to_string(),
                    format!(
                        "{} \u{b7} only {}",
                        NONSTOP[i].1,
                        self.wheel.group_name(&self.wheel.groups()[p])
                    ),
                ),
                None => (NONSTOP[i].0.to_string(), NONSTOP[i].1.to_string()),
            },
            Folder::Group(g) => {
                let kind = &self.wheel.groups()[g];
                let n = self.group_counts().get(g).copied().unwrap_or(0);
                let songs = format!("{n} song{}", if n == 1 { "" } else { "s" });
                if let GroupKind::Parent(name) = kind {
                    if self.folder_parent == Some(g) {
                        return (
                            format!("ALL {name}"),
                            format!("Every song in it \u{b7} {songs}"),
                        );
                    }
                    let subs = self.wheel.subgroups(g).len();
                    return (
                        name.clone(),
                        format!("Folder \u{b7} {subs} groups \u{b7} {songs}"),
                    );
                }
                let what = match kind {
                    GroupKind::All => "Every song",
                    GroupKind::Favorites => "Your favourites",
                    GroupKind::MostPlayed => "Played the most",
                    GroupKind::RecentlyPlayed => "Played lately",
                    GroupKind::Collection(_) => "Collection",
                    GroupKind::Pack(_) => "Pack",
                    GroupKind::Parent(_) => "Folder",
                };
                (
                    self.wheel.group_name(kind),
                    format!("{what} \u{b7} {songs}"),
                )
            }
        }
    }

    /// The group list, drawn like the song rows.
    fn draw_folders(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let mut rows = self.folder_visible();
        rows.sort_by_key(|(k, _)| std::cmp::Reverse(k.abs()));
        let neon = ctx
            .visualizer
            .tinted(ui::hot_colors(), self.logo.tint(ctx.now).as_ref());
        for (k, row) in rows {
            let (r, s, al) = Self::row_rect(k as f32 + self.anim);
            if al <= 0.0 {
                continue;
            }
            let radius = 12.0;
            Self::row_glow(frame, r, radius, s, al, neon);
            let fill = pal().row.lerp(pal().accent, 0.03 * s);
            frame.round_rect(r, radius, fill.with_alpha(0.8 * al));
            let (name, line) = self.folder_text(row);
            let nonstop = matches!(row, Folder::Nonstop(_));
            let tp = 27.0 + 5.0 * s;
            let ap = 20.0 + 2.0 * s;
            let block = tp * 1.15 + 2.0 + ap * 1.21;
            let top = r.y + (r.h - block) * 0.5;
            let tx = r.x + 22.0;
            let edge = 1.5 + 1.5 * s;
            let inner = r.h - 2.0 * edge;
            let art_w = inner * BANNER_ASPECT;
            let art = Rect::new(r.x + r.w - edge - art_w, r.y + edge, art_w, inner);
            let max_w = art.x - tx - if nonstop { 220.0 } else { 24.0 };
            let title = theme::fit_text(frame, f.bold, &name, tp, max_w);
            ui::label(
                frame,
                f.bold,
                &title,
                tx,
                top + tp * 0.575,
                tp,
                if nonstop {
                    pal().highlight_end
                } else {
                    pal().text
                }
                .with_alpha(al),
                Align::Left,
            );
            ui::label(
                frame,
                f.semi,
                &line,
                tx,
                top + tp * 1.15 + 2.0 + ap * 0.6,
                ap,
                pal().text.lerp(pal().label, 0.15).with_alpha(al),
                Align::Left,
            );
            // Right: the group's art in a banner box; Nonstop rows also get
            // a NONSTOP tag left of it.
            let cy = r.y + r.h * 0.5;
            if nonstop {
                let t = "NONSTOP";
                let w = ui::spaced_width(frame, f.xbold, t, 15.0, 2.0) + 28.0;
                let tr = Rect::new(art.x - 18.0 - w, cy - 17.0, w, 34.0);
                frame.round_border(tr, 9.0, 2.0, pal().highlight_end.with_alpha(al));
                ui::spaced(
                    frame,
                    f.xbold,
                    t,
                    tr.x + 14.0,
                    cy,
                    15.0,
                    2.0,
                    pal().highlight_end.with_alpha(al),
                    Align::Left,
                );
            }
            self.draw_folder_art(ctx, frame, art, row, al);
            Self::row_border(frame, r, radius, s, al, false, neon);
        }
    }

    /// Left panel on the group list: the selected group's name and counts.
    fn draw_folder_info(&self, ctx: &Ctx, frame: &mut Frame<'_>) {
        let f = &ctx.fonts;
        let (x, w) = (PANEL_X, PANEL_W);
        let y = 136.0;
        let Some(row) = self.folders else {
            return;
        };
        let (name, line) = self.folder_text(row);
        let br = Rect::new(x, y, w, 200.0);
        frame.round_rect(br, 20.0, pal().tile.with_alpha(0.92));
        frame.round_border(br, 20.0, 1.5, pal().outline.with_alpha(0.6));
        let big = theme::fit_text(frame, f.heavy, &name, 56.0, w - 60.0);
        ui::label(
            frame,
            f.heavy,
            &big,
            x + w * 0.5,
            y + 84.0,
            56.0,
            pal().text,
            Align::Center,
        );
        ui::label(
            frame,
            f.semi,
            &line,
            x + w * 0.5,
            y + 146.0,
            22.0,
            pal().muted,
            Align::Center,
        );
        // The group's art, large, under the help lines.
        let art_h = w / BANNER_ASPECT;
        let ar = Rect::new(x, y + 380.0, w, art_h);
        self.draw_folder_art(ctx, frame, ar, row, 1.0);
        frame.round_border(ar, 4.0, 1.5, pal().outline.with_alpha(0.6));
        let mut ty = y + 250.0;
        for t in [
            if row == Folder::Training {
                "START opens training"
            } else {
                "START opens the group"
            },
            "BACK on a song list comes back here",
            if self.folder_parent.is_some() {
                "BACK here goes up to all groups"
            } else if self.kiosk {
                "BACK here starts over"
            } else {
                "BACK here returns to the launcher"
            },
        ] {
            ui::label(
                frame,
                f.body,
                t,
                x + 8.0,
                ty,
                21.0,
                pal().muted,
                Align::Left,
            );
            ty += 38.0;
        }
    }
}

/// Songs per group, keyed by the (range, show-all) they were counted for.
type GroupCounts = ((DifficultyRange, bool), Vec<usize>);

/// Clickable areas from the last draw (they depend on measured text).
#[derive(Debug, Clone, Default)]
struct Hits {
    back: Option<Rect>,
    prev: Option<Rect>,
    next: Option<Rect>,
    filter: Option<Rect>,
    /// The SEARCH button, or the search box while searching.
    search: Option<Rect>,
    /// The ESC cap in the search box (ends the search).
    search_clear: Option<Rect>,
    tabs: Vec<(Rect, usize)>,
    /// Chart rows of the selected song: (rect, simfile chart index).
    charts: Vec<(Rect, usize)>,
    /// The HOLD START hint (a click opens the Start menu).
    more: Option<Rect>,
    /// Start menu rows, and its range row's arrows (true: up).
    menu: Vec<(Rect, menu::Item)>,
    range: Vec<(Rect, bool)>,
    /// The on-screen keyboard's keys.
    keys: Vec<(Rect, menu::Key)>,
}

/// A cleared chart's grade along the foot of its level chip `r`: small white
/// letters on the dark of the face strip, and a gold FC after a full combo.
/// The level stays where it is, so rows with and without one line up.
fn draw_badge(ctx: &Ctx, frame: &mut Frame<'_>, b: &Badge, r: Rect, s: f32, al: f32) {
    let font = ctx.fonts.heavy;
    let h = 20.0 + 6.0 * s;
    let mut px = 16.0 + 4.0 * s;
    let foot = Rect::new(r.x, r.y + r.h - h, r.w, h);
    frame.rect(foot, Color::BLACK.with_alpha(0.55 * al));
    let widths = |px: f32| {
        let grade = frame.measure_text(font, &b.grade, px)[0];
        let fc = frame.measure_text(font, "FC", px)[0];
        let gap = px * 0.4;
        (grade, gap, if b.full_combo { gap + fc } else { 0.0 })
    };
    // "AAAA FC" is a little wide for a 3-4 player chip.
    let (gw, _, fw) = widths(px);
    px *= ((foot.w - 6.0) / (gw + fw)).min(1.0);
    let (gw, gap, fw) = widths(px);
    let x = foot.x + (foot.w - gw - fw) * 0.5;
    let cy = foot.y + h * 0.5;
    let white = pal().text.with_alpha(al);
    ui::label(frame, font, &b.grade, x, cy, px, white, Align::Left);
    if b.full_combo {
        let gold = ui::STAR.with_alpha(al);
        ui::label(frame, font, "FC", x + gw + gap, cy, px, gold, Align::Left);
    }
}

/// A percent score as shown on the wheel and results ("97.84%").
pub fn pct(p: f64) -> String {
    format!("{p:.2}%")
}

/// A saved percent (0-100) as the score shown while playing: "835,200".
fn points(percent: f64) -> String {
    super::gameplay::money(percent / 100.0)
}

/// Profile style key for a chart style.
/// Which of `n` charts (easiest first) the list shows when it has room for
/// `max`: `picked` (sorted) always, with the charts around them, or with the
/// easiest ones when they are too far apart for one stretch.
fn shown_charts(n: usize, max: usize, picked: &[usize]) -> Vec<usize> {
    let (first, last) = match (picked.first(), picked.last()) {
        (Some(f), Some(l)) => (*f, *l),
        _ => (0, 0),
    };
    if last - first < max {
        let skip = (last + 1).saturating_sub(max);
        return (skip..n.min(skip + max)).collect();
    }
    let mut out = picked.to_vec();
    out.truncate(max);
    let others = (0..n).filter(|i| !picked.contains(i));
    out.extend(others.take(max - out.len()));
    out.sort_unstable();
    out
}

pub fn style_name(s: ChartStyle) -> &'static str {
    match s {
        ChartStyle::Single => "dance-single",
        ChartStyle::Double => "dance-double",
    }
}

/// StepStream's rating of a chart with one decimal (None: not rated).
pub(super) fn rating_text(c: &stepcraft_gameplay::ChartSummary) -> Option<String> {
    c.rating_x10
        .map(|r10| format!("{:.1}", f64::from(r10) / 10.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyones_chart_is_in_the_list() {
        use super::shown_charts;
        assert_eq!(shown_charts(4, 5, &[3]), [0, 1, 2, 3]);
        assert_eq!(shown_charts(8, 5, &[]), [0, 1, 2, 3, 4]);
        assert_eq!(shown_charts(8, 5, &[1, 2]), [0, 1, 2, 3, 4]);
        // P3 easier than the rest: all of them in one stretch.
        assert_eq!(shown_charts(8, 5, &[3, 5]), [1, 2, 3, 4, 5]);
        assert_eq!(shown_charts(8, 5, &[3, 7]), [3, 4, 5, 6, 7]);
        // Too far apart for that.
        assert_eq!(shown_charts(8, 5, &[0, 6, 7]), [0, 1, 2, 6, 7]);
        assert_eq!(shown_charts(8, 5, &[0, 2, 5, 7]), [0, 1, 2, 5, 7]);
    }

    #[test]
    fn rows_grade_cleared_charts_only() {
        use stepcraft_config::{PlayStyle, Profile, Score};
        let key = |song: &str, difficulty: &str| ScoreKey {
            song: song.into(),
            style: "dance-single".into(),
            difficulty: difficulty.into(),
            rate_mod: false,
            speed: SpeedTier::Any,
            side: Some(PlayStyle::Pad),
            steps: String::new(),
        };
        let score = Score {
            percent: 91.0,
            perfect: 90,
            great: 10,
            grade: "AA".into(),
            speed_mod: Some("C450".into()),
            ..Score::default()
        };
        let mut p = Profile::default();
        p.record_score("Lee", key("a", "Hard"), score.clone());
        let missed = Score {
            miss: 1,
            ..score.clone()
        };
        p.record_score("Lee", key("a", "Medium"), missed);
        let failed = Score {
            failed: true,
            ..score.clone()
        };
        p.record_score("Lee", key("b", "Hard"), failed);
        let slowed = ScoreKey {
            rate_mod: true,
            ..key("c", "Hard")
        };
        p.record_score("Lee", slowed, score.clone());
        let edited = ScoreKey {
            steps: "old".into(),
            ..key("e", "Hard")
        };
        p.record_score("Lee", edited, score.clone());
        p.record_score("Kids", key("d", "Hard"), score);
        let lee = Launcher::new("Lee", stepcraft_config::SpeedMod::C(450), 7, 9, 11);
        let badges_of = |p: &Profile, who: &Launcher, style: &str| {
            super::badges_of(p, who, style, |k| k.steps != "old")
        };
        let b = badges_of(&p, &lee, "dance-single");
        let keys = lee.on(PlayStyle::Keyboard);
        assert!(badges_of(&p, &keys, "dance-single").is_empty());
        assert_eq!(
            b.len(),
            1,
            "no fails, other speeds, other players or old steps"
        );
        let of = |d: &str| {
            b["a"]
                .iter()
                .find(|(k, _)| k == d)
                .map(|(_, b)| b.full_combo)
        };
        assert_eq!(of("Hard"), Some(true));
        assert_eq!(of("Medium"), Some(false));
        assert!(badges_of(&p, &lee, "dance-double").is_empty());
    }

    #[test]
    fn saved_percent_as_the_in_game_score() {
        assert_eq!(points(83.52), "835,200");
        assert_eq!(points(100.0), "1,000,000");
        assert_eq!(points(0.0), "0");
    }
}
