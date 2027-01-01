//! New / Open / Save / Save As / Save Iteration / Import / Export, plus the
//! "save changes?" prompt and the window title.

use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui;
use oxide_engine::{Color, Document, PaperSettings};

use super::OxideApp;
use super::file_dialogs::{Ask, FileJob};
use super::transform::Placing;
use crate::settings::DialogFolder;

const OXIDE_FILTER: (&str, &[&str]) = ("Oxide painting", &["oxide"]);
/// What File → Open accepts: Oxide paintings and importable .reb paintings.
const OPEN_FILTER: (&str, &[&str]) = ("Paintings", &["oxide", "reb"]);

/// Something the user asked for that has to wait for "save changes?".
#[derive(Clone, PartialEq, Debug)]
pub enum PendingAction {
    /// Start a new painting (from the New Artwork dialog).
    New(NewSpec),
    /// Choose a file to open.
    Open,
    /// Open this file (from the recent list).
    OpenPath(PathBuf),
    Quit,
}

/// Everything needed to start a new painting.
#[derive(Clone, PartialEq, Debug)]
pub struct NewSpec {
    pub width: usize,
    pub height: usize,
    pub dpi: f32,
    pub surface: PaperSettings,
    pub paper: Color,
}

impl NewSpec {
    pub fn create(&self) -> Document {
        let mut document = Document::with_surface(self.width, self.height, self.paper, self.surface);
        document.set_dpi(self.dpi);
        document
    }
}

/// A message shown in the status bar.
pub struct Status {
    pub text: String,
    pub is_error: bool,
}

impl OxideApp {
    pub(super) fn is_modified(&self) -> bool {
        self.document.state_id() != self.saved_state
            || self.palette_state() != self.mixing_palette.saved_state
            || self.palette_notes() != self.mixing_palette.saved_notes
            || self.document.reference.as_ref().map(Arc::as_ptr) != self.saved_reference.as_ref().map(Arc::as_ptr)
    }

    fn palette_notes(&self) -> String {
        self.document.palette.as_ref().map_or_else(String::new, |p| p.notes.clone())
    }

    /// Identifies the mixing palette's contents (0 = no palette).
    fn palette_state(&self) -> u64 {
        self.document.palette.as_ref().map_or(0, |p| p.state_id())
    }

    fn display_name(&self) -> String {
        match &self.file_path {
            Some(path) => path.file_name().map_or("Untitled".into(), |n| n.to_string_lossy().into_owned()),
            None => "Untitled".into(),
        }
    }

