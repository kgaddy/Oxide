//! The Layers panel (list, visibility, opacity, order) and the Paper panel
//! (surface texture and color).

use eframe::egui::{self, Vec2};
use oxide_engine::{Color, PaperKind};

use super::{Command, OxideApp, to_color32};

impl OxideApp {
    /// Choose the surface: paper/canvas type, texture size and depth, light, color.
    pub(super) fn paper_section(&mut self, ui: &mut egui::Ui) {
        let mut settings = self.document.surface().settings();
        let before = settings;
        if ui.button("Select Canvas…").on_hover_text("Choose texture and color").clicked() {
            let paper = self.document.paper();
            self.select_canvas.open_for(super::select_canvas::CanvasTarget::Document, settings, paper);
        }

        egui::ComboBox::from_id_salt("paper-kind").selected_text(settings.kind.label()).width(ui.available_width() - 8.0).show_ui(ui, |ui| {
            for kind in PaperKind::ALL {
                ui.selectable_value(&mut settings.kind, kind, kind.label());
            }
        });
        ui.add(egui::Slider::new(&mut settings.depth, 0.0..=1.0).text("Depth")).on_hover_text("How deep the texture is. 0 = perfectly smooth");
        ui.add(egui::Slider::new(&mut settings.scale, 0.5..=3.0).text("Scale")).on_hover_text("Size of the bumps or the weave");
        ui.add(egui::Slider::new(&mut settings.light_angle, 0.0..=360.0).suffix("°").max_decimals(0).text("Light"))
            .on_hover_text("Direction the light comes from (225° = top-left)");
        // Canvas visibility (Paper Texture / Paint Texture, 0–10).
        let mut paper_texture = settings.paper_visibility * 10.0;
        if ui
            .add(egui::Slider::new(&mut paper_texture, 0.0..=10.0).max_decimals(1).text("Paper texture"))
            .on_hover_text("How visible the texture is on bare paper")
            .changed()
        {
            settings.paper_visibility = paper_texture / 10.0;
        }
        let mut paint_texture = settings.paint_visibility * 10.0;
        if ui
            .add(egui::Slider::new(&mut paint_texture, 0.0..=10.0).max_decimals(1).text("Paint texture"))
            .on_hover_text("How much of the texture shows through the paint (thick paint hides the weave)")
            .changed()
        {
            settings.paint_visibility = paint_texture / 10.0;
        }
        ui.add_space(4.0);
        ui.label("Thick paint (impasto)");
        let mut depth = settings.impasto_depth * 10.0;
        if ui
            .add(egui::Slider::new(&mut depth, 0.0..=10.0).max_decimals(1).text("Impasto depth"))
            .on_hover_text("How strongly thick paint is lit: its ridges and brush marks. 0 = paint looks flat. (Brush thickness: Properties, Thickness.)")
            .changed()
        {
            settings.impasto_depth = depth / 10.0;
        }
        let mut gloss = settings.gloss * 10.0;
        if ui
            .add(egui::Slider::new(&mut gloss, 0.0..=10.0).max_decimals(1).text("Gloss"))
            .on_hover_text("How shiny thick paint is: highlights on ridges that face the light")
            .changed()
        {
            settings.gloss = gloss / 10.0;
        }
        let mut shadows = settings.shadows * 10.0;
        if ui
            .add(egui::Slider::new(&mut shadows, 0.0..=10.0).max_decimals(1).text("Shadows"))
            .on_hover_text("How dark the shadows thick paint casts on the paint and paper beside it")
            .changed()
        {
            settings.shadows = shadows / 10.0;
        }
        ui.add(egui::Slider::new(&mut settings.light_height, 10.0..=80.0).suffix("°").max_decimals(0).text("Light height")).on_hover_text(
            "How high the light is: low = long, raking shadows that show every brush mark; high = short shadows. (Its direction is the Light slider above.)",
        );
        if settings != before {
            self.document.set_surface(settings);
        }

        ui.horizontal(|ui| {
            let mut paper = to_color32(self.document.paper());
            if ui.color_edit_button_srgba(&mut paper).on_hover_text("Paper color").changed() {
                let [r, g, b, _] = paper.to_array();
                self.document.set_paper(Color::rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0));
            }
            ui.label("Color");
        });
    }

    pub(super) fn layers_section(&mut self, ui: &mut egui::Ui) {
        if self.transform.is_some() {
            ui.label("Transforming: Apply or Cancel first.");
            ui.disable();
        }
        // Collect what the user did, then apply it after drawing the list,
        // so we're not changing the layer list while looping over it.
        let mut select = None;
        let mut toggle_visible = None;
        let mut toggle_group_open = None;
        let mut toggle_group_visible = None;
        let mut rename = None;
        let mut rename_group = None;
        if self.renaming_group_row.as_ref().is_some_and(|r| self.document.group_span(r.0).is_none()) {
            self.renaming_group_row = None;
        }
        if self.renaming_row.as_ref().is_some_and(|r| r.0 >= self.document.layers().len()) {
            self.renaming_row = None;
        }

        // Show the top layer first, like every paint app. A group's layers
        // sit together, under a header row for the group.
        let count = self.document.layers().len();
        let stale = match self.layer_drag {
            Some(Dragging::Layer(i)) => i >= count,
            Some(Dragging::Group(id)) => self.document.group_span(id).is_none(),
            None => false,
        };
        if stale {
            self.layer_drag = None;
        }
        // Where each row is, for dropping a dragged layer.
        let mut rows: Vec<(egui::Rect, DropRow)> = Vec::new();
        let mut drag_started = None;
        let mut current_group: Option<u32> = None;
        for i in (0..count).rev() {
            let layer = &self.document.layers()[i];
            let active = i == self.document.active_index();
            if layer.group != current_group {
                current_group = layer.group;
                if let Some(group) = layer.group.and_then(|id| self.document.group(id)) {
                    let members = self.document.layers().iter().filter(|l| l.group == Some(group.id)).count();
                    let holds_active = self.document.layers()[self.document.active_index()].group == Some(group.id);
                    let header = ui.horizontal(|ui| {
                        if eye_button(ui, group.visible).on_hover_text("Show/hide the group").clicked() {
                            toggle_group_visible = Some((group.id, !group.visible));
                        }
                        let arrow = if group.open { egui_phosphor::regular::CARET_DOWN } else { egui_phosphor::regular::CARET_RIGHT };
                        if ui.add(egui::Button::new(arrow).frame(false)).on_hover_text("Open/close the group").clicked() {
                            toggle_group_open = Some((group.id, !group.open));
                        }
                        // Renaming in place: Enter or clicking away keeps it, Esc doesn't.
                        if let Some((_, text, focused)) = self.renaming_group_row.as_mut().filter(|r| r.0 == group.id) {
                            ui.label("📁");
                            let response = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width()));
                            if !*focused {
                                response.request_focus();
                                // Select it all, so typing replaces "Group 1".
                                if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
                                    let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
                                    state.cursor.set_char_range(Some(all));
                                    state.store(ui.ctx(), response.id);
                                    // (The text box keeps its state from its first frame on.)
                                    *focused = true;
                                }
                            } else if response.lost_focus() {
                                let keep = !ui.input(|inp| inp.key_pressed(egui::Key::Escape));
                                rename_group = Some((group.id, keep.then(|| text.trim().to_string()).filter(|t| !t.is_empty())));
                            }
                            return;
                        }
                        let text = egui::RichText::new(format!("📁 {}  ({members})", group.name)).strong();
                        let dragged = self.layer_drag == Some(Dragging::Group(group.id));
                        let text = if group.visible && !dragged { text } else { text.weak() };
                        let row = egui::Button::new(text).selected(holds_active && !group.open).min_size(Vec2::new(ui.available_width(), 0.0));
                        // Drag the header to move the whole group.
                        let response = ui
                            .add(row)
                            .interact(egui::Sense::drag())
                            .on_hover_text("Drag to move the group · Click to select its top layer · Double-click to rename");
                        if response.drag_started() {
                            drag_started = Some(Dragging::Group(group.id));
                        }
                        if response.hovered() && self.layer_drag.is_none() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        if response.clicked() {
                            select = Some(i);
                        }
                        let mut start_rename = response.double_clicked();
                        response.context_menu(|ui| {
                            if ui.button("Rename group…").clicked() {
                                start_rename = true;
                                ui.close();
                            }
                        });
                        if start_rename {
                            select = Some(i);
                            self.renaming_group_row = Some((group.id, group.name.clone(), false));
                        }
                    });
                    rows.push((header.response.rect, DropRow::Group { id: group.id, top: i }));
                }
            }
            // Layers of a closed group are hidden in the list.
            if layer.group.and_then(|id| self.document.group(id)).is_some_and(|g| !g.open) {
                continue;
            }
            let dragged = self.layer_drag == Some(Dragging::Layer(i));
            let line = ui.horizontal(|ui| {
                if layer.group.is_some() {
                    ui.add_space(14.0); // indent group members
                }
                if eye_button(ui, layer.visible).on_hover_text("Show/hide").clicked() {
                    toggle_visible = Some(i);
                }
                // Badges: T = tracing, 🔒 = locked, α = lock transparency.
                let mut label = layer.name.clone();
                if layer.tracing {
                    label = format!("T  {label}");
                } else if layer.locked {
                    label = format!("🔒 {label}");
                }
                if layer.lock_transparency() {
                    label.push_str("  α");
                }
                if let Some(m) = &layer.mask {
                    label.push_str(if m.enabled { "  ◐" } else { "  ◌" });
                }
                if layer.blend != oxide_engine::BlendMode::Normal {
                    label.push_str(&format!("  · {}", layer.blend.label()));
                }
                let name = if layer.visible && !dragged { egui::RichText::new(label) } else { egui::RichText::new(label).weak() };
                // Renaming in place: Enter or clicking away keeps it, Esc doesn't.
                if let Some((_, text, focused)) = self.renaming_row.as_mut().filter(|r| r.0 == i) {
                    let response = ui.add(egui::TextEdit::singleline(text).desired_width(ui.available_width()));
                    if !*focused {
                        response.request_focus();
                        *focused = true;
                    } else if response.lost_focus() {
                        let keep = !ui.input(|inp| inp.key_pressed(egui::Key::Escape));
                        rename = Some((i, keep.then(|| text.trim().to_string()).filter(|t| !t.is_empty())));
                    }
                    return;
                }
                let row = egui::Button::new(name).selected(active).min_size(Vec2::new(ui.available_width(), 0.0));
                // Drag a row to move the layer up or down, or into or out of a group.
                let response = ui.add(row).interact(egui::Sense::drag()).on_hover_text("Drag to move · Double-click to rename");
                if response.drag_started() {
                    drag_started = Some(Dragging::Layer(i));
                }
                if response.hovered() && self.layer_drag.is_none() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                }
                if response.clicked() {
                    select = Some(i);
                }
                let mut start_rename = response.double_clicked();
                response.context_menu(|ui| {
                    if ui.button("Rename…").clicked() {
                        start_rename = true;
                        ui.close();
                    }
                });
                if start_rename {
                    select = Some(i);
                    self.renaming_row = Some((i, layer.name.clone(), false));
                }
            });
            rows.push((line.response.rect, DropRow::Layer(i)));
        }

        // The paper is always at the bottom (its settings are in the Paper panel).
        let paper = ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(24.0, 16.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 2.0, to_color32(self.document.paper()));
            ui.weak(format!("Paper: {}", self.document.surface().settings().kind.label()));
        });
        rows.push((paper.response.rect, DropRow::Paper));

        let mut drop = None;
        if let Some(d) = drag_started {
            self.layer_drag = Some(d);
            self.renaming_row = None;
            self.renaming_group_row = None;
        }
        if let Some(dragging) = self.layer_drag {
            let (pointer, released, cancel) =
                ui.input(|inp| (inp.pointer.interact_pos(), !inp.pointer.primary_down(), inp.key_pressed(egui::Key::Escape)));
            // Dropped away from the list (or Esc): nothing moves.
            let (left, right) = (rows[0].0.left() - 40.0, rows[0].0.right() + 40.0);
            let target = pointer
                .filter(|p| (left..=right).contains(&p.x) && !cancel)
                .and_then(|p| match dragging {
                    Dragging::Layer(_) => drop_target(&rows, p.y, self.document.layers()),
                    Dragging::Group(id) => group_drop_target(&rows, p.y, self.document.layers(), id),
                });
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            if let Some(t) = &target {
                // A line where the layer will land (indented when it goes into a group).
                let left = rows[0].0.left() + if t.group.is_some() { 14.0 } else { 0.0 };
                let right = rows[0].0.right();
                let stroke = egui::Stroke::new(2.0, ui.visuals().selection.stroke.color);
                ui.painter().hline(left..=right, t.line_y, stroke);
            }
            if released || cancel {
                self.layer_drag = None;
                if let Some(t) = target {
                    drop = Some((dragging, t));
                }
            } else {
                ui.ctx().request_repaint();
            }
        }

        if let Some(i) = select {
            self.document.set_active(i);
        }
        match drop {
            Some((Dragging::Layer(from), t)) => {
                // `slot` counts positions before the layer is taken out.
                let to = if t.slot > from { t.slot - 1 } else { t.slot };
                self.document.move_layer_to(from, to, t.group);
            }
            Some((Dragging::Group(id), t)) => {
                self.document.move_group_to(id, t.slot);
            }
            None => {}
        }
        if let Some((id, name)) = rename_group {
            self.renaming_group_row = None;
            if let Some(name) = name {
                self.document.rename_group(id, name);
            }
        }
        if let Some((i, name)) = rename {
            self.renaming_row = None;
            if let Some(name) = name.filter(|n| *n != self.document.layers()[i].name) {
                self.document.rename_layer(i, name);
            }
        }
        if let Some(i) = toggle_visible {
            self.document.toggle_visible(i);
        }
        if let Some((id, open)) = toggle_group_open {
            self.document.set_group_open(id, open);
        }
        if let Some((id, visible)) = toggle_group_visible {
            self.document.set_group_visible(id, visible);
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("+").on_hover_text("New layer").clicked() {
                self.run(Command::NewLayer, ui.ctx());
            }
            let can_delete = count > 1;
            if ui.add_enabled(can_delete, egui::Button::new("🗑")).on_hover_text("Delete layer").clicked() {
                self.run(Command::DeleteLayer, ui.ctx());
            }
            if ui.button("⏶").on_hover_text("Move up").clicked() {
                self.run(Command::MoveLayerUp, ui.ctx());
            }
            if ui.button("⏷").on_hover_text("Move down").clicked() {
                self.run(Command::MoveLayerDown, ui.ctx());
            }
        });
        let active = self.document.active_index();
        ui.horizontal(|ui| {
            if ui.button("Duplicate").on_hover_text("Copy this layer (⌘J)").clicked() {
                self.run(Command::DuplicateLayer, ui.ctx());
            }
            if ui.add_enabled(active > 0, egui::Button::new("Merge ⏷")).on_hover_text("Merge into the layer below (⌘E). The merged paint is dried.").clicked()
            {
                self.run(Command::MergeDown, ui.ctx());
            }
            if ui.button("Clear").on_hover_text("Erase everything on this layer (⌘⌫)").clicked() {
                self.run(Command::ClearLayer, ui.ctx());
            }
            let in_group = self.document.layers()[active].group.is_some();
            if ui
                .add_enabled(!in_group, egui::Button::new("Group"))
                .on_hover_text("Put this layer in a new group (⌥⌘G). Drag other layers into it, or move them in with ⏶/⏷.")
                .clicked()
            {
                self.run(Command::GroupLayer, ui.ctx());
            }
        });
        let layer = &self.document.layers()[active];
        let (mut locked, mut alpha, mut tracing) = (layer.locked, layer.lock_transparency(), layer.tracing);
        ui.horizontal(|ui| {
            if ui.checkbox(&mut locked, "Lock").on_hover_text("No painting on this layer (⌘/)").changed() {
                self.document.set_locked(active, locked);
            }
            if ui.checkbox(&mut alpha, "Lock transparency").on_hover_text("Paint only where there's already paint (/)").changed() {
                self.document.set_lock_transparency(active, alpha);
            }
        });
        if ui
            .checkbox(&mut tracing, "Tracing layer")
            .on_hover_text("Use this layer as a reference photo: new strokes on other layers take their color from it where they start (⌥⇧T)")
            .changed()
        {
            self.document.set_tracing(active, tracing);
        }

        // Settings for the active layer.
        let mut opacity = self.document.layers()[active].opacity * 100.0;
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Name");
            // Edit a copy and commit when you press Enter or click away, so
            // a rename is one undo step instead of one per letter.
            let editing = self.renaming.get_or_insert_with(|| self.document.layers()[active].name.clone());
            let response = ui.text_edit_singleline(editing);
            if response.lost_focus() {
                let name = self.renaming.take().unwrap_or_default();
                if !name.trim().is_empty() {
                    self.document.rename_layer(active, name);
                }
            } else if !response.has_focus() {
                // Not editing: keep showing the current name (it may change via undo).
                self.renaming = None;
            }
        });
        if ui.add(egui::Slider::new(&mut opacity, 0.0..=100.0).suffix("%").max_decimals(0).text("Opacity")).changed() {
            self.document.set_opacity(active, opacity / 100.0);
        }
        // Blend mode: how this layer's colors combine with what's below.
        let current = self.document.layers()[active].blend;
        let mut chosen = current;
        ui.horizontal(|ui| {
            ui.label("Blend");
            egui::ComboBox::from_id_salt("layer-blend").selected_text(current.label()).width(140.0).show_ui(ui, |ui| {
                use oxide_engine::BlendMode::*;
                for (i, mode) in oxide_engine::BlendMode::ALL.into_iter().enumerate() {
                    // Separators between the families (darken, lighten, contrast, compare, color).
                    if matches!(mode, Multiply | Screen | Overlay | Difference | Hue) && i > 0 {
                        ui.separator();
                    }
                    ui.selectable_value(&mut chosen, mode, mode.label()).on_hover_text(mode.hint());
                }
            });
        });
        if chosen != current {
            self.document.set_layer_blend(active, chosen);
        }
        // Per-layer impasto depth: a flat glaze over a thick underpainting.
        let own = self.document.layers()[active].impasto;
        ui.horizontal(|ui| {
            let mut has_own = own.is_some();
            if ui
                .checkbox(&mut has_own, "Own impasto depth")
                .on_hover_text(
                    "Give this layer its own impasto depth instead of the painting's (Paper panel). E.g. 0 for a flat glaze or detail layer over thick paint.",
                )
                .changed()
            {
                let depth = has_own.then(|| self.document.layer_impasto(active));
                self.document.set_layer_impasto(active, depth);
                self.document.seal_history();
            }
            if let Some(depth) = own {
                let mut shown = depth * 10.0;
                if ui.add(egui::Slider::new(&mut shown, 0.0..=10.0).max_decimals(1)).changed() {
                    self.document.set_layer_impasto(active, Some(shown / 10.0));
                }
            }
        });
        // The current layer's group: name, opacity, ungroup.
        if let Some(group) = self.document.layers()[active].group.and_then(|id| self.document.group(id)).cloned() {
            ui.add_space(4.0);
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("📁 Group");
                let editing = self.renaming_group.get_or_insert_with(|| group.name.clone());
                let response = ui.text_edit_singleline(editing);
                if response.lost_focus() {
                    let name = self.renaming_group.take().unwrap_or_default();
                    if !name.trim().is_empty() {
                        self.document.rename_group(group.id, name.trim().to_string());
                    }
                } else if !response.has_focus() {
                    self.renaming_group = None;
                }
            });
            let mut opacity = group.opacity * 100.0;
            if ui
                .add(egui::Slider::new(&mut opacity, 0.0..=100.0).suffix("%").max_decimals(0).text("Group opacity"))
                .on_hover_text("Fades the whole group as one picture")
                .changed()
            {
                self.document.set_group_opacity(group.id, opacity / 100.0);
            }
            if ui.button("Ungroup").on_hover_text("Dissolve the group; its layers stay (⇧⌥⌘G)").clicked() {
                self.run(Command::Ungroup, ui.ctx());
            }
        }

        let layer = &self.document.layers()[active];
        let warning = if layer.tracing {
            Some("This is the tracing layer. Paint on another layer.")
        } else if layer.locked {
            Some("This layer is locked.")
        } else if !layer.visible {
            Some("This layer is hidden. Show it to paint.")
        } else {
            None
        };
        if let Some(text) = warning {
            ui.colored_label(ui.visuals().warn_fg_color, text);
        }
    }
}

