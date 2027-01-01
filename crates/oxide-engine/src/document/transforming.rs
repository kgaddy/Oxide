//! Transform: move, scale, rotate or flip a layer's paint (or just the
//! selected part, or paint being pasted onto it).

use super::*;

/// The layer being transformed, as it was before (see `begin_transform`).
pub(super) struct TransformSource {
    layer: usize,
    original: LayerPaint,
    /// Without a selection: all of the layer's paint (what moves).
    whole: Option<Buffers>,
    /// With a selection: the selected paint (what moves), the rest (what
    /// stays), and the selection (it moves with the paint).
    lifted: Option<(Buffers, LayerPaint, Arc<Vec<f32>>)>,
    /// Pasting: the pasted paint (what moves, over all of `original`), and
    /// the undo step for the selection that pasting dropped.
    pasted: Option<(Buffers, Option<Edit>)>,
    /// How wide the moving paint's buffers are: the canvas, or an image's own
    /// width (it can be bigger than the canvas).
    paint_width: usize,
    /// Where those buffers' top-left corner is on the canvas.
    offset: (i64, i64),
    /// Placing an image on a layer of its own, which was added for it (not
    /// in the history until it's applied; cancelling takes it away again).
    new_layer: bool,
    has_wet: bool,
    has_relief: bool,
    has_water: bool,
    /// The box around the paint (in its buffers): what the handles frame.
    bounds: Region,
    /// The transform shown now.
    current: Transform,
    /// The part of the canvas that looks different from the resting layer
    /// (`original`, or what a lifted selection leaves behind) now, so the
    /// next preview only has to redraw that and where the paint goes.
    shown: Region,
}

impl Document {
    /// Start transforming the current layer. Returns the box around its
    /// paint (the transform's starting frame), or None if the layer is
    /// empty or locked.
    pub fn begin_transform(&mut self) -> Option<Region> {
        if let Some(t) = &self.transforming {
            return Some(t.bounds);
        }
        let layer = &self.layers[self.active];
        if layer.locked {
            return None;
        }
        let original = layer.canvas.paint().clone();
        let has_wet = layer.canvas.has_wet_paint();
        let has_relief = original.relief.any(|&h| h > 0.0);
        let has_water = layer.canvas.has_water();
        // With a selection, only the selected paint moves; the handles frame the selection.
        let (whole, lifted, bounds) = match (&self.selection, self.selection_bounds()) {
            (Some(sel), Some(bounds)) => {
                let width = self.width;
                let lifted = original.scaled(|x, y| sel[y * width + x]).read_region(self.bounds());
                let base = original.scaled(|x, y| 1.0 - sel[y * width + x]);
                (None, Some((lifted, base, sel.clone())), bounds)
            }
            _ => {
                let whole = layer.canvas.buffers();
                let bounds = paint_bounds(&whole, self.width)?;
                (Some(whole), None, bounds)
            }
        };
        // (A whole layer: everything on it goes, even water outside the box.)
        let shown = if lifted.is_some() { bounds } else { self.bounds() };
        self.history.seal();
        self.transforming = Some(TransformSource {
            layer: self.active,
            original,
            whole,
            lifted,
            pasted: None,
            paint_width: self.width,
            offset: (0, 0),
            new_layer: false,
            has_wet,
            has_relief,
            has_water,
            bounds,
            current: Transform::default(),
            shown,
        });
        Some(bounds)
    }