    pub(super) fn update_title(&mut self, ctx: &egui::Context) {
        let title = format!("{}{} — Oxide", if self.is_modified() { "● " } else { "" }, self.display_name());
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    pub(super) fn info(&mut self, text: impl Into<String>) {
        self.status = Some(Status { text: text.into(), is_error: false });
    }

    pub(super) fn error(&mut self, text: impl Into<String>) {
        self.status = Some(Status { text: text.into(), is_error: true });
    }

    /// New/Open/Quit go through here so unsaved work is never lost silently.
    pub(super) fn request(&mut self, action: PendingAction, ctx: &egui::Context) {
        if self.is_modified() {
            self.pending = Some(action);
        } else {
            self.perform(action, ctx);
        }
    }

    pub(super) fn perform(&mut self, action: PendingAction, ctx: &egui::Context) {
        match action {
            PendingAction::New(spec) => {
                self.replace_document(spec.create(), None);
                self.info(format!("New painting: {} x {} px at {} DPI", spec.width, spec.height, spec.dpi));
            }
            PendingAction::Open => self.open_dialog(),
            PendingAction::OpenPath(path) => self.open_path(path),
            PendingAction::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn replace_document(&mut self, document: Document, path: Option<PathBuf>) {
        self.document = document;
        if let Some(r) = &mut self.recorder {
            r.document_replaced(&self.document, path.as_deref());
        }
        self.stroke = None;
        self.line_drag = None;
        self.last_stroke_end = None;
        self.stroke_preview = None; // (it belonged to the old document)
        self.water_preview = None;
        self.saved_state = self.document.state_id();
        self.saved_reference = self.document.reference.clone();
        self.mixing_palette.reset_view();
        self.mixing_palette.saved_state = self.palette_state();
        self.mixing_palette.saved_notes = self.palette_notes();
        self.file_path = path;
        self.view.fit = true;
        // Re-upload everything (a different size rebuilds the tile grid).
        self.document.take_dirty();
        let bounds = self.document.bounds();
        self.texture.update(&self.document, bounds);
    }

    fn open_dialog(&mut self) {
        let dialog = self.dialog(DialogFolder::Paintings).add_filter(OPEN_FILTER.0, OPEN_FILTER.1);
        self.ask_file(dialog, Ask::OpenFile, FileJob::OpenPainting);
    }

    pub(super) fn open_path(&mut self, path: PathBuf) {
        if oxide_commands::reb::is_reb(&path) {
            return self.import_reb(&path);
        }
        let result = File::open(&path).map_err(|e| e.to_string()).and_then(|f| Document::load(BufReader::new(f)).map_err(|e| e.to_string()));
        match result {
            Ok(document) => {
                self.replace_document(document, Some(path.clone()));
                self.info(format!("Opened {}", path.display()));
                self.app_settings.add_recent(path);
                self.save_app_settings();
            }
            Err(e) => self.error(format!("Couldn't open {}: {e}", path.display())),
        }
    }

    /// Open a .reb painting as a new, unsaved Oxide painting (Save asks
    /// where to put the .oxide; the original file is never written).
    fn import_reb(&mut self, path: &Path) {
        match oxide_commands::reb::load_reb(path) {
            Ok(document) => {
                self.replace_document(document, None);
                self.info(format!("Imported {}. Wet paint and thickness are approximate. Save to keep it as .oxide.", path.display()));
            }
            Err(e) => self.error(format!("Couldn't import {}: {e}", path.display())),
        }
    }

    /// Save to the current file, or ask where if it's never been saved.
    /// `then` is done once the painting is saved, and only if it was.
    pub(super) fn save(&mut self, then: Option<PendingAction>, ctx: &egui::Context) {
        let Some(path) = self.file_path.clone() else { return self.save_as(then) };
        if self.save_to(&path)
            && let Some(action) = then
        {
            self.perform(action, ctx);
        }
    }

    /// Ask where to save (`then`: see [`OxideApp::save`]).
    pub(super) fn save_as(&mut self, then: Option<PendingAction>) {
        let dialog = self.dialog(DialogFolder::Paintings).add_filter(OXIDE_FILTER.0, OXIDE_FILTER.1).set_file_name(format!("{}.oxide", self.file_stem()));
        self.ask_file(dialog, Ask::SaveFile, FileJob::SavePainting { then });
    }

    /// "Iterative save": painting_001.oxide, painting_002.oxide, ...
    /// keeps every version and switches to the new file.
    pub(super) fn save_iteration(&mut self) {
        let Some(current) = self.file_path.clone() else { return self.save_as(None) };
        self.save_to(&next_iteration_path(&current));
    }

    /// Returns true if the painting was saved.
    pub(super) fn save_to(&mut self, path: &Path) -> bool {
        let result = File::create(path).map_err(|e| e.to_string()).and_then(|f| self.document.save(BufWriter::new(f)).map_err(|e| e.to_string()));
        match result {
            Ok(()) => {
                self.file_path = Some(path.to_path_buf());
                self.saved_state = self.document.state_id();
                self.saved_reference = self.document.reference.clone();
                self.mixing_palette.saved_state = self.palette_state();
                self.mixing_palette.saved_notes = self.palette_notes();
                self.info(format!("Saved {}", path.display()));
                self.app_settings.add_recent(path.to_path_buf());
                self.save_app_settings();
                true
            }
            Err(e) => {
                self.error(format!("Couldn't save {}: {e}", path.display()));
                false
            }
        }
    }

    /// A file dialog that starts in the remembered folder for its kind.
    pub(super) fn dialog(&self, kind: DialogFolder) -> rfd::AsyncFileDialog {
        let dialog = rfd::AsyncFileDialog::new();
        match self.app_settings.folder(kind) {
            Some(dir) => dialog.set_directory(dir),
            None => dialog,
        }
    }

    /// Remember where a dialog of this kind was last used.
    pub(super) fn remember_folder(&mut self, kind: DialogFolder, file: &Path) {
        self.app_settings.remember_folder(kind, file);
        self.save_app_settings();
    }

    pub(super) fn file_stem(&self) -> String {
        self.file_path.as_ref().and_then(|p| p.file_stem()).map_or("Untitled".into(), |s| s.to_string_lossy().into_owned())
    }

    /// Pick an image, put it on a new layer (all of it: shrunk to fit if it's
    /// bigger than the canvas) and go into Transform to size and place it.
    pub(super) fn import_image(&mut self) {
        let dialog = self.dialog(DialogFolder::Images).add_filter("Images", &["png", "jpg", "jpeg", "tif", "tiff", "webp", "bmp"]);
        self.ask_file(dialog, Ask::OpenFile, FileJob::ImportImage);
    }

    /// Put an image file on a new layer and go into Transform.
    pub(super) fn import_image_file(&mut self, path: &std::path::Path) {
        // (Several images dropped at once: the one before stays where it is.)
        self.apply_transform();
        let img = match oxide_commands::import::load_image(path) {
            Ok(img) => img,
            Err(e) => return self.error(e),
        };
        let name = path.file_stem().map_or("Image".into(), |s| s.to_string_lossy().into_owned());
        match self.document.begin_import_image(&name, img.width() as usize, img.height() as usize, &img) {
            Ok(frame) => self.start_placing(frame, Placing::Image { path: path.to_path_buf(), name }),
            Err(e) => self.error(format!("Couldn't import {}: {e}", path.display())),
        }
    }

    /// File → Import Script as Layer: paint an oxide-run script (.jsonl)
    /// off to the side and add what it painted as a new layer.
    pub(super) fn import_script(&mut self) {
        let dialog = self.dialog(DialogFolder::Recordings).add_filter("oxide-run script", &["jsonl"]);
        self.ask_file(dialog, Ask::OpenFile, FileJob::ImportScript);
    }

    /// Paint the script at `path` onto a new layer above the current one.
    pub(super) fn import_script_file(&mut self, path: &Path) {
        let (w, h) = (self.document.width(), self.document.height());
        let painted = match oxide_commands::script_layer::paint_script(path, w, h) {
            Ok(painted) => painted,
            Err(e) => return self.error(e),
        };
        let name = path.file_stem().map_or("Script".into(), |s| s.to_string_lossy().into_owned());
        let mut layer = self.document.new_layer(&name);
        layer.canvas.replace_paint(oxide_engine::LayerPaint::from_buffers(w, h, &painted.buffers));
        self.document.insert_layer(layer);
        self.document.seal_history();
        self.with_recorder(|r, _, doc| {
            r.comment(&format!("(the script {} was painted onto a new layer here; not recorded)", path.display()));
            r.snapshot(doc);
        });
        let mut notes = Vec::new();
        if let Some((sw, sh)) = painted.other_size {
            notes.push(format!("it paints a {sw} × {sh} canvas, so it's centered"));
        }
        if painted.skipped > 0 {
            notes.push(format!("skipped {} export/save line(s)", painted.skipped));
        }
        let notes = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join("; ")) };
        match painted.errors.first() {
            Some(first) => self.error(format!("Imported {name}{notes}, but {} line(s) failed. First: {first}", painted.errors.len())),
            None => self.info(format!("Imported {name} as a new layer{notes}")),
        }
    }

    /// Files dropped on the window, or sent by Finder (double-clicking a
    /// .oxide, "Open With", dragging onto the Dock icon): paintings open,
    /// images and oxide-run scripts (.jsonl) become layers, brush files add
    /// tips.
    pub(super) fn open_files(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        // Like menu commands: finish what's being placed first.
        self.apply_transform();
        let ext = |p: &PathBuf| p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mut tips = Vec::new();
        let mut painting = None;
        for path in paths {
            match ext(&path).as_str() {
                "oxide" | "reb" => painting = painting.or(Some(path)),
                "abr" | "brush" | "brushset" | "gbr" | "gih" => tips.push(path),
                "png" | "jpg" | "jpeg" | "tif" | "tiff" | "webp" | "bmp" => self.import_image_file(&path),
                "jsonl" => self.import_script_file(&path),
                _ => self.error(format!(
                    "Oxide can't open {} (paintings: .oxide, .reb; images; scripts: .jsonl; brushes: .abr, .brush, .brushset, .gbr, .gih)",
                    path.display()
                )),
            }
        }
        if !tips.is_empty() {
            self.import_tip_files(&tips, ctx);
        }
        // Opening a painting may ask "save changes?" first.
        if let Some(path) = painting {
            self.request(PendingAction::OpenPath(path), ctx);
        }
    }

    /// The "Save changes?" dialog, shown while an action is pending.
    pub(super) fn pending_dialog(&mut self, ctx: &egui::Context) {
        let Some(action) = self.pending.clone() else { return };
        let verb = match action {
            PendingAction::New(_) => "starting a new painting",
            PendingAction::Open | PendingAction::OpenPath(_) => "opening another painting",
            PendingAction::Quit => "quitting",
        };
        let mut choice = None;
        let modal = egui::Modal::new(egui::Id::new("save-changes")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading("Save changes?");
            ui.label(format!("\"{}\" has unsaved changes. Save them before {verb}?", self.display_name()));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    choice = Some(true);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(false);
                }
                if ui.button("Cancel").clicked() {
                    self.pending = None;
                }
            });
        });
        if modal.should_close() {
            self.pending = None;
        }
        match choice {
            Some(true) => {
                self.pending = None;
                self.save(Some(action), ctx);
            }
            Some(false) => {
                self.pending = None;
                self.perform(action, ctx);
            }
            None => {}
        }
    }

    /// Intercept the window's close button so unsaved work isn't lost.
    pub(super) fn handle_close_request(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.file_dialog.is_some() {
                // Answer the open dialog first.
                return ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            // Paint still being placed counts as a change, like with ⌘Q.
            self.apply_transform();
            if self.is_modified() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending = Some(PendingAction::Quit);
            }
        }
    }
}

