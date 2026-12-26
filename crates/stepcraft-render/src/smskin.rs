//! Reading StepMania 5 / ITGmania / OutFox `dance` note skin folders
//! **without running Lua**.
//!
//! A note skin folder holds textures, a `metrics.ini`, MilkShape ASCII
//! models (`*.txt`), `[AnimatedTexture]` inis and small Lua files that
//! build actors. StepMania finds a skin part ("element") like this, and so
//! does [`SkinChain::element`]:
//!
//! 1. `NoteSkin.lua` may blank the element (`ret.Blank`); heads are
//!    redirected to `Tap Note` by every common skin (the caller does that).
//! 2. Every column uses the `Down` art, rotated (`RedirTable`, `Rotate`).
//! 3. The folders of the skin, its `[Global] FallbackNoteSkin` chain, then
//!    `common` and `default` are searched for a file named `Down <Element>`
//!    (any letter case, followed only by hints such as `4x1`,
//!    `(doubleres)` or `(res 64x64)`), then for `Fallback <Element>`. The
//!    bundled Cyber skin is the last fallback (the game's default skin).
//! 4. A `.redir` file names another file; an image is a sprite (frame grid
//!    from the name, `doubleres` = half size); a `.txt` is a model; a
//!    `.lua` is read by a small parser that understands the usual
//!    `return Def.Sprite{Texture=...}` / `Def.Model{Meshes=...}` /
//!    `Def.ActorFrame{...}` / `NOTESKIN:LoadActor(...)` /
//!    `LoadActor(NOTESKIN:GetPath(...))` forms and their command strings
//!    (`cmd(...)`, `NOTESKIN:GetMetricA(...)`). A Lua file with logic
//!    (`function`, `if`, loops) is refused: the element then comes from the
//!    next folder in the chain and a warning is logged.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

// ---- ini ------------------------------------------------------------------------------------

/// A parsed ini file (`metrics.ini`, `[AnimatedTexture]`, `.sprite`):
/// section and key lookups ignore letter case.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ini {
    map: HashMap<(String, String), String>,
}

impl Ini {
    /// Parse ini text (`#`, `;` and `//` comment lines are skipped).
    pub fn parse(text: &str) -> Ini {
        let mut map = HashMap::new();
        let mut section = String::new();
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') || l.starts_with(';') || l.starts_with("//") {
                continue;
            }
            if let Some(s) = l.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = s.trim().to_ascii_lowercase();
                continue;
            }
            if let Some((k, v)) = l.split_once('=') {
                // Trailing `// comment` (seen in SM's default metrics).
                let v = v.split(" //").next().unwrap_or(v);
                map.insert(
                    (section.clone(), k.trim().to_ascii_lowercase()),
                    v.trim().to_string(),
                );
            }
        }
        Ini { map }
    }

    /// A value.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.map
            .get(&(section.to_ascii_lowercase(), key.to_ascii_lowercase()))
            .map(String::as_str)
    }
}

// ---- file names -------------------------------------------------------------------------------

fn paren_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\(([^)]*)\)").unwrap())
}

fn grid_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)(?:^|\s)(\d+)x(\d+)\s*$").unwrap())
}

/// What a texture's file name says about it (StepMania conventions).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TexHints {
    /// Frame grid columns (`4x1` → 4).
    pub cols: u32,
    /// Frame grid rows.
    pub rows: u32,
    /// `(doubleres)`: the art is drawn at twice its size on screen.
    pub doubleres: bool,
    /// `(res WxH)`: the whole texture's size on screen.
    pub res: Option<[u32; 2]>,
}

/// Read the frame grid and size hints from a file name
/// (`_Down Receptor Go 4x1 (doubleres).png` → 4x1, doubleres).
pub fn texture_hints(file_name: &str) -> TexHints {
    let stem = file_stem(file_name);
    let mut h = TexHints {
        cols: 1,
        rows: 1,
        doubleres: false,
        res: None,
    };
    for c in paren_re().captures_iter(stem) {
        let inner = c[1].trim().to_ascii_lowercase();
        if inner == "doubleres" {
            h.doubleres = true;
        } else if let Some(r) = inner.strip_prefix("res") {
            if let Some((w, hh)) = r.trim().split_once('x') {
                if let (Ok(w), Ok(hh)) = (w.trim().parse(), hh.trim().parse()) {
                    h.res = Some([w, hh]);
                }
            }
        }
    }
    let plain = paren_re().replace_all(stem, "");
    if let Some(c) = grid_re().captures(plain.trim_end()) {
        h.cols = c[1].parse::<u32>().unwrap_or(1).max(1);
        h.rows = c[2].parse::<u32>().unwrap_or(1).max(1);
    }
    h
}

impl TexHints {
    /// On-screen size of one frame for a texture `size` pixels big
    /// (StepMania units: 64 = one arrow).
    pub fn frame_size(&self, size: [u32; 2]) -> [f32; 2] {
        let full = match self.res {
            Some(r) => [r[0] as f32, r[1] as f32],
            None if self.doubleres => [size[0] as f32 * 0.5, size[1] as f32 * 0.5],
            None => [size[0] as f32, size[1] as f32],
        };
        [full[0] / self.cols as f32, full[1] / self.rows as f32]
    }
}

fn file_stem(name: &str) -> &str {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    }
}

