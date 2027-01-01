//! One value per canvas pixel, stored in small tiles.
//!
//! Most layers are mostly empty, so a tile with nothing on it isn't stored at
//! all. Tiles are shared between copies until one of them changes: copying a
//! whole plane (for undo, or duplicating a layer) takes almost no memory.

use std::sync::Arc;

use rayon::prelude::*;

use crate::Region;

/// Tile size in pixels: small, so a thin stroke fills few of them.
pub(crate) const TILE: usize = 64;
const TILE_PIXELS: usize = TILE * TILE;

pub(super) type Tile<T> = [T; TILE_PIXELS];
/// None = blank: every pixel is zero.
pub(super) type Slot<T> = Option<Arc<Tile<T>>>;

/// What a plane can hold: premultiplied RGBA, or a single number.
pub trait Sample: Copy + PartialEq + Send + Sync + 'static {
    const ZERO: Self;
    /// Bytes in a file (little-endian f32s).
    const BYTES: usize;
    fn zeros() -> &'static Tile<Self>;
    /// Exactly the same value, bit for bit.
    fn same(self, other: Self) -> bool;
    fn put_bytes(self, out: &mut Vec<u8>);
    fn from_bytes(bytes: &[u8]) -> Self;
}

impl Sample for f32 {
    const ZERO: f32 = 0.0;
    const BYTES: usize = 4;

    fn zeros() -> &'static Tile<f32> {
        static ZEROS: Tile<f32> = [0.0; TILE_PIXELS];
        &ZEROS
    }

    fn same(self, other: f32) -> bool {
        self.to_bits() == other.to_bits()
    }

    fn put_bytes(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }

    fn from_bytes(b: &[u8]) -> f32 {
        f32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
}

impl Sample for [f32; 4] {
    const ZERO: [f32; 4] = [0.0; 4];
    const BYTES: usize = 16;

    fn zeros() -> &'static Tile<[f32; 4]> {
        static ZEROS: Tile<[f32; 4]> = [[0.0; 4]; TILE_PIXELS];
        &ZEROS
    }

    fn same(self, other: [f32; 4]) -> bool {
        self.map(f32::to_bits) == other.map(f32::to_bits)
    }

    fn put_bytes(self, out: &mut Vec<u8>) {
        self.iter().for_each(|v| v.put_bytes(out));
    }

    fn from_bytes(b: &[u8]) -> [f32; 4] {
        std::array::from_fn(|c| f32::from_bytes(&b[c * 4..]))
    }
}

/// One value for every pixel of the canvas (see the module's description).
#[derive(Clone)]
pub struct Plane<T> {
    width: usize,
    height: usize,
    columns: usize,
    /// Row by row. Tiles are all full size; past the canvas's edge they stay zero.
    pub(super) tiles: Vec<Slot<T>>,
}

impl<T: Sample> Plane<T> {
    /// Nothing anywhere.
    pub(crate) fn blank(width: usize, height: usize) -> Self {
        let columns = width.div_ceil(TILE);
        Plane { width, height, columns, tiles: vec![None; columns * height.div_ceil(TILE)] }
    }

    /// Every pixel worked out by `f(x, y)`.
    pub(crate) fn from_fn(width: usize, height: usize, f: impl Fn(usize, usize) -> T + Sync) -> Self {
        let mut plane = Self::blank(width, height);
        let columns = plane.columns;
        plane.tiles.par_iter_mut().enumerate().for_each(|(n, slot)| {
            let (left, top) = (n % columns * TILE, n / columns * TILE);
            let mut tile = *T::zeros();
            for y in top..(top + TILE).min(height) {
                for x in left..(left + TILE).min(width) {
                    tile[(y - top) * TILE + x - left] = f(x, y);
                }
            }
            *slot = (!is_blank(&tile)).then(|| Arc::new(tile));
        });
        plane
    }

