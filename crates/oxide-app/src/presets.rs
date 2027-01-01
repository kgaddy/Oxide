//! The Brushes panel's side of brush presets: thumbnails and the list the UI
//! shows. The presets themselves (built-in set, your saved TOML files) live
//! in `oxide_commands::presets`, shared with the command layer.

use std::fs;
use std::path::PathBuf;

use eframe::egui;
pub use oxide_commands::presets::MY_BRUSHES;
use oxide_commands::presets::{BrushPreset, brushes_dir, builtin_presets, file_stem, load_saved, preview_rgba};
use oxide_engine::{Brush, Color};

use crate::app::PAPER;
use crate::tools::{BrushShape, Tool, ToolState};

pub const THUMB_W: usize = 96;
pub const THUMB_H: usize = 40;

pub struct PresetEntry {
    pub preset: BrushPreset,
    pub thumbnail: egui::TextureHandle,
    /// Where it's saved, for presets you made (built-ins have none).
    pub file: Option<PathBuf>,
}

impl PresetEntry {
    /// The group it's listed under (your older presets: "My Brushes").
    pub fn group(&self) -> &str {
        if self.preset.group.is_empty() { MY_BRUSHES } else { &self.preset.group }
    }
}

pub struct PresetLibrary {
    pub entries: Vec<PresetEntry>,
    /// The last error from loading/saving, shown in the UI.
    pub error: Option<String>,
}

impl PresetLibrary {
    pub fn load(ctx: &egui::Context) -> Self {
        let mut library = PresetLibrary { entries: Vec::new(), error: None };
        for preset in builtin_presets() {
            library.push(ctx, preset, None);
        }
        if let Err(e) = library.load_user_presets(ctx) {
            library.error = Some(format!("Couldn't load your brushes: {e}"));
        }
        library
    }

    fn push(&mut self, ctx: &egui::Context, preset: BrushPreset, file: Option<PathBuf>) {
        let thumbnail = ctx.load_texture(format!("preset-{}", preset.name), thumbnail(&preset), egui::TextureOptions::LINEAR);
        self.entries.push(PresetEntry { preset, thumbnail, file });
    }

    fn load_user_presets(&mut self, ctx: &egui::Context) -> std::io::Result<()> {
        let (presets, errors) = load_saved();
        for (preset, path) in presets {
            self.push(ctx, preset, Some(path));
        }
        // Show the last unreadable file, as before.
        if let Some(e) = errors.into_iter().last() {
            self.error = Some(e);
        }
        Ok(())
    }

    /// The groups, in the order they first appear (built-ins first).
    pub fn groups(&self) -> Vec<String> {
        let mut groups: Vec<String> = Vec::new();
        for entry in &self.entries {
            let group = entry.group();
            if !groups.iter().any(|g| g == group) {
                groups.push(group.to_string());
            }
        }
        groups
    }

    /// Move one of your presets to another group (rewrites its file).
    pub fn set_group(&mut self, index: usize, group: &str) {
        let entry = &mut self.entries[index];
        let Some(path) = entry.file.clone() else { return };
        entry.preset.group = group.trim().to_string();
        match toml::to_string_pretty(&entry.preset).map_err(|e| e.to_string()).and_then(|t| fs::write(&path, t).map_err(|e| e.to_string())) {
            Ok(()) => self.error = None,
            Err(e) => self.error = Some(format!("Couldn't move {}: {e}", entry.preset.name)),
        }
    }

    /// Save `shape` as a preset file in `group` (empty = My Brushes),
    /// overwriting one with the same name.
    pub fn save_in(&mut self, ctx: &egui::Context, name: &str, group: &str, shape: &BrushShape) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the brush a name first.".into());
        }
        let dir = brushes_dir().ok_or("Couldn't find the Application Support folder.")?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{}.toml", file_stem(name)));
        let group = if group.trim().is_empty() { MY_BRUSHES } else { group.trim() };
        let preset = BrushPreset::from_shape(name, group, shape);
        let text = toml::to_string_pretty(&preset).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| e.to_string())?;

        self.entries.retain(|e| e.file.as_ref() != Some(&path));
        self.push(ctx, preset, Some(path));
        Ok(())
    }

    /// One of your saved presets (not a built-in) by name.
    pub fn user_index(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.file.is_some() && e.preset.name == name)
    }

    /// Overwrite one of your presets with `shape`, keeping its name, group
    /// and file (built-ins can't be changed).
    pub fn update(&mut self, ctx: &egui::Context, index: usize, shape: &BrushShape) -> Result<(), String> {
        let entry = &self.entries[index];
        let path = entry.file.clone().ok_or("Built-in brushes can't be changed: save it under a new name instead.")?;
        let preset = BrushPreset::from_shape(&entry.preset.name, &entry.preset.group, shape);
        let text = toml::to_string_pretty(&preset).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| e.to_string())?;
        let thumbnail = ctx.load_texture(format!("preset-{}", preset.name), thumbnail(&preset), egui::TextureOptions::LINEAR);
        self.entries[index] = PresetEntry { preset, thumbnail, file: Some(path) };
        Ok(())
    }

    /// Delete one of your presets (built-ins can't be deleted).
    pub fn delete(&mut self, index: usize) {
        if let Some(path) = &self.entries[index].file {
            if let Err(e) = fs::remove_file(path) {
                self.error = Some(format!("Couldn't delete {}: {e}", path.display()));
                return;
            }
            self.entries.remove(index);
        }
    }
}

/// [`preview_rgba`] as an egui image.
pub fn render_preview(brush: &Brush, width: usize, height: usize) -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([width, height], &preview_rgba(brush, PAPER, width, height))
}

/// A preset thumbnail: the shape with plain dark ink, independent of medium.
fn thumbnail(preset: &BrushPreset) -> egui::ColorImage {
    let ink = ToolState { shape: preset.shape(), ..Tool::Ink.default_state() };
    // (Ink is a dry medium, so the thumbnail shows only the shape and texture.)
    render_preview(&ink.brush(Tool::Ink, Color::rgb(0.15, 0.15, 0.18)), THUMB_W, THUMB_H)
}
