use std::sync::Arc;

use crate::paper::{Paper, surface_acceptance};
use crate::spectral::{Pigment, mix_pigments};
use crate::tip::DabTexture;
use crate::{Brush, Region};

mod layer_paint;
mod plane;
pub use layer_paint::LayerPaint;
pub(crate) use layer_paint::PaintChange;
pub(crate) use plane::TILE;
pub use plane::{Plane, Sample};

/// An RGBA color with each channel in 0.0..=1.0 (not premultiplied).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Color = Color::rgb(1.0, 1.0, 1.0);
    pub const BLACK: Color = Color::rgb(0.0, 0.0, 0.0);
    pub const TRANSPARENT: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Color { r, g, b, a: 1.0 }
    }
}

/// What a dab does to the pixels underneath.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DabMode {
    /// Lay the brush color on top.
    Paint,
    /// Remove paint (make pixels more transparent).
    Erase,
}

/// What a dab does to the *wetness* of the paint it lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wetness {
    /// Wet media (oils & acrylics): the paint it leaves is wet.
    Wet,
    /// Dry media (ink, pencil, ...): covers wet paint with dry paint.
    Dry,
    /// Leave wetness alone (smudging just moves paint around).
    Keep,
}

/// How a single dab is applied (beyond the brush's shape).
#[derive(Clone, Copy, Debug)]
pub struct DabStyle<'a> {
    pub color: Color,
    pub opacity: f32,
    pub mode: DabMode,
    pub wetness: Wetness,
    /// A natural, imperfect tip (ragged edges, streaks). `None` = perfect tip.
    pub texture: Option<&'a DabTexture>,
    /// How deep into the paper's valleys the paint reaches (0..=1).
    /// 1 = everywhere (loaded brush); low = only the peaks (dry, light touch).
    pub reach: f32,
    /// The paint color prepared for pigment mixing. When set, wet paint landing
    /// on *different* wet paint mixes like real pigment instead of blending
    /// like light (ultramarine + burnt umber → near-black, not purple).
    pub pigment: Option<&'a Pigment>,
    /// Paint thickness change (impasto), for wet media. None = flat media.
    pub relief: Option<ReliefDab>,
    /// MultiColored brush: colors in bands across the tip (and, for pigment
    /// mixing, each band's pigment). None = one color (`color`).
    pub bands: Option<Bands<'a>>,
    /// Build up instead of stacking (wet paint): `opacity` is how solid the
    /// finished stroke is, and each dab lays down this share of it (about
    /// 1 / how many dabs overlap a pixel). Anywhere the brush covers fairly
    /// well builds up to the full opacity; only the soft rim stays lighter.
    /// None = each dab paints `coverage × opacity`.
    pub flow: Option<Flow>,
}

/// How a wet brush builds up its stroke (see [`DabStyle::flow`]).
#[derive(Clone, Copy, Debug)]
pub struct Flow {
    /// The share of the stroke's opacity each dab lays down.
    pub share: f32,
    /// How solid the brush is by its settings (loading × opacity, before pen
    /// pressure), 0..=1. A firm brush covers dab by dab instead of building
    /// up in thin layers, which wet paint underneath would mix into.
    pub firm: f32,
}

/// A grid of pixels we paint into: one layer of a painting.
///
/// Pixels are stored as 32-bit floats, **premultiplied** by alpha
/// (a half-transparent red is stored as [0.5, 0, 0, 0.5]). Floats mean very
/// light strokes (airbrush at 5%) build up smoothly instead of getting
/// stuck on 8-bit rounding, and premultiplied alpha makes blending a simple
/// `src + dst * (1 - src_alpha)`.
///
/// Each layer has **two buffers**, a wet layer over a dry one:
/// - **dry** paint underneath: locked in, wet brushes glide over it
/// - **wet** paint on top: wet brushes pick it up, blend and smear it
///
/// The tallest paint can pile up on one layer (relief units: 1 = a thick,
/// loaded stroke).
pub const MAX_RELIEF: f32 = 2.0;

/// How many times its own thickness (`ReliefDab::build`) a plowing brush can
/// pile wet paint up to, stroke after stroke. The push adds more than the
/// plow scrapes, so without a limit any thickness at all, however small,
/// grew to the ceiling. At 15 the thickest oil paint (`OIL_THICKNESS_MAX`
/// 0.13) can still pile up to about the ceiling.
pub const PILE_UP: f32 = 15.0;

/// A layer's full contents: dry paint, wet paint (premultiplied RGBA) and
/// relief (paint thickness), whole-canvas or for one region.
#[derive(Clone, Debug, Default)]
pub struct Buffers {
    pub dry: Vec<[f32; 4]>,
    pub wet: Vec<[f32; 4]>,
    pub relief: Vec<f32>,
    /// How much of `relief` is still wet (movable) paint.
    pub wet_relief: Vec<f32>,
    /// Watercolor: how wet the paper is, 0 (dry) ..= 1 (soaked).
    pub water: Vec<f32>,
}

impl Buffers {
    /// Memory each pixel of a layer takes: dry and wet paint (4 floats each),
    /// relief, wet relief and water (1 float each).
    pub const BYTES_PER_PIXEL: usize = 2 * 16 + 3 * 4;

    /// Nothing painted, `n` pixels.
    pub fn empty(n: usize) -> Self {
        Buffers { dry: vec![[0.0; 4]; n], wet: vec![[0.0; 4]; n], relief: vec![0.0; n], wet_relief: vec![0.0; n], water: vec![0.0; n] }
    }

    pub fn bytes(&self) -> usize {
        (self.dry.len() + self.wet.len()) * 16 + (self.relief.len() + self.wet_relief.len() + self.water.len()) * 4
    }
}

/// How a dab changes the paint's thickness (impasto). Only wet media have one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReliefDab {
    /// Fresh paint piles up to this thickness (times the tip's coverage, so
    /// bristle streaks leave ridges).
    pub build: f32,
    /// Paint dragged by the brush levels the surface toward this thickness...
    pub smear_to: f32,
    /// ...this strongly (0 = not at all).
    pub smear: f32,
    /// How hard the brush plows through *wet* thick paint: it scrapes paint
    /// from under its middle (0 = glides over it)...
    pub plow: f32,
    /// ...and shoves this much up into ridges along its sides (no higher
    /// than `PILE_UP` × `build`, see there).
    pub push: f32,
    /// A knife: fresh paint is flat-topped (no grooves) with a crisp edge.
    pub flat: bool,
    /// A knife scraping: how much of the *wet* paint under it comes off (0..=1).
    pub scrape: f32,
    /// Flat paint: level the surface under the brush, wet and dried paint
    /// alike, instead of building on it.
    pub level: bool,
}

/// MultiColored brush: the colors loaded across the tip for one dab.
#[derive(Clone, Copy, Debug)]
pub struct Bands<'a> {
    pub colors: &'a [Color],
    pub pigments: Option<&'a [Pigment]>,
}

