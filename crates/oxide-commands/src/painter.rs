//! Painting live, with a pen, mouse or finger: a stroke grows a few points at
//! a time and always reaches the pointer. There's no window code here, so any
//! interface can paint through it. (Scripts and agents know the whole stroke
//! at once; see [`crate::Session`].)

use std::time::{Duration, Instant};

use oxide_engine::{Brush, Color, DabMode, Document, Preview, Region, Stroke, StrokePoint, WaterPreview};

use crate::smoothing::Stabilizer;
use crate::tools::{Tool, ToolState};

/// How long one frame's watercolor preview may take; a long stroke is
/// previewed only around the pen when settling all of it would take longer.
const PREVIEW_MS: f32 = 8.0;
/// How often wet paper dries a little.
pub const DRYING_TICK: Duration = Duration::from_millis(100);

/// What a stroke is painted with.
#[derive(Clone, Copy)]
pub struct Holding<'a> {
    pub tool: Tool,
    pub state: &'a ToolState,
    /// The tool's brush in the current color(s), from [`ToolState::brush`].
    pub brush: &'a Brush,
}

impl Holding<'_> {
    pub fn mode(&self) -> DabMode {
        if self.state.erases(self.tool) { DabMode::Erase } else { DabMode::Paint }
    }
}

/// How much to steady the hand. Zero = follow the pen exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Smoothing {
    /// The stabilizer's string, in canvas pixels.
    pub string: f32,
    /// 0..=1.
    pub pressure: f32,
}

/// The stroke being painted, and what stays on the brush between strokes.
/// Its previews belong to one document: [`Painter::forget`] them when another
/// one is opened.
pub struct Painter {
    stroke: Option<Stroke>,
    /// The stroke's end drawn ahead of time (held-back lift-off dabs and the
    /// gap to the cursor), taken off before the stroke goes on (see `Stroke::preview`).
    preview: Option<Preview>,
    /// Watercolor: the stroke shown settled while it's painted.
    water_preview: Option<WaterPreview>,
    /// Watercolor: how many pixels a live preview can settle in about 8 ms.
    water_budget: f32,
    /// Watercolor: when the paper last dried a little.
    last_drying: Option<Instant>,
    stabilizer: Stabilizer,
    /// Keep picked-up paint on the brush between strokes.
    pub dirty_brush: bool,
    /// The paint left on a dirty brush from the last stroke. Clear it to clean the brush.
    pub carried: Option<Color>,
}

impl Default for Painter {
    fn default() -> Self {
        Painter {
            stroke: None,
            preview: None,
            water_preview: None,
            water_budget: 300_000.0,
            last_drying: None,
            stabilizer: Stabilizer::default(),
            dirty_brush: true,
            carried: None,
        }
    }
}

impl Painter {
    pub fn is_painting(&self) -> bool {
        self.stroke.is_some()
    }

    /// Where the brush is, when smoothing makes it trail the pen.
    pub fn brush_position(&self) -> Option<(f32, f32)> {
        self.stabilizer.brush()
    }

    /// Paint left on a dirty brush from the last stroke, if `with` should start with it.
    pub fn dirty_tip(&self, with: &Holding) -> Option<Color> {
        // A multicolored brush starts each stroke clean, with its colors side by side.
        self.carried.filter(|_| with.tool.is_wet_medium() && self.dirty_brush && with.brush.colors.is_empty())
    }

    /// Another document was opened: what was in progress belonged to the old one.
    pub fn forget(&mut self) {
        self.stroke = None;
        self.forget_previews();
    }

    /// The canvas changed size: the previews don't fit it any more.
    pub fn forget_previews(&mut self) {
        self.preview = None;
        self.water_preview = None;
    }

    /// Pen down.
    pub fn begin(&mut self, doc: &mut Document, with: &Holding, point: StrokePoint) {
        self.take_off_previews(doc);
        let point = self.stabilizer.start(point);
        doc.begin_stroke();
        let tip = self.dirty_tip(with);
        let canvas = doc.active_canvas();
        let stroke = Stroke::begin_at(canvas, with.brush, with.mode(), point, tip);
        self.preview = stroke.preview(canvas, with.brush);
        self.stroke = Some(stroke);
        self.show_water_preview(doc, with, point);
    }

