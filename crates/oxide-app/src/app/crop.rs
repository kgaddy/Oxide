//! Crop (⌥⌘C): a box on the canvas showing what to keep; everything outside
//! it is dimmed. Drag inside the box to move it, a corner or edge handle to
//! resize it, or outside it to draw a new one. Shift keeps the proportions
//! (or a chosen aspect ratio always does). Enter crops, Esc cancels.
//! Image → Crop to Selection crops to the box around the selection at once.

use eframe::egui::{self, Color32, CursorIcon, Key, PointerButton, Pos2, Stroke as LineStroke, Vec2};
use oxide_engine::Region;

use super::{OxideApp, ViewXform};

/// Grab distance around a handle or edge, in screen points.
const GRAB: f32 = 10.0;

/// A common art proportion offered in the Crop panel, written portrait
/// (short side first); the panel turns it to landscape.
struct Preset {
    label: &'static str,
    /// Short side ÷ long side.
    ratio: f32,
    /// The canvas, print and paper sizes that have this shape.
    sizes: &'static str,
}

const PRESETS: [Preset; 10] = [
    Preset { label: "1 : 1", ratio: 1.0, sizes: "square: 8×8, 12×12, 24×24 in" },
    Preset { label: "4 : 5", ratio: 0.8, sizes: "8×10, 16×20, 24×30 in" },
    Preset { label: "3 : 4", ratio: 0.75, sizes: "6×8, 9×12, 12×16, 18×24 in" },
    Preset { label: "2 : 3", ratio: 2.0 / 3.0, sizes: "4×6, 12×18, 20×30, 24×36 in" },
    Preset { label: "5 : 7", ratio: 5.0 / 7.0, sizes: "5×7, 10×14, 20×28 in" },
    Preset { label: "11 : 14", ratio: 11.0 / 14.0, sizes: "11×14, 22×28 in" },
    Preset { label: "1 : √2", ratio: std::f32::consts::FRAC_1_SQRT_2, sizes: "A paper: A5, A4, A3, A2" },
    Preset { label: "1 : 1.618", ratio: 0.618_034, sizes: "golden rectangle" },
    Preset { label: "1 : 2", ratio: 0.5, sizes: "panoramic: 10×20, 12×24, 18×36 in" },
    Preset { label: "9 : 16", ratio: 9.0 / 16.0, sizes: "screen: phone, 1080×1920 px" },
];

/// What the Ratio menu is set to.
#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Free,
    /// The painting's own proportions.
    Original,
    Preset(usize),
}

pub struct CropTool {
    /// The box to keep, in canvas pixels: x0, y0, x1, y1 (x0 < x1, y0 < y1).
    rect: [f32; 4],
    /// A fixed width ÷ height, or None = free (follows `choice` and `landscape`).
    ratio: Option<f32>,
    choice: Choice,
    /// The fixed ratio's long side runs across.
    landscape: bool,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Move,
    /// Which sides move: -1 (left/top), 0 (neither) or 1 (right/bottom) on each axis.
    Resize {
        hx: i8,
        hy: i8,
    },
    /// Outside the box: draw a new one.
    New,
}

struct Drag {
    grip: Grip,
    start: [f32; 4],
    /// Canvas position where the drag started.
    from: Vec2,
}

impl CropTool {
    fn new(w: usize, h: usize) -> Self {
        CropTool { rect: [0.0, 0.0, w as f32, h as f32], ratio: None, choice: Choice::Free, landscape: w > h, drag: None }
    }

    /// The width ÷ height `choice` and `landscape` ask for on a `w` × `h` painting.
    fn wanted_ratio(&self, w: f32, h: f32) -> Option<f32> {
        let short_over_long = match self.choice {
            Choice::Free => return None,
            Choice::Original => w.min(h) / w.max(h).max(1.0),
            Choice::Preset(i) => PRESETS[i].ratio,
        };
        Some(if self.landscape { 1.0 / short_over_long } else { short_over_long })
    }

