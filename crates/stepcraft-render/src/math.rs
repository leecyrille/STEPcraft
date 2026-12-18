//! Virtual canvas → window mapping (letterboxing) and small geometry helpers.

/// Axis-aligned rectangle in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// New rectangle.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Centre point.
    pub fn center(&self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }

    /// Does the rectangle contain the point?
    pub fn contains(&self, p: [f32; 2]) -> bool {
        p[0] >= self.x && p[0] < self.x + self.w && p[1] >= self.y && p[1] < self.y + self.h
    }
}

/// How the fixed-size virtual canvas sits in the window: uniformly scaled to fit
/// and centred, with black bars on the sides (pillarbox) or top/bottom (letterbox).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Letterbox {
    /// Canvas size in virtual pixels.
    pub canvas: [f32; 2],
    /// Window size in physical pixels.
    pub window: [u32; 2],
    /// Physical pixels per virtual pixel.
    pub scale: f32,
    /// Where the canvas lands in the window, physical pixels (integer-aligned).
    pub viewport: Rect,
}

impl Letterbox {
    /// Fit `canvas` (virtual pixels) into a `window` (physical pixels).
    pub fn fit(canvas: [f32; 2], window: [u32; 2]) -> Self {
        let (ww, wh) = (window[0].max(1) as f32, window[1].max(1) as f32);
        let scale = (ww / canvas[0]).min(wh / canvas[1]);
        let w = (canvas[0] * scale).round().min(ww);
        let h = (canvas[1] * scale).round().min(wh);
        let x = ((ww - w) * 0.5).floor();
        let y = ((wh - h) * 0.5).floor();
        Self {
            canvas,
            window,
            scale,
            viewport: Rect::new(x, y, w, h),
        }
    }

    /// Window pixel → canvas coordinate (e.g. mouse position). May lie outside the canvas.
    pub fn window_to_canvas(&self, p: [f32; 2]) -> [f32; 2] {
        [
            (p[0] - self.viewport.x) * self.canvas[0] / self.viewport.w,
            (p[1] - self.viewport.y) * self.canvas[1] / self.viewport.h,
        ]
    }

    /// Canvas coordinate → window pixel.
    pub fn canvas_to_window(&self, p: [f32; 2]) -> [f32; 2] {
        [
            self.viewport.x + p[0] * self.viewport.w / self.canvas[0],
            self.viewport.y + p[1] * self.viewport.h / self.canvas[1],
        ]
    }
}

/// Column-major orthographic projection mapping canvas pixels (origin top-left,
/// y down) to clip space.
pub fn ortho(canvas: [f32; 2]) -> [[f32; 4]; 4] {
    let (w, h) = (canvas[0], canvas[1]);
    [
        [2.0 / w, 0.0, 0.0, 0.0],
        [0.0, -2.0 / h, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0, 1.0],
    ]
}

/// Apply a column-major 4x4 matrix to a 2D point (z = 0, w = 1).
pub fn transform_point(m: &[[f32; 4]; 4], p: [f32; 2]) -> [f32; 2] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[3][1],
    ]
}

/// Texture-coordinate rectangle (0..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvRect {
    /// Left.
    pub u0: f32,
    /// Top.
    pub v0: f32,
    /// Right.
    pub u1: f32,
    /// Bottom.
    pub v1: f32,
}

impl UvRect {
    /// The whole texture.
    pub const FULL: Self = Self {
        u0: 0.0,
        v0: 0.0,
        u1: 1.0,
        v1: 1.0,
    };

    /// UVs for a pixel rectangle inside a texture of `size`.
    pub fn from_pixels(x: u32, y: u32, w: u32, h: u32, size: [u32; 2]) -> Self {
        let (tw, th) = (size[0] as f32, size[1] as f32);
        Self {
            u0: x as f32 / tw,
            v0: y as f32 / th,
            u1: (x + w) as f32 / tw,
            v1: (y + h) as f32 / th,
        }
    }

