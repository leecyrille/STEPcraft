//! Notefield: plain view structs the game fills each frame, layout helpers for
//! 4/8 columns and several fields side by side, and conversion to sprites.

use std::f32::consts::{FRAC_PI_2, PI};

use crate::color::{Color, Quant};
use crate::math::UvRect;
use crate::shapes::{NoteSkin, Shape, ShapeTable, BODY_TILE, BODY_WIDTH, NOTE_TEX};
use crate::skin::{self, Part, SkinTable};
use crate::sprite::{Blend, DrawList, Instance, TextureId};

/// What kind of note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteKind {
    /// Plain tap.
    #[default]
    Tap,
    /// Hold head (body drawn from `hold_length`).
    Hold,
    /// Roll head (striped body).
    Roll,
    /// Mine.
    Mine,
}

/// State of a hold/roll body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoldState {
    /// Not reached yet.
    #[default]
    Pending,
    /// Being held right now (bright).
    Held,
    /// Let go / failed (dim grey).
    Dropped,
}

/// One visible note, already positioned by the game (from the song clock and speed mod).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteView {
    /// Index into [`NotefieldView::lanes`].
    pub column: u8,
    /// Centre y of the head, canvas pixels.
    pub y: f32,
    /// Quantization (colour).
    pub quant: Quant,
    /// Kind.
    pub kind: NoteKind,
    /// Hold/roll length from head centre to tail end, canvas pixels (signed; positive = tail below).
    pub hold_length: f32,
    /// Hold/roll state.
    pub hold_state: HoldState,
    /// Opacity 0..1.
    pub alpha: f32,
    /// Sideways shift from the lane, canvas pixels (modifier effects).
    pub dx: f32,
    /// Size multiplier (Mini, Tiny, perspective).
    pub zoom: f32,
    /// Extra spin, radians clockwise (Dizzy, Confusion).
    pub spin: f32,
    /// White glow 0..1 over the arrow (Hidden / Sudden fades).
    pub glow: f32,
    /// A bent hold body: these points of [`NotefieldView::hold_path`], head
    /// first. Empty = a straight body down the lane.
    pub path: PathRange,
    /// Drawn without its colours (a step shown again after a pause).
    pub grey: bool,
}

/// A run of [`NotefieldView::hold_path`] points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathRange {
    /// First point.
    pub start: u32,
    /// Number of points (0 = none).
    pub len: u32,
}

/// One point along a bent hold body, canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathPoint {
    /// Centre x.
    pub x: f32,
    /// Centre y.
    pub y: f32,
    /// Width multiplier.
    pub zoom: f32,
    /// Opacity 0..1.
    pub alpha: f32,
}

impl NoteView {
    /// A tap note.
    pub fn tap(column: u8, y: f32, quant: Quant) -> Self {
        Self {
            column,
            y,
            quant,
            kind: NoteKind::Tap,
            hold_length: 0.0,
            hold_state: HoldState::Pending,
            alpha: 1.0,
            dx: 0.0,
            zoom: 1.0,
            spin: 0.0,
            glow: 0.0,
            path: PathRange::default(),
            grey: false,
        }
    }

    /// Centre of the head on the canvas, in lane `lane`.
    pub fn pos(&self, lane: &LaneView) -> [f32; 2] {
        [lane.x + self.dx, self.y]
    }
}

/// One lane (column).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneView {
    /// Centre x, canvas pixels.
    pub x: f32,
    /// Arrow direction in radians, clockwise from up (see [`dance_rotation`]).
    pub rotation: f32,
    /// Receptor press glow 0..1.
    pub glow: f32,
    /// Judgment flash 0..1 (fades out).
    pub flash: f32,
    /// Judgment flash colour.
    pub flash_color: Color,
    /// Note-skin explosion for the last tap judged in this column (textured
    /// skins; the procedural ones use `flash`).
    pub explosion: Option<Explosion>,
    /// A hold or roll in this column is being held (hold explosion).
    pub holding: bool,
    /// Receptor shift down from [`NotefieldView::receptor_y`] (reverse,
    /// modifier effects).
    pub dy: f32,
    /// Receptor opacity 0..1 (Dark hides them).
    pub alpha: f32,
    /// Receptor size multiplier.
    pub zoom: f32,
    /// Extra receptor spin, radians clockwise (Confusion).
    pub spin: f32,
}