    /// From one value per pixel, row by row.
    pub(crate) fn from_slice(width: usize, height: usize, values: &[T]) -> Self {
        assert_eq!(values.len(), width * height, "one value for every pixel");
        Self::from_fn(width, height, |x, y| values[y * width + x])
    }

    /// The same value everywhere.
    pub(crate) fn filled(width: usize, height: usize, value: T) -> Self {
        let mut plane = Self::blank(width, height);
        if value.same(T::ZERO) {
            return plane;
        }
        // All the whole tiles can be one shared tile; those cut off by the canvas's edge can't.
        let whole = Arc::new([value; TILE_PIXELS]);
        for n in 0..plane.tiles.len() {
            let r = plane.tile_region(n);
            plane.tiles[n] = Some(if r.width() == TILE && r.height() == TILE {
                whole.clone()
            } else {
                let mut tile = *T::zeros();
                (0..r.height()).for_each(|y| tile[y * TILE..y * TILE + r.width()].fill(value));
                Arc::new(tile)
            });
        }
        plane
    }

    pub(crate) fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// How many pixels it covers.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        self.width * self.height
    }

    /// The value at (x, y).
    #[inline]
    pub fn at(&self, x: usize, y: usize) -> T {
        debug_assert!(x < self.width && y < self.height);
        match &self.tiles[y / TILE * self.columns + x / TILE] {
            Some(tile) => tile[y % TILE * TILE + x % TILE],
            None => T::ZERO,
        }
    }

    /// Pixels `x0..x1` of row `y`, left to right, as one slice per tile.
    /// (Planes of the same size are cut at the same places.)
    pub(crate) fn row(&self, y: usize, x0: usize, x1: usize) -> impl Iterator<Item = &[T]> {
        let (first, in_tile) = (y / TILE * self.columns, y % TILE * TILE);
        (x0 / TILE..x1.div_ceil(TILE)).map(move |column| {
            let left = column * TILE;
            let (a, b) = (x0.max(left) - left, x1.min(left + TILE) - left);
            let tile: &Tile<T> = self.tiles[first + column].as_deref().unwrap_or(T::zeros());
            &tile[in_tile + a..in_tile + b]
        })
    }

    /// Every pixel, row by row.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        (0..self.height).flat_map(|y| self.row(y, 0, self.width).flatten())
    }

    pub fn to_vec(&self) -> Vec<T> {
        self.read_region(Region::new(0, 0, self.width, self.height))
    }

    /// Is `f` true for any pixel? Skips empty areas, so `f` must be false for zero.
    pub fn any(&self, f: impl Fn(&T) -> bool) -> bool {
        self.tiles.iter().flatten().any(|tile| tile.iter().any(&f))
    }

    /// How many pixels `f` is true for. Skips empty areas, so `f` must be false for zero.
    pub(crate) fn count(&self, f: impl Fn(&T) -> bool + Sync) -> usize {
        self.tiles.par_iter().flatten().map(|tile| tile.iter().filter(|v| f(v)).count()).sum()
    }

    /// The memory its tiles take. (Shared tiles count in every copy.)
    pub(crate) fn bytes(&self) -> usize {
        self.tiles.iter().flatten().count() * size_of::<Tile<T>>()
    }

    /// Every pixel changed by `f(x, y, value)`, which must keep zero as zero.
    pub(crate) fn map(&self, f: impl Fn(usize, usize, T) -> T + Sync) -> Self {
        let mut out = self.clone();
        out.tiles.par_iter_mut().enumerate().for_each(|(n, slot)| {
            let r = self.tile_region(n);
            let Some(old) = &self.tiles[n] else { return };
            let mut tile = *T::zeros();
            for y in 0..r.height() {
                for x in 0..r.width() {
                    let i = y * TILE + x;
                    tile[i] = f(r.x0 + x, r.y0 + y, old[i]);
                }
            }
            *slot = (!is_blank(&tile)).then(|| Arc::new(tile));
        });
        out
    }

    /// Its tiles, or `other`'s where it's blank.
    pub(crate) fn or(mut self, other: &Self) -> Self {
        for (mine, other) in self.tiles.iter_mut().zip(&other.tiles) {
            if mine.is_none() {
                mine.clone_from(other);
            }
        }
        self
    }

    /// Copy `region` out, row by row.
    pub(crate) fn read_region(&self, region: Region) -> Vec<T> {
        let mut out = Vec::with_capacity(region.width() * region.height());
        for y in region.y0..region.y1 {
            self.row(y, region.x0, region.x1).for_each(|part| out.extend_from_slice(part));
        }
        out
    }

    /// Put `values` (row by row, region-sized) into `region`. Tiles that
    /// already hold the same values are left alone (so they stay shared).
    pub(crate) fn write_region(&mut self, region: Region, values: &[T]) {
        assert_eq!(values.len(), region.width() * region.height(), "one value for every pixel");
        for n in self.tiles_in(region) {
            let tile = self.tile_region(n);
            let part = Region::new(tile.x0.max(region.x0), tile.y0.max(region.y0), tile.x1.min(region.x1), tile.y1.min(region.y1));
            let new = |y: usize| {
                let start = (y - region.y0) * region.width() + part.x0 - region.x0;
                &values[start..start + part.width()]
            };
            let place = |y: usize| {
                let start = (y - tile.y0) * TILE + part.x0 - tile.x0;
                start..start + part.width()
            };
            let slot = &mut self.tiles[n];
            let old: &Tile<T> = slot.as_deref().unwrap_or(T::zeros());
            if (part.y0..part.y1).all(|y| old[place(y)].iter().zip(new(y)).all(|(a, b)| a.same(*b))) {
                continue;
            }
            let pixels = writable(slot);
            for y in part.y0..part.y1 {
                pixels[place(y)].copy_from_slice(new(y));
            }
            drop_if_blank(slot);
        }
    }

    /// The tiles that overlap `region`.
    pub(super) fn tiles_in(&self, region: Region) -> impl Iterator<Item = usize> + use<T> {
        let columns = self.columns;
        let across = region.x0 / TILE..if region.is_empty() { region.x0 / TILE } else { region.x1.div_ceil(TILE) };
        (region.y0 / TILE..region.y1.div_ceil(TILE)).flat_map(move |row| across.clone().map(move |column| row * columns + column))
    }

    /// The tiles that overlap `region` (not empty), in the order of `tiles_in`, to change.
    pub(super) fn slots_in(&mut self, region: Region) -> impl Iterator<Item = &mut Slot<T>> {
        let across = region.x0 / TILE..region.x1.div_ceil(TILE);
        let rows = region.y0 / TILE..region.y1.div_ceil(TILE);
        self.tiles[rows.start * self.columns..rows.end * self.columns].chunks_mut(self.columns).flat_map(move |row| &mut row[across.clone()])
    }

    /// The canvas pixels tile `n` covers.
    pub(super) fn tile_region(&self, n: usize) -> Region {
        let (x, y) = (n % self.columns * TILE, n / self.columns * TILE);
        Region::new(x, y, (x + TILE).min(self.width), (y + TILE).min(self.height))
    }
}