    /// The pen moved along `path`. `painted` gets each point the brush went
    /// to, after smoothing.
    pub fn extend(&mut self, doc: &mut Document, with: &Holding, path: &[StrokePoint], smoothing: Smoothing, mut painted: impl FnMut(StrokePoint)) {
        // Watercolor's settled preview comes off first (it went on last).
        self.take_off_previews(doc);
        let Some(stroke) = &mut self.stroke else { return };
        let canvas = doc.active_canvas();
        for &point in path {
            if let Some(point) = self.stabilizer.follow(point, smoothing.string, smoothing.pressure) {
                stroke.line_to_point(canvas, with.brush, point);
                painted(point);
            }
        }
        // A new preview shows the paint reaching the cursor.
        self.preview = stroke.preview(canvas, with.brush);
        if let Some(&last) = path.last() {
            self.show_water_preview(doc, with, last);
        }
    }

    /// Pen up. `lift` holds the pen's last moves as it left the surface,
    /// painted as they are. One undo step. Returns where the stroke ended.
    pub fn end(&mut self, doc: &mut Document, with: &Holding, lift: &[StrokePoint], mut painted: impl FnMut(StrokePoint)) -> Option<(f32, f32)> {
        self.take_off_previews(doc);
        let mut stroke = self.stroke.take()?;
        for &point in lift {
            stroke.line_to_point(doc.active_canvas(), with.brush, point);
            painted(point);
        }
        Some(self.finish(doc, with, stroke))
    }

    /// Paint one straight stroke from `from` to `to` (one undo step).
    pub fn line(&mut self, doc: &mut Document, with: &Holding, from: StrokePoint, to: StrokePoint) -> (f32, f32) {
        self.take_off_previews(doc);
        doc.begin_stroke();
        let tip = self.dirty_tip(with);
        let canvas = doc.active_canvas();
        let mut stroke = Stroke::begin_at(canvas, with.brush, with.mode(), from, tip);
        stroke.line_to_point(canvas, with.brush, to);
        self.finish(doc, with, stroke)
    }

    /// Take back the stroke in progress, as if it never started (a gesture
    /// took over). Undo and redo stay as they were.
    pub fn cancel(&mut self, doc: &mut Document) {
        self.take_off_previews(doc);
        if self.stroke.take().is_some() {
            doc.cancel_stroke();
        }
    }

    /// The stroke's held-back dabs, watercolor settling, the dirty tip, and
    /// one undo step.
    fn finish(&mut self, doc: &mut Document, with: &Holding, mut stroke: Stroke) -> (f32, f32) {
        stroke.finish(doc.active_canvas(), with.brush);
        // Watercolor: the stroke's water settles (one undo step with the stroke).
        let debug_water = std::env::var_os("OXIDE_DEBUG_WATER").is_some();
        if with.state.settles(with.tool) {
            let started = Instant::now();
            let report = doc.settle_watercolor(with.state.water_settle());
            if debug_water {
                eprintln!("[water] settled in {:.1} ms: {report}", started.elapsed().as_secs_f32() * 1000.0);
            }
        } else if debug_water {
            let mode = if with.tool.is_watercolor() { format!("{:?}", with.state.water_mode) } else { String::new() };
            eprintln!("[water] not settled: tool {} {mode}, radius {:.0}", with.tool.label(), with.state.shape.radius);
        }
        // A dirty brush keeps the paint it picked up for the next stroke.
        if with.tool.is_wet_medium() && self.dirty_brush {
            self.carried = stroke.carried_color();
        }
        doc.end_stroke();
        stroke.end()
    }

    fn take_off_previews(&mut self, doc: &mut Document) {
        if let Some(preview) = self.water_preview.take() {
            doc.restore_watercolor_preview(preview);
        }
        if let Some(preview) = self.preview.take() {
            preview.restore(doc.active_canvas());
        }
    }