/// A tap explosion: which judgment, how long ago.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Explosion {
    /// 0 = Marvelous (W1) .. 4 = Boo (W5).
    pub tier: u8,
    /// Seconds since the hit.
    pub age: f32,
    /// Bright explosions (high combo).
    pub bright: bool,
    /// Without its colours: the press didn't count.
    pub grey: bool,
}

impl LaneView {
    /// A lane at `x` pointing in `rotation`.
    pub fn new(x: f32, rotation: f32) -> Self {
        Self {
            x,
            rotation,
            glow: 0.0,
            flash: 0.0,
            flash_color: Color::WHITE,
            explosion: None,
            holding: false,
            dy: 0.0,
            alpha: 1.0,
            zoom: 1.0,
            spin: 0.0,
        }
    }

    /// Receptor centre, given the field's receptor row.
    pub fn receptor(&self, receptor_y: f32) -> [f32; 2] {
        [self.x, receptor_y + self.dy]
    }
}

/// Everything needed to draw one player's notefield this frame.
#[derive(Clone, Copy, Debug)]
pub struct NotefieldView<'a> {
    /// The columns (4 for single, 8 for double).
    pub lanes: &'a [LaneView],
    /// Receptor centre y.
    pub receptor_y: f32,
    /// Arrow size in canvas pixels (also the default column spacing).
    pub note_size: f32,
    /// Visible notes, in chronological order (earlier notes are drawn on top).
    pub notes: &'a [NoteView],
    /// Receptor beat pulse 0..1 (brightens receptors on the beat).
    pub beat_pulse: f32,
    /// Song beat (animates textured skins).
    pub beat: f32,
    /// Overall opacity 0..1.
    pub alpha: f32,
    /// Note skin.
    pub skin: NoteSkin,
    /// Player colour: tints the receptors and their press glow
    /// ([`Color::WHITE`] = untinted).
    pub accent: Color,
    /// Points of bent hold bodies (see [`NoteView::path`]).
    pub hold_path: &'a [PathPoint],
}

/// Hold body tint.
pub const HOLD_COLOR: Color = Color::hex(0x58D06A);
/// Roll body tint.
pub const ROLL_COLOR: Color = Color::hex(0xF0C838);
/// Dropped hold/roll tint.
pub const DROPPED_COLOR: Color = Color::hex(0x5A5A5A);

/// Arrow rotation for column `column` in dance mode: Left, Down, Up, Right, repeating for doubles.
pub fn dance_rotation(column: usize) -> f32 {
    match column % 4 {
        0 => -FRAC_PI_2,
        1 => PI,
        2 => 0.0,
        _ => FRAC_PI_2,
    }
}

/// Where the notefields go on the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldLayout {
    /// Centre x of each field.
    pub centers: Vec<f32>,
    /// Column spacing (and recommended note size) in canvas pixels.
    pub spacing: f32,
}

impl FieldLayout {
    /// Lane centre x positions of field `field`.
    pub fn lane_xs(&self, field: usize, columns: usize) -> impl Iterator<Item = f32> + '_ {
        let c = self.centers[field];
        let s = self.spacing;
        (0..columns).map(move |i| c + (i as f32 - (columns as f32 - 1.0) * 0.5) * s)
    }

    /// Ready-made [`LaneView`]s for field `field` (dance rotations, no glow).
    pub fn lanes(&self, field: usize, columns: usize) -> Vec<LaneView> {
        self.lane_xs(field, columns)
            .enumerate()
            .map(|(i, x)| LaneView::new(x, dance_rotation(i)))
            .collect()
    }
}

/// Lay out `fields` notefields of `columns` columns across a canvas `canvas_width` wide.
///
/// Each field gets an equal slot; the column spacing is `preferred_spacing`, shrunk
/// if needed so a field plus `gap` fits its slot. SOLO = 1x4, DOUBLES = 1x8,
/// 2P/3P/4P = 2..4 x 4, 2P DOUBLE = 2x8.
pub fn layout_fields(
    canvas_width: f32,
    fields: usize,
    columns: usize,
    preferred_spacing: f32,
    gap: f32,
) -> FieldLayout {
    let fields = fields.max(1);
    let columns = columns.max(1);
    let slot = canvas_width / fields as f32;
    let spacing = preferred_spacing.min((slot - gap).max(1.0) / columns as f32);
    let centers = (0..fields).map(|i| (i as f32 + 0.5) * slot).collect();
    FieldLayout { centers, spacing }
}

