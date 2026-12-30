//! Loading a photo onto a layer (Import Image as Layer / Import Reference
//! Photo), and reading another painting to take layers from (Import Layers).

use std::path::Path;

/// Read a PNG/JPEG/… at its own size.
pub fn load_image(path: &Path) -> Result<image::RgbaImage, String> {
    Ok(open_image(path)?.to_rgba8())
}

/// Read a PNG/JPEG/… scaled to fit a `width`×`height` canvas (reference photos).
pub fn load_image_fitted(path: &Path, width: usize, height: usize) -> Result<image::RgbaImage, String> {
    Ok(open_image(path)?.resize(width as u32, height as u32, image::imageops::FilterType::Lanczos3).to_rgba8())
}

fn open_image(path: &Path) -> Result<image::DynamicImage, String> {
    image::open(path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))
}

/// Read another painting (.oxide, or an importable .reb) to take layers from.
pub fn load_painting(path: &Path) -> Result<oxide_engine::Document, String> {
    if crate::reb::is_reb(path) {
        return crate::reb::load_reb(path).map_err(|e| format!("Couldn't read {}: {e}", path.display()));
    }
    let file = std::fs::File::open(path).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
    oxide_engine::Document::load(std::io::BufReader::new(file)).map_err(|e| format!("Couldn't open {}: {e}", path.display()))
}

/// Which of `source`'s layers to import: by index (0 = bottom) and/or by
/// name (case ignored). Neither = all of them.
pub fn pick_layers(source: &oxide_engine::Document, indices: &[usize], names: &[String]) -> Result<Vec<usize>, String> {
    let layers = source.layers();
    if indices.is_empty() && names.is_empty() {
        return Ok((0..layers.len()).collect());
    }
    let mut picked = Vec::new();
    for &i in indices {
        if i >= layers.len() {
            return Err(format!("No layer {i} in that painting (it has {}).", layers.len()));
        }
        picked.push(i);
    }
    for name in names {
        let i = layers.iter().position(|l| l.name.eq_ignore_ascii_case(name)).ok_or_else(|| {
            let all: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
            format!("No layer named \"{name}\" in that painting ({}).", all.join(", "))
        })?;
        picked.push(i);
    }
    Ok(picked)
}