/// A tile's pixels, to change: it's made if it was blank, and copied if it's shared.
pub(super) fn writable<T: Sample>(slot: &mut Slot<T>) -> &mut Tile<T> {
    Arc::make_mut(slot.get_or_insert_with(|| Arc::new(*T::zeros())))
}

pub(super) fn drop_if_blank<T: Sample>(slot: &mut Slot<T>) {
    if slot.as_deref().is_some_and(is_blank) {
        *slot = None;
    }
}

fn is_blank<T: Sample>(tile: &Tile<T>) -> bool {
    tile.iter().all(|v| v.same(T::ZERO))
}

/// Do they hold the very same tile (or both nothing)?
pub(super) fn shared<T>(a: &Slot<T>, b: &Slot<T>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// Pixel `i`, counting row by row.
impl<T: Sample> std::ops::Index<usize> for Plane<T> {
    type Output = T;

    fn index(&self, i: usize) -> &T {
        let (x, y) = (i % self.width, i / self.width);
        let tile: &Tile<T> = self.tiles[y / TILE * self.columns + x / TILE].as_deref().unwrap_or(T::zeros());
        &tile[y % TILE * TILE + x % TILE]
    }
}

impl<T: Sample> PartialEq for Plane<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.width, self.height) == (other.width, other.height) && self.iter().eq(other.iter())
    }
}

