//! Copy, cut and paste paint (with wetness and thickness).

use super::*;

/// Copied paint: where it came from (x, y), its size, and everything on it
/// (colors, wetness, thickness), region-sized.
#[derive(Clone, Debug)]
pub struct Clip {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub buffers: Buffers,
}

impl Clip {
    /// As a straight 8-bit RGBA image (for the system clipboard).
    pub fn rgba8(&self) -> Vec<u8> {
        let to8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.buffers
            .dry
            .iter()
            .zip(&self.buffers.wet)
            .flat_map(|(d, w)| {
                let p = over(*w, *d);
                let a = p[3];
                if a <= 0.0 { [0, 0, 0, 0] } else { [to8(p[0] / a), to8(p[1] / a), to8(p[2] / a), to8(a)] }
            })
            .collect()
    }
}

impl Document {
    /// Copy the selected part of the current layer (or all of it without a
    /// selection), as shown (its mask applied), with wetness and thickness.
    pub fn copy_selected(&self) -> Option<Clip> {
        let layer = &self.layers[self.active];
        let full = Region::new(0, 0, self.width, self.height);
        let region = self.selection_bounds().unwrap_or(full);
        let sel = self.selection.as_deref();
        let k = |i: usize| sel.map_or(1.0, |s| s[i]) * layer.mask_at(i);
        let w = region.width();
        let mut b = Buffers {
            dry: Vec::with_capacity(w * region.height()),
            wet: Vec::with_capacity(w * region.height()),
            relief: Vec::with_capacity(w * region.height()),
            wet_relief: Vec::with_capacity(w * region.height()),
            water: Vec::with_capacity(w * region.height()),
        };
        let all = layer.canvas.read_region(region);
        for (n, ((d, wt), (r, wr))) in all.dry.iter().zip(&all.wet).zip(all.relief.iter().zip(&all.wet_relief)).enumerate() {
            let i = (region.y0 + n / w) * self.width + region.x0 + n % w;
            let k = k(i);
            b.dry.push(scale(*d, k));
            b.wet.push(scale(*wt, k));
            b.relief.push(r * k);
            b.wet_relief.push(wr * k);
            b.water.push(all.water[n] * k);
        }
        // Nothing painted there? Nothing to copy.
        b.dry.iter().chain(&b.wet).any(|p| p[3] > 0.0).then_some(Clip { x: region.x0, y: region.y0, w, h: region.height(), buffers: b })
    }

    /// Copy, then erase what was copied (one undo step for the erase).
    /// None if there's nothing to copy, or the selection can't be erased
    /// (e.g. lock transparency).
    pub fn cut_selected(&mut self) -> Option<Clip> {
        let clip = self.copy_selected()?;
        if self.selection.is_some() {
            if !self.clear_selected() {
                return None;
            }
        } else {
            self.clear_active_layer();
        }
        Some(clip)
    }

    /// Paste on a new layer above the current one, at the same place (or
    /// centered if it came from elsewhere and wouldn't fit).
    pub fn paste(&mut self, clip: &Clip) {
        let b = self.placed(clip.w, clip.h, &clip.buffers, (clip.x, clip.y));
        let mut layer = self.new_layer("Pasted");
        let full = layer.canvas.bounds();
        layer.canvas.write_region(full, &b);
        layer.canvas.take_changed();
        self.insert_layer(layer);
        self.history.relabel_last("Paste");
    }

    /// Paste onto the current layer, at the same place (or centered if it
    /// wouldn't fit there). The pasted paint floats on top until
    /// `apply_transform` (one undo step) or `cancel_transform`; move it with
    /// `preview_transform`. Returns the box around it.
    pub fn begin_paste(&mut self, clip: &Clip) -> Result<Region, &'static str> {
        self.can_paste()?;
        let b = self.placed(clip.w, clip.h, &clip.buffers, (clip.x, clip.y));
        self.float_paste(b)
    }

    /// Like `begin_paste`, for an image (straight RGBA, 8-bit, row by row):
    /// centered at its own size. If it's bigger than the canvas the box
    /// reaches past the edges, and all of it can still be scaled or moved
    /// into view.
    pub fn begin_paste_image(&mut self, w: usize, h: usize, rgba: &[u8]) -> Result<Frame, &'static str> {
        self.can_paste()?;
        self.float_image(w, h, premultiplied(w, h, rgba)?, None)
    }

    /// Like `begin_paste_image`, but on a new layer above the current one
    /// (Import Image as Layer). Cancelling takes the layer away again.
    pub fn begin_import_image(&mut self, name: &str, w: usize, h: usize, rgba: &[u8]) -> Result<Frame, &'static str> {
        let pixels = premultiplied(w, h, rgba)?;
        let layer = self.new_layer(name);
        self.float_image(w, h, pixels, Some(layer))
    }

    /// Can paint be pasted onto the current layer?
    fn can_paste(&self) -> Result<(), &'static str> {
        if !self.can_paint_active() {
            Err("Can't paste here: this layer is locked, hidden or a tracing layer. Select another layer.")
        } else if self.layers[self.active].lock_transparency() {
            Err("Can't paste here: lock transparency is on for this layer. Turn it off, or select another layer.")
        } else {
            Ok(())
        }
    }

    /// `clip_w × clip_h` buffers on an empty canvas-sized sheet, at `x`, `y`
    /// (canvas pixels), or centered when they wouldn't fit there. Cropped if bigger than the canvas.
    fn placed(&self, clip_w: usize, clip_h: usize, buffers: &Buffers, (x, y): (usize, usize)) -> Buffers {
        let (w, h) = (clip_w.min(self.width), clip_h.min(self.height));
        let fits = x + w <= self.width && y + h <= self.height;
        let (x, y) = if fits { (x, y) } else { ((self.width - w) / 2, (self.height - h) / 2) };
        fn put<T: Copy + Default>(src: &[T], src_w: usize, (cw, ch): (usize, usize), r: Region) -> Vec<T> {
            let mut out = vec![T::default(); cw * ch];
            for row in 0..r.height() {
                let to = (r.y0 + row) * cw + r.x0;
                out[to..to + r.width()].copy_from_slice(&src[row * src_w..row * src_w + r.width()]);
            }
            out
        }
        let (canvas, r) = ((self.width, self.height), Region::new(x, y, x + w, y + h));
        Buffers {
            dry: put(&buffers.dry, clip_w, canvas, r),
            wet: put(&buffers.wet, clip_w, canvas, r),
            relief: put(&buffers.relief, clip_w, canvas, r),
            wet_relief: put(&buffers.wet_relief, clip_w, canvas, r),
            water: put(&buffers.water, clip_w, canvas, r),
        }
    }
}

/// Straight 8-bit RGBA as premultiplied pixels.
fn premultiplied(w: usize, h: usize, rgba: &[u8]) -> Result<Vec<[f32; 4]>, &'static str> {
    if w == 0 || h == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(rgba.len()) {
        return Err("The image couldn't be read.");
    }
    let pixel = |p: &[u8; 4]| {
        let a = p[3] as f32 / 255.0;
        [p[0] as f32 / 255.0 * a, p[1] as f32 / 255.0 * a, p[2] as f32 / 255.0 * a, a]
    };
    Ok(rgba.as_chunks::<4>().0.iter().map(pixel).collect())
}