/// What you see is wet over dry. "Dry layer" merges wet into dry.
#[derive(Clone)]
pub struct Canvas {
    width: usize,
    height: usize,
    /// The paint itself, wet and dry:
    /// - `relief` is its thickness (impasto), 0 = flat. Lit when the painting is shown.
    /// - `wet_relief` is the part of that which is still wet: the next stroke
    ///   can move it. Dried thickness stays put, and new paint piles on top of it.
    /// - `water` is for watercolor: how wet the paper is (0 dry ..= 1 soaked).
    ///   It dries over time ([`Canvas::evaporate`]); where it's gone, wet
    ///   paint dries.
    paint: LayerPaint,
    /// Might any pixel hold water? (Exact after whole-layer changes.)
    has_water: bool,
    /// Might any pixel have relief? (Exact after whole-layer changes; set as
    /// soon as paint builds up. Lets flat paintings skip impasto lighting.)
    has_relief: bool,
    /// How many pixels have any wet paint. Kept up to date as we paint, so
    /// asking "is anything wet?" is instant instead of scanning millions of
    /// pixels (the UI asks every frame).
    wet_count: usize,
    /// The area changed since the last [`Canvas::take_dirty`] (for the screen).
    dirty: Option<Region>,
    /// The area changed since the last [`Canvas::take_changed`] (for undo).
    changed: Option<Region>,
    /// The paper this layer is painted on (shared by all layers of a document).
    surface: Option<Arc<Paper>>,
    /// Lock transparency: paint only where there's already paint (recolor
    /// existing strokes); transparent areas stay transparent.
    preserve_alpha: bool,
    /// The selection while a stroke is painted (0..=1 per pixel): dabs only
    /// work inside it. None = no selection.
    clip: Option<Arc<Vec<f32>>>,
    /// The paint as it was before the stroke being painted (for undo).
    before: Option<LayerPaint>,
}

impl Canvas {
    pub fn new(width: usize, height: usize, background: Color) -> Self {
        let mut canvas = Self::holding(width, height, LayerPaint::blank(width, height));
        canvas.clear(background);
        canvas
    }

    /// A layer with this paint on it, to be counted (`paint_replaced`).
    fn holding(width: usize, height: usize, paint: LayerPaint) -> Self {
        Canvas {
            width,
            height,
            paint,
            has_water: false,
            has_relief: false,
            wet_count: 0,
            dirty: None,
            changed: None,
            surface: None,
            preserve_alpha: false,
            clip: None,
            before: None,
        }
    }

    /// Everything painted on this layer. Copying it is cheap (see [`LayerPaint`]).
    pub fn paint(&self) -> &LayerPaint {
        &self.paint
    }

    /// Replace everything on the layer, and get what was there (drying,
    /// rewetting, clearing, merging, transforming).
    pub fn replace_paint(&mut self, paint: LayerPaint) -> LayerPaint {
        assert_eq!(paint.dry.len(), self.width * self.height, "paint must match the canvas size");
        let old = std::mem::replace(&mut self.paint, paint);
        self.paint_replaced();
        old
    }

    /// The paint was replaced as a whole: work out what's on it again.
    fn paint_replaced(&mut self) {
        self.has_water = self.paint.water.any(|&w| w > 0.0);
        self.has_relief = self.paint.relief.any(|&h| h > 0.0);
        self.recount_wet();
        self.mark_dirty(self.bounds());
    }

    /// The memory this layer's paint takes. Empty areas take none.
    pub fn bytes(&self) -> usize {
        self.paint.bytes()
    }

    // ----- Undo -----

    /// From now on, remember what's painted over (forgetting anything earlier).
    pub(crate) fn start_backup(&mut self) {
        self.before = Some(self.paint.clone());
    }

    /// Stop remembering, and get what has changed inside `region`. Nothing if
    /// it wasn't remembering.
    pub(crate) fn take_backup(&mut self, region: Option<Region>) -> Option<PaintChange> {
        let (before, region) = (self.before.take()?, region?);
        self.paint.drop_blank_tiles(region);
        Some(self.paint.change_since(&before, region))
    }

    /// A copy for [`crate::Document::snapshot`]: the same paint, not being painted on.
    pub(crate) fn snapshot(&self) -> Canvas {
        Canvas { before: None, clip: None, ..self.clone() }
    }

    /// Put everything back as it was when the backup started, and stop remembering.
    pub(crate) fn restore_backup(&mut self) {
        let changed = self.take_changed();
        if let Some(before) = self.before.take() {
            self.paint = before;
            self.has_water = self.paint.water.any(|&w| w > 0.0);
            self.has_relief = self.paint.relief.any(|&h| h > 0.0);
            self.recount_wet();
            if let Some(region) = changed {
                self.mark_dirty(region);
            }
        }
    }

    /// Like [`Canvas::read_region`], but as it was when the backup started.
    pub(crate) fn read_region_before(&self, region: Region) -> Buffers {
        self.before.as_ref().unwrap_or(&self.paint).read_region(region)
    }

    /// What has changed since the layer looked like `before`.
    pub(crate) fn change_since(&self, before: &LayerPaint) -> PaintChange {
        self.paint.change_since(before, self.bounds())
    }

    /// Undo `change` (or redo it, if it was undone).
    pub(crate) fn swap_change(&mut self, change: &mut PaintChange) {
        self.paint.swap(change);
        self.paint_replaced();
    }

    pub fn width(&self) -> usize {
        self.width
    }

    /// Limit painting to a selection (None = everywhere).
    pub fn set_clip(&mut self, clip: Option<Arc<Vec<f32>>>) {
        self.clip = clip;
    }

    /// Erase (`color` None) or fill with `color` (dry paint), by `amount`
    /// 0..=1 per pixel (a selection), within `region`. With lock
    /// transparency, erasing does nothing and filling only recolors paint
    /// that's already there (its coverage stays the same).
    pub fn apply_amount(&mut self, amount: &[f32], region: Region, color: Option<Color>) {
        let preserve_alpha = self.preserve_alpha;
        if preserve_alpha && color.is_none() {
            return;
        }
        let paint = color.map(premultiply);
        self.edit_strips(region, |i, b, n| {
            let k = amount[i];
            if k <= 0.0 {
                return;
            }
            match paint {
                None => {
                    b.dry[n] = scale(b.dry[n], 1.0 - k);
                    b.wet[n] = scale(b.wet[n], 1.0 - k);
                    b.relief[n] *= 1.0 - k;
                    b.wet_relief[n] *= 1.0 - k;
                }
                Some(p) => {
                    // Fill: wet paint here dries under the new paint (like dry media).
                    if b.wet[n][3] > 0.0 {
                        b.dry[n] = over(b.wet[n], b.dry[n]);
                        b.wet[n] = [0.0; 4];
                        b.wet_relief[n] = 0.0;
                    }
                    b.dry[n] = if preserve_alpha {
                        // Recolor toward the fill, keeping how much paint is here.
                        let d = b.dry[n];
                        std::array::from_fn(|c| if c == 3 { d[3] } else { d[c] + (p[c] * d[3] - d[c]) * k })
                    } else {
                        over(scale(p, k), b.dry[n])
                    };
                }
            }
        });
    }

    /// Change every pixel in `region` with `f(pixel, buffers, its place in
    /// the buffers)`, a strip at a time so it never needs a copy of it all.
    fn edit_strips(&mut self, region: Region, f: impl Fn(usize, &mut Buffers, usize)) {
        if region.is_empty() {
            return;
        }
        for row in region.y0 / TILE..region.y1.div_ceil(TILE) {
            let strip = Region::new(region.x0, region.y0.max(row * TILE), region.x1, region.y1.min((row + 1) * TILE));
            let mut b = self.read_region(strip);
            for y in 0..strip.height() {
                for x in 0..strip.width() {
                    f((strip.y0 + y) * self.width + strip.x0 + x, &mut b, y * strip.width() + x);
                }
            }
            self.write_region(strip, &b);
        }
    }

    /// Like [`Canvas::apply_amount`] with a color, but the paint goes on
    /// **wet**, over the wet paint already there, so it can be blended
    /// afterwards. Dried paint underneath stays as it is. Flat (no thickness).
    pub fn apply_amount_wet(&mut self, amount: &[f32], region: Region, color: Color) {
        let (paint, preserve_alpha) = (premultiply(color), self.preserve_alpha);
        self.edit_strips(region, |i, b, n| {
            let mut k = amount[i];
            if preserve_alpha {
                // Lock transparency: only as much as there's already paint here.
                k *= over(b.wet[n], b.dry[n])[3];
            }
            if k > 0.0 {
                b.wet[n] = over(scale(paint, k), b.wet[n]);
            }
        });
    }

