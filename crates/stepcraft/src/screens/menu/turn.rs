//! A profile's name on its way from running up its slab (beside the chosen
//! one) to lying across it (chosen): one movement that turns, grows and
//! travels, and runs backwards when the choice moves on. Of a name that
//! ends up on two lines, the second word drops under the first on the way.

use stepcraft_render::{Align, Color, Frame, TextStyle};

use super::look::{self, Line, NameSpace, UP};
use crate::theme::Fonts;

/// Where a name runs up its slab, and the sizes it may have there.
pub struct Upright<'a> {
    /// The slab's middle line at the height of [`look::AXIS`].
    pub x: f32,
    pub cy: f32,
    pub sizes: &'a [f32],
    pub length: f32,
}

/// Where it lies once its slab is open.
pub struct Open<'a> {
    pub x: f32,
    pub cy: f32,
    pub room: NameSpace<'a>,
}

/// A stretch of text at some moment of the turn.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    center: [f32; 2],
    px: f32,
    /// Radians clockwise from level.
    angle: f32,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// How far the turn has got for a slab `d` places from the chosen one:
/// 0 = upright, 1 = level. Eased, so it starts and stops gently.
pub fn progress(d: f32) -> f32 {
    part(1.0 - d.abs(), 0.0, 1.0)
}

fn between(a: Pose, b: Pose, t: f32) -> Pose {
    Pose {
        center: [0, 1].map(|i| mix(a.center[i], b.center[i], t)),
        px: mix(a.px, b.px, t),
        angle: mix(a.angle, b.angle, t),
    }
}

