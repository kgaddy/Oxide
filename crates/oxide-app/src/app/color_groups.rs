//! Color groups: named sets of swatches you make yourself in the Color panel
//! ("Skin tones", "Sky", …). They're saved in the app settings, so they're
//! there in every painting.

use eframe::egui::{self, Vec2};
use oxide_engine::Color;

use super::OxideApp;
use super::panels::swatch;
use crate::settings::ColorGroup;

/// Most swatches in one group.
const MAX_COLORS: usize = 48;

/// The New / Rename color group dialog.
pub(super) struct GroupDialog {
    /// `None` makes a new group; `Some(i)` renames group `i`.
    rename: Option<usize>,
    name: String,
    /// New groups only: put the current color in it.
    with_current: bool,
}

/// What a click in the groups asked for, applied after drawing them.
enum Action {
    Pick(Color),
    Add(usize),
    Remove(usize, usize),
    MoveUp(usize),
    MoveDown(usize),
    Delete(usize),
    Rename(usize),
}

fn to_color([r, g, b]: [f32; 3]) -> Color {
    Color::rgb(r, g, b)
}

impl OxideApp {
    /// Each color group under its name (click a name to fold it away), then
    /// "New color group…".
    pub(super) fn color_groups(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        let count = self.app_settings.color_groups.len();
        for (g, group) in self.app_settings.color_groups.iter().enumerate() {
            let header = egui::CollapsingHeader::new(&group.name).id_salt(("color-group", g)).default_open(true).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(3.0);
                    for (c, &rgb) in group.colors.iter().enumerate() {
                        let color = to_color(rgb);
                        let response = swatch(ui, color).on_hover_text(format!("{}\nRight-click to remove", oxide_commands::palette::to_hex(color)));
                        if response.clicked() {
                            action = Some(Action::Pick(color));
                        }
                        response.context_menu(|ui| {
                            if ui.button("Remove from group").clicked() {
                                action = Some(Action::Remove(g, c));
                            }
                        });
                    }
                    let full = group.colors.len() >= MAX_COLORS;
                    let add = egui::Button::new("+").min_size(Vec2::splat(20.0));
                    if ui.add_enabled(!full, add).on_hover_text("Add the current color to this group").clicked() {
                        action = Some(Action::Add(g));
                    }
                });
            });
            header.header_response.on_hover_text("Click to fold. Right-click to rename, reorder or delete.").context_menu(|ui| {
                if ui.button("Add current color").clicked() {
                    action = Some(Action::Add(g));
                }
                if ui.button("Rename…").clicked() {
                    action = Some(Action::Rename(g));
                }
                if ui.add_enabled(g > 0, egui::Button::new("Move up")).clicked() {
                    action = Some(Action::MoveUp(g));
                }
                if ui.add_enabled(g + 1 < count, egui::Button::new("Move down")).clicked() {
                    action = Some(Action::MoveDown(g));
                }
                ui.separator();
                ui.menu_button("Delete group", |ui| {
                    if ui.button(format!("Delete \"{}\"", group.name)).clicked() {
                        action = Some(Action::Delete(g));
                    }
                });
            });
        }
        if ui.small_button("New color group…").on_hover_text("Make a named group of swatches, saved for every painting").clicked() {
            self.color_group_dialog = Some(GroupDialog { rename: None, name: String::new(), with_current: true });
        }

        let Some(action) = action else { return };
        let groups = &mut self.app_settings.color_groups;
        match action {
            Action::Pick(color) => return self.swatch_clicked(Some(color)),
            Action::Rename(g) => {
                self.color_group_dialog = Some(GroupDialog { rename: Some(g), name: groups[g].name.clone(), with_current: false });
                return;
            }
            Action::Add(g) => {
                let rgb = [self.color.r, self.color.g, self.color.b];
                let colors = &mut groups[g].colors;
                if colors.contains(&rgb) {
                    return; // already there
                }
                colors.push(rgb);
            }
            Action::Remove(g, c) => {
                groups[g].colors.remove(c);
            }
            Action::MoveUp(g) => groups.swap(g, g - 1),
            Action::MoveDown(g) => groups.swap(g, g + 1),
            Action::Delete(g) => {
                groups.remove(g);
            }
        }
        self.save_app_settings();
    }

    /// The New / Rename color group dialog, while it's open.
    pub(super) fn color_group_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.color_group_dialog.take() else { return };
        let taken = |name: &str| self.app_settings.color_groups.iter().enumerate().any(|(i, g)| Some(i) != dialog.rename && g.name.eq_ignore_ascii_case(name));
        let (mut ok, mut cancel) = (false, false);
        let modal = egui::Modal::new(egui::Id::new("color-group-dialog")).show(ctx, |ui| {
            ui.set_width(320.0);
            ui.heading(if dialog.rename.is_some() { "Rename color group" } else { "New color group" });
            ui.label("Name:");
            let edit = ui.add(egui::TextEdit::singleline(&mut dialog.name).hint_text("e.g. Skin tones").desired_width(f32::INFINITY));
            edit.request_focus();
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let name = dialog.name.trim();
            let duplicate = taken(name);
            if duplicate {
                ui.colored_label(ui.visuals().warn_fg_color, "There's already a group with that name.");
            }
            if dialog.rename.is_none() {
                ui.checkbox(&mut dialog.with_current, "Start with the current color");
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let ready = !name.is_empty() && !duplicate;
                let label = if dialog.rename.is_some() { "Rename" } else { "Create" };
                ok = (ui.add_enabled(ready, egui::Button::new(label)).clicked() || enter) && ready;
                cancel = ui.button("Cancel").clicked();
            });
        });
        if ok {
            let name = dialog.name.trim().to_string();
            let groups = &mut self.app_settings.color_groups;
            match dialog.rename {
                Some(g) => {
                    if let Some(group) = groups.get_mut(g) {
                        group.name = name;
                    }
                }
                None => {
                    let colors = if dialog.with_current { vec![[self.color.r, self.color.g, self.color.b]] } else { Vec::new() };
                    groups.push(ColorGroup { name, colors });
                }
            }
            self.save_app_settings();
        } else if !cancel && !modal.should_close() {
            self.color_group_dialog = Some(dialog); // still asking
        }
    }
}