fn extension(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rfind('.')
        .map(|i| base[i + 1..].to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether a file stem names `name`: equal (ignoring case), or `name`
/// followed only by size hints (`4x1`, `(doubleres)`...). So
/// `Down Tap Explosion Dim` matches `Down Tap Explosion Dim (doubleres)`
/// but not `Down Tap Explosion Dim W1`.
pub fn stem_matches(stem: &str, name: &str) -> bool {
    let (s, n) = (stem.to_lowercase(), name.trim().to_lowercase());
    if s == n {
        return true;
    }
    let Some(rest) = s.strip_prefix(&n) else {
        return false;
    };
    if !rest.starts_with(' ') && !rest.starts_with('(') {
        return false;
    }
    let plain = paren_re().replace_all(rest, "");
    let plain = plain.trim();
    plain.is_empty() || grid_re().is_match(plain) && plain.split_whitespace().count() == 1
}

/// Extensions a skin element can have, most preferred first.
const ELEMENT_EXTS: [&str; 10] = [
    "redir", "lua", "sprite", "png", "jpg", "jpeg", "gif", "bmp", "txt", "ini",
];

/// Image extensions (only PNG is decoded).
fn is_image(ext: &str) -> bool {
    matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "bmp")
}

// ---- actors -------------------------------------------------------------------------------------

/// Commands read from an actor's `InitCommand` (and similar): only what
/// changes how a still frame looks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cmds {
    /// Starts invisible (`diffusealpha,0` / `visible,false`): an overlay
    /// shown by a later command (press glow, explosion).
    pub hidden: bool,
    /// Additive blending.
    pub add: bool,
    /// `x,N` / `y,N` offset in skin units (64 = one arrow).
    pub offset: [f32; 2],
    /// `zoom,N`.
    pub zoom: f32,
    /// Uses an effect (`diffuseramp`, `glowshift`, `pulse`...).
    pub effect: bool,
    /// `diffuseramp` from `effectcolor1` to `effectcolor2`: their
    /// brightness (0..1).
    pub ramp: Option<[f32; 2]>,
    /// `diffuse` colour.
    pub diffuse: Option<[f32; 4]>,
    /// `spin` with `effectmagnitude` z (degrees per second or beat).
    pub spin: Option<f32>,
    /// The actor has a `PressCommand` (receptor overlay).
    pub press: bool,
}

/// One drawable thing, resolved to files.
#[derive(Clone, Debug, PartialEq)]
pub enum Actor {
    /// Draws nothing.
    Blank,
    /// A texture (one frame of a grid, or an animation through frames).
    Sprite {
        /// The image file.
        texture: PathBuf,
        /// `(frame index, delay)` in play order; empty = frame 0.
        frames: Vec<(u32, f32)>,
        /// Commands.
        cmds: Cmds,
    },
    /// A MilkShape ASCII model.
    Model {
        /// The `.txt` file.
        path: PathBuf,
        /// Commands.
        cmds: Cmds,
    },
    /// Several actors drawn on top of each other.
    Frame(Vec<Actor>),
}

impl Actor {
    /// The commands of a sprite / model (frames have none).
    pub fn cmds(&self) -> Option<&Cmds> {
        match self {
            Actor::Sprite { cmds, .. } | Actor::Model { cmds, .. } => Some(cmds),
            _ => None,
        }
    }

    /// Mutable commands of a sprite / model.
    pub fn cmds_mut(&mut self) -> Option<&mut Cmds> {
        match self {
            Actor::Sprite { cmds, .. } | Actor::Model { cmds, .. } => Some(cmds),
            _ => None,
        }
    }

    /// The sprites and models in drawing order.
    pub fn leaves(&self) -> Vec<&Actor> {
        match self {
            Actor::Blank => Vec::new(),
            Actor::Frame(v) => v.iter().flat_map(Actor::leaves).collect(),
            a => vec![a],
        }
    }
}

/// Parse a StepMania command string (`a,1;b,2`) into [`Cmds`] (merged into `c`).
pub fn parse_commands(text: &str, c: &mut Cmds) {
    static NUM: OnceLock<Regex> = OnceLock::new();
    let num = NUM.get_or_init(|| Regex::new(r"-?\d*\.?\d+").unwrap());
    let nums = |s: &str| -> Vec<f32> {
        num.find_iter(s)
            .filter_map(|m| m.as_str().parse().ok())
            .collect()
    };
    let mut c1: Option<Vec<f32>> = None;
    let mut c2: Option<Vec<f32>> = None;
    let mut ramp = false;
    let mut spin = false;
    let mut magnitude: Option<f32> = None;
    for part in text.split(';') {
        let part = part.trim();
        let (name, args) = match part.split_once(',') {
            Some((n, a)) => (n.trim().to_ascii_lowercase(), a.trim()),
            None => (part.to_ascii_lowercase(), ""),
        };
        let first = nums(args).first().copied();
        match name.as_str() {
            "diffusealpha" => {
                if first.is_some_and(|a| a <= 0.0) {
                    c.hidden = true;
                } else if first.is_some() {
                    c.hidden = false;
                }
            }
            "visible" => c.hidden = args.trim().eq_ignore_ascii_case("false"),
            "blend" => c.add = args.to_ascii_lowercase().contains("add"),
            "x" => c.offset[0] = first.unwrap_or(0.0),
            "y" => c.offset[1] = first.unwrap_or(0.0),
            "zoom" => c.zoom = first.unwrap_or(1.0),
            "diffuse" => {
                let v = nums(args);
                if v.len() >= 3 {
                    c.diffuse = Some([v[0], v[1], v[2], v.get(3).copied().unwrap_or(1.0)]);
                }
            }
            "diffuseramp" => {
                ramp = true;
                c.effect = true;
            }
            "glowshift" | "pulse" | "diffuseshift" | "diffuseblink" | "glowblink" | "bob"
            | "bounce" | "wag" | "vibrate" | "rainbow" => c.effect = true,
            "spin" => spin = true,
            "effectmagnitude" => magnitude = nums(args).get(2).copied(),
            "effectcolor1" => c1 = Some(nums(args)),
            "effectcolor2" => c2 = Some(nums(args)),
            _ => {}
        }
    }
    let lum = |v: &Option<Vec<f32>>, d: f32| {
        v.as_ref()
            .filter(|v| v.len() >= 3)
            .map_or(d, |v| (v[0] + v[1] + v[2]) / 3.0)
    };
    if ramp {
        c.ramp = Some([lum(&c1, 0.5), lum(&c2, 1.0)]);
    }
    if spin {
        c.spin = Some(magnitude.unwrap_or(-180.0));
    }
}

// ---- the Lua subset -------------------------------------------------------------------------