    /// Pick a ratio. A preset takes the box's current orientation, Original
    /// the painting's; then the box takes the new shape.
    fn choose(&mut self, choice: Choice, w: f32, h: f32) {
        self.choice = choice;
        let [x0, y0, x1, y1] = self.rect;
        self.landscape = if choice == Choice::Original { w > h } else { x1 - x0 > y1 - y0 };
        self.set_ratio(self.wanted_ratio(w, h), w, h);
    }

    /// Portrait or landscape for the chosen ratio.
    fn orient(&mut self, landscape: bool, w: f32, h: f32) {
        self.landscape = landscape;
        self.set_ratio(self.wanted_ratio(w, h), w, h);
    }

    /// Whether the chosen ratio has a portrait and a landscape (not Free or square).
    fn can_turn(&self, w: f32, h: f32) -> bool {
        self.ratio.is_some_and(|_| self.wanted_ratio(w, h).is_some_and(|k| (k - 1.0).abs() > 1e-3))
    }

    /// The ratio as the panel and the box label show it ("4 : 5", "5 : 4", "Original", "Free").
    fn ratio_label(&self) -> String {
        match self.choice {
            Choice::Free => "Free".into(),
            Choice::Original => "Original".into(),
            Choice::Preset(i) if self.landscape => flip_label(PRESETS[i].label),
            Choice::Preset(i) => PRESETS[i].label.into(),
        }
    }

    /// The box as whole pixels.
    pub fn region(&self) -> Region {
        let [x0, y0, x1, y1] = self.rect.map(|v| v.round().max(0.0) as usize);
        Region::new(x0, y0, x1, y1)
    }

    /// The 8 handles: (side x, side y) and their canvas position.
    fn handles(&self) -> [((i8, i8), Vec2); 8] {
        let [x0, y0, x1, y1] = self.rect;
        let (mx, my) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let at = |hx: i8, hy: i8| {
            let x = [x0, mx, x1][(hx + 1) as usize];
            let y = [y0, my, y1][(hy + 1) as usize];
            ((hx, hy), Vec2::new(x, y))
        };
        [at(-1, -1), at(0, -1), at(1, -1), at(1, 0), at(1, 1), at(0, 1), at(-1, 1), at(-1, 0)]
    }

    /// What dragging from this screen position would do.
    fn grip_at(&self, screen: Pos2, xf: &ViewXform) -> Grip {
        if let Some((hx, hy)) = super::canvas_view::nearest_handle(self.handles(), screen, xf, GRAB) {
            return Grip::Resize { hx, hy };
        }
        // Close to an edge (handles can be small on a small box).
        let p = xf.to_canvas(screen);
        let [x0, y0, x1, y1] = self.rect;
        let near = GRAB / xf.scale;
        let inside_y = p.y > y0 - near && p.y < y1 + near;
        let inside_x = p.x > x0 - near && p.x < x1 + near;
        if inside_y && (p.x - x0).abs() <= near {
            return Grip::Resize { hx: -1, hy: 0 };
        }
        if inside_y && (p.x - x1).abs() <= near {
            return Grip::Resize { hx: 1, hy: 0 };
        }
        if inside_x && (p.y - y0).abs() <= near {
            return Grip::Resize { hx: 0, hy: -1 };
        }
        if inside_x && (p.y - y1).abs() <= near {
            return Grip::Resize { hx: 0, hy: 1 };
        }
        if p.x > x0 && p.x < x1 && p.y > y0 && p.y < y1 { Grip::Move } else { Grip::New }
    }

