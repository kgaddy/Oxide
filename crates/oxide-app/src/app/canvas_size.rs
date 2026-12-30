//! Image → Canvas Size…: make the canvas bigger (or smaller) around the
//! painting. The paint keeps its size; the anchor says which side the
//! painting stays at, so the new room goes on the others.

use eframe::egui::{self, Color32, Key, Sense, Stroke as LineStroke, Vec2};
use oxide_commands::command::{CanvasSizeArgs, anchor_name};

use super::big_canvas::{BigCanvas, canvas_bytes, is_big, size_text};
use super::new_artwork::MAX_SIDE;
use super::{OxideApp, to_color32};
use crate::settings::Unit;

/// Smallest side you can type, in pixels.
const MIN_SIDE: f64 = 16.0;
/// Side of the square the sketch of the new canvas is drawn in, in points.
const SKETCH: f32 = 130.0;

pub struct CanvasSizeDialog {
    width_px: f64,
    height_px: f64,
    unit: Unit,
    keep_ratio: bool,
    /// Where the painting sits: -1, 0 or 1 on each axis (see `Document::resize_canvas`).
    anchor: (i8, i8),
}

impl CanvasSizeDialog {
    fn new(w: usize, h: usize, unit: Unit) -> Self {
        CanvasSizeDialog { width_px: w as f64, height_px: h as f64, unit, keep_ratio: false, anchor: (0, 0) }
    }

    fn size(&self) -> (usize, usize) {
        (self.width_px.round() as usize, self.height_px.round() as usize)
    }
}

/// The command that does this resize again. Only the sides that change: one
/// left alone may be smaller than the command accepts (after a narrow crop).
fn recorded(old: (usize, usize), new: (usize, usize), anchor: (i8, i8)) -> CanvasSizeArgs {
    let changed = |old: usize, new: usize| (new != old).then_some(new as u32);
    CanvasSizeArgs { width: changed(old.0, new.0), height: changed(old.1, new.1), anchor: Some(anchor_name(anchor).into()) }
}

/// Pixels added before and after the painting along one side (negative = cut).
fn added(old: usize, new: usize, anchor: i8) -> (i64, i64) {
    let diff = new as i64 - old as i64;
    let before = match anchor {
        -1 => 0,
        0 => diff / 2,
        _ => diff,
    };
    (before, diff - before)
}

impl OxideApp {
    pub(super) fn start_canvas_size(&mut self) {
        // The unit you last made a painting in.
        let unit = self.app_settings.last_new_artwork.as_ref().map_or(Unit::Pixel, |c| c.unit);
        self.canvas_size_dialog = Some(CanvasSizeDialog::new(self.document.width(), self.document.height(), unit));
    }

    pub(super) fn canvas_size_window(&mut self, ctx: &egui::Context) {
        let (old_w, old_h) = (self.document.width(), self.document.height());
        let dpi = f64::from(self.document.dpi());
        let layers = self.document.layers().len();
        let paper = to_color32(self.document.paper());
        if self.big_canvas.is_some() {
            return; // (asking about the size typed here)
        }
        let Some(d) = &mut self.canvas_size_dialog else { return };
        let mut apply = false;
        let mut cancel = false;

        // Checked before the fields run: Enter ends typing, and they let go of
        // the keyboard in that same frame.
        let typing = ctx.egui_wants_keyboard_input();
        let modal = egui::Modal::new(egui::Id::new("canvas-size")).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.heading("Canvas Size");
            ui.weak("Adds room around the painting. The paint itself keeps its size.");
            ui.add_space(8.0);

            egui::Grid::new("canvas-size-grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                let unit = d.unit;
                let size = |px: f64| match unit {
                    Unit::Pixel => format!("{px:.0}"),
                    _ => format!("{:.2}", unit.px_to(px, dpi)),
                };
                ui.label("Now");
                ui.label(format!("{} × {} {}", size(old_w as f64), size(old_h as f64), unit.short()));
                ui.end_row();

                let (decimals, speed) = if unit == Unit::Pixel { (0, 1.0) } else { (2, 0.01) };
                let field = |ui: &mut egui::Ui, px: f64| {
                    let mut v = unit.px_to(px, dpi);
                    let changed = ui.add(egui::DragValue::new(&mut v).speed(speed).max_decimals(decimals).range(0.01..=1.0e6)).changed();
                    changed.then(|| unit.to_px(v, dpi).clamp(MIN_SIDE, MAX_SIDE))
                };
                let ratio = old_w as f64 / old_h as f64;
                ui.label("Width");
                if let Some(w) = field(ui, d.width_px) {
                    d.width_px = w;
                    if d.keep_ratio {
                        d.height_px = (w / ratio).clamp(MIN_SIDE, MAX_SIDE);
                    }
                }
                ui.end_row();
                ui.label("Height");
                if let Some(h) = field(ui, d.height_px) {
                    d.height_px = h;
                    if d.keep_ratio {
                        d.width_px = (h * ratio).clamp(MIN_SIDE, MAX_SIDE);
                    }
                }
                ui.end_row();

                ui.label("Unit");
                ui.horizontal(|ui| {
                    for u in Unit::ALL {
                        ui.radio_value(&mut d.unit, u, u.label());
                    }
                });
                ui.end_row();

                ui.label("");
                if ui.checkbox(&mut d.keep_ratio, "Keep the painting's proportions").changed() && d.keep_ratio {
                    d.height_px = (d.width_px / ratio).clamp(MIN_SIDE, MAX_SIDE);
                }
                ui.end_row();
            });
            ui.add_space(8.0);