/// The show/hide button: an eye, or when hidden the same eye dimmed with a
/// slash through it (so the button stays the same size).
fn eye_button(ui: &mut egui::Ui, visible: bool) -> egui::Response {
    let text = if visible { egui::RichText::new("👁") } else { egui::RichText::new("👁").weak() };
    let response = ui.add(egui::Button::new(text).min_size(Vec2::new(24.0, 0.0)));
    if !visible {
        let r = response.rect.shrink2(Vec2::new(6.0, 3.0));
        let color = ui.visuals().widgets.inactive.fg_stroke.color;
        ui.painter().line_segment([r.left_bottom(), r.right_top()], egui::Stroke::new(1.5, color));
    }
    response
}

/// What's being dragged in the Layers panel.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Dragging {
    /// A layer, by index.
    Layer(usize),
    /// A whole group (by its header), by id.
    Group(u32),
}

/// A row in the Layers panel list, for dropping a dragged layer on.
#[derive(Clone, Copy)]
enum DropRow {
    /// A group's header; `top` is its top layer.
    Group { id: u32, top: usize },
    Layer(usize),
    Paper,
}

/// Where a dragged layer lands: `slot` is the index it goes in at, counted
/// before it is taken out of its old place; `group` is the group it ends up
/// in; `line_y` is where to draw the drop line.
struct DropTarget {
    slot: usize,
    group: Option<u32>,
    line_y: f32,
}