    /// Follow a drag to canvas point `p` (`w` × `h` = the canvas).
    fn dragged(&mut self, p: Vec2, keep_shape: bool, w: f32, h: f32) {
        let Some(drag) = &self.drag else { return };
        let s = drag.start;
        let inside = |p: Vec2| Vec2::new(p.x.clamp(0.0, w), p.y.clamp(0.0, h));
        // A handle keeps its distance to the pointer (no jump at the start).
        let off = match drag.grip {
            Grip::Resize { hx, hy } => Vec2::new(if hx < 0 { s[0] } else { s[2] }, if hy < 0 { s[1] } else { s[3] }) - drag.from,
            Grip::Move | Grip::New => Vec2::ZERO,
        };
        let p = inside(p + off);
        // A fixed ratio, or Shift: the box's current proportions.
        let ratio = self.ratio.or(keep_shape.then(|| (s[2] - s[0]).max(1.0) / (s[3] - s[1]).max(1.0)));
        self.rect = match drag.grip {
            Grip::Move => {
                let (bw, bh) = (s[2] - s[0], s[3] - s[1]);
                let d = p - drag.from;
                let x0 = (s[0] + d.x).clamp(0.0, w - bw);
                let y0 = (s[1] + d.y).clamp(0.0, h - bh);
                [x0, y0, x0 + bw, y0 + bh]
            }
            Grip::New => corner_drag(inside(drag.from), p, ratio, w, h),
            Grip::Resize { hx, hy } if hx != 0 && hy != 0 => {
                // The opposite corner stays put.
                let anchor = Vec2::new(if hx < 0 { s[2] } else { s[0] }, if hy < 0 { s[3] } else { s[1] });
                corner_drag(anchor, p, ratio, w, h)
            }
            Grip::Resize { hx, hy } => {
                let mut r = s;
                if hx < 0 {
                    r[0] = p.x.min(s[2] - 1.0);
                } else if hx > 0 {
                    r[2] = p.x.max(s[0] + 1.0);
                } else if hy < 0 {
                    r[1] = p.y.min(s[3] - 1.0);
                } else {
                    r[3] = p.y.max(s[1] + 1.0);
                }
                // With a ratio, the other side grows around the middle to match.
                if let Some(k) = ratio {
                    if hx != 0 {
                        let (cy, half) = ((s[1] + s[3]) / 2.0, (r[2] - r[0]) / k / 2.0);
                        r[1] = cy - half;
                        r[3] = cy + half;
                    } else {
                        let (cx, half) = ((s[0] + s[2]) / 2.0, (r[3] - r[1]) * k / 2.0);
                        r[0] = cx - half;
                        r[2] = cx + half;
                    }
                    r = fit_inside(r, w, h);
                }
                r
            }
        };
    }

    /// Give the box an aspect ratio (keeping its middle, as big as fits).
    fn set_ratio(&mut self, ratio: Option<f32>, w: f32, h: f32) {
        self.ratio = ratio;
        let Some(k) = ratio else { return };
        let [x0, y0, x1, y1] = self.rect;
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let area = (x1 - x0) * (y1 - y0);
        let (mut bw, mut bh) = ((area * k).sqrt(), (area / k).sqrt());
        let shrink = (w / bw).min(h / bh).min(1.0);
        bw *= shrink;
        bh *= shrink;
        let x0 = (cx - bw / 2.0).clamp(0.0, w - bw);
        let y0 = (cy - bh / 2.0).clamp(0.0, h - bh);
        self.rect = [x0, y0, x0 + bw, y0 + bh];
    }
}

/// A box from a fixed corner `a` to the pointer `p`, kept to `ratio` if set
/// (the side the pointer is further along wins) and inside the canvas.
fn corner_drag(a: Vec2, p: Vec2, ratio: Option<f32>, w: f32, h: f32) -> [f32; 4] {
    let mut d = p - a;
    if let Some(k) = ratio {
        let (sx, sy) = (if d.x < 0.0 { -1.0 } else { 1.0 }, if d.y < 0.0 { -1.0 } else { 1.0 });
        // As big as the pointer asks, but no further than the canvas edge allows.
        let room_x = if sx < 0.0 { a.x } else { w - a.x };
        let room_y = if sy < 0.0 { a.y } else { h - a.y };
        let bw = d.x.abs().max(d.y.abs() * k).min(room_x).min(room_y * k);
        d = Vec2::new(sx * bw, sy * bw / k);
    }
    let (x0, x1) = (a.x.min(a.x + d.x), a.x.max(a.x + d.x).max(a.x.min(a.x + d.x) + 1.0));
    let (y0, y1) = (a.y.min(a.y + d.y), a.y.max(a.y + d.y).max(a.y.min(a.y + d.y) + 1.0));
    [x0, y0, x1.min(w), y1.min(h)]
}

