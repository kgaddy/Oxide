//! The Fill tool: fill the connected area around a point with a color, like a
//! paint bucket. The area's edges come from what you see (all visible layers
//! over the paper color); the paint goes on the current layer.

use super::*;

/// How a fill behaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillOptions {
    /// How different a color may be from the clicked one and still be
    /// filled, 0..=1 (0 = exactly the same color only).
    pub tolerance: f32,
    /// Grow the filled area by this many pixels (0..=10), so it tucks under
    /// the soft, anti-aliased edges of the lines around it.
    pub grow: u32,
    /// Put the paint on wet (blendable) instead of dry.
    pub wet: bool,
    /// How strongly the color covers, 0..=1.
    pub opacity: f32,
}

impl Default for FillOptions {
    fn default() -> Self {
        FillOptions { tolerance: 0.2, grow: 1, wet: false, opacity: 1.0 }
    }
}

/// The most a fill can grow, in pixels.
pub const MAX_FILL_GROW: u32 = 10;

impl Document {
    /// The area a fill at (x, y) would cover: how much of each pixel (0..=1,
    /// row by row, painting-sized) and the box around it. None if the point
    /// is outside the painting or outside the selection.
    pub fn fill_area(&self, x: f32, y: f32, tolerance: f32, grow: u32) -> Option<(Vec<f32>, Region)> {
        if !(x >= 0.0 && y >= 0.0) {
            return None;
        }
        let (w, h) = (self.width, self.height);
        let (sx, sy) = (x as usize, y as usize);
        if sx >= w || sy >= h {
            return None;
        }
        let sel = self.selection();
        let inside = |i: usize| sel.is_none_or(|s| s[i] > 0.0);
        if !inside(sy * w + sx) {
            return None;
        }
        // The finished colors without lighting or paper texture, so the
        // canvas weave and impasto highlights don't break the area up.
        let plan = self.plan();
        let base = premultiply(Color { a: 1.0, ..self.paper });
        let seed = self.stack(&plan, sx, sy, base).0;
        let tolerance = tolerance.clamp(0.0, 1.0) + 1e-4;
        // Which pixels could be filled, worked out once for the whole
        // painting on all cores (the flood below then only reads this).
        let fillable: Vec<bool> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let c = self.stack(&plan, i % w, i / w, base).0;
                (0..3).all(|k| (c[k] - seed[k]).abs() <= tolerance) && inside(i)
            })
            .collect();
        let matches = |i: usize| fillable[i];

        // Scanline flood fill (4-connected).
        let mut mask = vec![0u8; w * h];
        let mut region = Region::new(sx, sy, sx + 1, sy + 1);
        let mut stack = vec![(sx, sy)];
        while let Some((px, py)) = stack.pop() {
            let row = py * w;
            if mask[row + px] != 0 {
                continue;
            }
            // Run left and right from here.
            let mut x0 = px;
            while x0 > 0 && mask[row + x0 - 1] == 0 && matches(row + x0 - 1) {
                x0 -= 1;
            }
            let mut x1 = px + 1;
            while x1 < w && mask[row + x1] == 0 && matches(row + x1) {
                x1 += 1;
            }
            mask[row + x0..row + x1].fill(1);
            region = region.union(Region::new(x0, py, x1, py + 1));
            // Seed the rows above and below: one point per matching run.
            for ny in [py.wrapping_sub(1), py + 1] {
                if ny >= h {
                    continue;
                }
                let nrow = ny * w;
                let mut in_run = false;
                for nx in x0..x1 {
                    let ok = mask[nrow + nx] == 0 && matches(nrow + nx);
                    if ok && !in_run {
                        stack.push((nx, ny));
                    }
                    in_run = ok;
                }
            }
        }

        let (mask, region) = grow_mask(mask, region, w, h, grow.min(MAX_FILL_GROW));
        let mut amount = vec![0.0f32; w * h];
        for y in region.y0..region.y1 {
            for x in region.x0..region.x1 {
                let i = y * w + x;
                if mask[i] != 0 {
                    amount[i] = sel.map_or(1.0, |s| s[i]);
                }
            }
        }
        Some((amount, region))
    }

    /// Fill the area around (x, y) with `color` on the current layer (one
    /// undo step, "Fill"). False if nothing was filled: the layer can't be
    /// painted on, or the point is outside the painting or the selection.
    pub fn fill_at(&mut self, x: f32, y: f32, color: Color, options: FillOptions) -> bool {
        if !self.can_paint_active() {
            return false;
        }
        let Some((mut amount, region)) = self.fill_area(x, y, options.tolerance, options.grow) else { return false };
        let opacity = options.opacity.clamp(0.0, 1.0);
        if opacity < 1.0 {
            amount.iter_mut().for_each(|a| *a *= opacity);
        }
        self.begin_stroke();
        let canvas = &mut self.layers[self.active].canvas;
        if options.wet {
            canvas.apply_amount_wet(&amount, region, color);
        } else {
            canvas.apply_amount(&amount, region, Some(color));
        }
        self.end_stroke();
        self.history.relabel_last("Fill");
        true
    }
}

/// Grow a 0/1 mask by `by` pixels, roughly round (alternating square and
/// cross steps make an octagon). Returns the mask and its new box.
fn grow_mask(mut mask: Vec<u8>, mut region: Region, w: usize, h: usize, by: u32) -> (Vec<u8>, Region) {
    for step in 0..by {
        let grown = Region::new(region.x0.saturating_sub(1), region.y0.saturating_sub(1), (region.x1 + 1).min(w), (region.y1 + 1).min(h));
        let diagonal = step % 2 == 1;
        let mut next = mask.clone();
        for y in grown.y0..grown.y1 {
            for x in grown.x0..grown.x1 {
                let i = y * w + x;
                if mask[i] != 0 {
                    continue;
                }
                let (l, r, u, d) = (x > 0, x + 1 < w, y > 0, y + 1 < h);
                let mut hit = (l && mask[i - 1] != 0) || (r && mask[i + 1] != 0) || (u && mask[i - w] != 0) || (d && mask[i + w] != 0);
                if diagonal && !hit {
                    hit = (l && u && mask[i - w - 1] != 0)
                        || (r && u && mask[i - w + 1] != 0)
                        || (l && d && mask[i + w - 1] != 0)
                        || (r && d && mask[i + w + 1] != 0);
                }
                if hit {
                    next[i] = 1;
                }
            }
        }
        mask = next;
        region = grown;
    }
    (mask, region)
}
