//! "This canvas is very large": how much memory a canvas needs, and the
//! question asked before making one that could use up the computer's memory.

use eframe::egui;
use oxide_engine::Buffers;

use super::OxideApp;
use super::files::{NewSpec, PendingAction};

const GB: f64 = (1u64 << 30) as f64;
/// Ask before making a canvas whose layers need more than this.
const CONFIRM_BYTES: f64 = 2.0 * GB;

/// Memory for `layers` layers of this size, painted all over. (Empty areas
/// take none; undo comes on top.)
pub(super) fn canvas_bytes(width: usize, height: usize, layers: usize) -> f64 {
    width as f64 * height as f64 * layers as f64 * Buffers::BYTES_PER_PIXEL as f64
}

/// Big enough to ask first?
pub(super) fn is_big(width: usize, height: usize, layers: usize) -> bool {
    canvas_bytes(width, height, layers) > CONFIRM_BYTES
}

/// "850 MB" or "11.0 GB".
pub(super) fn size_text(bytes: f64) -> String {
    if bytes < GB { format!("{:.0} MB", bytes / (1024.0 * 1024.0)) } else { format!("{:.1} GB", bytes / GB) }
}

/// What to do once a very large canvas is confirmed. The dialog that asked
/// stays open (hidden) meanwhile, so going back keeps what was typed.
pub enum BigCanvas {
    New(NewSpec),
    Resize { width: usize, height: usize },
}

impl OxideApp {
    pub(super) fn big_canvas_dialog(&mut self, ctx: &egui::Context) {
        let Some(big) = &self.big_canvas else { return };
        let (width, height, layers, verb) = match big {
            BigCanvas::New(spec) => (spec.width, spec.height, 1, "Create Anyway"),
            BigCanvas::Resize { width, height } => (*width, *height, self.document.layers().len(), "Resize Anyway"),
        };
        let mut go = false;
        let mut back = false;
        let modal = egui::Modal::new(egui::Id::new("big-canvas")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading("Very large canvas");
            let each = size_text(canvas_bytes(width, height, 1));
            ui.label(format!("{width} × {height} px needs up to about {each} of memory for each layer."));
            if layers > 1 {
                ui.label(format!("That's up to about {} for the painting's {layers} layers.", size_text(canvas_bytes(width, height, layers))));
            }
            ui.label("Empty areas take no memory, but the more you paint, the more it needs, plus undo. If your computer runs out of memory, Oxide can become very slow or crash.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                back = ui.button("Go Back").clicked();
                go = ui.button(verb).clicked();
            });
        });
        if go {
            match self.big_canvas.take() {
                Some(BigCanvas::New(spec)) => self.start_new_artwork(PendingAction::New(spec), ctx),
                Some(BigCanvas::Resize { .. }) => self.apply_canvas_size(),
                None => {}
            }
        } else if back || modal.should_close() {
            self.big_canvas = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{print_presets, screen_presets};

    #[test]
    fn asks_only_for_very_large_canvases() {
        assert!(is_big(16_384, 16_384, 1));
        assert!(!is_big(4096, 4096, 1));
        assert!(is_big(4096, 4096, 3), "every layer counts");
        for preset in print_presets().iter().chain(&screen_presets()) {
            let (w, h) = preset.pixels();
            assert!(!is_big(w.round() as usize, h.round() as usize, 1), "{} shouldn't ask", preset.name);
        }
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!(size_text(canvas_bytes(16_384, 16_384, 1)), "11.0 GB");
        assert_eq!(size_text(canvas_bytes(1024, 1024, 1)), "44 MB");
    }
}