/// Slide a box back inside the canvas, shrinking it (proportionally) if it's too big.
fn fit_inside(r: [f32; 4], w: f32, h: f32) -> [f32; 4] {
    let (mut bw, mut bh) = (r[2] - r[0], r[3] - r[1]);
    let shrink = (w / bw).min(h / bh).min(1.0);
    let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    bw *= shrink;
    bh *= shrink;
    let x0 = (cx - bw / 2.0).clamp(0.0, w - bw);
    let y0 = (cy - bh / 2.0).clamp(0.0, h - bh);
    [x0, y0, x0 + bw, y0 + bh]
}

impl OxideApp {
    /// ⌥⌘C: start cropping (the box starts as the selection's, else the whole canvas).
    pub(super) fn start_crop(&mut self) {
        let (w, h) = (self.document.width(), self.document.height());
        let mut tool = CropTool::new(w, h);
        if let Some(b) = self.document.selection_bounds() {
            tool.rect = [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32];
        }
        self.crop = Some(tool);
        self.info("Crop: drag the handles or the box, or drag outside it for a new box. Enter crops, Esc cancels.");
    }

    /// Crop to the box and leave crop mode.
    pub(super) fn apply_crop(&mut self) {
        let Some(tool) = self.crop.take() else { return };
        let r = tool.region();
        if self.document.crop(r) {
            self.record(oxide_commands::Command::Crop(oxide_commands::command::CropArgs {
                selection: None,
                x0: Some(r.x0 as f32),
                y0: Some(r.y0 as f32),
                x1: Some(r.x1 as f32),
                y1: Some(r.y1 as f32),
            }));
        }
    }

    pub(super) fn cancel_crop(&mut self) {
        self.crop = None;
    }

    /// Image → Crop to Selection.
    pub(super) fn crop_to_selection(&mut self) {
        if self.document.crop_to_selection() {
            self.record(oxide_commands::Command::Crop(oxide_commands::command::CropArgs { selection: Some(true), ..Default::default() }));
        } else {
            self.info("Select an area first (Select tool, L); the painting is cropped to the box around it.");
        }
    }

    /// Pointer input on the canvas while cropping (called by the canvas view).
    pub(super) fn crop_canvas_input(&mut self, ui: &egui::Ui, response: &egui::Response, xf: &ViewXform, navigating: bool) {
        let (w, h) = (self.document.width() as f32, self.document.height() as f32);
        let Some(tool) = &mut self.crop else { return };
        if !navigating && let Some(pos) = super::canvas_view::drag_started_at(ui, response) {
            tool.drag = Some(Drag { grip: tool.grip_at(pos, xf), start: tool.rect, from: xf.to_canvas(pos) });
        }
        if tool.drag.is_some() {
            if response.dragged_by(PointerButton::Primary)
                && let Some(pos) = response.interact_pointer_pos()
            {
                let shift = ui.input(|i| i.modifiers.shift);
                tool.dragged(xf.to_canvas(pos), shift, w, h);
            }
            if !ui.input(|i| i.pointer.primary_down()) {
                tool.drag = None;
            }
        }
        // Double-click inside the box crops.
        if response.double_clicked()
            && let Some(pos) = response.interact_pointer_pos()
            && tool.grip_at(pos, xf) == Grip::Move
        {
            self.apply_crop();
        }
    }