/// A Lua expression of the subset StepStream understands.
#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Str(String),
    Num(f64),
    /// `NOTESKIN:GetPath(button, element)`.
    Path(Box<Expr>, Box<Expr>),
    /// `NOTESKIN:LoadActor(button, element)`.
    LoadElement(Box<Expr>, Box<Expr>),
    /// `LoadActor(path)`.
    LoadFile(Box<Expr>),
    /// `NOTESKIN:GetMetricA(section, key)` (or `GetMetric`).
    Metric(Box<Expr>, Box<Expr>),
    /// `cmd(...)`: the command text.
    Cmd(String),
    /// `Var "Button"` and friends.
    Var(String),
    /// `Def.Kind { ... }`.
    Def(String, Vec<(Option<String>, Expr)>),
    /// `{ ... }`.
    Table(Vec<(Option<String>, Expr)>),
    /// `a .. b`.
    Concat(Box<Expr>, Box<Expr>),
    Ident(String),
    /// Anything else (a call we don't know, `color(...)`...).
    Other(String),
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

/// Remove `--` and `--[[ ]]` comments (outside strings).
fn strip_lua_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'"' || c == b'\'' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            i = (i + 1).min(b.len());
            out.push_str(&src[start..i]);
        } else if c == b'-' && b.get(i + 1) == Some(&b'-') {
            if src[i + 2..].starts_with("[[") {
                i = src[i..].find("]]").map_or(b.len(), |e| i + e + 2);
            } else {
                i = src[i..].find('\n').map_or(b.len(), |e| i + e);
            }
        } else {
            let ch = src[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }

    fn ws(&mut self) {
        let r = self.rest();
        self.i += r.len() - r.trim_start().len();
    }

    fn eat(&mut self, lit: &str) -> bool {
        self.ws();
        if self.rest().starts_with(lit) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn peek(&mut self) -> Option<char> {
        self.ws();
        self.rest().chars().next()
    }

    fn ident(&mut self) -> Option<&'a str> {
        self.ws();
        let r = self.rest();
        let n = r
            .char_indices()
            .take_while(|&(k, ch)| {
                ch == '_' || ch.is_ascii_alphabetic() || (k > 0 && ch.is_ascii_digit())
            })
            .count();
        (n > 0).then(|| {
            self.i += n;
            &r[..n]
        })
    }

    fn string(&mut self) -> Option<String> {
        self.ws();
        let r = self.rest();
        let q = r.chars().next()?;
        if q == '"' || q == '\'' {
            let mut out = String::new();
            let mut it = r.char_indices().skip(1);
            while let Some((k, ch)) = it.next() {
                if ch == '\\' {
                    if let Some((_, e)) = it.next() {
                        out.push(e);
                    }
                } else if ch == q {
                    self.i += k + 1;
                    return Some(out);
                } else {
                    out.push(ch);
                }
            }
            None
        } else if r.starts_with("[[") {
            let end = r.find("]]")?;
            self.i += end + 2;
            Some(r[2..end].to_string())
        } else {
            None
        }
    }

    /// Text up to the bracket matching the one just consumed.
    fn balanced(&mut self, open: char, close: char) -> Result<&'a str, String> {
        let r = self.rest();
        let mut depth = 1;
        let mut quote: Option<char> = None;
        let mut esc = false;
        for (k, ch) in r.char_indices() {
            if let Some(q) = quote {
                if esc {
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == q {
                    quote = None;
                }
                continue;
            }
            if ch == '"' || ch == '\'' {
                quote = Some(ch);
            } else if ch == open {
                depth += 1;
            } else if ch == close {
                depth -= 1;
                if depth == 0 {
                    self.i += k + 1;
                    return Ok(&r[..k]);
                }
            }
        }
        Err(format!("unbalanced {open}{close}"))
    }

    fn args(&mut self) -> Result<Vec<Expr>, String> {
        let mut out = Vec::new();
        if self.eat(")") {
            return Ok(out);
        }
        loop {
            out.push(self.expr()?);
            if self.eat(")") {
                return Ok(out);
            }
            if !self.eat(",") {
                return Err(format!("expected , or ) at {:?}", head(self.rest())));
            }
        }
    }

    fn two(mut v: Vec<Expr>) -> (Box<Expr>, Box<Expr>) {
        let b = v.get(1).cloned().unwrap_or(Expr::Str(String::new()));
        let a = if v.is_empty() {
            Expr::Str(String::new())
        } else {
            v.swap_remove(0)
        };
        (Box::new(a), Box::new(b))
    }

    fn table(&mut self) -> Result<Vec<(Option<String>, Expr)>, String> {
        // After `{`.
        let mut items = Vec::new();
        loop {
            if self.eat("}") {
                return Ok(items);
            }
            let save = self.i;
            let mut key = None;
            if let Some(id) = self.ident() {
                self.ws();
                if self.rest().starts_with('=') && !self.rest().starts_with("==") {
                    self.i += 1;
                    key = Some(id.to_string());
                } else {
                    self.i = save;
                }
            } else if self.eat("[") {
                // `["Name"] = value`
                let k = self.string();
                if k.is_some() && self.eat("]") && self.eat("=") {
                    key = k;
                } else {
                    self.i = save;
                }
            }
            let v = self.expr()?;
            items.push((key, v));
            if !self.eat(",") && !self.eat(";") {
                if self.eat("}") {
                    return Ok(items);
                }
                return Err(format!("expected , ; or }} at {:?}", head(self.rest())));
            }
        }
    }

    fn primary(&mut self) -> Result<Expr, String> {
        self.ws();
        if let Some(s) = self.string() {
            return Ok(Expr::Str(s));
        }
        let r = self.rest();
        if r.starts_with('{') {
            self.i += 1;
            return Ok(Expr::Table(self.table()?));
        }
        if r.starts_with('(') {
            self.i += 1;
            let e = self.expr()?;
            if !self.eat(")") {
                return Err("expected )".into());
            }
            return Ok(e);
        }
        let n = r
            .char_indices()
            .take_while(|&(k, ch)| {
                ch.is_ascii_digit()
                    || ch == '.' && !r[k..].starts_with("..")
                    || (k == 0 && ch == '-')
            })
            .count();
        if n > 0 && r[..n].chars().any(|c| c.is_ascii_digit()) {
            self.i += n;
            return Ok(Expr::Num(r[..n].parse().unwrap_or(0.0)));
        }
        let Some(id) = self.ident() else {
            return Err(format!("unexpected {:?}", head(r)));
        };
        // Dotted / method names: `Def.Sprite`, `NOTESKIN:GetPath`.
        let mut name = id.to_string();
        loop {
            self.ws();
            let r = self.rest();
            if (r.starts_with('.') && !r.starts_with("..")) || r.starts_with(':') {
                self.i += 1;
                let Some(more) = self.ident() else {
                    return Err(format!("bad name after {name}"));
                };
                name.push(if r.starts_with(':') { ':' } else { '.' });
                name.push_str(more);
            } else {
                break;
            }
        }
        if let Some(kind) = name.strip_prefix("Def.") {
            if !self.eat("{") {
                return Err(format!("expected {{ after {name}"));
            }
            return Ok(Expr::Def(kind.to_string(), self.table()?));
        }
        if name == "Var" {
            let v = if self.eat("(") {
                let a = self.args()?;
                match a.first() {
                    Some(Expr::Str(s)) => s.clone(),
                    _ => String::new(),
                }
            } else {
                self.string().unwrap_or_default()
            };
            return Ok(Expr::Var(v));
        }
        if self.eat("(") {
            let lname = name.to_ascii_lowercase();
            if lname == "cmd" {
                return Ok(Expr::Cmd(self.balanced('(', ')')?.to_string()));
            }
            if matches!(lname.as_str(), "color" | "rgba" | "hsv") {
                return Ok(Expr::Other(format!("{name}({})", self.balanced('(', ')')?)));
            }
            let args = self.args()?;
            return Ok(match lname.as_str() {
                "noteskin:getpath" => {
                    let (a, b) = Self::two(args);
                    Expr::Path(a, b)
                }
                "noteskin:loadactor" => {
                    let (a, b) = Self::two(args);
                    Expr::LoadElement(a, b)
                }
                "noteskin:getmetrica"
                | "noteskin:getmetric"
                | "noteskin:getmetricb"
                | "noteskin:getmetricf"
                | "noteskin:getmetrici" => {
                    let (a, b) = Self::two(args);
                    Expr::Metric(a, b)
                }
                "loadactor" | "def.sprite" => Expr::LoadFile(Box::new(
                    args.into_iter().next().unwrap_or(Expr::Str(String::new())),
                )),
                _ => Expr::Other(name),
            });
        }
        if self.peek() == Some('{') && name.eq_ignore_ascii_case("cmd") {
            return Err("cmd{} is not supported".into());
        }
        Ok(Expr::Ident(name))
    }

    fn expr(&mut self) -> Result<Expr, String> {
        let mut e = self.primary()?;
        while self.eat("..") {
            let r = self.primary()?;
            e = Expr::Concat(Box::new(e), Box::new(r));
        }
        Ok(e)
    }
}