    /// Start placing pasted paint (canvas-sized) over the current layer. The
    /// selection is dropped, so the pasted paint can go anywhere.
    pub(super) fn float_paste(&mut self, paint: Buffers) -> Result<Region, &'static str> {
        let bounds = paint_bounds(&paint, self.width).ok_or("There's no paint to paste.")?;
        self.float(paint, self.width, bounds, (0, 0), false);
        Ok(bounds)
    }

    /// Start placing an image (`width`×`height` premultiplied pixels), centered
    /// at its own size. Nothing is cropped until it's applied. It goes over
    /// the current layer, or on `layer`, added above it.
    pub(super) fn float_image(&mut self, width: usize, height: usize, pixels: Vec<[f32; 4]>, layer: Option<Layer>) -> Result<Frame, &'static str> {
        // (No wet paint, thickness or water: those are never read then.)
        let paint = Buffers { dry: pixels, wet: vec![], relief: vec![], wet_relief: vec![], water: vec![] };
        let bounds = paint_bounds(&paint, width).ok_or("The image is completely transparent.")?;
        let offset = ((self.width as i64 - width as i64) / 2, (self.height as i64 - height as i64) / 2);
        // (Before adding the layer: cancelling can take one away.)
        self.cancel_transform();
        let new_layer = layer.is_some();
        if let Some(layer) = layer {
            self.put_layer(layer);
        }
        self.float(paint, width, bounds, offset, new_layer);
        Ok(Frame::from(bounds).shifted(offset))
    }

    fn float(&mut self, paint: Buffers, paint_width: usize, bounds: Region, offset: (i64, i64), new_layer: bool) {
        self.cancel_transform();
        self.history.seal();
        // (An image on its own layer leaves the selection alone.)
        let deselect = if new_layer { None } else { self.replace_selection(None) };
        self.transforming = Some(TransformSource {
            layer: self.active,
            original: self.layers[self.active].canvas.paint().clone(),
            whole: None,
            lifted: None,
            has_wet: paint.wet.iter().any(|p| p[3] > 0.0),
            has_relief: paint.relief.iter().any(|&h| h > 0.0),
            has_water: paint.water.iter().any(|&w| w > 0.0),
            pasted: Some((paint, deselect)),
            paint_width,
            offset,
            new_layer,
            bounds,
            current: Transform::default(),
            shown: Region::new(0, 0, 0, 0),
        });
        self.show_transform();
    }

    pub fn is_transforming(&self) -> bool {
        self.transforming.is_some()
    }

    /// Show the layer with this transform (call as often as you like; it
    /// always resamples from the original paint).
    pub fn preview_transform(&mut self, t: &Transform) {
        let Some(src) = &mut self.transforming else { return };
        if src.current == *t {
            return;
        }
        src.current = *t;
        self.show_transform();
    }

    /// Put the layer as it looks with the current transform on the canvas:
    /// only where the paint was and where it goes, so dragging a small piece
    /// is quick on a big canvas.
    fn show_transform(&mut self) {
        let all = self.bounds();
        let Some(src) = &mut self.transforming else { return };
        // From the paint's own buffers to the canvas.
        let (ox, oy) = src.offset;
        let t = &Transform { dx: src.current.dx + ox as f32, dy: src.current.dy + oy as f32, ..src.current };
        let paint_width = src.paint_width;
        let whole_layer = src.pasted.is_none() && src.lifted.is_none();
        let goes = if whole_layer && t.is_identity() { all } else { transform::covered(src.bounds, t, self.width, self.height) };
        let r = match (src.shown.is_empty(), goes.is_empty()) {
            (true, true) => return,
            (true, false) => goes,
            (false, true) => src.shown,
            (false, false) => src.shown.union(goes),
        };
        src.shown = goes;
        let n = r.width() * r.height();
        let moved = |o: &Buffers| {
            let scalar = |on: bool, v: &[f32]| if on { transform::resample(v, paint_width, src.bounds, t, r) } else { vec![0.0; n] };
            Buffers {
                dry: transform::resample(&o.dry, paint_width, src.bounds, t, r),
                wet: if src.has_wet { transform::resample(&o.wet, paint_width, src.bounds, t, r) } else { vec![[0.0; 4]; n] },
                relief: scalar(src.has_relief, &o.relief),
                wet_relief: scalar(src.has_relief, &o.wet_relief),
                water: scalar(src.has_water, &o.water),
            }
        };
        let shown = match (&src.pasted, &src.lifted, &src.whole) {
            (Some((paint, _)), ..) => stacked(&moved(paint), &src.original.read_region(r)),
            // Back where it started: the exact original.
            _ if t.is_identity() => src.original.read_region(r),
            // The moved part goes on top of what stayed behind.
            (None, Some((lifted, base, _)), _) => {
                let (moved, base) = (moved(lifted), base.read_region(r));
                Buffers {
                    dry: moved.dry.iter().zip(&base.dry).map(|(m, b)| over(*m, *b)).collect(),
                    wet: moved.wet.iter().zip(&base.wet).map(|(m, b)| over(*m, *b)).collect(),
                    relief: moved.relief.iter().zip(&base.relief).map(|(m, b)| (m + b).min(MAX_RELIEF)).collect(),
                    wet_relief: moved.wet_relief.iter().zip(&base.wet_relief).map(|(m, b)| (m + b).min(MAX_RELIEF)).collect(),
                    water: moved.water.iter().zip(&base.water).map(|(m, b)| m.max(*b)).collect(),
                }
            }
            (None, None, Some(whole)) => moved(whole),
            (None, None, None) => return, // (there's always one of the three)
        };
        self.layers[src.layer].canvas.write_region_preview(r, &shown);
    }

    /// Keep the transform as one undo step.
    pub fn apply_transform(&mut self) -> bool {
        let Some(src) = self.transforming.take() else { return false };
        if src.new_layer {
            self.record_alone(Edit::AddLayer { index: src.layer });
            self.history.relabel_last("Import image");
            return true;
        }
        if let Some((_, deselect)) = src.pasted {
            // (Placed entirely off the canvas, no paint changed.)
            let paint = (!src.shown.is_empty()).then(|| Edit::Tiles { layer: src.layer, change: self.layers[src.layer].canvas.change_since(&src.original) });
            let edits: Vec<Edit> = deselect.into_iter().chain(paint).collect();
            if edits.is_empty() {
                return false;
            }
            self.record_batch(edits, "Paste");
            return true;
        }
        if src.current.is_identity() {
            // Nothing changed: put the exact original back (no resampling blur).
            self.layers[src.layer].canvas.replace_paint(src.original);
            return false;
        }
        let change = self.layers[src.layer].canvas.change_since(&src.original);
        let paint = Edit::Wetness { layers: vec![(src.layer, change)], label: "Transform" };
        match src.lifted {
            // The selection moves with the paint (one undo step for both).
            Some((_, _, sel)) => {
                let moved = transform::resample(&sel, self.width, src.bounds, &src.current, self.bounds());
                let edits = std::iter::once(paint).chain(self.replace_selection(Some(moved))).collect();
                self.record_batch(edits, "Transform selection");
            }
            None => self.record_alone(paint),
        }
        true
    }

    /// Throw the transform away and put the layer back as it was.
    pub fn cancel_transform(&mut self) -> bool {
        let Some(src) = self.transforming.take() else { return false };
        if src.new_layer {
            self.layers.remove(src.layer);
            self.active = src.layer - 1;
            self.all_dirty = true;
            return true;
        }
        self.layers[src.layer].canvas.replace_paint(src.original);
        // A cancelled paste brings the selection back too.
        if let Some((_, Some(deselect))) = src.pasted {
            self.flip(deselect);
        }
        true
    }

    /// Transform the current layer in one go (for scripts and agents).
    /// `fit` = Some(false) fits the paint inside the canvas, Some(true) fills it.
    pub fn transform_layer(&mut self, t: Transform, fit: Option<bool>) -> Result<Transform, &'static str> {
        if self.layers[self.active].locked {
            return Err("The layer is locked.");
        }
        let bounds = self.begin_transform().ok_or("The layer is empty.")?;
        let t = match fit {
            Some(fill) => t.fitted(bounds, self.width, self.height, fill),
            None => t,
        };
        self.preview_transform(&t);
        self.apply_transform();
        Ok(t)
    }
}