    /// The dimmed outside, the box with thirds lines and handles, and the cursor.
    pub(super) fn crop_overlay(&self, ui: &egui::Ui, painter: &egui::Painter, xf: &ViewXform, hover: Option<Pos2>) {
        let Some(tool) = &self.crop else { return };
        let (w, h) = (self.document.width() as f32, self.document.height() as f32);
        let [x0, y0, x1, y1] = tool.rect;
        let quad = |a: f32, b: f32, c: f32, d: f32| -> Vec<Pos2> { [(a, b), (c, b), (c, d), (a, d)].map(|(x, y)| xf.to_screen(Vec2::new(x, y))).to_vec() };
        // Outside the box: top, bottom, left, right bands.
        let shade = Color32::from_black_alpha(150);
        for band in [quad(0.0, 0.0, w, y0), quad(0.0, y1, w, h), quad(0.0, y0, x0, y1), quad(x1, y0, w, y1)] {
            painter.add(egui::Shape::convex_polygon(band, shade, LineStroke::NONE));
        }
        let line = |a: (f32, f32), b: (f32, f32), width: f32, color: Color32| {
            painter.line_segment([xf.to_screen(Vec2::new(a.0, a.1)), xf.to_screen(Vec2::new(b.0, b.1))], LineStroke::new(width, color));
        };
        // Thirds, to help with composition.
        let thirds = Color32::from_white_alpha(90);
        for t in [1.0 / 3.0, 2.0 / 3.0] {
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            line((x, y0), (x, y1), 1.0, thirds);
            line((x0, y), (x1, y), 1.0, thirds);
        }
        let accent = ui.visuals().selection.bg_fill;
        let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            line(a, b, 3.0, Color32::from_black_alpha(140));
            line(a, b, 1.5, accent);
        }
        for (_, c) in tool.handles() {
            let r = egui::Rect::from_center_size(xf.to_screen(c), Vec2::splat(9.0));
            painter.rect_filled(r, 1.0, Color32::WHITE);
            painter.rect_stroke(r, 1.0, LineStroke::new(1.5, accent), egui::StrokeKind::Middle);
        }
        // The size, under the box.
        let r = tool.region();
        let label = match tool.choice {
            Choice::Free => format!("{} × {} px", r.width(), r.height()),
            _ => format!("{} × {} px · {}", r.width(), r.height(), tool.ratio_label()),
        };
        let at = xf.to_screen(Vec2::new((x0 + x1) / 2.0, y1)) + Vec2::new(0.0, 16.0);
        painter.text(at + Vec2::splat(1.0), egui::Align2::CENTER_CENTER, &label, egui::FontId::proportional(13.0), Color32::BLACK);
        painter.text(at, egui::Align2::CENTER_CENTER, &label, egui::FontId::proportional(13.0), Color32::WHITE);

