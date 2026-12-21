//! Import Layers: copy layers from another painting into this one.

use super::*;

impl Document {
    /// Copy layers `indices` of `source` into this painting, above the
    /// current layer, in their order there, as one undo step. Each keeps its
    /// paint (wet and dry), thickness, water, mask, blend mode, opacity,
    /// visibility and locks. Groups come along: layers that shared a group
    /// in `source` share a new group here. If `source` is a different size,
    /// its layers are centered on this canvas (cropped if larger). Only one
    /// layer can be the tracing layer, so imported layers keep tracing only
    /// if this painting has none. Returns how many layers were added.
    pub fn import_layers(&mut self, source: &Document, indices: &[usize]) -> Result<usize, &'static str> {
        if self.transforming.is_some() {
            return Err("Finish the transform first");
        }
        let mut picked: Vec<usize> = indices.iter().copied().filter(|&i| i < source.layers.len()).collect();
        picked.sort_unstable();
        picked.dedup();
        if picked.is_empty() {
            return Err("No layers chosen");
        }

        // Where they go: just above the current layer. Imported groups can't
        // nest in a group here (groups are one level), so then they go above
        // the current layer's whole group instead.
        let imports_groups = picked.iter().any(|&i| source.layers[i].group.and_then(|g| source.group(g)).is_some());
        let active_group = self.layers[self.active].group;
        let (mut index, join) = match active_group {
            Some(g) if imports_groups => (self.layers.iter().rposition(|l| l.group == Some(g)).unwrap_or(self.active) + 1, None),
            _ => (self.active + 1, active_group),
        };

        let mut tracing_free = self.tracing_layer().is_none();
        let mut edits = Vec::with_capacity(picked.len() + 1);
        let mut placed = Vec::with_capacity(picked.len()); // (index here, group in source)
        for &i in &picked {
            let from = &source.layers[i];
            let mut layer = self.blank_layer();
            copy_centered(&mut layer, from, source.width, source.height);
            layer.tracing = from.tracing && tracing_free;
            tracing_free &= !layer.tracing;
            let source_group = from.group.filter(|&g| source.group(g).is_some());
            layer.group = if source_group.is_some() { None } else { join };
            self.layers.insert(index, layer);
            edits.push(Edit::AddLayer { index });
            placed.push((index, source_group));
            index += 1;
        }
        self.active = index - 1;

        // New groups for the ones that came in groups (one undo step with the layers).
        if imports_groups {
            let before = self.group_state();
            let mut ids: Vec<(u32, u32)> = Vec::new(); // (source id, new id)
            for &(at, source_group) in &placed {
                let Some(g) = source_group else { continue };
                let id = match ids.iter().find(|(s, _)| *s == g) {
                    Some(&(_, id)) => id,
                    None => {
                        let id = self.next_group_id;
                        self.next_group_id += 1;
                        let mut group = source.group(g).cloned().expect("checked above");
                        group.id = id;
                        self.groups.push(group);
                        ids.push((g, id));
                        id
                    }
                };
                self.layers[at].group = Some(id);
            }
            edits.push(Edit::Groups { other: before, label: "Import layers" });
        }

        self.all_dirty = true;
        self.record_batch(edits, "Import layers");
        Ok(picked.len())
    }
}

/// Fill `layer` (this painting's size, empty) with `from` (a `w`×`h`
/// painting's layer), centered: everything but its group and tracing.
fn copy_centered(layer: &mut Layer, from: &Layer, w: usize, h: usize) {
    let (tw, th) = (layer.canvas.width(), layer.canvas.height());
    // Top-left corner of the source on this canvas (negative if it's larger).
    let (ox, oy) = ((tw as i64 - w as i64) / 2, (th as i64 - h as i64) / 2);
    let src = Region::new((-ox).max(0) as usize, (-oy).max(0) as usize, (tw as i64 - ox).min(w as i64) as usize, (th as i64 - oy).min(h as i64) as usize);
    let dst = Region::new((src.x0 as i64 + ox) as usize, (src.y0 as i64 + oy) as usize, (src.x1 as i64 + ox) as usize, (src.y1 as i64 + oy) as usize);
    if !src.is_empty() {
        layer.canvas.write_region(dst, &from.canvas.read_region(src));
    }
    layer.canvas.take_changed();
    layer.canvas.set_preserve_alpha(from.canvas.preserve_alpha());
    layer.name = from.name.clone();
    layer.visible = from.visible;
    layer.opacity = from.opacity;
    layer.locked = from.locked;
    layer.impasto = from.impasto;
    layer.blend = from.blend;
    layer.mask = from.mask.as_ref().map(|m| {
        // Outside the source the layer is empty, so the mask there doesn't matter: shown.
        let mut data = vec![1.0; tw * th];
        if !src.is_empty() {
            write_mask(&mut data, tw, dst, &read_mask(&m.data, w, src));
        }
        LayerMask { data, enabled: m.enabled }
    });
}