fn head(s: &str) -> &str {
    let n = s.char_indices().nth(30).map_or(s.len(), |(k, _)| k);
    &s[..n]
}

/// Parse a note skin actor file: `local`s and a `return`. Returns the
/// returned expression with locals substituted.
fn parse_lua_actor(src: &str) -> Result<Expr, String> {
    static LOGIC: OnceLock<Regex> = OnceLock::new();
    let logic = LOGIC.get_or_init(|| {
        Regex::new(r"\b(function|if|for|while|repeat|elseif)\b|\[#|\bt\[").unwrap()
    });
    let code = strip_lua_comments(src);
    // Only words outside strings count.
    let mut bare = String::new();
    {
        let mut p = Parser { s: &code, i: 0 };
        while p.i < code.len() {
            let c0 = p.rest().chars().next().unwrap_or(' ');
            if (c0 == '"' || c0 == '\'' || p.rest().starts_with("[[")) && p.string().is_some() {
                bare.push_str("\"\"");
                continue;
            }
            let ch = p.rest().chars().next().unwrap_or(' ');
            bare.push(ch);
            p.i += ch.len_utf8();
        }
    }
    if let Some(m) = logic.find(&bare) {
        return Err(format!("uses Lua logic ({:?})", m.as_str()));
    }
    let mut p = Parser { s: &code, i: 0 };
    let mut locals: HashMap<String, Expr> = HashMap::new();
    loop {
        p.ws();
        if p.i >= code.len() {
            return Err("no return".into());
        }
        if p.eat(";") {
            continue;
        }
        let save = p.i;
        let Some(word) = p.ident() else {
            return Err(format!("unexpected {:?}", head(p.rest())));
        };
        match word {
            "return" => {
                let e = p.expr()?;
                return Ok(substitute(e, &locals));
            }
            "local" => {
                let name = p.ident().ok_or("bad local")?.to_string();
                if p.eat("=") {
                    let e = p.expr()?;
                    let e = substitute(e, &locals);
                    locals.insert(name, e);
                } else {
                    locals.insert(name, Expr::Other("nil".into()));
                }
            }
            _ => {
                p.i = save;
                let target = p.expr()?;
                if let (Expr::Ident(name), true) = (&target, p.eat("=")) {
                    let e = p.expr()?;
                    let e = substitute(e, &locals);
                    locals.insert(name.clone(), e);
                } else {
                    return Err(format!(
                        "unsupported statement near {:?}",
                        head(&code[save..])
                    ));
                }
            }
        }
    }
}