        let grip = tool.drag.as_ref().map(|d| d.grip).or_else(|| hover.map(|p| tool.grip_at(p, xf)));
        if let Some(grip) = grip {
            // (Resize cursors assume an unrotated view; close enough when rotated.)
            let cursor = match grip {
                Grip::Move => CursorIcon::Move,
                Grip::New => CursorIcon::Crosshair,
                Grip::Resize { hx: 0, .. } => CursorIcon::ResizeVertical,
                Grip::Resize { hy: 0, .. } => CursorIcon::ResizeHorizontal,
                Grip::Resize { hx, hy } if hx == hy => CursorIcon::ResizeNwSe,
                Grip::Resize { .. } => CursorIcon::ResizeNeSw,
            };
            ui.ctx().set_cursor_icon(cursor);
        }
    }

    /// The Crop panel: exact position and size, aspect ratio, Crop / Cancel.
    pub(super) fn crop_window(&mut self, ctx: &egui::Context) {
        let (cw, ch) = (self.document.width() as f32, self.document.height() as f32);
        let has_selection = self.document.selection().is_some();
        // Starts at the top left of the canvas area, out of the way of the
        // box; drag it by its title bar anywhere (egui remembers where).
        let start = self.last_workspace.left_top() + Vec2::new(12.0, 12.0);
        let Some(tool) = &mut self.crop else { return };
        // The canvas may have changed size under the box (undo): keep it inside.
        tool.rect = fit_inside(tool.rect, cw, ch);
        let mut apply = false;
        let mut cancel = false;

        // (Before the fields run: Enter ends typing in that same frame.)
        let typing = ctx.egui_wants_keyboard_input();
        egui::Window::new("Crop").order(egui::Order::Foreground).default_pos(start).movable(true).collapsible(false).resizable(false).show(ctx, |ui| {
            let [x0, y0, x1, y1] = tool.rect.map(f32::round);
            let (mut x, mut y, mut w, mut h) = (x0, y0, x1 - x0, y1 - y0);
            let mut changed = false;
            egui::Grid::new("crop-grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
                ui.label("Position");
                ui.horizontal(|ui| {
                    changed |= ui.add(egui::DragValue::new(&mut x).prefix("x ").suffix(" px").range(0.0..=cw - 1.0).max_decimals(0)).changed();
                    changed |= ui.add(egui::DragValue::new(&mut y).prefix("y ").suffix(" px").range(0.0..=ch - 1.0).max_decimals(0)).changed();
                });
                ui.end_row();

                ui.label("Size");
                ui.horizontal(|ui| {
                    let cw_ = ui.add(egui::DragValue::new(&mut w).prefix("W ").suffix(" px").range(1.0..=cw).max_decimals(0)).changed();
                    let ch_ = ui.add(egui::DragValue::new(&mut h).prefix("H ").suffix(" px").range(1.0..=ch).max_decimals(0)).changed();
                    if let Some(k) = tool.ratio {
                        if cw_ {
                            h = (w / k).round();
                        } else if ch_ {
                            w = (h * k).round();
                        }
                    }
                    changed |= cw_ || ch_;
                });
                ui.end_row();

                ui.label("Ratio");
                let mut pick = None;
                egui::ComboBox::from_id_salt("crop-ratio").selected_text(tool.ratio_label()).width(110.0).show_ui(ui, |ui| {
                    ui.set_min_width(300.0);
                    let mut item = |ui: &mut egui::Ui, choice: Choice, label: &str, note: &str| {
                        ui.horizontal(|ui| {
                            if ui.selectable_label(tool.choice == choice, label).clicked() {
                                pick = Some(choice);
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.weak(note));
                        });
                    };
                    item(ui, Choice::Free, "Free", "any shape");
                    item(ui, Choice::Original, "Original", "the painting's own shape");
                    ui.separator();
                    for (i, p) in PRESETS.iter().enumerate() {
                        item(ui, Choice::Preset(i), p.label, p.sizes);
                    }
                });
                if let Some(choice) = pick {
                    tool.choose(choice, cw, ch);
                }
                ui.end_row();

                ui.label("");
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(tool.can_turn(cw, ch), |ui| {
                        let landscape = tool.landscape;
                        if ui.selectable_label(!landscape, "Portrait").on_hover_text("Taller than wide").clicked() && landscape {
                            tool.orient(false, cw, ch);
                        }
                        if ui.selectable_label(landscape, "Landscape").on_hover_text("Wider than tall").clicked() && !landscape {
                            tool.orient(true, cw, ch);
                        }
                    });
                });
                ui.end_row();
            });
            if changed {
                let (x, y) = (x.clamp(0.0, cw - 1.0), y.clamp(0.0, ch - 1.0));
                tool.rect = [x, y, (x + w.max(1.0)).min(cw), (y + h.max(1.0)).min(ch)];
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Whole canvas").clicked() {
                    tool.rect = [0.0, 0.0, cw, ch];
                    tool.set_ratio(tool.ratio, cw, ch);
                }
                if ui.add_enabled(has_selection, egui::Button::new("Selection")).on_hover_text("The box around the selection").clicked()
                    && let Some(b) = self.document.selection_bounds()
                {
                    tool.choice = Choice::Free;
                    tool.ratio = None;
                    tool.rect = [b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32];
                }
            });
            ui.separator();
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new("  Crop  ").fill(ui.visuals().selection.bg_fill)).on_hover_text("Enter, or double-click inside the box").clicked() {
                    apply = true;
                }
                if ui.button("Cancel").on_hover_text("Esc").clicked() {
                    cancel = true;
                }
            });
        });

        // Keys (not while typing a number in the panel): Enter, Esc, arrows nudge the box.
        if !typing {
            ctx.input(|i| {
                apply |= i.key_pressed(Key::Enter);
                cancel |= i.key_pressed(Key::Escape);
                let step = if i.modifiers.shift { 10.0 } else { 1.0 };
                if i.modifiers.is_none() || i.modifiers.shift_only() {
                    let mut d = Vec2::ZERO;
                    for (key, v) in [(Key::ArrowLeft, -Vec2::X), (Key::ArrowRight, Vec2::X), (Key::ArrowUp, -Vec2::Y), (Key::ArrowDown, Vec2::Y)] {
                        if i.key_pressed(key) {
                            d += v * step;
                        }
                    }
                    if d != Vec2::ZERO {
                        let [x0, y0, x1, y1] = tool.rect;
                        let dx = d.x.clamp(-x0, cw - x1);
                        let dy = d.y.clamp(-y0, ch - y1);
                        tool.rect = [x0 + dx, y0 + dy, x1 + dx, y1 + dy];
                    }
                }
            });
        }
        if apply {
            self.apply_crop();
        } else if cancel {
            self.cancel_crop();
        }
    }
}

