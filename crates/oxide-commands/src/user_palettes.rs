//! The palettes a person has saved in the app, so AI agents can use them too
//! (`list_palettes`, `load_palette`):
//!
//! - the Mixing Palette Library: whole mixing palettes saved by name, each a
//!   small `.oxide` document in `<data dir>/Oxide/palettes/<name>.oxide`;
//! - color groups: named sets of swatches from the Color panel, kept in the
//!   app's `<data dir>/Oxide/settings.toml`.
//!
//! The app uses the same paths, so both sides always agree on where they live.

use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};

use oxide_engine::{Color, Document};
use serde::Deserialize;

/// The Mixing Palette Library folder (not created here).
pub fn library_dir() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Oxide").join("palettes"))
}

/// The app's settings file (holds the color groups).
pub fn settings_path() -> Option<PathBuf> {
    dirs::data_dir().map(|d| d.join("Oxide").join("settings.toml"))
}

/// A palette in the Mixing Palette Library.
pub struct SavedPalette {
    pub name: String,
    pub path: PathBuf,
}

/// The `.oxide` palettes in `dir`, sorted by name (case ignored).
pub fn saved_palettes_in(dir: &Path) -> Vec<SavedPalette> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut list: Vec<SavedPalette> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|ext| ext == "oxide"))
        .filter_map(|path| Some(SavedPalette { name: path.file_stem()?.to_string_lossy().into_owned(), path }))
        .collect();
    list.sort_by_key(|p| p.name.to_lowercase());
    list
}

/// The palettes in the library.
pub fn saved_palettes() -> Vec<SavedPalette> {
    library_dir().map(|dir| saved_palettes_in(&dir)).unwrap_or_default()
}

/// Read a palette file.
pub fn load_palette_file(path: &Path) -> Result<Document, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    Document::load(BufReader::new(file)).map_err(|e| e.to_string())
}

/// Find a saved palette by name (case ignored) in `list`.
pub fn find<'a>(list: &'a [SavedPalette], name: &str) -> Option<&'a SavedPalette> {
    list.iter().find(|p| p.name.eq_ignore_ascii_case(name.trim()))
}

/// A named group of swatches from the Color panel.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ColorGroup {
    pub name: String,
    /// RGB, 0..=1.
    #[serde(default)]
    pub colors: Vec<[f32; 3]>,
}

impl ColorGroup {
    pub fn colors(&self) -> impl Iterator<Item = Color> + '_ {
        self.colors.iter().map(|&[r, g, b]| Color::rgb(r, g, b))
    }
}

/// Just the color groups out of the app's settings (everything else in the
/// file is ignored). An unreadable file means no groups.
pub fn color_groups_from_toml(text: &str) -> Vec<ColorGroup> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Settings {
        color_groups: Vec<ColorGroup>,
    }
    toml::from_str::<Settings>(text).map(|s| s.color_groups).unwrap_or_default()
}

/// The color groups saved in the app.
pub fn color_groups() -> Vec<ColorGroup> {
    settings_path().and_then(|p| fs::read_to_string(p).ok()).map(|text| color_groups_from_toml(&text)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_groups_come_out_of_the_settings_file() {
        let text = r#"
theme = "Dark"
pressure_curve = 1.0

[[color_groups]]
name = "Skin tones"
colors = [[1.0, 0.8, 0.6], [0.5, 0.3, 0.2]]

[[color_groups]]
name = "Empty"
"#;
        let groups = color_groups_from_toml(text);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].name, "Skin tones");
        assert_eq!(groups[0].colors().count(), 2);
        assert!(groups[1].colors.is_empty());
        assert!(color_groups_from_toml("not = [valid").is_empty());
        assert!(color_groups_from_toml("").is_empty());
    }

    #[test]
    fn library_lists_oxide_files_by_name() {
        let dir = std::env::temp_dir().join(format!("oxide-palettes-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let palette = crate::palette::new_palette();
        for name in ["zebra", "Apple"] {
            palette.save(std::io::BufWriter::new(File::create(dir.join(format!("{name}.oxide"))).unwrap())).unwrap();
        }
        fs::write(dir.join("notes.txt"), "not a palette").unwrap();
        let list = saved_palettes_in(&dir);
        assert_eq!(list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Apple", "zebra"]);
        let found = find(&list, " apple ").unwrap();
        assert_eq!(load_palette_file(&found.path).unwrap().width(), crate::palette::PALETTE_SIZE.0);
        assert!(find(&list, "pear").is_none());
        fs::remove_dir_all(&dir).unwrap();
    }
}
