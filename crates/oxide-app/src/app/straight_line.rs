//! Straight lines with any painting tool: hold Shift and drag from one end to
//! the other (the line is painted when you let go), or Shift-click to paint a
//! line from where the last stroke ended. Holding ⌥ as well snaps the angle to
//! 15° steps.

use eframe::egui::{self, Color32, Stroke as LineStroke, Vec2};
use oxide_engine::{Brush, DabMode, Stroke, StrokePoint};

use super::OxideApp;
use super::canvas_view::ViewXform;

/// Screen pixels the pointer has to move before a Shift-press counts as a drag
/// (less than that is a Shift-click, which connects to the last stroke).
const CLICK_SLOP: f32 = 4.0;
/// The angle step (degrees) with ⌥ held.
const SNAP_DEGREES: f32 = 15.0;

/// A Shift-drag in progress: where it started and where the pointer is now.
pub(super) struct LineDrag {
    start: StrokePoint,
    end: StrokePoint,
    press: egui::Pos2,
    moved: bool,
    /// The firmest pressure during the drag: the whole line is painted with it
    /// (a pen's last readings ease off as it lifts, and that shouldn't thin the line).
    pressure: f32,
}

/// Snap the line from `start` to `end` to the nearest `step`-degree angle, keeping its length.
pub(super) fn snap_angle(start: (f32, f32), end: (f32, f32), step: f32) -> (f32, f32) {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len == 0.0 {
        return end;
    }
    let step = step.to_radians();
    let angle = (dy.atan2(dx) / step).round() * step;
    (start.0 + angle.cos() * len, start.1 + angle.sin() * len)
}

impl OxideApp {
    /// Should this press start (or continue) a straight line instead of a freehand stroke?
    pub(super) fn wants_line(&self, ui: &egui::Ui) -> bool {
        self.line_drag.is_some() || (self.stroke.is_none() && ui.input(|i| i.modifiers.shift))
    }

    /// The pointer is down during a Shift-drag: move the line's far end.
    pub(super) fn line_drag_to(&mut self, ui: &egui::Ui, point: StrokePoint, screen: egui::Pos2) {
        let snap = ui.input(|i| i.modifiers.alt);
        match &mut self.line_drag {
            None => self.line_drag = Some(LineDrag { start: point, end: point, press: screen, moved: false, pressure: point.pressure }),
            Some(line) => {
                line.moved |= (screen - line.press).length() > CLICK_SLOP;
                line.pressure = line.pressure.max(point.pressure);
                let (x, y) = if snap { snap_angle((line.start.x, line.start.y), (point.x, point.y), SNAP_DEGREES) } else { (point.x, point.y) };
                line.end = StrokePoint { x, y, ..point };
            }
        }
    }

    /// Pointer up: paint the line. A click without a drag joins the last
    /// stroke's end to the click (or just dabs, if there's no last stroke).
    pub(super) fn line_release(&mut self) {
        let Some(line) = self.line_drag.take() else { return };
        let start = StrokePoint { pressure: line.pressure, ..line.start };
        let end = StrokePoint { pressure: line.pressure, ..line.end };
        let (from, to) = match (line.moved, self.last_stroke_end) {
            (true, _) => (start, end),
            (false, Some((x, y))) => (StrokePoint { x, y, ..start }, start),
            (false, None) => (start, start),
        };
        self.paint_line(from, to);
    }

    /// Paint one straight stroke from `from` to `to` (one undo step).
    fn paint_line(&mut self, from: StrokePoint, to: StrokePoint) {
        let erasing = self.state().erases(self.tool);
        let mode = if erasing { DabMode::Erase } else { DabMode::Paint };
        // Tracing: the line takes its color from the reference photo where it starts.
        if self.tool.paints()
            && !erasing
            && let Some(c) = self.document.tracing_color(from.x, from.y)
        {
            self.set_color(c);
        }
        let brush = self.stroke_brush();
        self.drop_water_preview();
        self.with_recorder(|r, hand, doc| {
            r.begin_stroke(hand, doc, None);
            r.point(from);
        });
        self.document.begin_stroke();
        let tip = self.dirty_tip();
        let canvas = self.document.active_canvas();
        let mut stroke = Stroke::begin_at(canvas, &brush, mode, from, tip);
        stroke.line_to_point(canvas, &brush, to);
        if let Some(r) = &mut self.recorder {
            r.point(to);
        }
        if self.tool.paints() {
            self.remember_color(self.color);
        }
        self.finish_stroke(stroke, &brush);
    }

    /// While Shift-dragging: the line the brush will paint, at the brush's width.
    pub(super) fn draw_line_guide(&self, painter: &egui::Painter, xf: &ViewXform) {
        let Some(line) = &self.line_drag else { return };
        if !line.moved {
            return;
        }
        let a = xf.to_screen(Vec2::new(line.start.x, line.start.y));
        let b = xf.to_screen(Vec2::new(line.end.x, line.end.y));
        let brush: Brush = self.current_brush();
        let width = (brush.radius * 2.0 * xf.scale).max(1.0);
        let paint = super::to_color32(self.color);
        painter.line_segment([a, b], LineStroke::new(width, paint.gamma_multiply(0.45)));
        painter.line_segment([a, b], LineStroke::new(2.0, Color32::from_black_alpha(140)));
        painter.line_segment([a, b], LineStroke::new(1.0, Color32::from_white_alpha(220)));
        painter.circle_filled(a, 2.5, Color32::from_white_alpha(220));
    }
}

#[cfg(test)]
mod tests {
    use super::snap_angle;

    #[test]
    fn snapping_keeps_the_length_and_lands_on_a_step() {
        let (x, y) = snap_angle((0.0, 0.0), (10.0, 1.0), 15.0);
        assert!((x - 10.05).abs() < 0.01 && y.abs() < 1e-4, "({x}, {y})");
        let (x, y) = snap_angle((5.0, 5.0), (15.0, 14.0), 15.0);
        assert!((x - 5.0 - (y - 5.0)).abs() < 1e-3, "45°: ({x}, {y})");
    }

    #[test]
    fn a_zero_length_line_stays_put() {
        assert_eq!(snap_angle((3.0, 4.0), (3.0, 4.0), 15.0), (3.0, 4.0));
    }
}