fn substitute(e: Expr, locals: &HashMap<String, Expr>) -> Expr {
    match e {
        Expr::Ident(n) => locals.get(&n).cloned().unwrap_or(Expr::Ident(n)),
        Expr::Concat(a, b) => Expr::Concat(
            Box::new(substitute(*a, locals)),
            Box::new(substitute(*b, locals)),
        ),
        Expr::Def(k, items) => Expr::Def(
            k,
            items
                .into_iter()
                .map(|(k, v)| (k, substitute(v, locals)))
                .collect(),
        ),
        Expr::Table(items) => Expr::Table(
            items
                .into_iter()
                .map(|(k, v)| (k, substitute(v, locals)))
                .collect(),
        ),
        other => other,
    }
}

// ---- NoteSkin.lua tables --------------------------------------------------------------------

/// Element sets read from a `NoteSkin.lua` (lower case names).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LuaTables {
    /// `ret.Blank`.
    pub blank: Option<HashSet<String>>,
    /// `ret.PartsToRotate`.
    pub rotate: Option<HashSet<String>>,
}

/// Read `ret.Blank` and `ret.PartsToRotate` from `NoteSkin.lua` text.
pub fn parse_noteskin_lua(src: &str) -> LuaTables {
    let code = strip_lua_comments(src);
    let set = |table: &str| -> Option<HashSet<String>> {
        let at = code.find(&format!("ret.{table}"))?;
        let mut p = Parser { s: &code, i: at };
        p.i += table.len() + 4;
        if !p.eat("=") || !p.eat("{") {
            return None;
        }
        let items = p.table().ok()?;
        Some(
            items
                .into_iter()
                .filter(|(_, v)| !matches!(v, Expr::Ident(b) if b == "false"))
                .filter_map(|(k, _)| k.map(|k| k.to_ascii_lowercase()))
                .collect(),
        )
    };
    LuaTables {
        blank: set("Blank"),
        rotate: set("PartsToRotate"),
    }
}

// ---- folders and the fallback chain ---------------------------------------------------------

/// One note skin folder.
#[derive(Clone, Debug)]
pub struct SkinFolder {
    /// Folder name (the skin's name).
    pub name: String,
    /// The folder.
    pub dir: PathBuf,
    /// `metrics.ini`.
    pub metrics: Ini,
    /// `NoteSkin.lua` tables.
    pub lua: LuaTables,
    /// File names in the folder (and `textures/`... subfolders as `sub/name`).
    files: Vec<String>,
}

impl SkinFolder {
    /// Read a skin folder.
    pub fn open(dir: &Path) -> Result<SkinFolder, String> {
        let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut files = Vec::new();
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.path().is_file() {
                files.push(name);
            }
        }
        files.sort();
        let find = |n: &str| files.iter().find(|f| f.eq_ignore_ascii_case(n));
        let metrics = find("metrics.ini")
            .and_then(|f| std::fs::read_to_string(dir.join(f)).ok())
            .map(|t| Ini::parse(&t))
            .unwrap_or_default();
        let lua = find("NoteSkin.lua")
            .and_then(|f| std::fs::read_to_string(dir.join(f)).ok())
            .map(|t| parse_noteskin_lua(&t))
            .unwrap_or_default();
        Ok(SkinFolder {
            name: dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            dir: dir.to_path_buf(),
            metrics,
            lua,
            files,
        })
    }

    /// The file for a name (`Down Tap Note`), by [`stem_matches`], most
    /// preferred extension first.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        let mut best: Option<(usize, &String)> = None;
        for f in &self.files {
            let ext = extension(f);
            let Some(rank) = ELEMENT_EXTS.iter().position(|e| *e == ext) else {
                continue;
            };
            if stem_matches(file_stem(f), name) && best.is_none_or(|(r, _)| rank < r) {
                best = Some((rank, f));
            }
        }
        best.map(|(_, f)| self.dir.join(f))
    }

    /// A file given with its extension (`_mine model.txt`), any letter case,
    /// relative to this folder (subfolders allowed).
    pub fn exact(&self, rel: &str) -> Option<PathBuf> {
        let rel = rel.replace('\\', "/");
        let p = self.dir.join(&rel);
        if p.is_file() {
            return Some(p);
        }
        let (sub, base) = match rel.rsplit_once('/') {
            Some((s, b)) => (self.dir.join(s), b.to_string()),
            None => (self.dir.clone(), rel.clone()),
        };
        std::fs::read_dir(&sub).ok()?.flatten().find_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.eq_ignore_ascii_case(&base).then(|| e.path())
        })
    }
}

/// A skin and the skins it falls back on, in lookup order.
#[derive(Debug)]
pub struct SkinChain {
    /// Folders, the skin itself first.
    pub folders: Vec<SkinFolder>,
    /// Problems met while resolving (unsupported Lua...).
    pub warnings: std::cell::RefCell<Vec<String>>,
    /// Folders before this index are the skin and its real fallbacks; the
    /// rest (the game's default skin) lend parts but not metrics or
    /// `NoteSkin.lua` tables.
    own: usize,
}

/// Find a skin folder by name in `roots` (each a `NoteSkins/dance`-style
/// folder of skins; `common` skins are also looked for in the sibling
/// `../common` folder).
pub fn find_skin(name: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    for root in roots {
        let mut cands = vec![root.join(name)];
        if let Some(parent) = root.parent() {
            cands.push(parent.join("common").join(name));
        }
        for c in cands {
            if c.is_dir() {
                return Some(c);
            }
            // Any letter case.
            if let Ok(rd) = std::fs::read_dir(c.parent().unwrap_or(root)) {
                for e in rd.flatten() {
                    if e.path().is_dir()
                        && e.file_name().to_string_lossy().eq_ignore_ascii_case(name)
                    {
                        return Some(e.path());
                    }
                }
            }
        }
    }
    None
}