    /// UVs that crop a `tex`-sized image to fill a `target` aspect ratio ("cover").
    pub fn cover(tex: [u32; 2], target: [f32; 2]) -> Self {
        let ta = tex[0].max(1) as f32 / tex[1].max(1) as f32;
        let ra = target[0] / target[1];
        if ta > ra {
            let w = ra / ta;
            Self {
                u0: 0.5 - w * 0.5,
                v0: 0.0,
                u1: 0.5 + w * 0.5,
                v1: 1.0,
            }
        } else {
            let h = ta / ra;
            Self {
                u0: 0.0,
                v0: 0.5 - h * 0.5,
                u1: 1.0,
                v1: 0.5 + h * 0.5,
            }
        }
    }

    /// The sub-rectangle `[t0, t1]` of this one vertically (for tiling hold bodies).
    pub fn sub_v(&self, t0: f32, t1: f32) -> Self {
        let h = self.v1 - self.v0;
        Self {
            v0: self.v0 + h * t0,
            v1: self.v0 + h * t1,
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letterbox_exact_and_scaled() {
        let lb = Letterbox::fit([1920.0, 1080.0], [1920, 1080]);
        assert_eq!(lb.viewport, Rect::new(0.0, 0.0, 1920.0, 1080.0));
        let lb = Letterbox::fit([1920.0, 1080.0], [1280, 720]);
        assert_eq!(lb.viewport, Rect::new(0.0, 0.0, 1280.0, 720.0));
        assert!((lb.scale - 2.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn pillarbox_on_4_3_and_letterbox_on_ultrawide() {
        let lb = Letterbox::fit([1920.0, 1080.0], [1024, 768]);
        assert_eq!(lb.viewport.w, 1024.0);
        assert_eq!(lb.viewport.h, 576.0);
        assert_eq!(lb.viewport.y, 96.0);
        let lb = Letterbox::fit([1920.0, 1080.0], [3440, 1440]);
        assert_eq!(lb.viewport.h, 1440.0);
        assert_eq!(lb.viewport.w, 2560.0);
        assert_eq!(lb.viewport.x, 440.0);
    }

    #[test]
    fn window_canvas_round_trip() {
        let lb = Letterbox::fit([1920.0, 1080.0], [1024, 768]);
        let c = lb.window_to_canvas([512.0, 384.0]);
        assert!((c[0] - 960.0).abs() < 1e-3 && (c[1] - 540.0).abs() < 1e-3);
        let w = lb.canvas_to_window([0.0, 0.0]);
        assert_eq!(w, [0.0, 96.0]);
        let back = lb.window_to_canvas(lb.canvas_to_window([123.0, 456.0]));
        assert!((back[0] - 123.0).abs() < 1e-3 && (back[1] - 456.0).abs() < 1e-3);
    }

    #[test]
    fn ortho_maps_corners() {
        let m = ortho([1920.0, 1080.0]);
        assert_eq!(transform_point(&m, [0.0, 0.0]), [-1.0, 1.0]);
        assert_eq!(transform_point(&m, [1920.0, 1080.0]), [1.0, -1.0]);
        assert_eq!(transform_point(&m, [960.0, 540.0]), [0.0, 0.0]);
    }

    #[test]
    fn cover_crops_to_aspect() {
        // 4:3 image onto 16:9 → crop top and bottom.
        let uv = UvRect::cover([800, 600], [1920.0, 1080.0]);
        assert_eq!((uv.u0, uv.u1), (0.0, 1.0));
        assert!((uv.v1 - uv.v0 - 0.75).abs() < 1e-5);
        // 21:9 image → crop sides.
        let uv = UvRect::cover([2100, 900], [1920.0, 1080.0]);
        assert_eq!((uv.v0, uv.v1), (0.0, 1.0));
        assert!(uv.u0 > 0.0 && uv.u1 < 1.0);
    }
}