/// The box around all the paint, dry and wet (None if there is none).
fn paint_bounds(b: &Buffers, width: usize) -> Option<Region> {
    match (transform::content_bounds(&b.dry, width), transform::content_bounds(&b.wet, width)) {
        (Some(a), Some(b)) => Some(a.union(b)),
        (a, b) => a.or(b),
    }
}

/// Pasted paint on top of a layer. Where dry paint is pasted over wet, the
/// wet paint under it dries: a layer shows wet over dry, so it would cover
/// the paste otherwise. The paste also covers the ridges of what's under it.
fn stacked(top: &Buffers, under: &Buffers) -> Buffers {
    let uncovered = |i: usize| 1.0 - over(top.wet[i], top.dry[i])[3];
    let dries = |i: usize| top.dry[i][3] > 0.0;
    let n = under.dry.len();
    Buffers {
        dry: (0..n).into_par_iter().map(|i| if dries(i) { over(top.dry[i], over(under.wet[i], under.dry[i])) } else { under.dry[i] }).collect(),
        wet: (0..n).into_par_iter().map(|i| if dries(i) { top.wet[i] } else { over(top.wet[i], under.wet[i]) }).collect(),
        relief: (0..n).into_par_iter().map(|i| (top.relief[i] + under.relief[i] * uncovered(i)).min(MAX_RELIEF)).collect(),
        wet_relief: (0..n)
            .into_par_iter()
            .map(|i| (top.wet_relief[i] + if dries(i) { 0.0 } else { under.wet_relief[i] * uncovered(i) }).min(MAX_RELIEF))
            .collect(),
        water: (0..n).into_par_iter().map(|i| top.water[i].max(under.water[i] * uncovered(i))).collect(),
    }
}
