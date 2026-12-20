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
        }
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
        }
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
    let sq = [size, size];
    let skin = view.skin;
    let uv = |s: Shape| shapes.skin_uv(skin, s);

    // Receptors.
    let rc = Color::WHITE
        .lerp(view.accent, 0.45)
        .scale_rgb(0.85 + 0.15 * view.beat_pulse.clamp(0.0, 1.0))
        .with_alpha(fa);
    for lane in view.lanes {
        let c = [lane.x, view.receptor_y];
        out.push(
            tex,
            Instance::new(c, sq, lane.rotation, uv(Shape::Receptor), rc, Blend::Alpha),
        );
    }
    for lane in view.lanes {
        if lane.glow > 0.0 {
            let c = [lane.x, view.receptor_y];
            let col = Color::WHITE
                .lerp(view.accent, 0.3)
                .with_alpha(lane.glow.clamp(0.0, 1.0) * 0.8 * fa);
            out.push(
                tex,
                Instance::new(
                    c,
                    sq,
                    lane.rotation,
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
        let dir = note.hold_length.signum();
        let len = note.hold_length.abs();
        let cap_h = body_w * 0.5;
        let body_len = (len - cap_h).max(0.0);
        // Body: tiled for rolls (stripes must not stretch), stretched for plain holds.
        let start = note.y;
        if roll {
            let uv = uv(body);
            let mut done = 0.0;
            while done < body_len {
                let seg = (body_len - done).min(tile_h);
                let t = seg / tile_h;
                let cy = start + dir * (done + seg * 0.5);
                let seg_uv = if dir > 0.0 {
                    uv.sub_v(0.0, t)
                } else {
                    uv.sub_v(1.0 - t, 1.0)
                };
                out.push(
                    tex,
                    Instance::new([lane.x, cy], [body_w, seg], 0.0, seg_uv, tint, Blend::Alpha),
                );
                done += seg;
            }
        } else if body_len > 0.0 {
            let cy = start + dir * body_len * 0.5;
            out.push(
                tex,
                Instance::new(
                    [lane.x, cy],
                    [body_w, body_len],
                    0.0,
                    uv(body),
                    tint,
                    Blend::Alpha,
                ),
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
            Instance::new(
                [lane.x, cy],
                [body_w, cap_h],
                0.0,
                cap_uv,
                tint,
                Blend::Alpha,
            ),
        );
    }

    // Heads, taps and mines: later notes first so earlier ones are on top.
    for note in view.notes.iter().rev() {
        let Some(lane) = view.lanes.get(note.column as usize) else {
            continue;
        };
        let a = note.alpha * fa;
        let c = [lane.x, note.y];
        match note.kind {
            NoteKind::Mine => out.push(
                tex,
                Instance::new(
                    c,
                    sq,
                    0.0,
                    uv(Shape::Mine),
                    Color::WHITE.with_alpha(a),
                    Blend::Alpha,
                ),
            ),
            _ => {
                let tint = if note.hold_state == HoldState::Dropped {
                    Color::rgb(0.6, 0.6, 0.6)
                } else {
                    Color::WHITE
                };
                out.push(
                    tex,
                    Instance::new(
                        c,
                        sq,
                        lane.rotation,
                        uv(Shape::Arrow(note.quant)),
                        tint.with_alpha(a),
                        Blend::Alpha,
                    ),
                );
            }
        }
    }

    // Judgment flashes over the receptors.
    for lane in view.lanes {
        if lane.flash > 0.0 {
            let f = lane.flash.clamp(0.0, 1.0);
            let grow = size * (1.0 + 0.5 * (1.0 - f));
            let col = lane.flash_color.with_alpha(f * fa);
            out.push(
                tex,
                Instance::new(
                    [lane.x, view.receptor_y],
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

/// A textured skin's notefield (see [`crate::skin`] for the mapping).
pub fn build_skinned(view: &NotefieldView<'_>, t: &SkinTable, out: &mut DrawList) {
    let parts = t.parts_texture;
    let size = view.note_size;
    let fa = view.alpha.clamp(0.0, 1.0);
    let beat = view.beat;
    // The art points down; lanes rotate clockwise from up.
    let rot = |lane: &LaneView| lane.rotation + PI;
    let sz = |p: Part| [p.size[0] * size, p.size[1] * size];

    // Receptors: the beat frame with its brightness ramp, untinted (a
    // StepMania skin's receptors never take the player colour). While
    // pressed: the skin's press overlay, or an additive copy at 20 %.
    let (rp, bright, _) = t.receptor_at(beat);
    let rc = Color::WHITE.scale_rgb(bright).with_alpha(fa);
    let rrot = |lane: &LaneView| if t.receptor_rotates { rot(lane) } else { 0.0 };
    for lane in view.lanes {
        let c = [lane.x, view.receptor_y];
        out.push(
            parts,
            Instance::new(c, sz(rp), rrot(lane), rp.uv, rc, Blend::Alpha),
        );
    }
    for lane in view.lanes {
        if lane.glow > 0.0 {
            let c = [lane.x, view.receptor_y];
            let g = lane.glow.clamp(0.0, 1.0) * fa;
            // A skin without a press texture glows with its receptor,
            // added over itself and swelling a little with the flash.
            let (p, a, grow) = match t.receptor_press {
                Some(p) => (p, 0.8 * g, 1.0),
                None => (rp, 0.7 * g, 1.0 + 0.12 * g),
            };
            let [w, h] = sz(p);
            out.push(
                parts,
                Instance::new(
                    c,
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
        let tile_h = (size * body.size[1]).max(1.0);
        let body_w = size * body.size[0];
        let dir = note.hold_length.signum();
        let len = note.hold_length.abs();
        let cap_h = size * cap.size[1];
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
                Instance::new([lane.x, cy], [body_w, seg], 0.0, uv, tint, Blend::Alpha),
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
                [lane.x, cy],
                [size * cap.size[0], cap_h],
                0.0,
                cuv,
                tint,
                Blend::Alpha,
            ),
        );
    }

    // Heads, taps and mines: later notes first so earlier ones are on top.
    let (mine_uv, mine_rot) = t.mine_uv(beat);
    let tap_sq = [size * t.tap_size, size * t.tap_size];
    let mine_sq = [size * t.mine_size, size * t.mine_size];
    for note in view.notes.iter().rev() {
        let Some(lane) = view.lanes.get(note.column as usize) else {
            continue;
        };
        let a = note.alpha * fa;
        let c = [lane.x, note.y];
        match note.kind {
            NoteKind::Mine => out.push(
                parts,
                Instance::new(
                    c,
                    mine_sq,
                    mine_rot,
                    mine_uv,
                    Color::WHITE.with_alpha(a),
                    Blend::Alpha,
                ),
            ),
            _ => {
                let tint = if note.hold_state == HoldState::Dropped {
                    Color::rgb(0.6, 0.6, 0.6)
                } else {
                    Color::WHITE
                };
                out.push(
                    t.taps_texture,
                    Instance::new(
                        c,
                        tap_sq,
                        rot(lane),
                        t.tap_uv(note.quant, beat),
                        tint.with_alpha(a),
                        Blend::Alpha,
                    ),
                );
            }
        }
    }

    // Explosions over the receptors.
    for lane in view.lanes {
        let c = [lane.x, view.receptor_y];
        if let (true, Some(hp)) = (lane.holding, t.hold_explosion) {
            // Held: steady, with a quick glow shimmer (glowshift).
            let shimmer = 0.85 + 0.15 * (beat * 40.0).sin().abs();
            let col = Color::WHITE.with_alpha(shimmer * fa);
            let r = if t.hold_explosion_rotates {
                rot(lane)
            } else {
                0.0
            };
            out.push(parts, Instance::new(c, sz(hp), r, hp.uv, col, Blend::Alpha));
        }
        if let Some(e) = lane.explosion {
            if (0.0..skin::EXPLOSION_SECONDS).contains(&e.age) {
                if let Some((p, tint)) = t.explosion(e.tier, e.bright) {
                    // zoom 1.1 -> 1.0 accelerating; alpha 1 -> 0.
                    let k = e.age / skin::EXPLOSION_SECONDS;
                    let ease = k * k;
                    let z = 1.1 - 0.1 * ease;
                    let col = tint.with_alpha((1.0 - ease) * fa);
                    let [w, h] = sz(p);
                    let r = if t.explosion_rotates { rot(lane) } else { 0.0 };
                    out.push(
                        parts,
                        Instance::new(c, [w * z, h * z], r, p.uv, col, Blend::Alpha),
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
        build_shapes(&mut img, &mut packer)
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
        };
        let mut dl = DrawList::default();
        build_notefield(&view, &shapes, None, &mut dl);
        assert_eq!(dl.instances.len(), 4);
    }
}