    /// Watercolor: show the stroke so far as it will settle, so lifting the
    /// pen doesn't change how it looks.
    fn show_water_preview(&mut self, doc: &mut Document, with: &Holding, pen: StrokePoint) {
        if !with.state.settles(with.tool) {
            return;
        }
        let settle = with.state.water_settle();
        let Some(changed) = doc.layers()[doc.active_index()].canvas.changed_region() else { return };
        let reach = settle.reach();
        let whole = (changed.width() + 2 * reach) * (changed.height() + 2 * reach);
        let (focus, area) = if whole as f32 <= self.water_budget {
            (None, whole)
        } else {
            // Only the part of the stroke around the pen.
            let half = (self.water_budget.sqrt() / 2.0) as usize;
            let (cx, cy) = (pen.x.max(0.0) as usize, pen.y.max(0.0) as usize);
            let focus = Region::new(cx.saturating_sub(half), cy.saturating_sub(half), cx + half, cy + half);
            (Some(focus), 4 * half * half)
        };
        let started = Instant::now();
        self.water_preview = doc.preview_watercolor(settle, focus);
        // Aim for PREVIEW_MS per frame: preview a smaller or larger area next time.
        let ms = started.elapsed().as_secs_f32() * 1000.0;
        let scale = (PREVIEW_MS / ms.max(0.5)).clamp(0.5, 1.5);
        self.water_budget = (area as f32 * scale).clamp(40_000.0, 4_000_000.0);
    }