impl SkinChain {
    /// Open the skin at `dir` and its fallbacks: `[Global] FallbackNoteSkin`
    /// (followed through every skin), then `common` and `default`, all looked
    /// up in `roots`; then `last` (the bundled default skin), if given.
    pub fn open(dir: &Path, roots: &[PathBuf], last: Option<&Path>) -> Result<SkinChain, String> {
        let mut folders = vec![SkinFolder::open(dir)?];
        let mut seen: HashSet<PathBuf> = HashSet::new();
        seen.insert(dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf()));
        let mut add = |p: PathBuf, folders: &mut Vec<SkinFolder>| -> bool {
            let key = p.canonicalize().unwrap_or_else(|_| p.clone());
            if seen.insert(key) {
                if let Ok(f) = SkinFolder::open(&p) {
                    folders.push(f);
                    return true;
                }
            }
            false
        };
        let mut i = 0;
        while i < folders.len() && folders.len() < 8 {
            let fb = folders[i]
                .metrics
                .get("Global", "FallbackNoteSkin")
                .map(str::to_string);
            if let Some(fb) = fb.filter(|f| !f.is_empty()) {
                if let Some(p) = find_skin(&fb, roots) {
                    add(p, &mut folders);
                }
            }
            i += 1;
        }
        for name in ["common", "default"] {
            if let Some(p) = find_skin(name, roots) {
                add(p, &mut folders);
            }
        }
        let own = folders.len();
        if let Some(l) = last {
            add(l.to_path_buf(), &mut folders);
        }
        Ok(SkinChain {
            folders,
            warnings: Default::default(),
            own,
        })
    }

    /// The skin's name.
    pub fn name(&self) -> &str {
        &self.folders[0].name
    }

    /// A metric, looked up through the chain.
    pub fn metric(&self, section: &str, key: &str) -> Option<&str> {
        self.folders[..self.own]
            .iter()
            .find_map(|f| f.metrics.get(section, key))
    }

    /// A numeric metric.
    pub fn metric_f32(&self, section: &str, key: &str) -> Option<f32> {
        self.metric(section, key)
            .and_then(|v| v.trim().parse().ok())
    }

    /// The `ret.Blank` / `ret.PartsToRotate` table in effect: the first
    /// folder's `NoteSkin.lua` that sets it.
    fn table(&self, pick: fn(&LuaTables) -> &Option<HashSet<String>>) -> Option<&HashSet<String>> {
        self.folders[..self.own]
            .iter()
            .find_map(|f| pick(&f.lua).as_ref())
    }

    /// Whether `NoteSkin.lua` blanks an element.
    pub fn is_blank(&self, element: &str) -> bool {
        self.table(|t| &t.blank)
            .is_some_and(|s| s.contains(&element.to_ascii_lowercase()))
    }

    /// Whether an element turns with its column (`PartsToRotate`); `default`
    /// when no `NoteSkin.lua` says.
    pub fn rotates(&self, element: &str, default: bool) -> bool {
        self.table(|t| &t.rotate)
            .map_or(default, |s| s.contains(&element.to_ascii_lowercase()))
    }

    /// Log a problem and keep it in [`SkinChain::warnings`].
    pub fn warn(&self, msg: String) {
        log::warn!("note skin {}: {msg}", self.name());
        self.warnings.borrow_mut().push(msg);
    }

    /// Resolve an element for a button (StepStream always asks for `Down`).
    /// `None` if no folder has it (or it is blanked).
    pub fn element(&self, button: &str, element: &str) -> Option<Actor> {
        self.element_from(0, button, element, 0)
    }

    /// The first of several names any folder has (folders first, then
    /// names; blanked names are skipped): `(index into names, actor)`.
    pub fn first_of(&self, button: &str, names: &[&str]) -> Option<(usize, Actor)> {
        for fallback in [false, true] {
            for (fi, folder) in self.folders.iter().enumerate() {
                for (k, el) in names.iter().enumerate() {
                    if self.is_blank(el) {
                        continue;
                    }
                    let target = if fallback {
                        format!("Fallback {el}")
                    } else {
                        format!("{button} {el}")
                    };
                    if let Some(path) = folder.find(&target) {
                        match self.load_file(fi, &path, 0) {
                            Ok(a) => return Some((k, a)),
                            Err(e) => self.warn(format!("{}: {e}", path.display())),
                        }
                    }
                }
            }
        }
        None
    }

    fn element_from(&self, start: usize, button: &str, element: &str, depth: u32) -> Option<Actor> {
        if depth > 8 {
            return None;
        }
        if self.is_blank(element) {
            return Some(Actor::Blank);
        }
        let name = if button.is_empty() {
            element.to_string()
        } else {
            format!("{button} {element}")
        };
        let fallback = format!("Fallback {element}");
        for target in [&name, &fallback] {
            for (fi, folder) in self.folders.iter().enumerate().skip(start) {
                if let Some(path) = folder.find(target) {
                    match self.load_file(fi, &path, depth) {
                        Ok(a) => return Some(a),
                        Err(e) => self.warn(format!(
                            "{}: {e}; using the next skin's {element}",
                            path.display()
                        )),
                    }
                }
            }
        }
        None
    }

    /// Resolve a bare name (a `.redir` target or a texture named in Lua)
    /// starting from folder `fi`.
    fn resolve_name(&self, fi: usize, name: &str) -> Option<(usize, PathBuf)> {
        let name = name.trim().trim_start_matches("./");
        if !extension(name).is_empty() && ELEMENT_EXTS.contains(&extension(name).as_str()) {
            for (k, f) in self.folders.iter().enumerate().skip(fi) {
                if let Some(p) = f.exact(name) {
                    return Some((k, p));
                }
            }
        }
        for (k, f) in self.folders.iter().enumerate().skip(fi) {
            if let Some(p) = f.find(name) {
                return Some((k, p));
            }
        }
        None
    }

    fn load_file(&self, fi: usize, path: &Path, depth: u32) -> Result<Actor, String> {
        if depth > 8 {
            return Err("redirects loop".into());
        }
        let fname = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match extension(&fname).as_str() {
            "redir" => {
                let target = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                let target = target.lines().next().unwrap_or("").trim();
                let (k, p) = self
                    .resolve_name(fi, target)
                    .ok_or_else(|| format!("redirect target {target:?} not found"))?;
                self.load_file(k, &p, depth + 1)
            }
            "lua" => {
                let src = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                let expr = parse_lua_actor(&src)?;
                self.eval(fi, &expr, depth + 1)
            }
            "sprite" => {
                let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                let ini = Ini::parse(&text);
                let tex = ini.get("Sprite", "Texture").ok_or("no Texture")?;
                let (_, tp) = self
                    .resolve_name(fi, tex)
                    .ok_or_else(|| format!("texture {tex:?} not found"))?;
                let frames = (0..64)
                    .map_while(|k| {
                        let f = ini.get("Sprite", &format!("Frame{k:04}"))?.parse().ok()?;
                        let d = ini
                            .get("Sprite", &format!("Delay{k:04}"))
                            .and_then(|d| d.parse().ok())
                            .unwrap_or(1.0);
                        Some((f, d))
                    })
                    .collect();
                Ok(Actor::Sprite {
                    texture: tp,
                    frames,
                    cmds: Cmds::default(),
                })
            }
            "txt" => Ok(Actor::Model {
                path: path.to_path_buf(),
                cmds: Cmds::default(),
            }),
            "ini" => Err("an animated texture is not an actor".into()),
            e if is_image(e) => {
                if e != "png" {
                    return Err(format!("{e} textures are not supported (PNG only)"));
                }
                Ok(Actor::Sprite {
                    texture: path.to_path_buf(),
                    frames: Vec::new(),
                    cmds: Cmds::default(),
                })
            }
            e => Err(format!("unknown file type {e:?}")),
        }
    }

    /// Evaluate an expression to text (paths, names, commands).
    fn text(&self, e: &Expr) -> Option<String> {
        match e {
            Expr::Str(s) => Some(s.clone()),
            Expr::Num(n) => Some(n.to_string()),
            Expr::Var(v) if v.eq_ignore_ascii_case("Button") => Some("Down".into()),
            Expr::Cmd(c) => Some(c.clone()),
            Expr::Path(a, b) => {
                let (a, b) = (self.text(a)?, self.text(b)?);
                Some(
                    match (a.is_empty(), b.is_empty()) {
                        (true, _) => b,
                        (_, true) => a,
                        _ => format!("{a} {b}"),
                    }
                    .trim()
                    .to_string(),
                )
            }
            Expr::Metric(s, k) => self
                .metric(&self.text(s)?, &self.text(k)?)
                .map(str::to_string),
            Expr::Concat(a, b) => Some(format!("{}{}", self.text(a)?, self.text(b)?)),
            _ => None,
        }
    }

    fn apply_items(&self, cmds: &mut Cmds, items: &[(Option<String>, Expr)]) {
        // InitCommand first, then OnCommand (both run at load).
        for key in ["InitCommand", "OnCommand"] {
            for (k, v) in items {
                if k.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(key)) {
                    if let Some(t) = self.text(v) {
                        parse_commands(&t, cmds);
                    }
                }
            }
        }
        if items.iter().any(|(k, _)| {
            k.as_deref()
                .is_some_and(|k| k.eq_ignore_ascii_case("PressCommand"))
        }) {
            cmds.press = true;
        }
    }

    fn eval(&self, fi: usize, e: &Expr, depth: u32) -> Result<Actor, String> {
        if depth > 12 {
            return Err("too deeply nested".into());
        }
        match e {
            Expr::Def(kind, items) => {
                let get = |key: &str| {
                    items
                        .iter()
                        .find(|(k, _)| k.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(key)))
                        .map(|(_, v)| v)
                };
                match kind.as_str() {
                    "ActorFrame" => {
                        let mut kids = Vec::new();
                        for (k, v) in items {
                            let actorish = matches!(
                                v,
                                Expr::Def(..)
                                    | Expr::LoadElement(..)
                                    | Expr::LoadFile(..)
                                    | Expr::Concat(..)
                            );
                            if k.is_none() && actorish {
                                kids.push(self.eval(fi, v, depth + 1)?);
                            }
                        }
                        let mut frame_cmds = Cmds::default();
                        self.apply_items(&mut frame_cmds, items);
                        if frame_cmds.hidden {
                            for kid in &mut kids {
                                if let Some(c) = kid.cmds_mut() {
                                    c.hidden = true;
                                }
                            }
                        }
                        Ok(Actor::Frame(kids))
                    }
                    "Sprite" => {
                        let tex = get("Texture").ok_or("Def.Sprite without Texture")?;
                        let name = self.text(tex).ok_or("Texture is not a plain name")?;
                        let (_, path) = self
                            .resolve_name(fi, &name)
                            .ok_or_else(|| format!("texture {name:?} not found"))?;
                        if extension(&path.to_string_lossy()) != "png" {
                            return Err(format!("{} is not a PNG", path.display()));
                        }
                        let mut frames = Vec::new();
                        for k in 0..64 {
                            let Some(f) = get(&format!("Frame{k:04}")) else {
                                break;
                            };
                            let f = match f {
                                Expr::Num(n) => *n as u32,
                                _ => 0,
                            };
                            let d = match get(&format!("Delay{k:04}")) {
                                Some(Expr::Num(n)) => *n as f32,
                                _ => 1.0,
                            };
                            frames.push((f, d));
                        }
                        let mut cmds = Cmds::default();
                        self.apply_items(&mut cmds, items);
                        Ok(Actor::Sprite {
                            texture: path,
                            frames,
                            cmds,
                        })
                    }
                    "Model" => {
                        let m = get("Meshes").ok_or("Def.Model without Meshes")?;
                        let name = self.text(m).ok_or("Meshes is not a plain name")?;
                        let (_, path) = self
                            .resolve_name(fi, &name)
                            .ok_or_else(|| format!("model {name:?} not found"))?;
                        let mut cmds = Cmds::default();
                        self.apply_items(&mut cmds, items);
                        Ok(Actor::Model { path, cmds })
                    }
                    "Actor" | "Quad" | "BitmapText" | "Sound" => Ok(Actor::Blank),
                    other => Err(format!("Def.{other} is not supported")),
                }
            }
            Expr::LoadElement(b, el) => {
                let button = self.text(b).unwrap_or_else(|| "Down".into());
                let element = self.text(el).ok_or("element name is not plain text")?;
                self.element_from(0, &button, &element, depth + 1)
                    .ok_or_else(|| format!("element {element:?} not found"))
            }
            Expr::LoadFile(p) => {
                let name = self.text(p).ok_or("LoadActor path is not plain text")?;
                let (k, path) = self
                    .resolve_name(fi, &name)
                    .ok_or_else(|| format!("{name:?} not found"))?;
                self.load_file(k, &path, depth + 1)
            }
            Expr::Concat(a, b) => {
                let mut actor = self.eval(fi, a, depth + 1)?;
                if let Expr::Table(items) = &**b {
                    let mut extra = Cmds::default();
                    self.apply_items(&mut extra, items);
                    let has_init = items.iter().any(|(k, _)| {
                        k.as_deref()
                            .is_some_and(|k| k.eq_ignore_ascii_case("InitCommand"))
                    });
                    let set = |c: &mut Cmds| {
                        if has_init {
                            c.hidden = extra.hidden;
                            if extra.add {
                                c.add = true;
                            }
                        }
                        c.press |= extra.press;
                    };
                    match &mut actor {
                        Actor::Frame(kids) => {
                            kids.iter_mut().filter_map(Actor::cmds_mut).for_each(set)
                        }
                        a => {
                            if let Some(c) = a.cmds_mut() {
                                set(c);
                            }
                        }
                    }
                }
                Ok(actor)
            }
            Expr::Table(_) => Err("a plain table is not an actor".into()),
            other => Err(format!("unsupported expression {other:?}")),
        }
    }
}