    /// The area changed since the last [`Canvas::take_changed`], without resetting it.
    pub fn changed_region(&self) -> Option<Region> {
        self.changed
    }

    /// Replace the wet paint in `region` (row by row, region-sized), e.g.
    /// after watercolor has settled.
    pub fn write_wet_region(&mut self, region: Region, wet: &[[f32; 4]]) {
        self.put_wet_region(region, wet);
        self.mark_changed(region);
    }

    /// Like [`Canvas::write_wet_region`], for a temporary preview that will be
    /// put back exactly: only redrawn on screen, not counted as a change.
    pub fn write_wet_region_preview(&mut self, region: Region, wet: &[[f32; 4]]) {
        self.put_wet_region(region, wet);
        self.mark_dirty(region);
    }

    fn put_wet_region(&mut self, region: Region, wet: &[[f32; 4]]) {
        let before = self.wet_pixels_in(region);
        self.paint.wet.write_region(region, wet);
        self.wet_count = self.wet_count - before + wet.iter().filter(|p| p[3] > 0.0).count();
    }

    fn wet_pixels_in(&self, region: Region) -> usize {
        (region.y0..region.y1).flat_map(|y| self.paint.wet.row(y, region.x0, region.x1)).flatten().filter(|p| p[3] > 0.0).count()
    }

    pub fn preserve_alpha(&self) -> bool {
        self.preserve_alpha
    }

    pub fn set_preserve_alpha(&mut self, on: bool) {
        self.preserve_alpha = on;
    }

    /// Paint on this paper from now on (its texture shapes where paint lands).
    pub fn set_surface(&mut self, surface: Arc<Paper>) {
        self.surface = Some(surface);
    }

    pub fn height(&self) -> usize {
        self.height
    }

    /// The dry paint (premultiplied RGBA), row by row.
    pub fn dry_pixels(&self) -> &Plane<[f32; 4]> {
        &self.paint.dry
    }

    /// The wet paint on top (premultiplied RGBA), row by row.
    pub fn wet_pixels(&self) -> &Plane<[f32; 4]> {
        &self.paint.wet
    }

    /// Paint thickness (impasto), row by row.
    pub fn relief(&self) -> &Plane<f32> {
        &self.paint.relief
    }

    /// How much of the thickness is still wet, row by row.
    pub fn wet_relief(&self) -> &Plane<f32> {
        &self.paint.wet_relief
    }

    /// Watercolor: how wet the paper is, row by row (0 dry ..= 1 soaked).
    pub fn water(&self) -> &Plane<f32> {
        &self.paint.water
    }

    /// Might any pixel hold water?
    pub fn has_water(&self) -> bool {
        self.has_water
    }

    /// Replace the water map (loading a file). None = dry paper.
    pub fn set_water(&mut self, water: Option<Vec<f32>>) {
        self.paint.water = match water {
            Some(water) => Plane::from_slice(self.width, self.height, &water),
            None => Plane::blank(self.width, self.height),
        };
        self.has_water = self.paint.water.any(|&w| w > 0.0);
    }

    /// Let the paper dry by `amount` (water 1 = soaked dries in `amount` 1).
    /// Where the water is gone, the wet paint on it dries too. Only redrawn,
    /// not counted as a change: drying over time isn't an undo step.
    /// Returns whether anything changed.
    pub fn evaporate(&mut self, amount: f32) -> bool {
        use rayon::prelude::*;
        if !self.has_water || amount <= 0.0 {
            return false;
        }
        /// What happened in one tile with water.
        struct Dried {
            tile: usize,
            pixels: usize,
            /// The first and last row (in the tile) where paint dried.
            rows: Option<(usize, usize)>,
            water_left: bool,
        }
        let LayerPaint { dry, wet, wet_relief, water, .. } = &mut self.paint;
        let tiles: Vec<Dried> = water
            .tiles
            .par_iter_mut()
            .zip(&mut wet.tiles)
            .zip(&mut dry.tiles)
            .zip(&mut wet_relief.tiles)
            .enumerate()
            .filter(|(_, (((water, _), _), _))| water.is_some())
            .map(|(n, (((water_slot, wet), dry), wet_relief))| {
                let water = plane::writable(water_slot);
                let (mut dried, mut rows, mut left) = (0, None, false);
                for i in 0..water.len() {
                    if water[i] <= 0.0 {
                        continue;
                    }
                    water[i] -= amount;
                    if water[i] > 0.0 {
                        left = true;
                        continue;
                    }
                    water[i] = 0.0;
                    if wet.as_ref().is_some_and(|wet| wet[i][3] > 0.0) {
                        let (wet, dry) = (plane::writable(wet), plane::writable(dry));
                        dry[i] = over(wet[i], dry[i]);
                        wet[i] = [0.0; 4];
                        if wet_relief.is_some() {
                            plane::writable(wet_relief)[i] = 0.0;
                        }
                        dried += 1;
                        let y = i / TILE;
                        rows = Some(rows.map_or((y, y), |(first, _)| (first, y)));
                    }
                }
                if !left {
                    *water_slot = None;
                }
                Dried { tile: n, pixels: dried, rows, water_left: left }
            })
            .collect();
        let mut first_last: Option<(usize, usize)> = None;
        for Dried { tile, pixels, rows, .. } in &tiles {
            self.wet_count = self.wet_count.checked_sub(*pixels).expect("wet count stays in range");
            if let Some((a, b)) = rows {
                let top = self.paint.water.tile_region(*tile).y0;
                first_last = Some(first_last.map_or((top + a, top + b), |(first, last)| (first.min(top + a), last.max(top + b))));
            }
        }
        self.has_water = tiles.iter().any(|t| t.water_left);
        if let Some((y0, y1)) = first_last {
            self.mark_dirty(Region::new(0, y0, self.width, y1 + 1));
        }
        !tiles.is_empty()
    }

    /// Is there (possibly) any thick paint on this layer?
    pub fn has_relief(&self) -> bool {
        self.has_relief
    }

    /// Replace the thickness maps (loading a file, merging): total, and how
    /// much of it is wet (None = all dry).
    pub fn set_relief(&mut self, relief: Vec<f32>, wet_relief: Option<Vec<f32>>) {
        self.paint.relief = Plane::from_slice(self.width, self.height, &relief);
        self.paint.wet_relief = match wet_relief {
            Some(wet) => Plane::from_slice(self.width, self.height, &wet),
            None => Plane::blank(self.width, self.height),
        };
        self.has_relief = self.paint.relief.any(|&h| h > 0.0);
        self.mark_changed(self.bounds());
    }

    /// A copy of everything on this layer, one value per pixel.
    pub fn buffers(&self) -> Buffers {
        self.read_region(self.bounds())
    }

    /// The paint at (x, y) (premultiplied): only the wet paint, or with
    /// `include_dry` everything. None off the canvas.
    pub fn paint_at(&self, x: f32, y: f32, include_dry: bool) -> Option<[f32; 4]> {
        if x < 0.0 || y < 0.0 || x >= self.width as f32 || y >= self.height as f32 {
            return None;
        }
        let (x, y) = (x as usize, y as usize);
        Some(if include_dry { self.combined_at(x, y) } else { self.paint.wet.at(x, y) })
    }

    /// What pixel `i` looks like: wet paint over dry paint (premultiplied).
    /// (Pixels count row by row.)
    pub fn combined(&self, i: usize) -> [f32; 4] {
        self.combined_at(i % self.width, i / self.width)
    }

    /// What pixel (x, y) looks like: wet paint over dry paint (premultiplied).
    #[inline]
    pub fn combined_at(&self, x: usize, y: usize) -> [f32; 4] {
        over(self.paint.wet.at(x, y), self.paint.dry.at(x, y))
    }

