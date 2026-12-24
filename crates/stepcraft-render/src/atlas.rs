//! Shelf (skyline-lite) rectangle packer for texture atlases.

/// A packed rectangle in atlas pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AtlasRect {
    /// Left.
    pub x: u32,
    /// Top.
    pub y: u32,
    /// Width.
    pub w: u32,
    /// Height.
    pub h: u32,
}

#[derive(Clone, Copy, Debug)]
struct Shelf {
    y: u32,
    h: u32,
    x: u32,
}

/// Packs rectangles into rows ("shelves"). Simple, fast and good enough for
/// glyphs and a few dozen procedural sprites. Every rectangle gets `padding`
/// empty pixels around it so linear filtering never bleeds between entries.
#[derive(Clone, Debug)]
pub struct ShelfPacker {
    width: u32,
    height: u32,
    padding: u32,
    shelves: Vec<Shelf>,
    /// Allocation mark that [`ShelfPacker::reset_to`] can roll back to.
    used_bottom: u32,
}

/// A rollback point (see [`ShelfPacker::mark`]).
#[derive(Clone, Debug)]
pub struct PackerMark {
    shelves: Vec<(u32, u32, u32)>,
    used_bottom: u32,
}

impl ShelfPacker {
    /// An empty `width` x `height` atlas.
    pub fn new(width: u32, height: u32, padding: u32) -> Self {
        Self {
            width,
            height,
            padding,
            shelves: Vec::new(),
            used_bottom: 0,
        }
    }

    /// Empty pixels kept around every entry.
    pub fn padding(&self) -> u32 {
        self.padding
    }

    /// Atlas size.
    pub fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    /// Reserve a `w` x `h` rectangle, or `None` if it does not fit.
    pub fn pack(&mut self, w: u32, h: u32) -> Option<AtlasRect> {
        let p = self.padding;
        let (pw, ph) = (w + 2 * p, h + 2 * p);
        if pw > self.width || ph > self.height {
            return None;
        }
        // Best fit: the shortest shelf that is tall enough and has room.
        let mut best: Option<usize> = None;
        for (i, s) in self.shelves.iter().enumerate() {
            if s.h >= ph && self.width - s.x >= pw {
                // Do not waste a very tall shelf on a tiny entry.
                if s.h > ph * 2 && ph < 32 {
                    continue;
                }
                if best.is_none_or(|b| self.shelves[b].h > s.h) {
                    best = Some(i);
                }
            }
        }
        let idx = match best {
            Some(i) => i,
            None => {
                if self.used_bottom + ph > self.height {
                    return None;
                }
                self.shelves.push(Shelf {
                    y: self.used_bottom,
                    h: ph,
                    x: 0,
                });
                self.used_bottom += ph;
                self.shelves.len() - 1
            }
        };
        let s = &mut self.shelves[idx];
        let r = AtlasRect {
            x: s.x + p,
            y: s.y + p,
            w,
            h,
        };
        s.x += pw;
        Some(r)
    }

    /// Remember the current state (e.g. after the permanent sprites are packed).
    pub fn mark(&self) -> PackerMark {
        PackerMark {
            shelves: self.shelves.iter().map(|s| (s.y, s.h, s.x)).collect(),
            used_bottom: self.used_bottom,
        }
    }

    /// Forget everything packed after `mark` (e.g. flush the glyph cache).
    pub fn reset_to(&mut self, mark: &PackerMark) {
        self.shelves = mark
            .shelves
            .iter()
            .map(|&(y, h, x)| Shelf { y, h, x })
            .collect();
        self.used_bottom = mark.used_bottom;
    }

    /// Fraction of rows used (0..1).
    pub fn fill_ratio(&self) -> f32 {
        self.used_bottom as f32 / self.height as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlaps(a: &AtlasRect, b: &AtlasRect) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    #[test]
    fn packs_without_overlap_and_within_bounds() {
        let mut p = ShelfPacker::new(512, 512, 1);
        let mut rects = Vec::new();
        let mut seed = 12345u32;
        for _ in 0..300 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let w = 4 + (seed >> 16) % 40;
            let h = 4 + (seed >> 8) % 40;
            if let Some(r) = p.pack(w, h) {
                assert!(r.x + r.w < 512 && r.y + r.h < 512);
                assert_eq!((r.w, r.h), (w, h));
                rects.push(r);
            }
        }
        assert!(rects.len() > 100, "only {} packed", rects.len());
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(!overlaps(a, b), "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn rejects_too_big_and_reports_full() {
        let mut p = ShelfPacker::new(64, 64, 0);
        assert!(p.pack(65, 1).is_none());
        assert!(p.pack(64, 64).is_some());
        assert!(p.pack(1, 1).is_none());
    }

    #[test]
    fn mark_and_reset() {
        let mut p = ShelfPacker::new(128, 128, 0);
        p.pack(128, 64).unwrap();
        let m = p.mark();
        assert!(p.pack(128, 64).is_some());
        assert!(p.pack(10, 10).is_none());
        p.reset_to(&m);
        assert_eq!(
            p.pack(128, 64),
            Some(AtlasRect {
                x: 0,
                y: 64,
                w: 128,
                h: 64
            })
        );
    }
}
