//! File → Import Layers from Painting…: pick another painting, tick the
//! layers to bring over, and they're added above the current layer (one
//! undo step). Paint, thickness, masks, blend modes and groups come along.

use std::path::{Path, PathBuf};

use eframe::egui;
use oxide_engine::Document;

use super::OxideApp;
use crate::settings::DialogFolder;

/// The painting being imported from, while its layers are being chosen.
#[derive(Default)]
pub struct ImportLayersDialog {
    source: Option<Source>,
}

struct Source {
    path: PathBuf,
    doc: Document,
    /// One per layer (bottom first): bring it over?
    chosen: Vec<bool>,
}

impl ImportLayersDialog {
    pub fn is_open(&self) -> bool {
        self.source.is_some()
    }
}

impl OxideApp {
    /// Ask for the painting, then show its layers to choose from.
    pub(super) fn import_layers(&mut self) {
        let Some(path) = self.dialog(DialogFolder::Paintings).add_filter("Paintings", &["oxide", "reb"]).pick_file() else {
            return;
        };
        self.remember_folder(DialogFolder::Paintings, &path);
        self.import_layers_from(&path);
    }

    /// Read `path` and show its layers (a one-layer painting is imported at once).
    pub(super) fn import_layers_from(&mut self, path: &Path) {
        let doc = match oxide_commands::import::load_painting(path) {
            Ok(doc) => doc,
            Err(e) => return self.error(e),
        };
        let n = doc.layers().len();
        let source = Source { path: path.to_path_buf(), doc, chosen: vec![true; n] };
        if n == 1 {
            self.finish_import_layers(source);
        } else {
            self.import_layers_dialog.source = Some(source);
        }
    }

    pub(super) fn import_layers_window(&mut self, ctx: &egui::Context) {
        let Some(source) = &mut self.import_layers_dialog.source else { return };
        let (w, h) = (self.document.width(), self.document.height());
        let mut go = false;
        let mut cancel = false;

        let modal = egui::Modal::new(egui::Id::new("import-layers")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading("Import Layers");
            let name = source.path.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            ui.weak(format!("From {name}. They go above the current layer."));
            let (sw, sh) = (source.doc.width(), source.doc.height());
            if (sw, sh) != (w, h) {
                let fit = if sw > w || sh > h { ", cropped where it's larger" } else { "" };
                ui.weak(format!("It's {sw} × {sh} px and this painting is {w} × {h}: the layers are centered{fit}."));
            }
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                if ui.small_button("All").clicked() {
                    source.chosen.fill(true);
                }
                if ui.small_button("None").clicked() {
                    source.chosen.fill(false);
                }
            });
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // Top layer first, as in the Layers panel.
                    for (i, layer) in source.doc.layers().iter().enumerate().rev() {
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut source.chosen[i], &layer.name);
                            let group = layer.group.and_then(|g| source.doc.group(g)).map(|g| g.name.as_str());
                            let mut notes: Vec<&str> = group.into_iter().collect();
                            if !layer.visible {
                                notes.push("hidden");
                            }
                            if layer.tracing {
                                notes.push("tracing");
                            }
                            if !notes.is_empty() {
                                ui.weak(notes.join(" · "));
                            }
                        });
                    }
                });
            });

            ui.add_space(8.0);
            let count = source.chosen.iter().filter(|&&c| c).count();
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = if count == 1 { "  Import 1 Layer  ".to_string() } else { format!("  Import {count} Layers  ") };
                    if ui.add_enabled(count > 0, egui::Button::new(label).fill(ui.visuals().selection.bg_fill)).clicked() {
                        go = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        });

        if go {
            let source = self.import_layers_dialog.source.take().expect("open");
            self.finish_import_layers(source);
        } else if cancel || modal.should_close() {
            self.import_layers_dialog.source = None;
        }
    }

    fn finish_import_layers(&mut self, source: Source) {
        let indices: Vec<usize> = source.chosen.iter().enumerate().filter_map(|(i, &c)| c.then_some(i)).collect();
        match self.document.import_layers(&source.doc, &indices) {
            Ok(n) => {
                let all = indices.len() == source.doc.layers().len();
                self.record(oxide_commands::Command::ImportLayers(oxide_commands::command::ImportLayersArgs {
                    path: source.path.display().to_string(),
                    indices: (!all).then_some(indices),
                    names: None,
                }));
                let name = source.path.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                self.info(format!("Imported {n} layer{} from {name}", if n == 1 { "" } else { "s" }));
            }
            Err(e) => self.error(e),
        }
    }
}