    /// The area covering the whole canvas.
    pub fn bounds(&self) -> Region {
        Region::new(0, 0, self.width, self.height)
    }

    /// The color of one pixel (wet over dry), or `None` if (x, y) is off the canvas.
    pub fn pixel(&self, x: usize, y: usize) -> Option<Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        Some(unpremultiply(self.combined_at(x, y)))
    }

    /// How wet pixel (x, y) is: the opacity of its wet paint, 0..=1.
    pub fn wetness_at(&self, x: usize, y: usize) -> f32 {
        self.paint.wet.at(x, y)[3]
    }

    /// Is there any wet paint on this layer?
    pub fn has_wet_paint(&self) -> bool {
        self.wet_count > 0
    }

    /// Recount wet pixels after the wet buffer was replaced wholesale.
    fn recount_wet(&mut self) {
        self.wet_count = self.paint.wet.count(|p| p[3] > 0.0);
    }

    pub fn clear(&mut self, color: Color) {
        self.paint = LayerPaint::blank(self.width, self.height);
        self.paint.dry = Plane::filled(self.width, self.height, premultiply(color));
        self.has_water = false;
        self.has_relief = false;
        self.wet_count = 0;
        self.mark_changed(self.bounds());
    }

    /// Take (and reset) the area that changed since the last call.
    pub fn take_dirty(&mut self) -> Option<Region> {
        self.dirty.take()
    }

    /// Mark an area as needing to be redrawn on screen.
    pub fn mark_dirty(&mut self, region: Region) {
        self.dirty = Some(union(self.dirty, region));
    }

    /// Take (and reset) the area whose pixels changed since the last call.
    /// Undo uses this to know what a stroke touched.
    pub fn take_changed(&mut self) -> Option<Region> {
        self.changed.take()
    }

    fn mark_changed(&mut self, region: Region) {
        self.changed = Some(union(self.changed, region));
        self.mark_dirty(region);
    }

    /// A new layer holding just `region` of this one (region-sized), with the
    /// same paper and lock-transparency setting. Used to crop a painting.
    pub fn cropped(&self, region: Region) -> Canvas {
        let (width, height) = (region.width(), region.height());
        let mut canvas = Canvas::holding(width, height, LayerPaint::from_buffers(width, height, &self.read_region(region)));
        canvas.surface = self.surface.clone();
        canvas.preserve_alpha = self.preserve_alpha;
        canvas.paint_replaced();
        canvas
    }

    /// Copy everything in `region` out, row by row.
    pub fn read_region(&self, region: Region) -> Buffers {
        self.paint.read_region(region)
    }

    /// Like [`Canvas::write_region`], for a temporary preview that will be
    /// put back exactly: only redrawn on screen, not counted as a change.
    pub fn write_region_preview(&mut self, region: Region, b: &Buffers) {
        let changed = self.changed;
        self.write_region(region, b);
        // (write_region counted it as a change: take that back; it stays redrawn.)
        self.changed = changed;
    }

    /// Put pixels (as returned by [`Canvas::read_region`]) back into `region`.
    pub fn write_region(&mut self, region: Region, b: &Buffers) {
        // Adjust the wet count for just the pixels being replaced.
        let before = self.wet_pixels_in(region);
        let after = b.wet.iter().filter(|p| p[3] > 0.0).count();
        self.wet_count = self.wet_count - before + after;
        self.paint.write_region(region, b);
        self.has_relief |= b.relief.iter().any(|&h| h > 0.0);
        self.has_water |= b.water.iter().any(|&w| w > 0.0);
        self.mark_changed(region);
    }

    /// Replace every pixel at once (used when loading a file).
    pub fn set_pixels(&mut self, dry: Vec<[f32; 4]>, wet: Option<Vec<[f32; 4]>>) {
        self.paint.dry = Plane::from_slice(self.width, self.height, &dry);
        self.paint.wet = match wet {
            Some(wet) => Plane::from_slice(self.width, self.height, &wet),
            None => Plane::blank(self.width, self.height),
        };
        self.recount_wet();
        self.mark_changed(self.bounds());
    }

    /// The pixels a dab centered at (cx, cy) can touch, clamped to the canvas.
    fn dab_bounds(&self, cx: f32, cy: f32, brush: &Brush) -> Option<Region> {
        let r = brush.radius.max(0.5);
        let x0 = ((cx - r).floor().max(0.0)) as usize;
        let y0 = ((cy - r).floor().max(0.0)) as usize;
        let x1 = ((cx + r).ceil().max(0.0) as usize).min(self.width);
        let y1 = ((cy + r).ceil().max(0.0) as usize).min(self.height);
        let region = Region::new(x0, y0, x1, y1);
        (!region.is_empty()).then_some(region)
    }

    /// Stamp one brush mark (a "dab") centered at (cx, cy) with dry paint.
    ///
    /// Strokes are made of many overlapping dabs; see [`crate::Stroke`].
    pub fn dab(&mut self, cx: f32, cy: f32, brush: &Brush, mode: DabMode) {
        let style = DabStyle {
            color: brush.color,
            opacity: brush.opacity,
            mode,
            wetness: Wetness::Dry,
            texture: None,
            reach: 1.0,
            pigment: None,
            relief: None,
            bands: None,
            flow: None,
        };
        self.dab_with(cx, cy, brush, &style);
    }

    /// Like [`Canvas::dab`], but with a specific color, opacity, wetness, and
    /// tip texture (wet strokes change these from dab to dab).
    pub fn dab_with(&mut self, cx: f32, cy: f32, brush: &Brush, style: &DabStyle) {
        let Some(region) = self.dab_bounds(cx, cy, brush) else { return };
        // Only consult the paper if this brush feels it.
        let paper = self.surface.clone().filter(|_| brush.grain > 0.0 && style.mode == DabMode::Paint);
        let pixels = DabPixels {
            cx,
            cy,
            region,
            width: self.width,
            brush,
            style,
            src: premultiply(style.color),
            // The tip's angle, and which band of a MultiColored brush a pixel is
            // in (that depends on where it is across the tip).
            turn: brush.angle.to_radians().sin_cos(),
            band_span: 0.5 / brush.radius.max(0.5),
            paper: paper.as_deref(),
            clip: self.clip.as_deref().map(|c| c.as_slice()),
            preserve_alpha: self.preserve_alpha,
        };
        let access = DabAccess::new(brush, style);
        let LayerPaint { dry, wet, relief, wet_relief, water } = &mut self.paint;
        let numbers = dry.tiles_in(region);
        let corners: Vec<(usize, usize)> = numbers.map(|n| dry.tile_region(n)).map(|r| (r.x0, r.y0)).collect();
        let slots = dry.slots_in(region).zip(wet.slots_in(region)).zip(relief.slots_in(region)).zip(wet_relief.slots_in(region)).zip(water.slots_in(region));
        let preserve_alpha = self.preserve_alpha;
        let bands = corners.into_iter().zip(slots).filter_map(|((left, top), ((((dry, wet), relief), wet_relief), water))| {
            if preserve_alpha && dry.is_none() && wet.is_none() {
                return None; // lock transparency: no paint here to work on
            }
            let (dry, locked_dry) =
                if preserve_alpha && access.dry == Access::Leave { (None, dry.as_deref().map(|tile| tile.as_slice())) } else { (access.dry.open(dry), None) };
            let band = Band {
                left,
                top,
                dry,
                locked_dry,
                wet: access.wet.open(wet),
                relief: access.relief.open(relief),
                wet_relief: access.wet_relief.open(wet_relief),
                water: access.water.open(water),
            };
            (!band.is_empty()).then_some(band)
        });
        // No pixel depends on another, so big dabs spread over all the cores.
        let (wet_change, relief) = if region.width() * region.height() >= PARALLEL_DAB_PIXELS {
            use rayon::prelude::*;
            let bands: Vec<Band> = bands.flat_map(Band::split).collect();
            bands.into_par_iter().map(|band| pixels.band(band)).reduce(|| (0, false), |a, b| (a.0 + b.0, a.1 || b.1))
        } else {
            bands.map(|band| pixels.band(band)).fold((0, false), |a, b| (a.0 + b.0, a.1 || b.1))
        };
        self.has_water |= brush.water > 0.0;
        self.wet_count = self.wet_count.checked_add_signed(wet_change).expect("wet count stays in range");
        self.has_relief |= relief;
        self.mark_changed(region);
    }
}