/// Against one value per pixel, row by row.
impl<T: Sample> PartialEq<[T]> for Plane<T> {
    fn eq(&self, other: &[T]) -> bool {
        self.iter().eq(other)
    }
}

impl<T: Sample> std::fmt::Debug for Plane<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Plane({} × {}, {} of {} tiles)", self.width, self.height, self.tiles.iter().flatten().count(), self.tiles.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // (Not a multiple of the tile size, so the canvas's edge cuts through tiles.)
    const W: usize = 150;
    const H: usize = 100;

    fn busy() -> Plane<f32> {
        Plane::from_fn(W, H, |x, y| if x < 70 { (y * W + x) as f32 } else { 0.0 })
    }

    #[test]
    fn reads_back_what_was_written() {
        let flat: Vec<f32> = (0..W * H).map(|i| if i % W < 70 { i as f32 } else { 0.0 }).collect();
        let plane = busy();
        assert_eq!(plane, *flat);
        assert_eq!(plane, Plane::from_slice(W, H, &flat));
        assert_eq!(plane.to_vec(), flat);
        assert_eq!((plane.at(69, 99), plane[99 * W + 69], plane.at(70, 99)), (14919.0, 14919.0, 0.0));
        // A box that cuts through tiles, moved somewhere else.
        let from = Region::new(30, 50, 140, 99);
        let mut other = Plane::blank(W, H);
        other.write_region(Region::new(0, 10, 110, 59), &plane.read_region(from));
        assert_eq!(other.read_region(Region::new(0, 10, 110, 59)), plane.read_region(from));
        assert_eq!(other.count(|v| *v != 0.0), 40 * 49, "nothing outside the box");
    }

    #[test]
    fn only_tiles_with_something_on_them_take_memory() {
        let tile = TILE * TILE * 4;
        let mut plane = busy();
        assert_eq!(plane.bytes(), 4 * tile, "the right column is empty");
        assert_eq!(Plane::filled(W, H, 1.0f32).count(|v| *v == 1.0), W * H, "nothing past the edge");
        // Writing nothing makes no tiles, and emptying one frees it.
        plane.write_region(Region::new(130, 0, W, H), &vec![0.0; 20 * H]);
        assert_eq!(plane.bytes(), 4 * tile);
        plane.write_region(Region::new(0, 0, 64, 64), &[0.0; 64 * 64]);
        assert_eq!(plane.bytes(), 3 * tile);
    }

    #[test]
    fn copies_share_tiles_until_one_changes() {
        let before = busy();
        let mut after = before.clone();
        after.write_region(Region::new(0, 0, 10, 10), &before.read_region(Region::new(0, 0, 10, 10)));
        assert!(before.tiles.iter().zip(&after.tiles).all(|(a, b)| shared(a, b)), "the same values change nothing");
        after.write_region(Region::new(5, 5, 6, 6), &[-1.0]);
        assert_eq!((before.at(5, 5), after.at(5, 5)), ((5 * W + 5) as f32, -1.0));
        assert_eq!(before.tiles.iter().zip(&after.tiles).filter(|(a, b)| !shared(a, b)).count(), 1);
    }
}
