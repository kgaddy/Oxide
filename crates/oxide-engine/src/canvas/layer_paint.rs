//! Everything painted on one layer, and what a change to it replaced (for undo).

use super::plane::{Slot, drop_if_blank, shared};
use super::{Buffers, Plane, Region};

/// A layer's paint. Copies share their tiles until one of them changes, so
/// keeping one (as it was before a stroke, say) costs only what changes after.
#[derive(Clone)]
pub struct LayerPaint {
    pub(crate) dry: Plane<[f32; 4]>,
    pub(crate) wet: Plane<[f32; 4]>,
    pub(crate) relief: Plane<f32>,
    pub(crate) wet_relief: Plane<f32>,
    pub(crate) water: Plane<f32>,
}

/// One tile of each kind.
struct Tiles {
    dry: Slot<[f32; 4]>,
    wet: Slot<[f32; 4]>,
    relief: Slot<f32>,
    wet_relief: Slot<f32>,
    water: Slot<f32>,
}

/// The tiles that differ between two states of a layer: holds the *other*
/// state's, and [`LayerPaint::swap`] trades them.
pub(crate) struct PaintChange {
    /// By tile number. All five kinds, even if only one differs: wet paint can
    /// dry before the change is undone, which moves it from one to another.
    tiles: Vec<(usize, Tiles)>,
    /// The memory it takes: just the tiles the layer doesn't have too.
    bytes: usize,
}

impl PaintChange {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }
}

impl LayerPaint {
    pub(crate) fn blank(width: usize, height: usize) -> Self {
        LayerPaint {
            dry: Plane::blank(width, height),
            wet: Plane::blank(width, height),
            relief: Plane::blank(width, height),
            wet_relief: Plane::blank(width, height),
            water: Plane::blank(width, height),
        }
    }

    pub fn from_buffers(width: usize, height: usize, b: &Buffers) -> Self {
        LayerPaint {
            dry: Plane::from_slice(width, height, &b.dry),
            wet: Plane::from_slice(width, height, &b.wet),
            relief: Plane::from_slice(width, height, &b.relief),
            wet_relief: Plane::from_slice(width, height, &b.wet_relief),
            water: Plane::from_slice(width, height, &b.water),
        }
    }

    /// All of it dried: the wet paint merged into the dry.
    pub(crate) fn all_dry(&self) -> Self {
        LayerPaint { dry: self.merged(), relief: self.relief.clone(), ..Self::blank_like(self) }
    }

    /// All of it wet again.
    pub(crate) fn all_wet(&self) -> Self {
        LayerPaint { wet: self.merged(), relief: self.relief.clone(), wet_relief: self.relief.clone(), ..Self::blank_like(self) }
    }

    fn blank_like(other: &Self) -> Self {
        let (width, height) = other.dry.size();
        Self::blank(width, height)
    }

    /// Wet over dry. (Where nothing's wet, the dry tiles are shared.)
    fn merged(&self) -> Plane<[f32; 4]> {
        let wet_over_dry = self.wet.map(|x, y, wet| super::over(wet, self.dry.at(x, y)));
        wet_over_dry.or(&self.dry)
    }

    /// Everything, with each pixel scaled by `k(x, y)` (0..=1).
    pub(crate) fn scaled(&self, k: impl Fn(usize, usize) -> f32 + Sync) -> Self {
        LayerPaint {
            dry: self.dry.map(|x, y, p| super::scale(p, k(x, y))),
            wet: self.wet.map(|x, y, p| super::scale(p, k(x, y))),
            relief: self.relief.map(|x, y, h| h * k(x, y)),
            wet_relief: self.wet_relief.map(|x, y, h| h * k(x, y)),
            water: self.water.map(|x, y, w| w * k(x, y)),
        }
    }

    /// Copy everything in `region` out, row by row.
    pub(crate) fn read_region(&self, region: Region) -> Buffers {
        Buffers {
            dry: self.dry.read_region(region),
            wet: self.wet.read_region(region),
            relief: self.relief.read_region(region),
            wet_relief: self.wet_relief.read_region(region),
            water: self.water.read_region(region),
        }
    }

    pub(super) fn write_region(&mut self, region: Region, b: &Buffers) {
        self.dry.write_region(region, &b.dry);
        self.wet.write_region(region, &b.wet);
        self.relief.write_region(region, &b.relief);
        self.wet_relief.write_region(region, &b.wet_relief);
        self.water.write_region(region, &b.water);
    }

    /// The memory it takes. (Tiles shared with a copy count in both.)
    pub fn bytes(&self) -> usize {
        self.dry.bytes() + self.wet.bytes() + self.relief.bytes() + self.wet_relief.bytes() + self.water.bytes()
    }

    /// Free the tiles in `region` that turned out blank (all erased, or only
    /// the empty corner of a dab).
    pub(super) fn drop_blank_tiles(&mut self, region: Region) {
        for n in self.dry.tiles_in(region) {
            drop_if_blank(&mut self.dry.tiles[n]);
            drop_if_blank(&mut self.wet.tiles[n]);
            drop_if_blank(&mut self.relief.tiles[n]);
            drop_if_blank(&mut self.wet_relief.tiles[n]);
            drop_if_blank(&mut self.water.tiles[n]);
        }
    }

    /// What has changed inside `region` since it was `before`.
    pub(super) fn change_since(&self, before: &LayerPaint, region: Region) -> PaintChange {
        let mut change = PaintChange { tiles: Vec::new(), bytes: 0 };
        for n in self.dry.tiles_in(region) {
            let old = before.tiles(n);
            let bytes = self.bytes_unshared(n, &old);
            if let Some(bytes) = bytes {
                change.bytes += bytes;
                change.tiles.push((n, old));
            }
        }
        change
    }

    /// Trade tiles with `change`: undoes it, and leaves what redoes it.
    pub(super) fn swap(&mut self, change: &mut PaintChange) {
        change.bytes = 0;
        for (n, other) in &mut change.tiles {
            std::mem::swap(&mut self.dry.tiles[*n], &mut other.dry);
            std::mem::swap(&mut self.wet.tiles[*n], &mut other.wet);
            std::mem::swap(&mut self.relief.tiles[*n], &mut other.relief);
            std::mem::swap(&mut self.wet_relief.tiles[*n], &mut other.wet_relief);
            std::mem::swap(&mut self.water.tiles[*n], &mut other.water);
            change.bytes += self.bytes_unshared(*n, other).unwrap_or(0);
        }
    }

    fn tiles(&self, n: usize) -> Tiles {
        Tiles {
            dry: self.dry.tiles[n].clone(),
            wet: self.wet.tiles[n].clone(),
            relief: self.relief.tiles[n].clone(),
            wet_relief: self.wet_relief.tiles[n].clone(),
            water: self.water.tiles[n].clone(),
        }
    }

    /// The memory of the tiles in `other` that aren't this layer's tile `n`
    /// too. None if they're all the same.
    fn bytes_unshared(&self, n: usize, other: &Tiles) -> Option<usize> {
        fn one<T>(mine: &Slot<T>, other: &Slot<T>) -> Option<usize> {
            (!shared(mine, other)).then(|| other.as_deref().map_or(0, size_of_val))
        }
        [
            one(&self.dry.tiles[n], &other.dry),
            one(&self.wet.tiles[n], &other.wet),
            one(&self.relief.tiles[n], &other.relief),
            one(&self.wet_relief.tiles[n], &other.wet_relief),
            one(&self.water.tiles[n], &other.water),
        ]
        .into_iter()
        .flatten()
        .reduce(|a, b| a + b)
    }
}