/// Dabs covering at least this many pixels are painted on all cores (below
/// it, handing out the work costs more than it saves).
const PARALLEL_DAB_PIXELS: usize = 64 * 64;

/// What a dab does to one kind of data.
#[derive(Clone, Copy, PartialEq)]
enum Access {
    /// Nothing: its tiles stay shared, or blank.
    Leave,
    /// Only changes what's there: where it's zero it stays zero.
    Change,
    /// Can put something where there was nothing.
    Fill,
}

impl Access {
    /// The tile's pixels, if the dab can change any.
    fn open<T: Sample>(self, slot: &mut plane::Slot<T>) -> Option<&mut [T]> {
        match self {
            Access::Leave => None,
            Access::Change if slot.is_none() => None,
            _ => Some(plane::writable(slot)),
        }
    }
}

/// Which data a dab works on. Must match what [`DabPixels::row`] does.
struct DabAccess {
    dry: Access,
    wet: Access,
    relief: Access,
    wet_relief: Access,
    water: Access,
}

impl DabAccess {
    fn new(brush: &Brush, style: &DabStyle) -> Self {
        use Access::*;
        let thick = style.relief.is_some();
        let water = if brush.water > 0.0 { Fill } else { Leave };
        match style.mode {
            DabMode::Erase => {
                let relief = if brush.lift { Leave } else { Change };
                DabAccess { dry: Change, wet: Change, relief, wet_relief: relief, water }
            }
            DabMode::Paint => DabAccess {
                dry: if style.wetness == Wetness::Wet { Leave } else { Fill },
                wet: if style.wetness == Wetness::Wet { Fill } else { Change },
                relief: if thick { Fill } else { Leave },
                wet_relief: match (thick, style.wetness) {
                    (true, _) => Fill,
                    (false, Wetness::Dry) => Change,
                    (false, _) => Leave,
                },
                water,
            },
        }
    }
}

/// Rows of one tile, in all of its data. None = the dab leaves it alone, or
/// it's blank and stays blank.
struct Band<'a> {
    /// Where its first pixel is on the canvas.
    left: usize,
    top: usize,
    dry: Option<&'a mut [[f32; 4]]>,
    /// Dry paint the dab doesn't change but must know about (lock transparency).
    locked_dry: Option<&'a [[f32; 4]]>,
    wet: Option<&'a mut [[f32; 4]]>,
    relief: Option<&'a mut [f32]>,
    wet_relief: Option<&'a mut [f32]>,
    water: Option<&'a mut [f32]>,
}

impl<'a> Band<'a> {
    fn is_empty(&self) -> bool {
        self.dry.is_none() && self.wet.is_none() && self.relief.is_none() && self.wet_relief.is_none() && self.water.is_none()
    }

    /// In smaller parts, to share out over the cores.
    fn split(self) -> impl Iterator<Item = Band<'a>> {
        const ROWS: usize = 16;
        fn parts<T>(data: Option<&mut [T]>) -> impl Iterator<Item = Option<&mut [T]>> {
            let mut chunks = data.map(|d| d.chunks_mut(ROWS * TILE));
            (0..TILE / ROWS).map(move |_| chunks.as_mut().and_then(Iterator::next))
        }
        let (left, top, locked) = (self.left, self.top, self.locked_dry);
        parts(self.dry).zip(parts(self.wet)).zip(parts(self.relief)).zip(parts(self.wet_relief)).zip(parts(self.water)).enumerate().map(
            move |(n, ((((dry, wet), relief), wet_relief), water))| Band {
                left,
                top: top + n * ROWS,
                dry,
                locked_dry: locked.map(|d| &d[n * ROWS * TILE..(n + 1) * ROWS * TILE]),
                wet,
                relief,
                wet_relief,
                water,
            },
        )
    }

    fn rows(&self) -> usize {
        let lengths = [self.dry.as_ref().map(|d| d.len()), self.wet.as_ref().map(|d| d.len())];
        let more = [&self.relief, &self.wet_relief, &self.water].map(|d| d.as_ref().map(|d| d.len()));
        lengths.into_iter().chain(more).flatten().next().unwrap_or(0) / TILE
    }
}

/// One tile row's pixels, in all of its data.
struct PixelRow<'a> {
    dry: &'a mut [[f32; 4]],
    wet: &'a mut [[f32; 4]],
    relief: &'a mut [f32],
    wet_relief: &'a mut [f32],
    water: &'a mut [f32],
}

/// Everything one dab needs to paint a pixel, worked out once per dab.
struct DabPixels<'a> {
    cx: f32,
    cy: f32,
    region: Region,
    width: usize,
    brush: &'a Brush,
    style: &'a DabStyle<'a>,
    src: [f32; 4],
    turn: (f32, f32),
    band_span: f32,
    paper: Option<&'a Paper>,
    clip: Option<&'a [f32]>,
    preserve_alpha: bool,
}

