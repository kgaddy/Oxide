//! Canvas size: add room around the painting (or cut it away) without
//! scaling the paint, as one undo step.

use super::*;

impl Document {
    /// Make the canvas `width` × `height`, keeping every pixel of paint at its
    /// size. `anchor` says where the painting sits on the new canvas: -1 = at
    /// the left (top), 0 = centered, 1 = at the right (bottom), for x and y.
    /// New room is empty on every layer (the paper shows); a side that gets
    /// smaller is cut. False if the size is 0 or already this one, or a
    /// transform is in progress.
    pub fn resize_canvas(&mut self, width: usize, height: usize, anchor: (i8, i8)) -> bool {
        if width == 0 || height == 0 || (width, height) == (self.width, self.height) || self.transforming.is_some() {
            return false;
        }
        let (src_x, dst_x) = overlap(self.width, width, anchor.0);
        let (src_y, dst_y) = overlap(self.height, height, anchor.1);
        let src = Region::new(src_x.start, src_y.start, src_x.end, src_y.end);
        let dst = Region::new(dst_x.start, dst_y.start, dst_x.end, dst_y.end);
        // `outside` fills the new room.
        let place = |data: &[f32], outside: f32| {
            let mut out = vec![outside; width * height];
            write_mask(&mut out, width, dst, &read_mask(data, self.width, src));
            out
        };
        let layers = self
            .layers
            .iter()
            .map(|l| {
                let mut canvas = Canvas::new(width, height, Color::TRANSPARENT);
                canvas.set_surface(self.surface.clone());
                canvas.write_region(dst, &l.canvas.read_region(src));
                canvas.take_changed();
                canvas.set_preserve_alpha(l.canvas.preserve_alpha());
                Layer {
                    name: l.name.clone(),
                    canvas,
                    // Not masked in the new room, so painting there shows.
                    mask: l.mask.as_ref().map(|m| LayerMask { data: place(&m.data, 1.0), enabled: m.enabled }),
                    ..*l
                }
            })
            .collect();
        let selection = self.selection.as_ref().map(|s| place(s, 0.0)).filter(|s| s.iter().any(|&v| v > 0.0)).map(Arc::new);
        self.replace_all(width, height, layers, selection, "Canvas size");
        true
    }
}

/// Along one side: which pixels of the old length are kept, and where they go
/// on the new one.
fn overlap(old: usize, new: usize, anchor: i8) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
    let len = old.min(new);
    let slack = old.max(new) - len;
    let start = match anchor.signum() {
        -1 => 0,
        0 => slack / 2,
        _ => slack,
    };
    let (inner, outer) = (0..len, start..start + len);
    if new >= old { (inner, outer) } else { (outer, inner) }
}
