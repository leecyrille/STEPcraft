//! The standalone visualizer: projectM full screen, listening to the
//! computer's sound instead of a song (`stepcraft visualizer`, which the
//! tiny `stepcraft-visualizer` launcher starts, so it adds almost nothing
//! to the download).
//!
//! As Lee described it (Dec 2026):
//! - Before it starts it asks what to listen to: outputs (what the
//!   speakers play), inputs (microphones, line in), any mix of devices, or
//!   everything. "Remember" skips the question next time
//!   (`visualizer_app.remember` / `.sources` in the machine settings).
//! - Esc closes it.
//! - Moving the mouse more than 10% of the screen width within 5 seconds
//!   shows a bar with the sound source menu, the visual (preset) menu with
//!   Random at the top, and a close button. It hides again 10 seconds after
//!   the mouse stops.

use std::collections::VecDeque;
use std::path::PathBuf;

use anyhow::{anyhow, Context, Result};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Keycode;
use sdl3::mouse::{MouseButton, MouseWheelDirection};
use serde_json::json;
use stepcraft_audio::capture::{list_sources, Capture, CaptureSource, SourceKind, OUTPUT_LOOPBACK};
use stepcraft_audio::PcmTap;
use stepcraft_config::ConfigStore;
use stepcraft_render::{Align, Color, Frame, Rect, RenderConfig, Renderer};

use crate::app::{load_fonts, sdl_seconds, set_window_icon, to_canvas};
use crate::theme::{pal, Fonts, H, W};
use crate::ui;
use crate::visualizer::{self, presets, Visualizer, Want};

/// Mouse travel that shows the bar: this share of the screen width...
const SHOW_DISTANCE: f32 = 0.10;
/// ...within this many seconds.
const SHOW_WINDOW_S: f64 = 5.0;
/// The bar hides this long after the mouse stops.
const HIDE_AFTER_S: f64 = 10.0;
/// Rows in the visual (preset) menu.
const MENU_ROWS: usize = 14;

/// A sound choice as stored in `visualizer_app.sources`.
const EVERYTHING: &str = "everything";
const OUTPUTS: &str = "outputs";
const INPUTS: &str = "inputs";

fn token(s: &CaptureSource) -> String {
    match s.kind {
        SourceKind::Output => format!("output:{}", s.id),
        SourceKind::Input => format!("input:{}", s.id),
    }
}

/// The devices the tokens stand for.
fn resolve(tokens: &[String], sources: &[CaptureSource]) -> Vec<(SourceKind, String)> {
    sources
        .iter()
        .filter(|s| {
            tokens.iter().any(|t| match t.as_str() {
                EVERYTHING => true,
                OUTPUTS => s.kind == SourceKind::Output,
                INPUTS => s.kind == SourceKind::Input,
                other => other == token(s),
            })
        })
        .map(|s| (s.kind, s.id.clone()))
        .collect()
}

/// The default choice: what the speakers play where that works.
fn default_tokens() -> Vec<String> {
    vec![if OUTPUT_LOOPBACK { OUTPUTS } else { INPUTS }.to_string()]
}

/// "Everything", "All outputs", "Speakers (Realtek)", "2 devices".
fn summary(tokens: &[String], sources: &[CaptureSource]) -> String {
    match tokens {
        [t] if t == EVERYTHING => "Everything".into(),
        [t] if t == OUTPUTS => "All outputs".into(),
        [t] if t == INPUTS => "All inputs".into(),
        [t] => sources
            .iter()
            .find(|s| token(s) == *t)
            .map_or_else(|| "Not connected".into(), |s| s.name.clone()),
        many => format!("{} devices", many.len()),
    }
}

/// One line of the source list (the picker and the Sound menu).
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    /// "everything" / "outputs" / "inputs": picks just that.
    Group(&'static str, &'static str),
    Header(&'static str),
    /// A device (index into the sources): toggles it.
    Device(usize),
}

fn entries(sources: &[CaptureSource]) -> Vec<Entry> {
    let mut e = vec![Entry::Group(
        EVERYTHING,
        "Everything (every output and input)",
    )];
    if OUTPUT_LOOPBACK {
        e.push(Entry::Group(
            OUTPUTS,
            "What your speakers play (all outputs)",
        ));
    }
    e.push(Entry::Group(INPUTS, "Microphones and line in (all inputs)"));
    for (kind, header) in [
        (SourceKind::Output, "Outputs"),
        (SourceKind::Input, "Inputs"),
    ] {
        let idx: Vec<usize> = (0..sources.len())
            .filter(|i| sources[*i].kind == kind)
            .collect();
        if !idx.is_empty() {
            e.push(Entry::Header(header));
            e.extend(idx.into_iter().map(Entry::Device));
        }
    }
    e
}