/// "sky.oxide" -> "sky_001.oxide"; "sky_001.oxide" -> "sky_002.oxide";
/// skips numbers whose files already exist.
fn next_iteration_path(current: &Path) -> PathBuf {
    let stem = current.file_stem().map_or("Untitled".into(), |s| s.to_string_lossy().into_owned());
    // Strip an existing _NNN suffix so we count up instead of adding another.
    let (base, mut n) = match stem.rsplit_once('_') {
        Some((base, num)) if num.len() == 3 && num.chars().all(|c| c.is_ascii_digit()) => (base.to_string(), num.parse::<u32>().unwrap_or(0)),
        _ => (stem.clone(), 0),
    };
    loop {
        n += 1;
        let candidate = current.with_file_name(format!("{base}_{n:03}.oxide"));
        if !candidate.exists() {
            return candidate;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iteration_names_count_up() {
        let dir = std::env::temp_dir().join("oxide-iteration-test-does-not-exist");
        assert_eq!(next_iteration_path(&dir.join("sky.oxide")), dir.join("sky_001.oxide"));
        assert_eq!(next_iteration_path(&dir.join("sky_001.oxide")), dir.join("sky_002.oxide"));
        assert_eq!(next_iteration_path(&dir.join("sky_v2.oxide")), dir.join("sky_v2_001.oxide"));
    }
}