/// Append the sprites of a notefield to `out` (all from the atlas → one batch).
///
/// Order: receptors, receptor glow, hold/roll bodies, heads/taps/mines (later
/// notes first so earlier ones end up on top), judgment flashes.
///
/// A textured skin ([`NoteSkin::Textured`]) uses `textured` when it is
/// installed (else the flat shapes).
pub fn build_notefield(
    view: &NotefieldView<'_>,
    shapes: &ShapeTable,
    textured: Option<&SkinTable>,
    out: &mut DrawList,
) {
    if let (NoteSkin::Textured(_), Some(t)) = (view.skin, textured) {
        build_skinned(view, t, out);
        return;
    }
    let tex = TextureId::ATLAS;
    let size = view.note_size;
    let fa = view.alpha.clamp(0.0, 1.0);
    let skin = view.skin;
    let uv = |s: Shape| shapes.skin_uv(skin, s);

    // Receptors.
    let rc = Color::WHITE
        .lerp(view.accent, 0.45)
        .scale_rgb(0.85 + 0.15 * view.beat_pulse.clamp(0.0, 1.0));
    for lane in view.lanes {
        let a = fa * lane.alpha;
        if a <= 0.0 {
            continue;
        }
        let z = size * lane.zoom;
        out.push(
            tex,
            Instance::new(
                lane.receptor(view.receptor_y),
                [z, z],
                lane.rotation + lane.spin,
                uv(Shape::Receptor),
                rc.with_alpha(a),
                Blend::Alpha,
            ),
        );
    }
    for lane in view.lanes {
        let a = fa * lane.alpha;
        if lane.glow > 0.0 && a > 0.0 {
            let col = Color::WHITE
                .lerp(view.accent, 0.3)
                .with_alpha(lane.glow.clamp(0.0, 1.0) * 0.8 * a);
            let z = size * lane.zoom;
            out.push(
                tex,
                Instance::new(
                    lane.receptor(view.receptor_y),
                    [z, z],
                    lane.rotation + lane.spin,
                    uv(Shape::ReceptorGlow),
                    col,
                    Blend::Additive,
                ),
            );
        }
    }

    // Bodies (behind every head).
    let body_w = size * BODY_WIDTH;
    let tile_h = size * BODY_TILE as f32 / NOTE_TEX as f32;
    for note in view.notes.iter().rev() {
        let Some(lane) = view.lanes.get(note.column as usize) else {
            continue;
        };
        if !matches!(note.kind, NoteKind::Hold | NoteKind::Roll) || note.hold_length == 0.0 {
            continue;
        }
        let roll = note.kind == NoteKind::Roll;
        let base = if roll { ROLL_COLOR } else { HOLD_COLOR };
        let tint = match note.hold_state {
            HoldState::Pending => base.scale_rgb(0.85),
            HoldState::Held => base.lerp(Color::WHITE, 0.25),
            HoldState::Dropped => DROPPED_COLOR,
        }
        .with_alpha(note.alpha * fa);
        let (body, cap) = if roll {
            (Shape::RollBody, Shape::RollCap)
        } else {
            (Shape::HoldBody, Shape::HoldCap)
        };
        let points = path_of(view, note);
        if !points.is_empty() {
            let body = BodyArt {
                uv: uv(body),
                grey: note.grey,
                width: body_w,
                // Rolls tile (stripes must not stretch); holds stretch.
                tile: if roll { tile_h } else { 0.0 },
                cap_uv: uv(cap),
                cap_w: body_w,
                cap_h: body_w * 0.5,
            };
            draw_bent_body(out, tex, points, &body, tint);
            continue;
        }
        let w = body_w * note.zoom;
        let x = lane.x + note.dx;
        let dir = note.hold_length.signum();
        let len = note.hold_length.abs();
        let cap_h = w * 0.5;
        let body_len = (len - cap_h).max(0.0);
        // Body: tiled for rolls (stripes must not stretch), stretched for plain holds.
        let start = note.y;
        if roll {
            let uv = uv(body);
            let th = tile_h * note.zoom;
            let mut done = 0.0;
            while done < body_len {
                let seg = (body_len - done).min(th);
                let t = seg / th;
                let cy = start + dir * (done + seg * 0.5);
                let seg_uv = if dir > 0.0 {
                    uv.sub_v(0.0, t)
                } else {
                    uv.sub_v(1.0 - t, 1.0)
                };
                out.push(
                    tex,
                    Instance::new([x, cy], [w, seg], 0.0, seg_uv, tint, Blend::Alpha),
                );
                done += seg;
            }
        } else if body_len > 0.0 {
            let cy = start + dir * body_len * 0.5;
            out.push(
                tex,
                Instance::new([x, cy], [w, body_len], 0.0, uv(body), tint, Blend::Alpha),
            );
        }
        // Tail cap; flipped for upward tails.
        let cy = start + dir * (body_len + cap_h * 0.5);
        let cap_uv = uv(cap);
        let cap_uv = if dir > 0.0 {
            cap_uv
        } else {
            UvRect {
                v0: cap_uv.v1,
                v1: cap_uv.v0,
                ..cap_uv
            }
        };
        out.push(
            tex,
            Instance::new([x, cy], [w, cap_h], 0.0, cap_uv, tint, Blend::Alpha),
        );
    }

    // Heads, taps and mines: later notes first so earlier ones are on top.
    for note in view.notes.iter().rev() {
        let Some(lane) = view.lanes.get(note.column as usize) else {
            continue;
        };
        let a = note.alpha * fa;
        let c = note.pos(lane);
        let z = size * note.zoom;
        let (shape, rot, tint) = match note.kind {
            NoteKind::Mine => (Shape::Mine, note.spin, Color::WHITE),
            _ => (
                Shape::Arrow(note.quant),
                lane.rotation + note.spin,
                if note.hold_state == HoldState::Dropped {
                    Color::rgb(0.6, 0.6, 0.6)
                } else {
                    Color::WHITE
                },
            ),
        };
        if a > 0.0 {
            out.push(
                tex,
                Instance::new(c, [z, z], rot, uv(shape), tint.with_alpha(a), Blend::Alpha)
                    .greyed(note.grey),
            );
        }
        push_glow(out, tex, c, [z, z], rot, uv(shape), note.glow * fa);
    }

    // Judgment flashes over the receptors.
    for lane in view.lanes {
        if lane.flash > 0.0 {
            let f = lane.flash.clamp(0.0, 1.0);
            let grow = size * lane.zoom * (1.0 + 0.5 * (1.0 - f));
            let col = lane.flash_color.with_alpha(f * fa);
            out.push(
                tex,
                Instance::new(
                    lane.receptor(view.receptor_y),
                    [grow, grow],
                    0.0,
                    shapes.uv(Shape::Flash),
                    col,
                    Blend::Additive,
                ),
            );
        }
    }
}