/// Applies a click on `entry` to the choice.
fn toggle(tokens: &mut Vec<String>, entry: &Entry, sources: &[CaptureSource]) {
    match entry {
        Entry::Group(t, _) => *tokens = vec![(*t).to_string()],
        Entry::Device(i) => {
            let t = token(&sources[*i]);
            tokens.retain(|x| x != EVERYTHING && x != OUTPUTS && x != INPUTS);
            if let Some(pos) = tokens.iter().position(|x| *x == t) {
                tokens.remove(pos);
            } else {
                tokens.push(t);
            }
            if tokens.is_empty() {
                *tokens = default_tokens();
            }
        }
        Entry::Header(_) => {}
    }
}

fn selected(tokens: &[String], entry: &Entry, sources: &[CaptureSource]) -> bool {
    match entry {
        Entry::Group(t, _) => tokens.len() == 1 && tokens[0] == *t,
        Entry::Device(i) => tokens.contains(&token(&sources[*i])),
        Entry::Header(_) => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Menu {
    Sound,
    Visual,
}

struct State {
    sources: Vec<CaptureSource>,
    tokens: Vec<String>,
    remember: bool,
    /// The source picker is up (before starting).
    picking: bool,
    /// Picker keyboard focus: an entry, then Remember, then Start.
    focus: usize,
    capture: Option<Capture>,
    tap: PcmTap,
    /// Recent mouse travel: (time, canvas px).
    travel: VecDeque<(f64, f32)>,
    bar_until: f64,
    menu: Option<Menu>,
    /// Visual menu: preset paths below the preset folders, and the scroll.
    presets: Vec<String>,
    scroll: usize,
    locked: Option<String>,
    pointer: Option<[f32; 2]>,
}

impl State {
    fn start_capture(&mut self) {
        self.capture = None;
        let want = resolve(&self.tokens, &self.sources);
        let cap = Capture::start(&want);
        log::info!(
            "visualizer: listening to {} of {} sources ({})",
            cap.running(),
            want.len(),
            summary(&self.tokens, &self.sources)
        );
        self.tap = cap.tap();
        self.capture = Some(cap);
    }

    fn save(&self, store: &mut ConfigStore) {
        let r = store
            .set("settings.visualizer_app.remember", json!(self.remember))
            .and_then(|_| store.set("settings.visualizer_app.sources", json!(self.tokens)));
        if let Err(e) = r {
            log::warn!("visualizer: saving the source choice: {e}");
        }
    }

    fn bar_shown(&self, now: f64) -> bool {
        !self.picking && (now < self.bar_until || self.menu.is_some())
    }

    /// Mouse moved `d` canvas pixels.
    fn moved(&mut self, now: f64, d: f32) {
        self.travel.push_back((now, d));
        while self
            .travel
            .front()
            .is_some_and(|(t, _)| now - t > SHOW_WINDOW_S)
        {
            self.travel.pop_front();
        }
        let total: f32 = self.travel.iter().map(|(_, d)| d).sum();
        if total > SHOW_DISTANCE * W || now < self.bar_until {
            self.bar_until = now + HIDE_AFTER_S;
        }
    }
}

// ---- layout ---------------------------------------------------------------------------

const PICK_W: f32 = 1040.0;

fn pick_row_h(n: usize) -> f32 {
    // Room for the title, the rows, Remember and Start.
    ((H - 420.0) / n.max(1) as f32).clamp(30.0, 54.0)
}

fn pick_rows(entries: &[Entry]) -> (Vec<Rect>, Rect, Rect) {
    let rh = pick_row_h(entries.len());
    let total = rh * entries.len() as f32 + 250.0;
    let top = (H - total) * 0.5 + 110.0;
    let x = (W - PICK_W) * 0.5 + 50.0;
    let rows = (0..entries.len())
        .map(|i| Rect::new(x, top + i as f32 * rh, PICK_W - 100.0, rh))
        .collect();
    let after = top + entries.len() as f32 * rh + 20.0;
    let remember = Rect::new(x, after, PICK_W - 100.0, 50.0);
    let start = Rect::new(W * 0.5 - 160.0, after + 74.0, 320.0, 70.0);
    (rows, remember, start)
}

const BAR: Rect = Rect {
    x: 40.0,
    y: 30.0,
    w: W - 80.0,
    h: 84.0,
};

fn sound_button() -> Rect {
    Rect::new(BAR.x + 16.0, BAR.y + 12.0, 760.0, 60.0)
}

fn visual_button() -> Rect {
    Rect::new(BAR.x + 792.0, BAR.y + 12.0, 860.0, 60.0)
}

fn close_button() -> Rect {
    Rect::new(BAR.x + BAR.w - 76.0, BAR.y + 12.0, 60.0, 60.0)
}

fn sound_rows(n: usize) -> Vec<Rect> {
    let b = sound_button();
    (0..n)
        .map(|i| Rect::new(b.x, b.y + b.h + 16.0 + i as f32 * 50.0, b.w, 50.0))
        .collect()
}

/// The visual menu's rows: Random plus up to `MENU_ROWS - 1` presets.
fn visual_rows(presets: usize) -> Vec<Rect> {
    let b = visual_button();
    (0..MENU_ROWS.min(presets + 1))
        .map(|i| Rect::new(b.x, b.y + b.h + 16.0 + i as f32 * 50.0, b.w, 50.0))
        .collect()
}

/// "Fractal/Nested Dancer/custom9.milk" -> ("custom9", "Fractal / Nested Dancer").
fn preset_label(rel: &str) -> (String, String) {
    let rel = rel.trim_end_matches(".milk");
    let mut parts: Vec<&str> = rel.split('/').collect();
    let name = parts.pop().unwrap_or(rel).to_string();
    // Drop the pack folder ("cream-of-the-crop") when there's more.
    if parts.len() > 1 {
        parts.remove(0);
    }
    (name, parts.join(" / "))
}

fn fit(frame: &Frame<'_>, font: stepcraft_render::FontId, text: &str, px: f32, w: f32) -> String {
    if frame.measure_text(font, text, px)[0] <= w {
        return text.to_string();
    }
    let mut s: String = text.to_string();
    while !s.is_empty() && frame.measure_text(font, &format!("{s}\u{2026}"), px)[0] > w {
        s.pop();
    }
    format!("{s}\u{2026}")
}

// ---- drawing --------------------------------------------------------------------------

fn draw_check(frame: &mut Frame<'_>, r: Rect, on: bool, round: bool) {
    let s = 26.0;
    let b = Rect::new(r.x + 8.0, r.y + (r.h - s) * 0.5, s, s);
    let radius = if round { s * 0.5 } else { 6.0 };
    frame.round_border(b, radius, 2.5, if on { pal().accent } else { pal().label });
    if on {
        frame.round_rect(ui::inset(b, 6.0), radius - 6.0, pal().accent);
    }
}

fn draw_picker(st: &State, fonts: &Fonts, frame: &mut Frame<'_>) {
    let list = entries(&st.sources);
    let (rows, remember, start) = pick_rows(&list);
    let top = rows.first().map_or(H * 0.5, |r| r.y);
    let card = Rect::new(
        (W - PICK_W) * 0.5,
        top - 130.0,
        PICK_W,
        start.y + start.h + 66.0 - (top - 130.0),
    );
    ui::card(frame, card, 32.0, pal().card, pal().accent, 3.0);
    ui::label(
        frame,
        fonts.bold,
        "StepStream Visualizer",
        W * 0.5,
        top - 82.0,
        44.0,
        pal().text,
        Align::Center,
    );
    ui::label(
        frame,
        fonts.body,
        "What should it listen to?",
        W * 0.5,
        top - 36.0,
        24.0,
        pal().label,
        Align::Center,
    );
    let rh = pick_row_h(list.len());
    let px = (rh * 0.46).clamp(16.0, 24.0);
    for (i, (e, r)) in list.iter().zip(&rows).enumerate() {
        let hot = ui::hit(st.pointer, *r) || st.focus == i;
        if hot && !matches!(e, Entry::Header(_)) {
            frame.round_rect(*r, 10.0, pal().card_selected);
        }
        match e {
            Entry::Header(h) => ui::label(
                frame,
                fonts.bold,
                h,
                r.x + 8.0,
                r.y + r.h * 0.62,
                px * 0.8,
                pal().label,
                Align::Left,
            ),
            Entry::Group(_, label) => {
                draw_check(frame, *r, selected(&st.tokens, e, &st.sources), true);
                ui::label(
                    frame,
                    fonts.semi,
                    label,
                    r.x + 48.0,
                    r.y + r.h * 0.5,
                    px,
                    pal().text,
                    Align::Left,
                );
            }
            Entry::Device(d) => {
                let s = &st.sources[*d];
                draw_check(frame, *r, selected(&st.tokens, e, &st.sources), false);
                let name = if s.is_default {
                    format!("{} (default)", s.name)
                } else {
                    s.name.clone()
                };
                let name = fit(frame, fonts.body, &name, px, r.w - 60.0);
                ui::label(
                    frame,
                    fonts.body,
                    &name,
                    r.x + 48.0,
                    r.y + r.h * 0.5,
                    px,
                    pal().text,
                    Align::Left,
                );
            }
        }
    }
    let hot = ui::hit(st.pointer, remember) || st.focus == list.len();
    if hot {
        frame.round_rect(remember, 10.0, pal().card_selected);
    }
    draw_check(frame, remember, st.remember, false);
    ui::label(
        frame,
        fonts.body,
        "Remember this and start straight away next time",
        remember.x + 48.0,
        remember.y + remember.h * 0.5,
        22.0,
        pal().text,
        Align::Left,
    );
    ui::text_button(
        frame,
        fonts,
        start,
        "Start",
        30.0,
        true,
        st.focus == list.len() + 1,
        ui::hit(st.pointer, start),
    );
    ui::label(
        frame,
        fonts.body,
        "Esc closes \u{b7} move the mouse later to change the sound or the visual",
        W * 0.5,
        start.y + start.h + 22.0,
        18.0,
        pal().label,
        Align::Center,
    );
}

fn draw_bar(st: &State, current: Option<&str>, fonts: &Fonts, frame: &mut Frame<'_>) {
    ui::card(
        frame,
        BAR,
        24.0,
        pal().card.with_alpha(0.9),
        pal().accent.with_alpha(0.7),
        2.0,
    );
    let button = |frame: &mut Frame<'_>, r: Rect, label: &str, value: &str, open: bool| {
        let hot = ui::hit(st.pointer, r) || open;
        frame.round_rect(
            r,
            14.0,
            if hot {
                pal().card_selected
            } else {
                pal().menu_background
            },
        );
        ui::label(
            frame,
            fonts.bold,
            label,
            r.x + 20.0,
            r.y + r.h * 0.5,
            20.0,
            pal().label,
            Align::Left,
        );
        let lw = frame.measure_text(fonts.bold, label, 20.0)[0] + 32.0;
        let v = fit(frame, fonts.semi, value, 22.0, r.w - lw - 60.0);
        ui::label(
            frame,
            fonts.semi,
            &v,
            r.x + lw,
            r.y + r.h * 0.5,
            22.0,
            pal().text,
            Align::Left,
        );
        ui::chevron(
            frame,
            [r.x + r.w - 28.0, r.y + r.h * 0.5],
            12.0,
            ui::Dir::Down,
            pal().text,
            3.0,
        );
    };
    button(
        frame,
        sound_button(),
        "SOUND",
        &summary(&st.tokens, &st.sources),
        st.menu == Some(Menu::Sound),
    );
    let visual = match (&st.locked, current) {
        (Some(rel), _) => preset_label(rel).0,
        (None, Some(rel)) => format!("Random \u{b7} {}", preset_label(rel).0),
        (None, None) => "Random".into(),
    };
    button(
        frame,
        visual_button(),
        "VISUAL",
        &visual,
        st.menu == Some(Menu::Visual),
    );
    let c = close_button();
    let hot = ui::hit(st.pointer, c);
    frame.round_rect(
        c,
        14.0,
        if hot {
            pal().judgment_miss
        } else {
            pal().menu_background
        },
    );
    ui::cross(
        frame,
        [c.x + c.w * 0.5, c.y + c.h * 0.5],
        26.0,
        4.0,
        pal().text,
    );

    match st.menu {
        Some(Menu::Sound) => {
            let list = entries(&st.sources);
            let rows = sound_rows(list.len());
            if let (Some(first), Some(last)) = (rows.first(), rows.last()) {
                let panel = Rect::new(
                    first.x - 8.0,
                    first.y - 8.0,
                    first.w + 16.0,
                    last.y + last.h - first.y + 16.0,
                );
                ui::card(frame, panel, 16.0, pal().card, pal().border_strong, 1.5);
            }
            for (e, r) in list.iter().zip(&rows) {
                if !matches!(e, Entry::Header(_)) && ui::hit(st.pointer, *r) {
                    frame.round_rect(*r, 10.0, pal().card_selected);
                }
                let (text, font, color) = match e {
                    Entry::Header(h) => ((*h).to_string(), fonts.bold, pal().label),
                    Entry::Group(_, l) => ((*l).to_string(), fonts.semi, pal().text),
                    Entry::Device(d) => (st.sources[*d].name.clone(), fonts.body, pal().text),
                };
                if !matches!(e, Entry::Header(_)) {
                    draw_check(
                        frame,
                        *r,
                        selected(&st.tokens, e, &st.sources),
                        matches!(e, Entry::Group(..)),
                    );
                }
                let text = fit(frame, font, &text, 20.0, r.w - 60.0);
                ui::label(
                    frame,
                    font,
                    &text,
                    r.x + 48.0,
                    r.y + r.h * 0.5,
                    20.0,
                    color,
                    Align::Left,
                );
            }
        }
        Some(Menu::Visual) => {
            let rows = visual_rows(st.presets.len());
            let first = rows[0];
            let last = rows[rows.len() - 1];
            let panel = Rect::new(
                first.x - 8.0,
                first.y - 8.0,
                first.w + 16.0,
                last.y + last.h - first.y + 16.0,
            );
            ui::card(frame, panel, 16.0, pal().card, pal().border_strong, 1.5);
            // Row 0 is Random; the presets follow, scrolled.
            for (i, r) in rows.iter().enumerate() {
                let item = if i == 0 {
                    None
                } else {
                    Some(st.scroll + i - 1)
                };
                let (name, folder, on) = match item {
                    None => (
                        "Random (a new one every so often)".to_string(),
                        String::new(),
                        st.locked.is_none(),
                    ),
                    Some(p) => match st.presets.get(p) {
                        Some(rel) => {
                            let (n, f) = preset_label(rel);
                            (n, f, st.locked.as_deref() == Some(rel.as_str()))
                        }
                        None => continue,
                    },
                };
                if ui::hit(st.pointer, *r) {
                    frame.round_rect(*r, 10.0, pal().card_selected);
                }
                draw_check(frame, *r, on, true);
                let fw = if folder.is_empty() { 0.0 } else { 300.0 };
                let name = fit(frame, fonts.semi, &name, 20.0, r.w - 70.0 - fw);
                ui::label(
                    frame,
                    fonts.semi,
                    &name,
                    r.x + 48.0,
                    r.y + r.h * 0.5,
                    20.0,
                    pal().text,
                    Align::Left,
                );
                if !folder.is_empty() {
                    let folder = fit(frame, fonts.body, &folder, 16.0, fw - 16.0);
                    ui::label(
                        frame,
                        fonts.body,
                        &folder,
                        r.x + r.w - 12.0,
                        r.y + r.h * 0.5,
                        16.0,
                        pal().label,
                        Align::Right,
                    );
                }
            }
            // Scroll position.
            if st.presets.len() < MENU_ROWS {
                return;
            }
            let n = st.presets.len().max(1) as f32;
            let track = Rect::new(
                panel.x + panel.w - 6.0,
                first.y,
                4.0,
                last.y + last.h - first.y,
            );
            let h = (track.h * (MENU_ROWS as f32 / n)).clamp(24.0, track.h);
            let y = track.y
                + (track.h - h) * (st.scroll as f32 / (n - MENU_ROWS as f32 + 1.0).max(1.0));
            frame.round_rect(Rect::new(track.x, y, track.w, h), 2.0, pal().label);
        }
        None => {}
    }
}

// ---- input ----------------------------------------------------------------------------

/// What a click did.
enum Clicked {
    Nothing,
    Start,
    Close,
}

fn click(st: &mut State, store: &mut ConfigStore, vis: &mut Visualizer, p: [f32; 2]) -> Clicked {
    if st.picking {
        let list = entries(&st.sources);
        let (rows, remember, start) = pick_rows(&list);
        if let Some(i) = rows.iter().position(|r| r.contains(p)) {
            toggle(&mut st.tokens, &list[i], &st.sources);
            st.focus = i;
        } else if remember.contains(p) {
            st.remember = !st.remember;
        } else if start.contains(p) {
            return Clicked::Start;
        }
        return Clicked::Nothing;
    }
    if !st.bar_shown(sdl_seconds()) {
        return Clicked::Nothing;
    }
    match st.menu {
        Some(Menu::Sound) => {
            let list = entries(&st.sources);
            if let Some(i) = sound_rows(list.len()).iter().position(|r| r.contains(p)) {
                toggle(&mut st.tokens, &list[i], &st.sources);
                st.start_capture();
                if st.remember {
                    st.save(store);
                }
                return Clicked::Nothing;
            }
        }
        Some(Menu::Visual) => {
            if let Some(i) = visual_rows(st.presets.len())
                .iter()
                .position(|r| r.contains(p))
            {
                st.locked = if i == 0 {
                    None
                } else {
                    st.presets.get(st.scroll + i - 1).cloned()
                };
                vis.lock_preset(st.locked.clone());
                st.menu = None;
                return Clicked::Nothing;
            }
        }
        None => {}
    }
    if close_button().contains(p) {
        return Clicked::Close;
    }
    let was = st.menu;
    st.menu = None;
    if sound_button().contains(p) && was != Some(Menu::Sound) {
        st.menu = Some(Menu::Sound);
    } else if visual_button().contains(p) && was != Some(Menu::Visual) {
        if st.presets.is_empty() {
            let dirs = presets::preset_dirs(store.dir());
            st.presets = presets::scan(&dirs, store.settings().video.visualizer_presets)
                .into_iter()
                .map(|p| p.rel)
                .collect();
            st.presets.sort_by_key(|r| r.to_lowercase());
        }
        // Open at the preset showing.
        if let Some(cur) = st.locked.clone().or_else(|| vis.current_preset()) {
            if let Some(i) = st.presets.iter().position(|r| *r == cur) {
                st.scroll = i.saturating_sub(MENU_ROWS / 2);
            }
        }
        st.menu = Some(Menu::Visual);
    }
    Clicked::Nothing
}

fn scroll(st: &mut State, rows: f32) {
    if st.menu != Some(Menu::Visual) {
        return;
    }
    let max = (st.presets.len() + 1).saturating_sub(MENU_ROWS);
    let next = (st.scroll as f32 - rows * 3.0).round();
    st.scroll = (next.max(0.0) as usize).min(max);
}

/// Picker keys: Up / Down move, Space / Enter pick, Enter on Start starts.
fn picker_key(st: &mut State, key: Keycode) -> bool {
    let list = entries(&st.sources);
    let last = list.len() + 1;
    let focusable = |i: usize| i >= list.len() || !matches!(list[i], Entry::Header(_));
    match key {
        Keycode::Up => {
            let mut i = st.focus;
            while i > 0 {
                i -= 1;
                if focusable(i) {
                    st.focus = i;
                    break;
                }
            }
        }
        Keycode::Down | Keycode::Tab => {
            let mut i = st.focus;
            while i < last {
                i += 1;
                if focusable(i) {
                    st.focus = i;
                    break;
                }
            }
        }
        Keycode::Space | Keycode::Return | Keycode::KpEnter => {
            if st.focus < list.len() {
                toggle(&mut st.tokens, &list[st.focus], &st.sources);
            } else if st.focus == list.len() {
                st.remember = !st.remember;
            } else {
                return true;
            }
        }
        _ => {}
    }
    false
}

// ---- run ------------------------------------------------------------------------------

/// Options from the command line.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub config_dir: Option<PathBuf>,
    /// Show the source picker even when a choice is remembered.
    pub pick: bool,
    pub windowed: bool,
    /// Close after this many seconds (tests).
    pub quit_after: Option<f64>,
    /// Screenshots: (seconds after start, PNG path) (tests, docs).
    pub shots: Vec<(f64, PathBuf)>,
    /// Open with the bar up: "bar", "sound" or "visual" (tests, docs).
    pub demo: Option<String>,
}