impl DabPixels<'_> {
    /// Paint the dab's part of `band`. Gives back how many more pixels are
    /// wet than before, and whether any paint has thickness.
    fn band(&self, mut band: Band) -> (isize, bool) {
        let y0 = self.region.y0.max(band.top);
        let y1 = self.region.y1.min(band.top + band.rows());
        // Stand-ins for the data that's blank and stays blank.
        let (mut no_dry, mut no_wet) = ([[0.0f32; 4]; TILE], [[0.0f32; 4]; TILE]);
        let (mut no_relief, mut no_wet_relief, mut no_water) = ([0.0f32; TILE], [0.0f32; TILE], [0.0f32; TILE]);
        let mut total = (0, false);
        for y in y0..y1 {
            let r = (y - band.top) * TILE..(y - band.top + 1) * TILE;
            if let Some(dry) = band.locked_dry {
                no_dry.copy_from_slice(&dry[r.clone()]);
            }
            let row = PixelRow {
                dry: band.dry.as_deref_mut().map_or(&mut no_dry[..], |d| &mut d[r.clone()]),
                wet: band.wet.as_deref_mut().map_or(&mut no_wet[..], |d| &mut d[r.clone()]),
                relief: band.relief.as_deref_mut().map_or(&mut no_relief[..], |d| &mut d[r.clone()]),
                wet_relief: band.wet_relief.as_deref_mut().map_or(&mut no_wet_relief[..], |d| &mut d[r.clone()]),
                water: band.water.as_deref_mut().map_or(&mut no_water[..], |d| &mut d[r.clone()]),
            };
            let (wet_change, relief) = self.row(y, band.left, row);
            total = (total.0 + wet_change, total.1 || relief);
        }
        debug_assert!(band.locked_dry.is_some() || no_dry == [[0.0; 4]; TILE], "DabAccess::dry is wrong");
        debug_assert!(no_wet == [[0.0; 4]; TILE], "DabAccess::wet is wrong");
        debug_assert!([no_relief, no_wet_relief, no_water] == [[0.0; TILE]; 3], "DabAccess is wrong");
        total
    }

    /// Paint the dab's part of canvas row `y` in one tile, which starts at `left`.
    fn row(&self, y: usize, left: usize, row: PixelRow) -> (isize, bool) {
        let PixelRow { dry, wet, relief, wet_relief, water } = row;
        let (brush, style) = (self.brush, self.style);
        let (cx, cy) = (self.cx, self.cy);
        let (band_sin, band_cos) = self.turn;
        let (mut wet_change, mut any_relief) = (0isize, false);
        for x in self.region.x0.max(left)..self.region.x1.min(left + TILE) {
            // (`i` is the pixel within this tile row.)
            let i = x - left;
            // Offset from the dab center to this pixel's center.
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let clip = self.clip.map_or(1.0, |clip| clip[y * self.width + x]);
            let coverage = match style.texture {
                Some(tex) => brush.textured_coverage_turned(self.turn, dx, dy, x, y, tex),
                None => brush.coverage_turned(self.turn, dx, dy),
            };
            // Watercolor: the brush wets the paper it touches: where its tip
            // (with its ragged edge and streaks) leaves paint, or, for a
            // clear-water brush with no paint at all, its whole tip. With lock
            // transparency, only where there's paint.
            if brush.water > 0.0 && clip > 0.0 {
                let wets = if brush.loading > 0.0 { coverage } else { brush.coverage_turned(self.turn, dx, dy) };
                let mut w = brush.water * wets.min(1.0) * clip;
                if self.preserve_alpha {
                    w *= over(wet[i], dry[i])[3];
                }
                water[i] = water[i].max(w);
            }
            if coverage <= 0.0 {
                continue;
            }
            // A selection limits where this dab can work.
            let coverage = coverage * clip;
            if coverage <= 0.0 {
                continue;
            }
            let mut strength = match style.flow {
                Some(Flow { share, firm }) => {
                    let total = style.opacity.clamp(0.0, 0.995);
                    let built = 1.0 - (1.0 - total).powf(share * (coverage * 3.0).min(1.0));
                    // A fully loaded brush at full opacity just covers, dab
                    // by dab, as a solid brush does (built up in thin
                    // layers, wet paint underneath would mix into every one).
                    let solid = (coverage * style.opacity).clamp(0.0, 1.0);
                    let k = ((firm - 0.85) / 0.15).clamp(0.0, 1.0);
                    built + (solid.max(built) - built) * k * k
                }
                None => (coverage * style.opacity).clamp(0.0, 1.0),
            };
            if self.preserve_alpha {
                // Lock transparency: no erasing, and paint only as much as
                // there's already paint here.
                if style.mode == DabMode::Erase {
                    continue;
                }
                strength *= over(wet[i], dry[i])[3];
                if strength <= 0.0 {
                    continue;
                }
            }
            if let Some(paper) = self.paper {
                strength *= surface_acceptance(paper.height_at(x, y), brush.grain, style.reach);
            }
            let (color, pigment) = match style.bands {
                Some(bands) => {
                    let t = 0.5 + (dx * band_cos + dy * band_sin) * self.band_span;
                    let (c, n) = crate::multicolor::band_at(bands.colors, t);
                    (c, bands.pigments.map(|p| &p[n]))
                }
                None => (style.color, style.pigment),
            };
            let paint = if style.bands.is_some() { scale(premultiply(color), strength) } else { scale(self.src, strength) };
            let was_wet = wet[i][3] > 0.0;
            match style.mode {
                DabMode::Paint => match style.wetness {
                    // Wet paint goes into the wet buffer, on top, mixing
                    // with the wet paint already there.
                    Wetness::Wet => wet[i] = deposit_wet(paint, wet[i], color, pigment),
                    // Dry paint on top of wet paint: whatever wet paint is
                    // here dries underneath it, then the dry paint covers it.
                    Wetness::Dry => {
                        if wet[i][3] > 0.0 {
                            dry[i] = over(wet[i], dry[i]);
                            wet[i] = [0.0; 4];
                            wet_relief[i] = 0.0; // its thickness dries too
                        }
                        dry[i] = over(paint, dry[i]);
                    }
                    // Smudging: moved paint stays wet where it's wet, dry where it's dry.
                    Wetness::Keep => {
                        if wet[i][3] > 0.01 {
                            wet[i] = deposit_wet(paint, wet[i], color, pigment);
                        } else {
                            dry[i] = over(paint, dry[i]);
                        }
                    }
                },
                // Lifting watercolor: dried pigment comes off much less easily
                // than wet, and the paper's tooth (thickness) stays.
                DabMode::Erase if brush.lift => {
                    dry[i] = scale(dry[i], 1.0 - 0.3 * strength);
                    wet[i] = scale(wet[i], 1.0 - strength);
                }
                DabMode::Erase => {
                    dry[i] = scale(dry[i], 1.0 - strength);
                    wet[i] = scale(wet[i], 1.0 - strength);
                    relief[i] *= 1.0 - strength;
                    wet_relief[i] *= 1.0 - strength;
                }
            }
            // Impasto: dragged paint levels the surface, fresh paint piles up.
            // Only the wet part moves; dried thickness is a base the new paint sits on.
            if let (DabMode::Paint, Some(r)) = (style.mode, style.relief) {
                let mut dry_h = (relief[i] - wet_relief[i]).max(0.0);
                let mut h = wet_relief[i];
                let c = coverage.clamp(0.0, 1.0);
                let start = dry_h + h;
                if r.plow > 0.0 {
                    let before = h;
                    // Plowing: scrape wet paint from under the brush's middle...
                    h -= h * (r.plow * strength).min(1.0);
                    // ...and shove it up along the brush's edges, at most to
                    // PILE_UP × the thickness this brush lays down here
                    // (shaped like its fresh paint, so bristle grooves stay
                    // lower). Without a limit, a trace of thickness grew dab
                    // by dab up to the ceiling.
                    let ridge = r.push * r.plow * 4.0 * c * (1.0 - c);
                    let limit = before.max(PILE_UP * r.build * c.sqrt());
                    h = (h + ridge).min(limit).max(h);
                }
                if r.smear > 0.0 {
                    h += (r.smear_to - h) * (r.smear * strength).min(1.0);
                }
                // A full body of paint with softer grooves where the bristles part
                // (the square root lifts the grooves without filling them).
                if r.scrape > 0.0 {
                    // Scraping: wet paint comes off the canvas (dried paint stays).
                    // (By where the blade touches, not by how much paint it lays down.)
                    let k = (r.scrape * c).min(0.95);
                    wet[i] = scale(wet[i], 1.0 - k);
                    h *= 1.0 - k;
                }
                let target = if r.flat { r.build * (c / 0.35).min(1.0) } else { r.build * c.sqrt() };
                if target > h {
                    h += (target - h) * strength;
                }
                if r.level {
                    // Flat paint: whatever was here sinks flat where the brush covers.
                    let k = strength.min(1.0);
                    h *= 1.0 - k;
                    dry_h *= 1.0 - k;
                }
                // Near the ceiling paint piles up ever more slowly instead of
                // being cut off flat (a hard cap leaves a smooth plateau).
                let h = soft_ceiling(start, dry_h + h.max(0.0)) - dry_h;
                let h = h.clamp(0.0, (MAX_RELIEF - dry_h).max(0.0));
                wet_relief[i] = h;
                relief[i] = dry_h + h;
                any_relief |= relief[i] > 0.0;
            }
            match (was_wet, wet[i][3] > 0.0) {
                (false, true) => wet_change += 1,
                (true, false) => wet_change -= 1,
                _ => {}
            }
        }
        (wet_change, any_relief)
    }
}