/// "4 : 5" → "5 : 4".
fn flip_label(label: &str) -> String {
    match label.split_once(" : ") {
        Some((a, b)) => format!("{b} : {a}"),
        None => label.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_drag_keeps_the_ratio_and_stays_inside() {
        let r = corner_drag(Vec2::new(10.0, 10.0), Vec2::new(110.0, 30.0), Some(1.0), 200.0, 200.0);
        assert_eq!(r, [10.0, 10.0, 110.0, 110.0], "the longer side wins");
        let r = corner_drag(Vec2::new(150.0, 10.0), Vec2::new(400.0, 400.0), Some(2.0), 200.0, 200.0);
        assert_eq!(r, [150.0, 10.0, 200.0, 35.0], "stops at the canvas edge, still 2 : 1");
        let r = corner_drag(Vec2::new(50.0, 50.0), Vec2::new(20.0, 80.0), None, 200.0, 200.0);
        assert_eq!(r, [20.0, 50.0, 50.0, 80.0], "dragging left works");
    }

    fn xform() -> ViewXform {
        ViewXform { center: Pos2::new(200.0, 200.0), scale: 1.0, angle: 0.0, flip: false, size: Vec2::splat(300.0) }
    }

    /// Press each handle a little off its middle and drag fast: the first
    /// move already leaves the handle, which used to start a new box.
    #[test]
    fn every_handle_resizes_even_when_dragged_fast() {
        let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::splat(400.0));
        for i in 0..8 {
            let xf = xform();
            let mut tool = CropTool::new(300, 300);
            tool.rect = [50.0, 60.0, 250.0, 260.0];
            let ((hx, hy), c) = tool.handles()[i];
            let press = xf.to_screen(c) + Vec2::new(4.0, 3.0);
            let ctx = egui::Context::default();
            let button = |pressed| egui::Event::PointerButton { pos: press, button: PointerButton::Primary, pressed, modifiers: Default::default() };
            let by = Vec2::new(-30.0, -25.0);
            let frames = [vec![], vec![egui::Event::PointerMoved(press)], vec![button(true)], vec![egui::Event::PointerMoved(press + by)]];
            let mut started = None;
            for events in frames {
                let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| {
                    let response = ui.interact(screen, egui::Id::new("canvas"), egui::Sense::click_and_drag());
                    started = started.or(super::super::canvas_view::drag_started_at(ui, &response));
                });
                // (Nothing is drawn here; egui wants that said.)
                output.textures_delta.clear();
            }
            assert_eq!(started, Some(press), "handle {hx}, {hy}: where it was pressed");
            let grip = tool.grip_at(press, &xf);
            assert!(grip == Grip::Resize { hx, hy }, "handle {hx}, {hy}");
            tool.drag = Some(Drag { grip, start: tool.rect, from: xf.to_canvas(press) });
            tool.dragged(xf.to_canvas(press + by), false, 300.0, 300.0);
            // Only the grabbed sides move, by exactly what the pointer moved.
            let side = |on: bool, v: f32, d: f32| if on { v + d } else { v };
            let want = [side(hx < 0, 50.0, by.x), side(hy < 0, 60.0, by.y), side(hx > 0, 250.0, by.x), side(hy > 0, 260.0, by.y)];
            assert!(tool.rect.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3), "handle {hx}, {hy}: {:?}, not {want:?}", tool.rect);
        }
    }

    #[test]
    fn a_small_box_grabs_the_nearest_handle() {
        let xf = xform();
        let mut tool = CropTool::new(300, 300);
        tool.rect = [100.0, 100.0, 108.0, 108.0];
        for ((hx, hy), c) in tool.handles() {
            assert!(tool.grip_at(xf.to_screen(c), &xf) == Grip::Resize { hx, hy }, "handle {hx}, {hy}");
        }
    }

    #[test]
    fn set_ratio_fits_inside() {
        let mut t = CropTool::new(300, 100);
        t.set_ratio(Some(1.0), 300.0, 100.0);
        let [x0, y0, x1, y1] = t.rect;
        assert!((x1 - x0 - 100.0).abs() < 1e-3 && (y1 - y0 - 100.0).abs() < 1e-3, "{:?}", t.rect);
        assert!(x0 >= 0.0 && y0 >= 0.0 && x1 <= 300.0 && y1 <= 100.0);
        assert_eq!(flip_label("4 : 5"), "5 : 4");
    }

    #[test]
    fn presets_follow_the_box_orientation_and_turn() {
        // A landscape painting: a 4 : 5 preset comes out landscape (5 : 4).
        let mut t = CropTool::new(1000, 600);
        t.choose(Choice::Preset(1), 1000.0, 600.0);
        assert!(t.landscape);
        assert_eq!(t.ratio_label(), "5 : 4");
        let [x0, y0, x1, y1] = t.rect;
        assert!(((x1 - x0) / (y1 - y0) - 1.25).abs() < 1e-3, "{:?}", t.rect);
        assert!(x0 >= 0.0 && y0 >= 0.0 && x1 <= 1000.0 && y1 <= 600.0);
        // Turned to portrait, still inside.
        t.orient(false, 1000.0, 600.0);
        let [x0, y0, x1, y1] = t.rect;
        assert!(((x1 - x0) / (y1 - y0) - 0.8).abs() < 1e-3, "{:?}", t.rect);
        assert!(y0 >= 0.0 && y1 <= 600.0);
        // Square can't turn; Free has no ratio.
        t.choose(Choice::Preset(0), 1000.0, 600.0);
        assert!(!t.can_turn(1000.0, 600.0));
        t.choose(Choice::Free, 1000.0, 600.0);
        assert!(t.ratio.is_none() && !t.can_turn(1000.0, 600.0));
        // Original on a landscape painting is the painting's own ratio.
        t.choose(Choice::Original, 1000.0, 600.0);
        assert!((t.ratio.unwrap() - 1000.0 / 600.0).abs() < 1e-3);
    }
}