pub fn run(opts: Options) -> Result<()> {
    let mut store = crate::cli::open_store(opts.config_dir.as_ref())?;
    let sdl = sdl3::init().map_err(|e| anyhow!("SDL init: {e}"))?;
    let video = sdl.video().map_err(|e| anyhow!("SDL video: {e}"))?;
    let mut window = video
        .window("StepStream Visualizer", 1280, 720)
        .position_centered()
        .resizable()
        .high_pixel_density()
        .build()
        .context("creating window")?;
    set_window_icon(&mut window);
    if !opts.windowed {
        if let Err(e) = window.set_fullscreen(true) {
            log::warn!("fullscreen: {e}");
        }
    }
    let (pw, ph) = window.size_in_pixels();
    let rcfg = RenderConfig {
        vsync: true,
        clear_color: Color::BLACK,
        ..RenderConfig::default()
    };
    // SAFETY: `window` is declared before `renderer` and outlives it; the
    // renderer is dropped first at the end of this function.
    let mut renderer =
        unsafe { Renderer::new_from_raw(&window, [pw, ph], rcfg) }.context("creating renderer")?;
    let fonts = load_fonts(&mut renderer, store.dir(), &store.settings().theme.fonts)?;
    crate::theme::apply(&store.settings().theme);

    let saved = store.machine().visualizer_app;
    let sources = list_sources();
    for s in &sources {
        log::info!(
            "visualizer: source {:?} {}{}",
            s.kind,
            s.name,
            if s.is_default { " (default)" } else { "" }
        );
    }
    let tokens = if saved.sources.is_empty() {
        default_tokens()
    } else {
        saved.sources.clone()
    };
    let picking = opts.pick || !saved.remember || resolve(&tokens, &sources).is_empty();
    let mut st = State {
        sources,
        tokens,
        remember: saved.remember,
        picking,
        focus: 0,
        capture: None,
        tap: PcmTap::silent(),
        travel: VecDeque::new(),
        bar_until: 0.0,
        menu: None,
        presets: Vec::new(),
        scroll: 0,
        locked: None,
        pointer: None,
    };
    if !st.picking {
        st.start_capture();
    }
    let mut vis = Visualizer::new(Some(video.clone()));
    let mouse_util = sdl.mouse();
    let mut events = sdl.event_pump().map_err(|e| anyhow!("SDL events: {e}"))?;
    let t0 = sdl_seconds();
    let mut want = Want::standalone(&store);
    let mut last_want = t0;
    let mut last_pos: Option<[f32; 2]> = None;
    let mut cursor_shown = true;
    let mut shots = opts.shots.clone();
    shots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut shot_pending: Option<PathBuf> = None;
    if let Some(demo) = opts.demo.as_deref() {
        if st.picking {
            st.picking = false;
            st.start_capture();
        }
        st.bar_until = f64::INFINITY;
        let p = match demo {
            "sound" => Some(sound_button()),
            "visual" => Some(visual_button()),
            _ => None,
        };
        if let Some(r) = p {
            click(&mut st, &mut store, &mut vis, [r.x + 10.0, r.y + 10.0]);
        }
    }

    'main: loop {
        let now = sdl_seconds();
        if opts.quit_after.is_some_and(|q| now - t0 >= q) && shot_pending.is_none() {
            break;
        }
        if shot_pending.is_none() && shots.first().is_some_and(|(t, _)| now - t0 >= *t) {
            shot_pending = Some(shots.remove(0).1);
            renderer.request_screen_screenshot();
        }
        for ev in events.poll_iter() {
            match &ev {
                Event::Quit { .. } => break 'main,
                Event::Window { window_id, .. } if *window_id != window.id() => {}
                Event::Window {
                    win_event: WindowEvent::PixelSizeChanged(w, h),
                    ..
                } => renderer.resize((*w).max(0) as u32, (*h).max(0) as u32),
                Event::KeyDown {
                    keycode: Some(k),
                    repeat,
                    ..
                } => {
                    if *k == Keycode::Escape {
                        if st.menu.is_some() {
                            st.menu = None;
                        } else {
                            break 'main;
                        }
                    } else if st.picking && !repeat && picker_key(&mut st, *k) {
                        st.picking = false;
                        st.save(&mut store);
                        st.start_capture();
                    }
                }
                Event::MouseMotion { x, y, .. } => {
                    let p = to_canvas(&window, &renderer, *x, *y);
                    if let Some(prev) = last_pos {
                        let d = ((p[0] - prev[0]).powi(2) + (p[1] - prev[1]).powi(2)).sqrt();
                        st.moved(now, d);
                    }
                    last_pos = Some(p);
                    st.pointer = Some(p);
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    let p = to_canvas(&window, &renderer, *x, *y);
                    st.pointer = Some(p);
                    match click(&mut st, &mut store, &mut vis, p) {
                        Clicked::Close => break 'main,
                        Clicked::Start => {
                            st.picking = false;
                            st.save(&mut store);
                            st.start_capture();
                        }
                        Clicked::Nothing => {}
                    }
                    if st.bar_shown(now) {
                        st.bar_until = now + HIDE_AFTER_S;
                    }
                }
                Event::MouseWheel { y, direction, .. } => {
                    let sign = if matches!(direction, MouseWheelDirection::Flipped) {
                        -1.0
                    } else {
                        1.0
                    };
                    scroll(&mut st, y * sign);
                    if st.bar_shown(now) {
                        st.bar_until = now + HIDE_AFTER_S;
                    }
                }
                _ => {}
            }
        }
        if !st.bar_shown(now) {
            st.menu = None;
        }
        let show_cursor = st.picking || st.bar_shown(now);
        if show_cursor != cursor_shown {
            mouse_util.show_cursor(show_cursor);
            cursor_shown = show_cursor;
        }
        if !show_cursor {
            st.pointer = None;
        }

        if now - last_want >= 1.0 {
            last_want = now;
            want = Want::standalone(&store);
            let hz = window
                .get_display()
                .ok()
                .and_then(|d| d.get_mode().ok())
                .map(|m| m.refresh_rate)
                .filter(|r| *r > 0.0);
            vis.set_display(hz, window.size_in_pixels().1);
        }
        if !st.picking {
            vis.update(&want, &mut renderer, &st.tap, now);
        }
        vis.after_frame();

        let mut frame = renderer.begin_frame();
        if st.picking {
            ui::visualizer_lines(&mut frame, [W * 0.5, H * 0.5], 1.0, [H * 0.3, H * 0.7]);
            draw_picker(&st, &fonts, &mut frame);
        } else {
            match vis.texture(now) {
                Some((tex, size)) => visualizer::draw_frame(&mut frame, tex, size, 1.0),
                None => {
                    ui::visualizer_lines(&mut frame, [W * 0.5, H * 0.5], 1.0, [H * 0.3, H * 0.7])
                }
            }
            if st.bar_shown(now) {
                let current = vis.current_preset();
                draw_bar(&st, current.as_deref(), &fonts, &mut frame);
            }
        }
        if let Err(e) = frame.end() {
            log::warn!("frame: {e}");
        }
        if let Some(img) = renderer.take_screenshot() {
            if let Some(path) = shot_pending.take() {
                match img.save_png(&path) {
                    Ok(()) => log::info!("screenshot saved to {}", path.display()),
                    Err(e) => log::warn!("screenshot {}: {e}", path.display()),
                }
            }
        }
    }
    drop(vis);
    drop(st);
    drop(renderer);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(kind: SourceKind, id: &str) -> CaptureSource {
        CaptureSource {
            kind,
            id: id.into(),
            name: id.to_uppercase(),
            is_default: false,
        }
    }

    #[test]
    fn choices_resolve_to_devices() {
        let s = vec![
            src(SourceKind::Output, "spk"),
            src(SourceKind::Output, "hdmi"),
            src(SourceKind::Input, "mic"),
        ];
        assert_eq!(resolve(&[EVERYTHING.into()], &s).len(), 3);
        assert_eq!(resolve(&[OUTPUTS.into()], &s).len(), 2);
        assert_eq!(
            resolve(&[INPUTS.into()], &s),
            vec![(SourceKind::Input, "mic".to_string())]
        );
        // Devices toggle on top of each other and replace a group.
        let mut t = vec![EVERYTHING.to_string()];
        toggle(&mut t, &Entry::Device(2), &s);
        assert_eq!(t, vec!["input:mic".to_string()]);
        toggle(&mut t, &Entry::Device(0), &s);
        assert_eq!(resolve(&t, &s).len(), 2);
        assert_eq!(summary(&t, &s), "2 devices");
        toggle(&mut t, &Entry::Device(0), &s);
        toggle(&mut t, &Entry::Device(2), &s);
        assert_eq!(t, default_tokens(), "nothing left: back to the default");
        toggle(&mut t, &Entry::Group(INPUTS, ""), &s);
        assert_eq!(summary(&t, &s), "All inputs");
    }

    #[test]
    fn mouse_travel_shows_the_bar() {
        let mut st = State {
            sources: Vec::new(),
            tokens: default_tokens(),
            remember: false,
            picking: false,
            focus: 0,
            capture: None,
            tap: PcmTap::silent(),
            travel: VecDeque::new(),
            bar_until: 0.0,
            menu: None,
            presets: Vec::new(),
            scroll: 0,
            locked: None,
            pointer: None,
        };
        // 150 px over 6 s: never 10% of the width within 5 s.
        for i in 0..6 {
            st.moved(100.0 + f64::from(i), 25.0);
        }
        assert!(!st.bar_shown(106.0));
        // 200 px within a second.
        st.moved(107.0, 120.0);
        st.moved(107.5, 80.0);
        assert!(st.bar_shown(107.5));
        assert!(st.bar_shown(117.0));
        assert!(!st.bar_shown(117.6), "hides 10 s after the mouse stops");
        assert_eq!(
            preset_label("cream-of-the-crop/Fractal/Nested Dancer/custom9.milk"),
            ("custom9".to_string(), "Fractal / Nested Dancer".to_string())
        );
    }
}
