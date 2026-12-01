//! Watercolor: show strokes settled while they're still being painted, so
//! lifting the pen doesn't change how they look.

use oxide_engine::Region;

use super::OxideApp;

/// How long one frame's preview may take; a long stroke is previewed only
/// around the pen when settling all of it would take longer.
const PREVIEW_MS: f32 = 8.0;

impl OxideApp {
    /// Take the preview off (before painting more of the stroke, or ending it).
    pub(super) fn drop_water_preview(&mut self) {
        if let Some(preview) = self.water_preview.take() {
            self.document.restore_watercolor_preview(preview);
        }
    }

    /// Show the stroke so far settled, around canvas point (x, y).
    pub(super) fn show_water_preview(&mut self, x: f32, y: f32) {
        if !self.state().settles(self.tool) {
            return;
        }
        let settle = self.state().water_settle();
        let layer = &self.document.layers()[self.document.active_index()];
        let Some(changed) = layer.canvas.changed_region() else { return };
        let reach = settle.reach();
        let whole = (changed.width() + 2 * reach) * (changed.height() + 2 * reach);
        let (focus, area) = if whole as f32 <= self.water_budget {
            (None, whole)
        } else {
            // Only the part of the stroke around the pen.
            let half = (self.water_budget.sqrt() / 2.0) as usize;
            let (cx, cy) = (x.max(0.0) as usize, y.max(0.0) as usize);
            let focus = Region::new(cx.saturating_sub(half), cy.saturating_sub(half), cx + half, cy + half);
            (Some(focus), 4 * half * half)
        };
        let started = std::time::Instant::now();
        self.water_preview = self.document.preview_watercolor(settle, focus);
        // Aim for PREVIEW_MS per frame: preview a smaller or larger area next time.
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        let scale = (PREVIEW_MS / ms.max(0.5)).clamp(0.5, 1.5);
        self.water_budget = (area as f32 * scale).clamp(40_000.0, 4_000_000.0);
    }
}