/// White additive copy of a sprite (Hidden / Sudden glow).
fn push_glow(
    out: &mut DrawList,
    tex: TextureId,
    c: [f32; 2],
    size: [f32; 2],
    rot: f32,
    uv: UvRect,
    glow: f32,
) {
    if glow > 0.0 {
        out.push(
            tex,
            Instance::new(
                c,
                size,
                rot,
                uv,
                Color::WHITE.with_alpha(glow.min(1.0)),
                Blend::Additive,
            ),
        );
    }
}

/// The path points of a bent hold body (empty = straight).
fn path_of<'a>(view: &NotefieldView<'a>, note: &NoteView) -> &'a [PathPoint] {
    let s = note.path.start as usize;
    let e = s + note.path.len as usize;
    if note.path.len < 2 || e > view.hold_path.len() {
        return &[];
    }
    &view.hold_path[s..e]
}

/// Hold body art for [`draw_bent_body`].
struct BodyArt {
    uv: UvRect,
    /// Without its colours.
    grey: bool,
    width: f32,
    /// Tile height (0 = stretch over the whole body).
    tile: f32,
    cap_uv: UvRect,
    cap_w: f32,
    cap_h: f32,
}

/// Draw a hold body along `points` (head first) as short straight
/// segments, each turned to follow the path, then the tail cap.
fn draw_bent_body(
    out: &mut DrawList,
    tex: TextureId,
    points: &[PathPoint],
    art: &BodyArt,
    tint: Color,
) {
    let seg_len = |a: &PathPoint, b: &PathPoint| ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    // Drop points closer than 1.5 px to the last kept one: tiny pieces
    // would spin to odd angles where a path folds back on itself.
    let mut kept: Vec<PathPoint> = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        match kept.last() {
            Some(l) if seg_len(l, p) < 1.5 && i + 1 < points.len() => {}
            _ => kept.push(*p),
        }
    }
    if kept.len() < 2 {
        return;
    }
    let points = &kept[..];
    let total: f32 = points.windows(2).map(|w| seg_len(&w[0], &w[1])).sum();
    let last = points[points.len() - 1];
    let cap_h = art.cap_h * last.zoom;
    let body_len = (total - cap_h).max(0.0);
    let ta = tint.a;
    let mut at = 0.0;
    let mut cap_at: Option<([f32; 2], f32, f32)> = None;
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = seg_len(&a, &b);
        if len <= 1e-4 {
            continue;
        }
        let rot = (-(b.x - a.x)).atan2(b.y - a.y);
        let lerp = |t: f32| [a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t];
        // Body pieces of this segment: up to `body_len`, cut at tile edges.
        let mut s0 = at;
        let end = (at + len).min(body_len);
        while s0 < end {
            let mut s1 = end;
            if art.tile > 0.0 {
                let next_edge = ((s0 / art.tile).floor() + 1.0) * art.tile;
                s1 = s1.min(next_edge);
            }
            let (t0, t1) = ((s0 - at) / len, (s1 - at) / len);
            let (p0, p1) = (lerp(t0), lerp(t1));
            let zoom = a.zoom + (b.zoom - a.zoom) * (t0 + t1) * 0.5;
            let uv = if art.tile > 0.0 {
                let base = (s0 / art.tile).floor() * art.tile;
                art.uv.sub_v((s0 - base) / art.tile, (s1 - base) / art.tile)
            } else {
                art.uv
                    .sub_v(s0 / body_len.max(1e-3), s1 / body_len.max(1e-3))
            };
            let alpha = ta * a.alpha.min(b.alpha);
            if alpha > 0.0 {
                out.push(
                    tex,
                    Instance::new(
                        [(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5],
                        // A little longer so neighbouring pieces meet
                        // on the outside of a bend.
                        [
                            art.width * zoom,
                            (s1 - s0) + (art.width * zoom * 0.06).max(0.5),
                        ],
                        rot,
                        uv,
                        tint.with_alpha(alpha),
                        Blend::Alpha,
                    )
                    .greyed(art.grey),
                );
            }
            s0 = s1;
        }
        let mid = body_len + cap_h * 0.5;
        if cap_at.is_none() && at + len >= mid {
            let p = lerp(((mid - at) / len).clamp(0.0, 1.0));
            cap_at = Some((p, rot, b.alpha));
        }
        at += len;
    }
    if let Some((p, rot, alpha)) = cap_at {
        let alpha = ta * alpha;
        if alpha > 0.0 {
            out.push(
                tex,
                Instance::new(
                    p,
                    [art.cap_w * last.zoom, cap_h],
                    rot,
                    art.cap_uv,
                    tint.with_alpha(alpha),
                    Blend::Alpha,
                )
                .greyed(art.grey),
            );
        }
    }
}