            let (w, h) = d.size();
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label("Painting stays at");
                    ui.spacing_mut().item_spacing = Vec2::splat(3.0);
                    for y in -1..=1 {
                        ui.horizontal(|ui| {
                            for x in -1..=1 {
                                let button = egui::Button::new("").selected(d.anchor == (x, y)).min_size(Vec2::splat(28.0));
                                if ui.add(button).on_hover_text(anchor_name((x, y)).replace('_', " ")).clicked() {
                                    d.anchor = (x, y);
                                }
                            }
                        });
                    }
                });
                ui.add_space(24.0);
                sketch(ui, (old_w, old_h), (w, h), d.anchor, paper);
            });
            ui.add_space(8.0);

            let ((left, right), (top, bottom)) = (added(old_w, w, d.anchor.0), added(old_h, h, d.anchor.1));
            ui.label(format!("New canvas: {w} × {h} px"));
            ui.weak(format!("Left {left:+} · right {right:+} · top {top:+} · bottom {bottom:+} px"));
            if w < old_w || h < old_h {
                ui.colored_label(ui.visuals().warn_fg_color, "Smaller than the painting: paint past the new edge is cut away.");
            }
            if is_big(w, h, layers) {
                let total = size_text(canvas_bytes(w, h, layers));
                let plural = if layers == 1 { "" } else { "s" };
                ui.colored_label(ui.visuals().warn_fg_color, format!("Very large: about {total} for {layers} layer{plural}, plus undo."));
            }

            ui.add_space(8.0);
            // (Inside a row: on its own, this layout takes all the height it's offered.)
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ok = egui::Button::new("  Resize Canvas  ").fill(ui.visuals().selection.bg_fill);
                    apply = ui.add_enabled((w, h) != (old_w, old_h), ok).clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        });
        // Enter (not while typing a number).
        apply |= !typing && ctx.input(|i| i.key_pressed(Key::Enter));

        let (width, height) = d.size();
        if apply && width * height > old_w * old_h && is_big(width, height, layers) {
            self.big_canvas = Some(BigCanvas::Resize { width, height });
        } else if apply {
            self.apply_canvas_size();
        } else if cancel || modal.should_close() {
            self.canvas_size_dialog = None;
        }
    }

    pub(super) fn apply_canvas_size(&mut self) {
        let Some(d) = self.canvas_size_dialog.take() else { return };
        let (w, h) = d.size();
        let old = (self.document.width(), self.document.height());
        if self.document.resize_canvas(w, h, d.anchor) {
            self.record(oxide_commands::Command::CanvasSize(recorded(old, (w, h), d.anchor)));
            self.info(format!("The canvas is now {w} × {h} px."));
        }
    }
}

/// The new canvas (paper color) with the painting's place on it outlined.
fn sketch(ui: &mut egui::Ui, old: (usize, usize), new: (usize, usize), anchor: (i8, i8), paper: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(SKETCH), Sense::hover());
    let old_size = Vec2::new(old.0 as f32, old.1 as f32);
    let new_size = Vec2::new(new.0 as f32, new.1 as f32);
    let offset = Vec2::new(added(old.0, new.0, anchor.0).0 as f32, added(old.1, new.1, anchor.1).0 as f32);
    // Both boxes in new-canvas pixels, scaled together to fit.
    let canvas = egui::Rect::from_min_size(egui::Pos2::ZERO, new_size);
    let painting = egui::Rect::from_min_size(offset.to_pos2(), old_size);
    let all = canvas.union(painting);
    let scale = (SKETCH - 4.0) / all.size().max_elem();
    let on_screen = |r: egui::Rect| egui::Rect::from_center_size(rect.center() + (r.center() - all.center()) * scale, r.size() * scale);
    let painter = ui.painter();
    painter.rect(on_screen(canvas), 0.0, paper, LineStroke::new(1.0, ui.visuals().text_color()), egui::StrokeKind::Middle);
    let accent = ui.visuals().selection.bg_fill;
    painter.rect(on_screen(painting), 0.0, accent.gamma_multiply(0.35), LineStroke::new(1.5, accent), egui::StrokeKind::Middle);
}

#[cfg(test)]
mod tests {
    use super::{added, recorded};
    use oxide_commands::{Command, Session};
    use oxide_engine::{Color, Document};

    #[test]
    fn recorded_resizes_replay() {
        // An unchanged side below the smallest size you can type, and one past 8192.
        for (old, new) in [((300, 10), (400, 10)), ((300, 20), (9000, 20)), ((300, 20), (400, 30))] {
            let mut s = Session::new(Document::new(old.0, old.1, Color::WHITE));
            s.execute(Command::CanvasSize(recorded(old, new, (-1, 0)))).unwrap();
            assert_eq!((s.document.width(), s.document.height()), new);
        }
    }

    #[test]
    fn new_room_goes_opposite_the_anchor() {
        assert_eq!(added(100, 150, -1), (0, 50));
        assert_eq!(added(100, 150, 0), (25, 25));
        assert_eq!(added(100, 150, 1), (50, 0));
        assert_eq!(added(100, 80, 0), (-10, -10));
    }
}
