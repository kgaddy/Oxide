//! Crop: cut the painting down to a rectangle (every layer, its mask and
//! the selection), as one undo step.

use super::*;

impl Document {
    /// Crop the painting to `region` (clamped to the canvas). Every layer
    /// keeps just that part; the selection is cut to match (and dropped if
    /// nothing of it is left). False if the region is empty, already the
    /// whole canvas, or a transform is in progress.
    pub fn crop(&mut self, region: Region) -> bool {
        let r = Region::new(region.x0.min(self.width), region.y0.min(self.height), region.x1.min(self.width), region.y1.min(self.height));
        if r.is_empty() || r == self.bounds() || self.transforming.is_some() {
            return false;
        }
        let layers = self
            .layers
            .iter()
            .map(|l| Layer {
                name: l.name.clone(),
                canvas: l.canvas.cropped(r),
                mask: l.mask.as_ref().map(|m| LayerMask { data: read_mask(&m.data, self.width, r), enabled: m.enabled }),
                ..*l
            })
            .collect();
        let selection = self.selection.as_ref().map(|s| read_mask(s, self.width, r)).filter(|s| s.iter().any(|&v| v > 0.0)).map(Arc::new);
        let edit = Edit::Resize {
            width: std::mem::replace(&mut self.width, r.width()),
            height: std::mem::replace(&mut self.height, r.height()),
            layers: std::mem::replace(&mut self.layers, layers),
            selection: std::mem::replace(&mut self.selection, selection),
        };
        self.after_resize();
        self.record_alone(edit);
        true
    }

    /// Crop to the box around what's selected. False without a selection.
    pub fn crop_to_selection(&mut self) -> bool {
        match self.selection_bounds() {
            Some(r) => self.crop(r),
            None => false,
        }
    }

    /// After the size changed: nothing in progress refers to the old size.
    pub(super) fn after_resize(&mut self) {
        self.stroke_snapshot = None;
        self.mask_stroke = None;
        self.all_dirty = true;
        self.selection_version += 1;
    }
}