    /// Let wet watercolor dry by the time since the last call; a soaked wash
    /// takes `seconds` (0 = it stays wet). Call every [`DRYING_TICK`] or so
    /// while the painting has water. `paused`: something else is working on
    /// the paint. Returns how much it dried, if it did.
    pub fn dry_over_time(&mut self, doc: &mut Document, seconds: f32, paused: bool) -> Option<f32> {
        if seconds <= 0.0 || paused || self.is_painting() || !doc.has_water() {
            self.last_drying = None;
            return None;
        }
        let now = Instant::now();
        let last = *self.last_drying.get_or_insert(now);
        if now - last < DRYING_TICK {
            return None;
        }
        let amount = (now - last).as_secs_f32() / seconds;
        doc.evaporate(amount);
        self.last_drying = Some(now);
        Some(amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: Color = Color::rgb(0.95, 0.94, 0.9);

    fn at(x: f32, y: f32) -> StrokePoint {
        StrokePoint { pressure: 0.8, ..StrokePoint::mouse(x, y) }
    }

    fn pixels(doc: &Document) -> Vec<u8> {
        doc.composite_rgba8(doc.bounds())
    }

    /// `points`, a few per frame, as an app paints them.
    fn paint(painter: &mut Painter, doc: &mut Document, tool: Tool, color: Color, points: &[StrokePoint]) {
        let state = tool.default_state();
        let brush = state.brush(tool, color);
        let with = Holding { tool, state: &state, brush: &brush };
        painter.begin(doc, &with, points[0]);
        for chunk in points[1..].chunks(3) {
            painter.extend(doc, &with, chunk, Smoothing::default(), |_| {});
        }
        painter.end(doc, &with, &[], |_| {});
    }

    fn wave(y: f32) -> Vec<StrokePoint> {
        (0..40).map(|i| at(20.0 + i as f32 * 4.0, y + (i as f32 * 0.4).sin() * 12.0)).collect()
    }

    #[test]
    fn previews_leave_no_trace_with_any_tool() {
        for tool in Tool::ALL.into_iter().filter(|t| t.paints() || matches!(t, Tool::Eraser | Tool::Smudge)) {
            // Something underneath to smudge, erase and mix with.
            let mut live = Document::new(200, 120, PAPER);
            paint(&mut Painter::default(), &mut live, Tool::OilsAcrylics, Color::rgb(0.9, 0.7, 0.1), &wave(60.0));
            let mut whole = Document::new(200, 120, PAPER);
            paint(&mut Painter::default(), &mut whole, Tool::OilsAcrylics, Color::rgb(0.9, 0.7, 0.1), &wave(60.0));

            let blue = Color::rgb(0.1, 0.2, 0.7);
            paint(&mut Painter::default(), &mut live, tool, blue, &wave(66.0));
            // The same stroke in one go, without any previews.
            let state = tool.default_state();
            let brush = state.brush(tool, blue);
            let with = Holding { tool, state: &state, brush: &brush };
            whole.begin_stroke();
            let mut stroke = Stroke::begin_at(whole.active_canvas(), &brush, with.mode(), wave(66.0)[0], None);
            for &p in &wave(66.0)[1..] {
                stroke.line_to_point(whole.active_canvas(), &brush, p);
            }
            stroke.finish(whole.active_canvas(), &brush);
            if state.settles(tool) {
                whole.settle_watercolor(state.water_settle());
            }
            whole.end_stroke();
            assert!(pixels(&live) == pixels(&whole), "{}", tool.label());
        }
    }

    #[test]
    fn a_cancelled_stroke_never_happened() {
        for tool in [Tool::OilsAcrylics, Tool::Watercolor, Tool::Ink, Tool::Eraser] {
            let mut doc = Document::new(200, 120, PAPER);
            let mut painter = Painter::default();
            paint(&mut painter, &mut doc, Tool::OilsAcrylics, Color::rgb(0.8, 0.1, 0.1), &wave(50.0));
            paint(&mut painter, &mut doc, Tool::OilsAcrylics, Color::rgb(0.1, 0.5, 0.1), &wave(70.0));
            let both = pixels(&doc);
            doc.undo();
            let (before, id, carried) = (pixels(&doc), doc.state_id(), painter.carried);

            let state = tool.default_state();
            let brush = state.brush(tool, Color::BLACK);
            let with = Holding { tool, state: &state, brush: &brush };
            painter.begin(&mut doc, &with, at(30.0, 60.0));
            painter.extend(&mut doc, &with, &wave(60.0), Smoothing::default(), |_| {});
            assert!(pixels(&doc) != before);
            doc.take_dirty();
            painter.cancel(&mut doc);

            assert!(pixels(&doc) == before, "{}", tool.label());
            assert!(doc.take_dirty().is_some(), "the screen must be redrawn");
            assert_eq!(doc.state_id(), id);
            assert_eq!(painter.carried, carried);
            // The stroke undone earlier can still be redone.
            doc.redo();
            assert!(pixels(&doc) == both, "{}", tool.label());
        }
    }

    #[test]
    fn a_dirty_brush_carries_paint_until_its_cleaned() {
        let mut doc = Document::new(200, 120, PAPER);
        let mut painter = Painter::default();
        paint(&mut painter, &mut doc, Tool::OilsAcrylics, Color::rgb(0.9, 0.8, 0.1), &wave(60.0));
        paint(&mut painter, &mut doc, Tool::OilsAcrylics, Color::rgb(0.1, 0.2, 0.7), &wave(60.0));
        let state = Tool::OilsAcrylics.default_state();
        let brush = state.brush(Tool::OilsAcrylics, Color::BLACK);
        let oils = Holding { tool: Tool::OilsAcrylics, state: &state, brush: &brush };
        assert!(painter.dirty_tip(&oils).is_some());
        assert!(painter.dirty_tip(&Holding { tool: Tool::Ink, ..oils }).is_none(), "ink starts clean");
        painter.dirty_brush = false;
        assert!(painter.dirty_tip(&oils).is_none());
    }

    #[test]
    fn washes_dry_by_themselves() {
        let mut doc = Document::new(200, 120, PAPER);
        let mut painter = Painter::default();
        paint(&mut painter, &mut doc, Tool::Watercolor, Color::rgb(0.1, 0.2, 0.7), &wave(60.0));
        assert!(doc.has_water());
        assert_eq!(painter.dry_over_time(&mut doc, 0.0, false), None, "drying is off");
        assert_eq!(painter.dry_over_time(&mut doc, 0.05, false), None, "the clock starts");
        std::thread::sleep(DRYING_TICK);
        assert!(painter.dry_over_time(&mut doc, 0.05, false).is_some_and(|dried| dried >= 1.0));
        assert!(!doc.has_water());
    }
}
