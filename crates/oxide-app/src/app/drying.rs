//! Watercolor dries by itself over time (Watercolor → Dries by itself).

use eframe::egui;

use oxide_commands::painter::DRYING_TICK;

use super::OxideApp;
use crate::tools::Tool;

impl OxideApp {
    /// Let wet paper dry by the time since the last frame. Paused while
    /// painting or transforming (a stroke works on the paint as it was), and
    /// while a file dialog is open.
    pub(super) fn dry_over_time(&mut self, ctx: &egui::Context) {
        let seconds = self.tool_states[Tool::Watercolor.index()].drying;
        let paused = self.transform.is_some() || self.file_dialog.is_some() || ctx.input(|i| i.pointer.any_down());
        let dried = self.painter.dry_over_time(&mut self.document, seconds, paused);
        if let (Some(amount), Some(r)) = (dried, &mut self.recorder) {
            r.dried(amount);
        }
        if seconds > 0.0 && !paused && !self.painter.is_painting() && self.document.has_water() {
            ctx.request_repaint_after(DRYING_TICK);
        }
    }
}
