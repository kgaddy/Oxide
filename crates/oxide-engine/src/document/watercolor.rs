//! Watercolor strokes settle when they end (see [`crate::watercolor`]).

use super::*;
use crate::watercolor::{WaterSettle, Window, settle};

/// What a live watercolor preview covered, to put back with
/// [`Document::restore_watercolor_preview`] before the stroke goes on.
pub struct WaterPreview {
    region: Region,
    saved: Buffers,
}

impl Document {
    /// Let the watercolor stroke being painted settle: call after the
    /// stroke's last dab and before [`Document::end_stroke`], so the stroke
    /// and its settling are one undo step.
    /// Returns a one-line description of what happened (for diagnostics).
    pub fn settle_watercolor(&mut self, s: WaterSettle) -> String {
        let changed = self.stroke_snapshot.as_ref().and_then(|snap| self.layers[snap.layer].canvas.changed_region());
        match self.settled_window(s, None) {
            Some((layer, region, settled)) => {
                let n = settled.water.len().max(1);
                let wet = settled.water.iter().filter(|&&w| w > 0.5).count();
                self.layers[layer].canvas.write_region(region, &settled);
                format!("layer {layer}, stroke area {changed:?}, settled {}x{} px, {}% of it wet, {s:?}", region.width(), region.height(), wet * 100 / n)
            }
            None => format!("nothing to settle (stroke area {changed:?}, stroke started: {})", self.stroke_snapshot.is_some()),
        }
    }

    /// Show what the stroke so far will look like once it settles, while it's
    /// still being painted. Put the raw stroke back with
    /// [`Document::restore_watercolor_preview`] before painting more of it.
    ///
    /// `focus` limits the preview to part of the stroke (around the pen), to
    /// keep a long stroke fast; the rest shows unsettled until the end.
    pub fn preview_watercolor(&mut self, s: WaterSettle, focus: Option<Region>) -> Option<WaterPreview> {
        let (layer, region, settled) = self.settled_window(s, focus)?;
        let canvas = &mut self.layers[layer].canvas;
        let saved = canvas.read_region(region);
        canvas.write_region_preview(region, &settled);
        Some(WaterPreview { region, saved })
    }

    /// Undo a [`Document::preview_watercolor`].
    pub fn restore_watercolor_preview(&mut self, preview: WaterPreview) {
        let Some(layer) = self.stroke_snapshot.as_ref().map(|s| s.layer) else { return };
        self.layers[layer].canvas.write_region_preview(preview.region, &preview.saved);
    }

    /// The stroke's area (grown by how far its water can reach) and its
    /// settled paint and water.
    fn settled_window(&self, s: WaterSettle, focus: Option<Region>) -> Option<(usize, Region, Buffers)> {
        let snapshot = self.stroke_snapshot.as_ref()?;
        let layer = snapshot.layer;
        let mut changed = self.layers[layer].canvas.changed_region()?;
        if let Some(f) = focus {
            changed = Region::new(changed.x0.max(f.x0), changed.y0.max(f.y0), changed.x1.min(f.x1), changed.y1.min(f.y1));
            if changed.width() == 0 || changed.height() == 0 {
                return None;
            }
        }
        let reach = s.reach();
        let region = Region::new(
            changed.x0.saturating_sub(reach),
            changed.y0.saturating_sub(reach),
            (changed.x1 + reach).min(self.width),
            (changed.y1 + reach).min(self.height),
        );
        let (w, h) = (region.width(), region.height());
        if w == 0 || h == 0 {
            return None;
        }
        let canvas = &self.layers[layer].canvas;
        let rows = |buffer: &[[f32; 4]]| -> Vec<[f32; 4]> {
            let mut out = Vec::with_capacity(w * h);
            for y in region.y0..region.y1 {
                out.extend_from_slice(&buffer[y * self.width + region.x0..y * self.width + region.x1]);
            }
            out
        };
        let rows1 = |buffer: &[f32]| -> Vec<f32> {
            let mut out = Vec::with_capacity(w * h);
            for y in region.y0..region.y1 {
                out.extend_from_slice(&buffer[y * self.width + region.x0..y * self.width + region.x1]);
            }
            out
        };
        let mut current = canvas.read_region(region);
        let before = rows(&snapshot.wet);
        let dry = rows(&snapshot.dry);
        let before_water = rows1(&snapshot.water);
        // Where paint may go: inside the selection, and (with lock
        // transparency) only where the layer already had paint.
        let lock = canvas.preserve_alpha();
        let mut allowed = vec![1.0f32; w * h];
        for (row, y) in (region.y0..region.y1).enumerate() {
            for x in region.x0..region.x1 {
                let i = y * self.width + x;
                let mut a = self.selection.as_ref().map_or(1.0, |s| s[i]);
                if lock {
                    a *= over(snapshot.wet[i], snapshot.dry[i])[3];
                }
                allowed[row * w + (x - region.x0)] = a;
            }
        }
        let surface = &self.surface;
        let ground = [self.paper.r, self.paper.g, self.paper.b];
        let window = Window {
            w,
            h,
            x0: region.x0,
            y0: region.y0,
            before: &before,
            now: &current.wet,
            dry: &dry,
            before_water: &before_water,
            now_water: &current.water,
            ground,
            allowed: &allowed,
        };
        let settled = settle(&window, |x, y| surface.height_at(region.x0 + x, region.y0 + y), s);
        current.wet = settled.wet;
        current.dry = settled.dry;
        current.water = settled.water;
        Some((layer, region, current))
    }
}