/// The drop spot for a pointer at height `y` over the list (top layer first).
/// The top half of a layer's row drops above it, the bottom half below it,
/// both in that layer's group. A group's header: the top half drops above
/// the group, the bottom half into it, at its top. The paper row drops at
/// the bottom, outside any group. So every spot is reachable and groups stay
/// together.
fn drop_target(rows: &[(egui::Rect, DropRow)], y: f32, layers: &[oxide_engine::Layer]) -> Option<DropTarget> {
    let first = rows.first()?.0;
    let last = rows.last()?.0;
    // Above the list counts as the top row; below it as the paper.
    let (rect, row) = if y < first.top() {
        rows[0]
    } else if y > last.bottom() {
        *rows.last()?
    } else {
        // (Rows have a small gap between them: take the nearest.)
        *rows.iter().min_by(|a, b| dist(a.0, y).total_cmp(&dist(b.0, y)))?
    };
    let upper = y < rect.center().y;
    Some(match row {
        DropRow::Layer(j) => {
            let group = layers[j].group;
            if upper {
                DropTarget { slot: j + 1, group, line_y: rect.top() }
            } else {
                DropTarget { slot: j, group, line_y: rect.bottom() }
            }
        }
        DropRow::Group { id, top } => {
            if upper {
                DropTarget { slot: top + 1, group: None, line_y: rect.top() }
            } else {
                DropTarget { slot: top + 1, group: Some(id), line_y: rect.bottom() }
            }
        }
        DropRow::Paper => DropTarget { slot: 0, group: None, line_y: rect.top() },
    })
}