impl Canvas {
    /// The average paint under a dab, weighted by the brush shape
    /// (premultiplied RGBA). This is what a wet brush "picks up".
    ///
    /// With `include_dry` false, only the *wet* paint counts: dry paint is
    /// locked in. With it true (the Smudge tool), everything counts.
    pub fn sample_under(&self, cx: f32, cy: f32, brush: &Brush, include_dry: bool) -> [f32; 4] {
        let Some(Region { x0, y0, x1, y1 }) = self.dab_bounds(cx, cy, brush) else { return [0.0; 4] };
        let mut sum = [0.0_f32; 4];
        let mut weight = 0.0;
        for y in y0..y1 {
            let pixels = self.paint.wet.row(y, x0, x1).flatten().zip(self.paint.dry.row(y, x0, x1).flatten());
            for (x, (wet, dry)) in (x0..x1).zip(pixels) {
                let w = brush.coverage(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if w > 0.0 {
                    let p = if include_dry { over(*wet, *dry) } else { *wet };
                    for c in 0..4 {
                        sum[c] += p[c] * w;
                    }
                    weight += w;
                }
            }
        }
        if weight > 0.0 { scale(sum, 1.0 / weight) } else { [0.0; 4] }
    }
}

impl Canvas {
    /// The average *wet* paint thickness under a dab, weighted by the brush
    /// shape: what the brush can move.
    pub fn sample_relief(&self, cx: f32, cy: f32, brush: &Brush) -> f32 {
        let Some(Region { x0, y0, x1, y1 }) = self.dab_bounds(cx, cy, brush) else { return 0.0 };
        let step = ((x1 - x0).max(y1 - y0) / 6).max(1);
        let (mut sum, mut weight) = (0.0f32, 0.0f32);
        for y in (y0..y1).step_by(step) {
            for x in (x0..x1).step_by(step) {
                let w = brush.coverage(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if w > 0.0 {
                    sum += self.paint.wet_relief.at(x, y) * w;
                    weight += w;
                }
            }
        }
        if weight > 0.0 { sum / weight } else { 0.0 }
    }

    /// Like [`Canvas::sample_under`], but the colors under the brush are
    /// averaged **like paint** (pigment mixing) instead of like light, so
    /// blending blue against brown gives a dark neutral, not purple.
    /// Uses a grid of up to ~25 sample points to stay fast.
    /// Returns (straight color, average alpha).
    pub fn sample_under_pigment(&self, cx: f32, cy: f32, brush: &Brush, include_dry: bool) -> ([f32; 3], f32) {
        let Some(Region { x0, y0, x1, y1 }) = self.dab_bounds(cx, cy, brush) else { return ([0.0; 3], 0.0) };
        let step = ((x1 - x0).max(y1 - y0) / 5).max(1);
        let mut samples: Vec<(Pigment, f32)> = Vec::with_capacity(36);
        let (mut alpha_sum, mut weight_sum) = (0.0f32, 0.0f32);
        for y in (y0..y1).step_by(step) {
            for x in (x0..x1).step_by(step) {
                let w = brush.coverage(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if w <= 0.0 {
                    continue;
                }
                let p = if include_dry { self.combined_at(x, y) } else { self.paint.wet.at(x, y) };
                weight_sum += w;
                alpha_sum += p[3] * w;
                if p[3] > 0.01 {
                    let color = [p[0] / p[3], p[1] / p[3], p[2] / p[3]];
                    samples.push((Pigment::from_srgb(color), w * p[3]));
                }
            }
        }
        if weight_sum <= 0.0 {
            return ([0.0; 3], 0.0);
        }
        let alpha = alpha_sum / weight_sum;
        let color = crate::spectral::mix_many(&samples).unwrap_or([0.0; 3]);
        (color, alpha)
    }
}

/// How far paint piles up from `before` to a wanted `after` (total relief).
/// Lowering, and building below a knee, are as asked; above the knee each
/// new bit of paint adds less, easing toward [`MAX_RELIEF`] without ever
/// reaching it, so thick paint keeps its ridges and grooves instead of
/// being cut flat at the ceiling.
fn soft_ceiling(before: f32, after: f32) -> f32 {
    const KNEE: f32 = 0.6 * MAX_RELIEF;
    if after <= before || after <= KNEE {
        return after;
    }
    let base = before.max(KNEE);
    let room = MAX_RELIEF - base;
    if room <= 0.0 {
        return before.max(base);
    }
    base + room * (1.0 - (-(after - base) / (MAX_RELIEF - KNEE)).exp())
}

/// Put `paint` (premultiplied) onto wet paint `dst`. With a pigment, where the
/// two colors really differ, the colors mix like paint (Kubelka-Munk);
/// otherwise (or where they're the same color) it's a plain "over".
#[inline]
fn deposit_wet(paint: [f32; 4], dst: [f32; 4], src: Color, pigment: Option<&Pigment>) -> [f32; 4] {
    let (a_new, a_old) = (paint[3], dst[3]);
    let plain = over(paint, dst);
    let Some(pigment) = pigment else { return plain };
    // Nothing (much) underneath, or the new paint fully covers it: no mixing needed.
    if a_old < 0.01 || a_new >= 0.98 || a_new <= 0.0 {
        return plain;
    }
    // Same color underneath (the usual case inside a stroke): mixing would
    // give the same color, so skip the expensive part.
    let old = [dst[0] / a_old, dst[1] / a_old, dst[2] / a_old];
    let diff = (old[0] - src.r).abs() + (old[1] - src.g).abs() + (old[2] - src.b).abs();
    if diff < 0.02 {
        return plain;
    }
    // How much of the paint in this pixel is the new paint.
    let alpha = plain[3];
    let t = a_new / alpha;
    let mixed = mix_pigments(&Pigment::from_srgb(old), pigment, t);
    [mixed[0] * alpha, mixed[1] * alpha, mixed[2] * alpha, alpha]
}

fn union(existing: Option<Region>, region: Region) -> Region {
    match existing {
        Some(d) => d.union(region),
        None => region,
    }
}

/// "Source over": put `src` on top of `dst` (both premultiplied).
pub(crate) fn over(src: [f32; 4], dst: [f32; 4]) -> [f32; 4] {
    let k = 1.0 - src[3];
    [src[0] + dst[0] * k, src[1] + dst[1] * k, src[2] + dst[2] * k, src[3] + dst[3] * k]
}

pub(crate) fn scale(p: [f32; 4], s: f32) -> [f32; 4] {
    [p[0] * s, p[1] * s, p[2] * s, p[3] * s]
}

pub(crate) fn premultiply(c: Color) -> [f32; 4] {
    [c.r * c.a, c.g * c.a, c.b * c.a, c.a]
}

pub(crate) fn unpremultiply(p: [f32; 4]) -> Color {
    if p[3] <= 0.0 {
        return Color::TRANSPARENT;
    }
    Color { r: p[0] / p[3], g: p[1] / p[3], b: p[2] / p[3], a: p[3] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_per_pixel_matches_the_buffers() {
        assert_eq!(Buffers::empty(10).bytes(), 10 * Buffers::BYTES_PER_PIXEL);
    }

    fn close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 1e-4 && (a.g - b.g).abs() < 1e-4 && (a.b - b.b).abs() < 1e-4 && (a.a - b.a).abs() < 1e-4
    }

    #[test]
    fn new_canvas_is_filled_with_background() {
        let canvas = Canvas::new(4, 3, Color::WHITE);
        assert_eq!(canvas.dry_pixels().len(), 4 * 3);
        assert_eq!(canvas.pixel(3, 2), Some(Color::WHITE));
    }

    #[test]
    fn dab_paints_center_but_not_far_away() {
        let mut canvas = Canvas::new(50, 50, Color::WHITE);
        let brush = Brush { radius: 5.0, ..Brush::default() };
        canvas.dab(25.0, 25.0, &brush, DabMode::Paint);

        assert_eq!(canvas.pixel(25, 25), Some(Color::BLACK));
        assert_eq!(canvas.pixel(0, 0), Some(Color::WHITE));
    }

    #[test]
    fn dab_off_the_edge_does_not_panic() {
        let mut canvas = Canvas::new(10, 10, Color::WHITE);
        let brush = Brush { radius: 8.0, ..Brush::default() };
        canvas.dab(-3.0, 12.0, &brush, DabMode::Paint);
        canvas.dab(100.0, 100.0, &brush, DabMode::Paint);
    }

    #[test]
    fn soft_edge_on_transparent_layer_keeps_its_color() {
        // On a transparent layer, a faint red dab must be faint *red*, not dark red.
        let mut canvas = Canvas::new(10, 10, Color::TRANSPARENT);
        let brush = Brush { color: Color::rgb(1.0, 0.0, 0.0), opacity: 0.3, radius: 4.0, ..Brush::default() };
        canvas.dab(5.0, 5.0, &brush, DabMode::Paint);
        let p = canvas.pixel(5, 5).unwrap();
        assert!(close(p, Color { r: 1.0, g: 0.0, b: 0.0, a: 0.3 }), "{p:?}");
    }

    #[test]
    fn light_strokes_build_up() {
        // 100 dabs at 2% should get close to full coverage (8-bit storage would stall).
        let mut canvas = Canvas::new(10, 10, Color::TRANSPARENT);
        let brush = Brush { opacity: 0.02, radius: 4.0, ..Brush::default() };
        for _ in 0..100 {
            canvas.dab(5.0, 5.0, &brush, DabMode::Paint);
        }
        let a = canvas.pixel(5, 5).unwrap().a;
        assert!(a > 0.85, "alpha only reached {a}");
    }

    #[test]
    fn erase_removes_paint() {
        let mut canvas = Canvas::new(10, 10, Color::BLACK);
        let brush = Brush { radius: 4.0, ..Brush::default() };
        canvas.dab(5.0, 5.0, &brush, DabMode::Erase);
        assert_eq!(canvas.pixel(5, 5).unwrap().a, 0.0);
        assert_eq!(canvas.pixel(0, 0), Some(Color::BLACK));
    }

    #[test]
    fn read_and_write_region_round_trip() {
        let mut canvas = Canvas::new(10, 10, Color::WHITE);
        let region = Region::new(2, 3, 6, 8);
        let saved = canvas.read_region(region);
        assert_eq!(saved.dry.len(), 4 * 5);
        canvas.dab(4.0, 5.0, &Brush { radius: 2.0, ..Brush::default() }, DabMode::Paint);
        assert_eq!(canvas.pixel(4, 5), Some(Color::BLACK));
        canvas.write_region(region, &saved);
        assert_eq!(canvas.pixel(4, 5), Some(Color::WHITE));
    }

    #[test]
    fn wet_paint_sits_on_top_and_only_it_is_picked_up() {
        let mut canvas = Canvas::new(20, 20, Color::TRANSPARENT);
        let brush = Brush { radius: 5.0, ..Brush::default() };
        // Dry red underneath, wet blue on top.
        canvas.dab(10.0, 10.0, &Brush { color: Color::rgb(1.0, 0.0, 0.0), ..brush.clone() }, DabMode::Paint);
        let wet_blue = DabStyle {
            color: Color::rgb(0.0, 0.0, 1.0),
            opacity: 0.5,
            mode: DabMode::Paint,
            wetness: Wetness::Wet,
            texture: None,
            reach: 1.0,
            pigment: None,
            relief: None,
            bands: None,
            flow: None,
        };
        canvas.dab_with(10.0, 10.0, &brush, &wet_blue);
        assert!(canvas.has_wet_paint());

        // A wet brush picks up only the blue...
        let picked = unpremultiply(canvas.sample_under(10.0, 10.0, &brush, false));
        assert!(picked.b > 0.99 && picked.r < 0.01, "{picked:?}");
        // ...the Smudge tool sees both.
        let all = unpremultiply(canvas.sample_under(10.0, 10.0, &brush, true));
        assert!(all.r > 0.3 && all.b > 0.3, "{all:?}");
    }

    #[test]
    fn wet_count_stays_exact() {
        let mut canvas = Canvas::new(40, 40, Color::TRANSPARENT);
        let brush = Brush { radius: 6.0, ..Brush::default() };
        let wet = DabStyle {
            color: Color::BLACK,
            opacity: 0.7,
            mode: DabMode::Paint,
            wetness: Wetness::Wet,
            texture: None,
            reach: 1.0,
            pigment: None,
            relief: None,
            bands: None,
            flow: None,
        };
        let exact = |c: &Canvas| c.wet_pixels().iter().filter(|p| p[3] > 0.0).count();
        canvas.dab_with(10.0, 10.0, &brush, &wet);
        canvas.dab_with(14.0, 12.0, &brush, &wet);
        assert_eq!(canvas.wet_count, exact(&canvas));
        canvas.dab(12.0, 11.0, &brush, DabMode::Paint); // dry paint dries what it covers
        assert_eq!(canvas.wet_count, exact(&canvas));
        canvas.dab(12.0, 11.0, &Brush { radius: 3.0, ..brush.clone() }, DabMode::Erase);
        assert_eq!(canvas.wet_count, exact(&canvas));
        let saved = canvas.read_region(canvas.bounds());
        canvas.clear(Color::TRANSPARENT);
        assert!(!canvas.has_wet_paint());
        canvas.write_region(canvas.bounds(), &saved);
        assert_eq!(canvas.wet_count, exact(&canvas));
        assert!(canvas.has_wet_paint());
    }

    #[test]
    fn lock_transparency_paints_only_on_existing_paint() {
        let mut canvas = Canvas::new(40, 20, Color::TRANSPARENT);
        canvas.dab(10.0, 10.0, &Brush { radius: 6.0, ..Brush::default() }, DabMode::Paint); // black blob on the left
        canvas.set_preserve_alpha(true);
        let red = Brush { color: Color::rgb(1.0, 0.0, 0.0), radius: 30.0, ..Brush::default() };
        canvas.dab(20.0, 10.0, &red, DabMode::Paint);
        assert_eq!(canvas.pixel(10, 10), Some(Color::rgb(1.0, 0.0, 0.0)), "existing paint recolored");
        assert_eq!(canvas.pixel(35, 10).unwrap().a, 0.0, "transparent area stays transparent");
        canvas.dab(10.0, 10.0, &red, DabMode::Erase);
        assert_eq!(canvas.pixel(10, 10).unwrap().a, 1.0, "erasing is blocked");
    }

    #[test]
    fn dry_media_dries_the_wet_paint_it_covers() {
        let mut canvas = Canvas::new(20, 20, Color::TRANSPARENT);
        let brush = Brush { radius: 5.0, ..Brush::default() };
        let wet = DabStyle {
            color: Color::BLACK,
            opacity: 1.0,
            mode: DabMode::Paint,
            wetness: Wetness::Wet,
            texture: None,
            reach: 1.0,
            pigment: None,
            relief: None,
            bands: None,
            flow: None,
        };
        canvas.dab_with(10.0, 10.0, &brush, &wet);
        canvas.dab(10.0, 10.0, &Brush { color: Color::WHITE, ..brush }, DabMode::Paint);
        assert_eq!(canvas.wetness_at(10, 10), 0.0);
        assert_eq!(canvas.pixel(10, 10), Some(Color::WHITE));
    }

    #[test]
    fn dirty_region_covers_the_dab() {
        let mut canvas = Canvas::new(50, 50, Color::WHITE);
        canvas.take_dirty();
        canvas.dab(25.0, 25.0, &Brush { radius: 5.0, ..Brush::default() }, DabMode::Paint);
        let d = canvas.take_dirty().unwrap();
        assert!(d.x0 <= 20 && d.x1 >= 30 && d.y0 <= 20 && d.y1 >= 30, "{d:?}");
        assert!(canvas.take_dirty().is_none());
    }
}