/// A textured skin's notefield (see [`crate::skin`] for the mapping).
pub fn build_skinned(view: &NotefieldView<'_>, t: &SkinTable, out: &mut DrawList) {
    let parts = t.parts_texture;
    let size = view.note_size;
    let fa = view.alpha.clamp(0.0, 1.0);
    let beat = view.beat;
    // The art points down; lanes rotate clockwise from up.
    let rot = |lane: &LaneView| lane.rotation + PI;
    let sz = |p: Part, z: f32| [p.size[0] * size * z, p.size[1] * size * z];

    // Receptors: the beat frame with its brightness ramp, untinted (a
    // StepMania skin's receptors never take the player colour). While
    // pressed: the skin's press overlay, or an additive copy at 20 %.
    let (rp, bright, _) = t.receptor_at(beat);
    let rrot = |lane: &LaneView| lane.spin + if t.receptor_rotates { rot(lane) } else { 0.0 };
    for lane in view.lanes {
        let a = fa * lane.alpha;
        if a <= 0.0 {
            continue;
        }
        let rc = Color::WHITE.scale_rgb(bright).with_alpha(a);
        out.push(
            parts,
            Instance::new(
                lane.receptor(view.receptor_y),
                sz(rp, lane.zoom),
                rrot(lane),
                rp.uv,
                rc,
                Blend::Alpha,
            ),
        );
    }
    for lane in view.lanes {
        let la = fa * lane.alpha;
        if lane.glow > 0.0 && la > 0.0 {
            let g = lane.glow.clamp(0.0, 1.0) * la;
            // A skin without a press texture glows with its receptor,
            // added over itself and swelling a little with the flash.
            let (p, a, grow) = match t.receptor_press {
                Some(p) => (p, 0.8 * g, 1.0),
                None => (rp, 0.7 * g, 1.0 + 0.12 * g),
            };
            let [w, h] = sz(p, lane.zoom);
            out.push(
                parts,
                Instance::new(
                    lane.receptor(view.receptor_y),
                    [w * grow, h * grow],
                    rrot(lane),
                    p.uv,
                    Color::WHITE.with_alpha(a),
                    Blend::Additive,
                ),
            );
        }
    }

    // Hold and roll bodies, then their bottom caps.
    for note in view.notes.iter().rev() {
        let Some(lane) = view.lanes.get(note.column as usize) else {
            continue;
        };
        if !matches!(note.kind, NoteKind::Hold | NoteKind::Roll) || note.hold_length == 0.0 {
            continue;
        }
        let roll = note.kind == NoteKind::Roll;
        let active = usize::from(note.hold_state == HoldState::Held);
        let tint = if note.hold_state == HoldState::Dropped {
            skin::let_go_color(t.let_go)
        } else {
            Color::WHITE
        }
        .with_alpha(note.alpha * fa);
        let (body, cap) = if roll {
            (t.roll_body[active].at(beat), t.roll_cap[active].at(beat))
        } else {
            (t.hold_body[active].at(beat), t.hold_cap[active].at(beat))
        };
        let points = path_of(view, note);
        if !points.is_empty() {
            let art = BodyArt {
                uv: body.uv,
                grey: note.grey,
                width: size * body.size[0],
                tile: (size * body.size[1]).max(1.0),
                cap_uv: cap.uv,
                cap_w: size * cap.size[0],
                cap_h: size * cap.size[1],
            };
            draw_bent_body(out, parts, points, &art, tint);
            continue;
        }
        let z = note.zoom;
        let x = lane.x + note.dx;
        let tile_h = (size * body.size[1] * z).max(1.0);
        let body_w = size * body.size[0] * z;
        let dir = note.hold_length.signum();
        let len = note.hold_length.abs();
        let cap_h = size * cap.size[1] * z;
        let body_len = (len - cap_h).max(0.0);
        let mut done = 0.0;
        while done < body_len {
            let seg = (body_len - done).min(tile_h);
            let k = seg / tile_h;
            let cy = note.y + dir * (done + seg * 0.5);
            let f = body.uv.sub_v(0.0, k);
            let uv = if dir > 0.0 {
                f
            } else {
                UvRect {
                    v0: f.v1,
                    v1: f.v0,
                    ..f
                }
            };
            out.push(
                parts,
                Instance::new([x, cy], [body_w, seg], 0.0, uv, tint, Blend::Alpha)
                    .greyed(note.grey),
            );
            done += seg;
        }
        let cy = note.y + dir * (body_len + cap_h * 0.5);
        let cuv = if dir > 0.0 {
            cap.uv
        } else {
            UvRect {
                v0: cap.uv.v1,
                v1: cap.uv.v0,
                ..cap.uv
            }
        };
        out.push(
            parts,
            Instance::new(
                [x, cy],
                [size * cap.size[0] * z, cap_h],
                0.0,
                cuv,
                tint,
                Blend::Alpha,
            )
            .greyed(note.grey),
        );
    }

    // Heads, taps and mines: later notes first so earlier ones are on top.
    let (mine_uv, mine_rot) = t.mine_uv(beat);
    for note in view.notes.iter().rev() {
        let Some(lane) = view.lanes.get(note.column as usize) else {
            continue;
        };
        let a = note.alpha * fa;
        let c = note.pos(lane);
        let (texture, sq, r, uv, tint) = match note.kind {
            NoteKind::Mine => {
                let m = size * t.mine_size * note.zoom;
                (parts, [m, m], mine_rot + note.spin, mine_uv, Color::WHITE)
            }
            _ => {
                let s = size * t.tap_size * note.zoom;
                let tint = if note.hold_state == HoldState::Dropped {
                    Color::rgb(0.6, 0.6, 0.6)
                } else {
                    Color::WHITE
                };
                (
                    t.taps_texture,
                    [s, s],
                    rot(lane) + note.spin,
                    t.tap_uv(note.quant, beat),
                    tint,
                )
            }
        };
        if a > 0.0 {
            out.push(
                texture,
                Instance::new(c, sq, r, uv, tint.with_alpha(a), Blend::Alpha).greyed(note.grey),
            );
        }
        push_glow(out, texture, c, sq, r, uv, note.glow * fa);
    }

    // Explosions over the receptors.
    for lane in view.lanes {
        let c = lane.receptor(view.receptor_y);
        if let (true, Some(hp)) = (lane.holding, t.hold_explosion) {
            // Held: steady, with a quick glow shimmer (glowshift).
            let shimmer = 0.85 + 0.15 * (beat * 40.0).sin().abs();
            let col = Color::WHITE.with_alpha(shimmer * fa);
            let r = if t.hold_explosion_rotates {
                rot(lane)
            } else {
                0.0
            };
            out.push(
                parts,
                Instance::new(c, sz(hp, lane.zoom), r, hp.uv, col, Blend::Alpha),
            );
        }
        if let Some(e) = lane.explosion {
            if (0.0..skin::EXPLOSION_SECONDS).contains(&e.age) {
                if let Some((p, tint)) = t.explosion(e.tier, e.bright) {
                    // zoom 1.1 -> 1.0 accelerating; alpha 1 -> 0.
                    let k = e.age / skin::EXPLOSION_SECONDS;
                    let ease = k * k;
                    let z = 1.1 - 0.1 * ease;
                    let col = tint.with_alpha((1.0 - ease) * fa);
                    let [w, h] = sz(p, lane.zoom);
                    let r = if t.explosion_rotates { rot(lane) } else { 0.0 };
                    out.push(
                        parts,
                        Instance::new(c, [w * z, h * z], r, p.uv, col, Blend::Alpha).greyed(e.grey),
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::ShelfPacker;
    use crate::shapes::{build_shapes, Image};

    fn table() -> ShapeTable {
        let mut img = Image::new(1024, 1024);
        let mut packer = ShelfPacker::new(1024, 1024, 2);
        build_shapes(&mut img, &mut packer, false)
    }

    #[test]
    fn layouts_for_every_play_mode_fit_the_canvas() {
        // (fields, columns): SOLO, DOUBLES, 2P, 3P, 4P, 2P DOUBLE
        for (fields, cols) in [(1, 4), (1, 8), (2, 4), (3, 4), (4, 4), (2, 8)] {
            for width in [1920.0, 1280.0] {
                let l = layout_fields(width, fields, cols, 128.0 * width / 1920.0, 24.0);
                assert_eq!(l.centers.len(), fields);
                let mut all: Vec<f32> = Vec::new();
                for f in 0..fields {
                    let xs: Vec<f32> = l.lane_xs(f, cols).collect();
                    assert_eq!(xs.len(), cols);
                    // Lanes are evenly spaced and centred on the field.
                    let mid = (xs[0] + xs[cols - 1]) * 0.5;
                    assert!((mid - l.centers[f]).abs() < 1e-3);
                    all.extend(xs);
                }
                // Nothing leaves the canvas and fields don't overlap.
                let half = l.spacing * 0.5;
                assert!(
                    all.iter().all(|&x| x - half >= 0.0 && x + half <= width),
                    "{fields}x{cols} @ {width}"
                );
                assert!(all.windows(2).all(|w| w[1] - w[0] >= l.spacing - 1e-3));
            }
        }
        let solo = layout_fields(1920.0, 1, 4, 128.0, 24.0);
        assert_eq!(solo.spacing, 128.0);
        assert_eq!(solo.centers, vec![960.0]);
        let four = layout_fields(1920.0, 4, 4, 128.0, 24.0);
        assert!(four.spacing < 128.0);
    }

    #[test]
    fn dance_rotations_cycle_ldur() {
        assert_eq!(dance_rotation(0), -FRAC_PI_2);
        assert_eq!(dance_rotation(1), PI);
        assert_eq!(dance_rotation(2), 0.0);
        assert_eq!(dance_rotation(3), FRAC_PI_2);
        assert_eq!(dance_rotation(4), dance_rotation(0));
        assert_eq!(dance_rotation(7), dance_rotation(3));
    }

    #[test]
    fn notefield_sprite_counts_and_order() {
        let shapes = table();
        let l = layout_fields(1920.0, 1, 8, 110.0, 24.0);
        let mut lanes = l.lanes(0, 8);
        lanes[2].glow = 1.0;
        lanes[5].flash = 0.5;
        let notes = [
            NoteView {
                kind: NoteKind::Hold,
                hold_length: 400.0,
                hold_state: HoldState::Held,
                ..NoteView::tap(1, 200.0, Quant::Q8)
            },
            NoteView::tap(0, 300.0, Quant::Q4),
            NoteView {
                kind: NoteKind::Roll,
                hold_length: 300.0,
                ..NoteView::tap(6, 500.0, Quant::Q16)
            },
            NoteView {
                kind: NoteKind::Mine,
                ..NoteView::tap(7, 600.0, Quant::Q4)
            },
        ];
        let view = NotefieldView {
            lanes: &lanes,
            receptor_y: 150.0,
            note_size: 110.0,
            notes: &notes,
            beat_pulse: 0.0,
            beat: 0.0,
            alpha: 1.0,
            skin: NoteSkin::Flat,
            accent: Color::WHITE,
            hold_path: &[],
        };
        let mut dl = DrawList::default();
        build_notefield(&view, &shapes, None, &mut dl);
        // One draw call for the whole field.
        assert_eq!(dl.batches.len(), 1);
        let roll_tiles =
            ((300.0 - 110.0 * BODY_WIDTH * 0.5) / (110.0 * 0.5) as f32).ceil() as usize;
        let expected = 8 /*receptors*/ + 1 /*glow*/ + 2 /*hold body+cap*/ + roll_tiles + 1 /*roll cap*/ + 4 /*heads*/ + 1 /*flash*/;
        assert_eq!(dl.instances.len(), expected);
        // The first note in time (y=200, the hold head) is drawn after the later ones.
        let heads: Vec<f32> = dl.instances[dl.instances.len() - 5..dl.instances.len() - 1]
            .iter()
            .map(|i| i.pos[1])
            .collect();
        assert_eq!(heads, vec![600.0, 500.0, 300.0, 200.0]);
        // Hold body spans head → tail.
        let body = *dl
            .instances
            .iter()
            .find(|i| i.pos[0] == lanes[1].x && i.size[1] > 200.0)
            .unwrap();
        assert!((body.pos[1] - body.size[1] * 0.5 - 200.0).abs() < 1e-3);
    }

    #[test]
    fn bent_hold_bodies_follow_their_path() {
        let shapes = table();
        let lanes = layout_fields(1920.0, 1, 4, 128.0, 0.0).lanes(0, 4);
        // A hold whose body swings right as it goes down.
        let path = [
            PathPoint {
                x: lanes[0].x,
                y: 200.0,
                zoom: 1.0,
                alpha: 1.0,
            },
            PathPoint {
                x: lanes[0].x + 60.0,
                y: 300.0,
                zoom: 1.0,
                alpha: 1.0,
            },
            PathPoint {
                x: lanes[0].x + 60.0,
                y: 400.0,
                zoom: 1.0,
                alpha: 1.0,
            },
        ];
        let notes = [NoteView {
            kind: NoteKind::Hold,
            hold_length: 200.0,
            path: PathRange { start: 0, len: 3 },
            ..NoteView::tap(0, 200.0, Quant::Q4)
        }];
        let view = NotefieldView {
            lanes: &lanes,
            receptor_y: 100.0,
            note_size: 128.0,
            notes: &notes,
            beat_pulse: 0.0,
            beat: 0.0,
            alpha: 1.0,
            skin: NoteSkin::Flat,
            accent: Color::WHITE,
            hold_path: &path,
        };
        let mut dl = DrawList::default();
        build_notefield(&view, &shapes, None, &mut dl);
        // 4 receptors, 2 body pieces + cap, 1 head.
        assert_eq!(dl.instances.len(), 4 + 3 + 1);
        let first_piece = dl.instances[4];
        // Turned toward the lower right (clockwise from straight down).
        assert!(first_piece.pos[0] > lanes[0].x && first_piece.pos[1] > 200.0);
        let straight = dl.instances[5];
        assert!((straight.pos[0] - (lanes[0].x + 60.0)).abs() < 1e-3);
    }

    #[test]
    fn out_of_range_columns_are_ignored() {
        let shapes = table();
        let lanes = layout_fields(1920.0, 1, 4, 128.0, 0.0).lanes(0, 4);
        let notes = [NoteView::tap(9, 300.0, Quant::Q4)];
        let view = NotefieldView {
            lanes: &lanes,
            receptor_y: 100.0,
            note_size: 128.0,
            notes: &notes,
            beat_pulse: 1.0,
            beat: 0.0,
            alpha: 1.0,
            skin: NoteSkin::Classic,
            accent: Color::hex(0xEC008C),
            hold_path: &[],
        };
        let mut dl = DrawList::default();
        build_notefield(&view, &shapes, None, &mut dl);
        assert_eq!(dl.instances.len(), 4);
    }
}