/// The StepStream names of the parts a dance note skin needs, as StepMania
/// calls them (used by [`SkinChain::element`] with button `Down`).
pub mod elements {
    pub const TAP_NOTE: &str = "Tap Note";
    pub const TAP_MINE: &str = "Tap Mine";
    pub const RECEPTOR: &str = "Receptor";
    pub const HOLD_EXPLOSION: &str = "Hold Explosion";
    pub const HOLD_BODY: [&str; 2] = ["Hold Body Inactive", "Hold Body Active"];
    pub const HOLD_CAP: [&str; 2] = ["Hold BottomCap Inactive", "Hold BottomCap Active"];
    pub const ROLL_BODY: [&str; 2] = ["Roll Body Inactive", "Roll Body Active"];
    pub const ROLL_CAP: [&str; 2] = ["Roll BottomCap Inactive", "Roll BottomCap Active"];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_hints() {
        let h = texture_hints("_Down Receptor Go 4x1 (doubleres).png");
        assert_eq!((h.cols, h.rows, h.doubleres), (4, 1, true));
        assert_eq!(h.frame_size([512, 128]), [64.0, 64.0]);
        let h = texture_hints("_arrow 1x8 (doubleres).png");
        assert_eq!((h.cols, h.rows), (1, 8));
        let h = texture_hints("Tap Note parts (mipmaps).png");
        assert_eq!((h.cols, h.rows, h.doubleres), (1, 1, false));
        let h = texture_hints("x 2x3 (res 128x96).png");
        assert_eq!(h.frame_size([1024, 1024]), [64.0, 32.0]);
        assert!(stem_matches(
            "Down Tap Explosion Dim (doubleres)",
            "down tap explosion dim"
        ));
        assert!(!stem_matches(
            "Down Tap Explosion Dim W1",
            "Down Tap Explosion Dim"
        ));
        assert!(stem_matches(
            "_Down Roll Body active 4x1",
            "_Down roll body active"
        ));
        assert!(!stem_matches("Down Tap Note Lift", "Down Tap Note"));
        assert!(stem_matches("down hold explosion", "Down Hold Explosion"));
    }