/// `t` between `from` and `to`, as an eased 0 to 1.
fn part(t: f32, from: f32, to: f32) -> f32 {
    let t = ((t - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Two words at `t`: like [`between`], but the second one first drops under
/// the line and then slides below the first, so that they never touch.
fn wrap(a: [Pose; 2], b: [Pose; 2], t: f32) -> [Pose; 2] {
    // The middle, and the way from it to the second word as the text lies:
    // along the line and down from it, in letter heights so that the gap
    // between the words grows with them.
    let split = |p: [Pose; 2]| {
        let m = [0, 1].map(|i| (p[0].center[i] + p[1].center[i]) * 0.5);
        let v = [p[1].center[0] - m[0], p[1].center[1] - m[1]];
        let (sin, cos) = p[1].angle.sin_cos();
        let px = p[1].px;
        (
            m,
            [
                (v[0] * cos + v[1] * sin) / px,
                (v[1] * cos - v[0] * sin) / px,
            ],
        )
    };
    let ((ma, va), (mb, vb)) = (split(a), split(b));
    let m = [0, 1].map(|i| mix(ma[i], mb[i], t));
    let v = [
        mix(va[0], vb[0], part(t, 0.3, 1.0)),
        mix(va[1], vb[1], part(t, 0.0, 0.5)),
    ];
    let place = |i: usize, k: f32| {
        let p = between(a[i], b[i], t);
        let (sin, cos) = p.angle.sin_cos();
        let v = [v[0] * k * p.px, v[1] * k * p.px];
        Pose {
            center: [
                m[0] + v[0] * cos - v[1] * sin,
                m[1] + v[0] * sin + v[1] * cos,
            ],
            ..p
        }
    };
    [place(0, -1.0), place(1, 1.0)]
}

/// Draws the name `t` of the way from `up` to `open` (see [`progress`]).
pub fn name(
    frame: &mut Frame<'_>,
    f: &Fonts,
    name: &str,
    up: &Upright<'_>,
    open: &Open<'_>,
    t: f32,
    color: Color,
) {
    let full = name.to_uppercase();
    let (up_px, cut) = look::fit(frame, f, &full, up.sizes, up.length);
    if t <= 0.0 {
        return look::text_up(frame, f, &cut, up.x, up.cy, up_px, color);
    }
    let lines = look::name_lines(frame, f, name, open.x, open.cy, &open.room);
    if t >= 1.0 {
        for l in &lines {
            look::text(frame, f, &l.s, l.x, l.cy, l.px, color, Align::Left);
        }
        return;
    }
    let level = |l: &Line| Pose {
        center: [l.x + look::text_w(frame, f, &l.s, l.px) * 0.5, l.cy],
        px: l.px,
        angle: 0.0,
    };
    // Upright, `along` its line from the middle.
    let (sin, cos) = UP.sin_cos();
    let mid = [look::lean_x(up.x, up.cy), up.cy];
    let upright = |along: f32| Pose {
        center: [mid[0] + along * cos, mid[1] + along * sin],
        px: up_px,
        angle: UP,
    };
    let width = |s: &str| frame.measure_text(f.display, s, up_px)[0];
    match lines.as_slice() {
        [a, b] => {
            let (w, wa, wb) = (width(&full), width(&a.s), width(&b.s));
            let from = [upright((wa - w) * 0.5), upright((w - wb) * 0.5)];
            let at = wrap(from, [level(a), level(b)], t);
            // A dash between the words goes as soon as they part.
            let dash = full[a.s.len()..full.len() - b.s.len()].trim();
            let gone = (1.0 - t * 5.0).clamp(0.0, 1.0);
            if !dash.is_empty() {
                let along = wa + (w - wa - wb) * 0.5 - w * 0.5;
                let dash_at = between(upright(along), at[0], t);
                let color = color.with_alpha(color.a * gone);
                draw(frame, f, dash, dash_at, (up_px, a.px), t, color);
            }
            for (l, p) in lines.iter().zip(at) {
                draw(frame, f, &l.s, p, (up_px, l.px), t, color);
            }
        }
        [l] => {
            let p = between(upright(0.0), level(l), t);
            draw(frame, f, &l.s, p, (up_px, l.px), t, color);
        }
        _ => {}
    }
}

/// Rasterizes the letters of a name that may open next, so that its turn
/// doesn't have to wait for them.
pub fn warm(frame: &mut Frame<'_>, f: &Fonts, name: &str, open: &Open<'_>) {
    for l in look::name_lines(frame, f, name, open.x, open.cy, &open.room) {
        frame.warm_text(f.display, &l.s, &TextStyle::new(l.px));
    }
}

/// One stretch of text at `p`, from the nearer of the two sizes (upright,
/// open) it rests at: a new size every frame would fill the glyph cache.
fn draw(
    frame: &mut Frame<'_>,
    f: &Fonts,
    s: &str,
    p: Pose,
    sizes: (f32, f32),
    t: f32,
    color: Color,
) {
    if color.a <= 0.004 {
        return;
    }
    let rest = if p.px * p.px > sizes.0 * sizes.1 {
        sizes.0.max(sizes.1)
    } else {
        sizes.0.min(sizes.1)
    };
    // A hair under the whole size: the same bitmaps, not snapped to pixels.
    let px = rest * 0.9997;
    let zoom = p.px / px;
    // The upright name has no tracking, the big open one has.
    let spacing = look::tracking(sizes.1) / sizes.1 * px * t;
    let w = crate::ui::spaced_width(frame, f.display, s, px, spacing);
    let (sin, cos) = p.angle.sin_cos();
    let up = -frame.cap_middle(f.display, px) * zoom;
    let mut x = -w * 0.5 * zoom;
    let mut buf = [0u8; 4];
    for ch in s.chars() {
        let g = ch.encode_utf8(&mut buf);
        frame.text_rotated(
            f.display,
            g,
            [
                p.center[0] + x * cos - up * sin,
                p.center[1] + x * sin + up * cos,
            ],
            &TextStyle::new(px).color(color).zoom(zoom),
            p.angle,
        );
        x += (frame.measure_text(f.display, g, px)[0] + spacing) * zoom;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(x: f32, y: f32, px: f32, angle: f32) -> Pose {
        Pose {
            center: [x, y],
            px,
            angle,
        }
    }

    #[test]
    fn the_turn_starts_upright_and_ends_level() {
        assert_eq!([-1.0, 1.0, 2.5].map(progress), [0.0; 3]);
        assert_eq!(progress(0.0), 1.0);
        // The same both ways, never back.
        for k in 0..20 {
            let d = k as f32 / 20.0;
            assert_eq!(progress(d), progress(-d));
            assert!(progress(d) > progress(d + 0.05));
        }
    }

    #[test]
    fn two_words_part_without_touching() {
        // Widths of the words upright, then level.
        let (sin, cos) = UP.sin_cos();
        let (w, wide) = ([60.0, 190.0], [110.0, 350.0]);
        let gap = 24.0;
        let (px, big) = (118.0, 220.0);
        let along = |v: f32| pose(300.0 + v * cos, 430.0 + v * sin, px, UP);
        let a = [along(-(w[1] + gap) * 0.5), along((w[0] + gap) * 0.5)];
        let b = [
            pose(520.0 + wide[0] * 0.5, 300.0, big, 0.0),
            pose(490.0 + wide[1] * 0.5, 480.0, big, 0.0),
        ];
        for (t, want) in [(0.0, a), (1.0, b)] {
            for (p, q) in wrap(a, b, t).into_iter().zip(want) {
                for i in 0..2 {
                    assert!((p.center[i] - q.center[i]).abs() < 0.01, "{p:?} {q:?}");
                }
            }
        }
        for k in 0..=50 {
            let t = k as f32 / 50.0;
            let [p, q] = wrap(a, b, t);
            let (sin, cos) = p.angle.sin_cos();
            let v = [q.center[0] - p.center[0], q.center[1] - p.center[1]];
            let (x, y) = (v[0] * cos + v[1] * sin, v[1] * cos - v[0] * sin);
            let half = (0..2).map(|i| mix(w[i], wide[i], t) * 0.5).sum::<f32>();
            // Capitals are 0.7 em tall.
            assert!(x >= half - 0.5 || y >= p.px * 0.7, "{t}: {x} {y}");
        }
    }
}