/// The drop spot for a dragged group (`dragged`): like a layer, but never
/// inside another group (one level deep), so over another group (its header
/// and its shown layers), the top half of it drops above that group and the
/// bottom half below it. Over the dragged group itself, nothing moves.
fn group_drop_target(rows: &[(egui::Rect, DropRow)], y: f32, layers: &[oxide_engine::Layer], dragged: u32) -> Option<DropTarget> {
    let first = rows.first()?.0;
    let last = rows.last()?.0;
    let index = if y < first.top() {
        0
    } else if y > last.bottom() {
        rows.len() - 1
    } else {
        (0..rows.len()).min_by(|&a, &b| dist(rows[a].0, y).total_cmp(&dist(rows[b].0, y)))?
    };
    let (rect, row) = rows[index];
    let group_of = |row: DropRow| match row {
        DropRow::Group { id, .. } => Some(id),
        DropRow::Layer(j) => layers[j].group,
        DropRow::Paper => None,
    };
    let Some(g) = group_of(row) else {
        let upper = y < rect.center().y;
        return Some(match row {
            DropRow::Layer(j) if upper => DropTarget { slot: j + 1, group: None, line_y: rect.top() },
            DropRow::Layer(j) => DropTarget { slot: j, group: None, line_y: rect.bottom() },
            _ => DropTarget { slot: 0, group: None, line_y: rect.top() },
        });
    };
    if g == dragged {
        return None;
    }
    // The other group's rows, header to last shown layer.
    let span: Vec<usize> = (0..rows.len()).filter(|&r| group_of(rows[r].1) == Some(g)).collect();
    let (top_row, bottom_row) = (rows[*span.first()?].0, rows[*span.last()?].0);
    let (lo, hi) = (layers.iter().position(|l| l.group == Some(g))?, layers.iter().rposition(|l| l.group == Some(g))?);
    Some(if y < (top_row.top() + bottom_row.bottom()) / 2.0 {
        DropTarget { slot: hi + 1, group: None, line_y: top_row.top() }
    } else {
        DropTarget { slot: lo, group: None, line_y: bottom_row.bottom() }
    })
}

fn dist(rect: egui::Rect, y: f32) -> f32 {
    if y < rect.top() {
        rect.top() - y
    } else if y > rect.bottom() {
        y - rect.bottom()
    } else {
        0.0
    }
}
