//! Watercolor dries by itself over time (Watercolor → Dries by itself).

use std::time::{Duration, Instant};

use eframe::egui;

use super::OxideApp;
use crate::tools::Tool;

/// How often the paper dries a little (and the painting is redrawn).
const TICK: Duration = Duration::from_millis(100);

impl OxideApp {
    /// Let wet paper dry by the time since the last frame. Paused while
    /// painting or transforming (a stroke works on the paint as it was), and
    /// while a file dialog is open.
    pub(super) fn dry_over_time(&mut self, ctx: &egui::Context) {
        let drying = self.tool_states[Tool::Watercolor.index()].drying;
        let busy = self.stroke.is_some() || self.transform.is_some() || self.file_dialog.is_some() || ctx.input(|i| i.pointer.any_down());
        if drying <= 0.0 || busy || !self.document.has_water() {
            self.last_drying = None;
            return;
        }
        let now = Instant::now();
        let Some(last) = self.last_drying else {
            self.last_drying = Some(now);
            ctx.request_repaint_after(TICK);
            return;
        };
        let elapsed = now - last;
        if elapsed >= TICK {
            let amount = elapsed.as_secs_f32() / drying;
            self.document.evaporate(amount);
            if let Some(r) = &mut self.recorder {
                r.dried(amount);
            }
            self.last_drying = Some(now);
        }
        ctx.request_repaint_after(TICK);
    }
}