    #[test]
    fn commands() {
        let mut c = Cmds::default();
        parse_commands(
            "effectclock,\"beat\";diffuseramp;effectcolor1,0.1,0.1,0.1,1;effectcolor2,1,1,1,1",
            &mut c,
        );
        assert_eq!(c.ramp, Some([0.1, 1.0]));
        let mut c = Cmds::default();
        parse_commands("blend,'BlendMode_Add';diffusealpha,0;y,-15", &mut c);
        assert!(c.add && c.hidden);
        assert_eq!(c.offset, [0.0, -15.0]);
        let mut c = Cmds::default();
        parse_commands("diffuse,color(\"1,.5,1,1\");sleep,.1", &mut c);
        assert_eq!(c.diffuse, Some([1.0, 0.5, 1.0, 1.0]));
    }

    #[test]
    fn lua_subset() {
        let e = parse_lua_actor(
            "-- c\nlocal t = Def.ActorFrame {\n Def.Sprite { Texture=NOTESKIN:GetPath( '_down', 'Receptor Go' ); Frame0000=0; Delay0000=1; InitCommand=cmd(blend,'BlendMode_Add';diffusealpha,0); };\n};\nreturn t;",
        )
        .unwrap();
        let Expr::Def(k, items) = e else { panic!() };
        assert_eq!(k, "ActorFrame");
        assert!(matches!(&items[0].1, Expr::Def(s, _) if s == "Sprite"));
        assert!(parse_lua_actor("return LoadActor(NOTESKIN:GetPath(\"\", \"_x\"))").is_ok());
        assert!(parse_lua_actor("return NOTESKIN:LoadActor(Var \"Button\", \"Tap Note\") .. { InitCommand=cmd(zoom,2) }").is_ok());
        let err =
            parse_lua_actor("local function f() return 1 end\nreturn Def.Actor{}").unwrap_err();
        assert!(err.contains("logic"), "{err}");
        let t = parse_noteskin_lua(
            "ret.Blank = { [\"Hold Tail Active\"] = true, [\"Tap Explosion Dim\"] = true };\nret.PartsToRotate = { [\"Receptor\"] = true };",
        );
        assert!(t.blank.unwrap().contains("tap explosion dim"));
        assert!(t.rotate.unwrap().contains("receptor"));
    }
}
