//! Watercolor: when a stroke ends, its water settles. Pigment spreads
//! through the water (and bleeds into wet paint the water touches), gathers
//! at the edges of the wash as it "dries", and sinks into the paper's grain.
//!
//! This runs once per stroke, on the stroke's area only, so it's
//! deterministic and one undo step like any other stroke. Afterwards the
//! paper stays wet (the layer's water map) until it dries over time
//! ([`crate::Document::evaporate`]); new water dropped into a half-dry wash
//! makes a backrun (bloom).

use rayon::prelude::*;

use crate::spectral::glaze_srgb;
use crate::tip::hash2;

/// How a watercolor stroke settles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterSettle {
    /// How far pigment spreads and bleeds, and how soft the inside of a wash
    /// becomes, 0..=1.
    pub water: f32,
    /// How much pigment gathers at the edges of the wash, 0..=1.
    pub edges: f32,
    /// How much pigment settles into the paper's valleys, 0..=1.
    pub granulation: f32,
    /// A clear-water stroke (no pigment): it dilutes wet paint, re-wets
    /// dried paint and makes backruns, but leaves no wash edge of its own.
    pub clear_water: bool,
    /// How big the effects are, relative to an 18 px brush: a bigger brush
    /// spreads further, with wider dark edges and bigger blooms, so it looks
    /// the same at any size. 1 = the 18 px brush (and smaller).
    pub scale: f32,
}

impl Default for WaterSettle {
    fn default() -> Self {
        WaterSettle { water: 0.5, edges: 0.5, granulation: 0.3, clear_water: false, scale: 1.0 }
    }
}

impl WaterSettle {
    /// How far (in pixels) the settled paint can reach beyond the stroke.
    pub fn reach(&self) -> usize {
        // The largest diffusion step times a few, rounded up.
        ((8.0 + self.water.clamp(0.0, 1.0) * 56.0) * self.size()).ceil() as usize
    }

    /// The effects' scale (at least 1).
    fn size(&self) -> f32 {
        self.scale.clamp(1.0, 20.0)
    }

    /// `px` (sized for an 18 px brush) at this brush's size.
    fn px(&self, px: f32) -> f32 {
        px * self.size()
    }

    fn iterations(&self) -> usize {
        10 + (self.water.clamp(0.0, 1.0) * 30.0) as usize
    }

    /// The jump size of diffusion step `n`: a mix of short and long steps
    /// spreads pigment a long way in few iterations.
    fn step_size(&self, n: usize) -> usize {
        let max = 2 + (self.water.clamp(0.0, 1.0) * 10.0).round() as usize;
        let step = [1, 3, 6, 2, 9, 1, 4, 12, 2, 7][n % 10].min(max);
        // A big brush takes big steps, but keeps some 1-pixel ones (fine detail).
        if step == 1 { 1 } else { (step as f32 * self.size()).round() as usize }
    }
}

/// The pixels a stroke settles in: a window of `w` x `h` pixels, row by row.
pub struct Window<'a> {
    pub w: usize,
    pub h: usize,
    /// Where the window's top-left pixel is on the painting (the paper's
    /// texture and irregularities belong to the painting, not the stroke).
    pub x0: usize,
    pub y0: usize,
    /// The layer's wet paint (premultiplied RGBA) before the stroke...
    pub before: &'a [[f32; 4]],
    /// ...and after it was painted.
    pub now: &'a [[f32; 4]],
    /// The layer's dried paint underneath (premultiplied RGBA). A wash over
    /// dried paint *glazes* it: like a transparent film of pigment, it tints
    /// what's under it instead of covering it (blue over yellow = green).
    pub dry: &'a [[f32; 4]],
    /// How wet the paper was before the stroke (0 dry ..= 1 soaked)...
    pub before_water: &'a [f32],
    /// ...and after it was painted.
    pub now_water: &'a [f32],
    /// The paper color, seen through thin dried paint.
    pub ground: [f32; 3],
    /// 0..=1 where paint may go (the selection, lock transparency).
    pub allowed: &'a [f32],
}

/// A settled stroke: the window's new wet paint, dried paint (clear water
/// re-wets some of it) and water.
pub struct Settled {
    pub wet: Vec<[f32; 4]>,
    pub dry: Vec<[f32; 4]>,
    pub water: Vec<f32>,
}

/// Old water at or above this is a wet wash (wet-in-wet); between a trace of
/// water and this it's half-dry (where new water makes a backrun).
const WET: f32 = 0.55;

/// Settle a watercolor stroke in `win`. `height(x, y)` is the paper's height
/// in the window (0 valley, 1 peak).
pub fn settle(win: &Window, height: impl Fn(usize, usize) -> f32 + Sync, s: WaterSettle) -> Settled {
    let Window { w, h, x0, y0, before, now, dry, before_water, now_water, ground, allowed } = *win;
    // A pixel's place on the painting, for the paper's fixed irregularities.
    let at = |i: usize| (x0 + i % w, y0 + i / w);
    let n = w * h;
    debug_assert!([before.len(), now.len(), dry.len(), before_water.len(), now_water.len(), allowed.len()].iter().all(|&l| l == n));
    // How much this stroke changed each pixel's pigment, and its water.
    let change: Vec<f32> = (0..n).into_par_iter().map(|i| (0..4).map(|c| (now[i][c] - before[i][c]).abs()).fold(0.0f32, f32::max)).collect();
    let added: Vec<f32> = (0..n).into_par_iter().map(|i| (now_water[i] - before_water[i]).max(0.0) * allowed[i]).collect();
    let most = change.iter().copied().fold(0.0f32, f32::max);
    let most_water = added.iter().copied().fold(0.0f32, f32::max);
    if most <= 0.0 && most_water <= 0.0 {
        return Settled { wet: now.to_vec(), dry: dry.to_vec(), water: now_water.to_vec() };
    }
    // This stroke's water has a crisp edge where the brush wet the paper
    // (a brush's soft rim is wet paper too): the faint outer fringe of the
    // stroke is taken off, so the wash ends in a clean line.
    // On paper that's still wet the stroke adds no water there, so where it
    // laid down paint counts too (otherwise its paint would be taken off as
    // if it were the fringe).
    let fresh: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let by_water = if most_water > 0.0 { smoothstep(0.28 * most_water, 0.4 * most_water, added[i]) } else { 0.0 };
            let by_paint = if most > 0.0 { smoothstep(0.28 * most, 0.4 * most, change[i]) * allowed[i] } else { 0.0 };
            by_water.max(by_paint)
        })
        .collect();
    // Inside that line the paper is evenly wet, so the brush's soft rim is
    // evened out toward the middle of the stroke instead of fading away.
    let mut paint: Vec<[f32; 4]> = (0..n)
        .into_par_iter()
        .map(|i| {
            let d = change[i];
            if fresh[i] <= 0.0 || d <= 0.0 {
                return before[i];
            }
            let lift = (0.8 * most / d).clamp(1.0, 1.8);
            let k = fresh[i] * lift;
            let mut p: [f32; 4] = std::array::from_fn(|c| before[i][c] + (now[i][c] - before[i][c]) * k);
            p[3] = p[3].clamp(0.0, 1.0);
            for c in 0..3 {
                p[c] = p[c].clamp(0.0, p[3]);
            }
            p
        })
        .collect();

    // Clear water on dried paint re-wets some of it, so it can move again.
    // The split keeps the look: k·D over D(1 − k)/(1 − k·Da) shows D.
    let mut dry_out = dry.to_vec();
    paint.par_iter_mut().zip(dry_out.par_iter_mut()).enumerate().for_each(|(i, (p, d))| {
        let clear = 1.0 - (change[i] * 6.0).min(1.0);
        let k = 0.6 * fresh[i] * clear;
        let da = d[3];
        if k <= 0.0 || da <= 0.0 || p[3] > 0.01 {
            return;
        }
        let rest = (1.0 - k) / (1.0 - k * da).max(1e-6);
        *p = std::array::from_fn(|c| p[c] + d[c] * k);
        *d = d.map(|c| c * rest);
    });

    // The paper's state before the stroke: wet (bleeds), half-dry (blooms),
    // or dry. The edge of a bloom is ragged (cauliflower-like), so how easily
    // water gets through half-dry paper varies from place to place.
    let wet_old: Vec<f32> = before_water.par_iter().map(|&b| smoothstep(0.02, 0.06, b)).collect();
    let half: Vec<f32> = before_water.par_iter().map(|&b| smoothstep(0.02, 0.08, b) * (1.0 - smoothstep(WET - 0.1, WET + 0.1, b))).collect();
    let damp: Vec<f32> = (0..n)
        .into_par_iter()
        .map(|i| {
            let (px, py) = at(i);
            let ragged = 1.0 - half[i] * (1.0 - (0.15 + 0.85 * value_noise(px, py, s.px(7.0))));
            fresh[i].max(wet_old[i] * ragged) * allowed[i]
        })
        .collect();

    // The new water spreads through damp paper and carries pigment.
    // Clear water dropped into a wet wash dilutes it: the pigment under it
    // thins out (and the spreading below softens the light patch it leaves).
    let clear_stroke = s.clear_water || most <= 0.05;
    if clear_stroke {
        paint.par_iter_mut().enumerate().for_each(|(i, p)| {
            let k = 1.0 - 0.45 * fresh[i] * wet_old[i] * (1.0 - half[i]);
            if k < 1.0 {
                *p = p.map(|c| c * k);
            }
        });
    }
    let mut water = fresh.clone();
    let mut next_water = water.clone();
    let mut next_paint = paint.clone();
    let rate = 0.2;
    // Only rows with damp paper change; the rest are copied once and left alone.
    let damp_rows: Vec<bool> = damp.par_chunks(w).map(|row| row.iter().any(|&d| d > 0.0)).collect();
    for it in 0..s.iterations() {
        let step = s.step_size(it);
        let half_step = step / 2;
        // How easily paint passes from i to its neighbor j: both must be damp,
        // and so must the pixel between them (a long step can't jump a dry gap).
        let link = |i: usize, j: usize, mid: usize| damp[i].min(damp[j]).min(damp[mid]);
        let (prev_water, prev_paint) = (&water, &paint);
        let half = &half;
        next_water.par_chunks_mut(w).zip(next_paint.par_chunks_mut(w)).enumerate().for_each(|(y, (row_water, row_paint))| {
            if !damp_rows[y] {
                return;
            }
            for x in 0..w {
                let i = y * w + x;
                let (wi, pi) = (prev_water[i], prev_paint[i]);
                if damp[i] <= 0.0 {
                    row_water[x] = wi;
                    row_paint[x] = pi;
                    continue;
                }
                let mut dw = 0.0;
                let mut dp = [0.0f32; 4];
                let mut visit = |j: usize, mid: usize| {
                    let k = link(i, j, mid);
                    if k <= 0.0 {
                        return;
                    }
                    let wj = prev_water[j];
                    dw += k * (wj - wi);
                    // In half-dry paper the pigment has partly settled: it mixes less
                    // (the water pushes it out into a bloom instead, below).
                    let flow = k * wi.max(wj) * (1.0 - 0.5 * half[i].max(half[j]));
                    let pj = prev_paint[j];
                    if flow > 0.0 {
                        for c in 0..4 {
                            dp[c] += flow * (pj[c] - pi[c]);
                        }
                    }
                };
                if x >= step {
                    visit(i - step, i - half_step);
                }
                if x + step < w {
                    visit(i + step, i + half_step);
                }
                if y >= step {
                    visit(i - step * w, i - half_step * w);
                }
                if y + step < h {
                    visit(i + step * w, i + half_step * w);
                }
                row_water[x] = wi + rate * dw;
                row_paint[x] = std::array::from_fn(|c| (pi[c] + rate * dp[c]).max(0.0));
            }
        });
        std::mem::swap(&mut water, &mut next_water);
        std::mem::swap(&mut paint, &mut next_paint);
    }

    // Backrun: new water that reaches half-dry paper floods out into it,
    // pushing the half-settled pigment ahead of it: a pale bloom with a dark,
    // ragged (cauliflower) rim where it stops.
    let bloom = bloom_distance(&fresh, &half, allowed, (w, h), (x0, y0), s);
    if let Some((dist, radius)) = bloom {
        paint.par_iter_mut().enumerate().for_each(|(i, p)| {
            let d = dist[i];
            if d >= radius || half[i] <= 0.0 {
                return;
            }
            let t = d / radius;
            // Paler inside, a darker band that builds up toward the rim.
            let rim = smoothstep(0.5, 0.93, t) * (1.0 - smoothstep(0.95, 1.0, t));
            let k = 1.0 + half[i] * (0.75 * rim * rim - 0.35 * (1.0 - t).sqrt() * (1.0 - rim));
            let mut q = p.map(|c| c * k.max(0.0));
            if q[3] > 1.0 {
                let a = q[3];
                q = q.map(|c| c / a);
            }
            *p = q;
        });
        // The flood wets the paper again.
        for (i, &d) in dist.iter().enumerate() {
            if d < radius {
                water[i] = water[i].max(WET * (1.0 - d / radius) * half[i]);
            }
        }
    }

    // Edges: pigment gathers where the wash meets dry paper. The wash's
    // shape (wet paint the water reached), minus a blurred copy of it, is
    // high just inside its edge.
    // (The wash is all the wet paper with paint on it, including washes that
    // were already wet: strokes laid into a wet wash merge with it, so their
    // own edges inside it don't darken.)
    let wash: Vec<f32> = (0..n).into_par_iter().map(|i| if (water[i] > 0.02 || wet_old[i] > 0.5) && paint[i][3] > 0.01 { 1.0 } else { 0.0 }).collect();
    let blurred = box_blur(&wash, w, h, s.px(7.0).round() as usize);
    // (Clear water brings no pigment: no new wash edge, nothing new to granulate.)
    let brings_pigment = !clear_stroke;
    // Mottling: paper doesn't take water evenly, so a wash dries a little
    // blotchy, more so the wetter it was (big soft patches plus smaller ones).
    let mottle = 0.22 * (0.4 + 0.6 * s.water.clamp(0.0, 1.0));
    paint.par_iter_mut().enumerate().for_each(|(i, p)| {
        if !brings_pigment || water[i] <= 0.02 || p[3] <= 0.0 {
            return;
        }
        let (x, y) = (i % w, i / w);
        let (px, py) = at(i);
        let edge = ((wash[i] - blurred[i]) * 2.0).clamp(0.0, 1.0);
        let mut k = 1.0 + s.edges * (1.1 * edge - 0.1);
        let blotch = 0.65 * value_noise(px, py, s.px(28.0)) + 0.35 * value_noise(px + 7919, py + 104_729, s.px(9.0)) - 0.5;
        k *= 1.0 + 2.0 * mottle * blotch;
        if s.granulation > 0.0 {
            // Pigment sinks into the paper's valleys, and clumps a little.
            let valley = 1.0 - height(x, y).clamp(0.0, 1.0);
            let clump = (hash2(px as u32, py as u32) & 0xffff) as f32 / 65535.0 - 0.5;
            k *= 1.0 + s.granulation * (1.4 * valley + 0.35 * clump);
        }
        let k = k.max(0.0) * water[i].min(1.0) + (1.0 - water[i].min(1.0));
        let mut q = p.map(|c| c * k);
        if q[3] > 1.0 {
            let a = q[3];
            q = q.map(|c| c / a);
        }
        for c in 0..3 {
            q[c] = q[c].min(q[3]);
        }
        *p = q;
    });

    // Glazing: where the new wash lies over dried paint (and not over wet
    // paint, which it mixed with instead), it filters the color underneath
    // like a transparent film (see [`glaze_srgb`]). The wash's own color is
    // chosen so that, shown as wet over dry, it looks like that glaze.
    paint.par_iter_mut().enumerate().for_each(|(i, p)| {
        let (a, d) = (p[3], dry_out[i]);
        let da = d[3];
        if a <= 0.001 || da <= 0.0 || water[i] <= 0.02 {
            return;
        }
        // (Thin dried paint is handled by seeing the paper through it below;
        // this only fades the glaze out where there's next to no paint.)
        // (Only pigment this stroke brought glazes; re-wetted paint is the paint underneath.)
        let brought = (change[i] * 6.0).min(1.0);
        let glaze = brought * (da * 8.0).min(1.0) * (1.0 - (before[i][3] * 3.0).min(1.0)) * (1.0 - wet_old[i]) * water[i].min(1.0);
        if glaze <= 0.0 {
            return;
        }
        let a = a.min(1.0);
        let wash: [f32; 3] = std::array::from_fn(|c| (p[c] / a).clamp(0.0, 1.0));
        // What's seen under the wash: the dried paint over the paper.
        let da1 = da.min(1.0);
        let under: [f32; 3] = std::array::from_fn(|c| (d[c] + ground[c] * (1.0 - da1)).clamp(0.0, 1.0));
        let target = glaze_srgb(under, wash, a);
        // Shown as wet over dry: own·k + under·(1 − k) = target. A glaze can
        // be darker than a wash of strength `a` could show, so the wet paint
        // gets just enough opacity `k` for its own color to stay in range.
        let k = (0..3).map(|c| if under[c] > 0.0 { 1.0 - target[c] / under[c] } else { 0.0 }).fold(a, f32::max).clamp(a, 1.0);
        let glazed: [f32; 4] = {
            let own: [f32; 3] = std::array::from_fn(|c| ((target[c] - under[c] * (1.0 - k)) / k).clamp(0.0, 1.0));
            [own[0] * k, own[1] * k, own[2] * k, k]
        };
        let original = *p;
        *p = std::array::from_fn(|c| original[c] + (glazed[c] - original[c]) * glaze);
    });

    // The paper stays as wet as the new water left it (it dries later).
    let water_out = (0..n).into_par_iter().map(|i| before_water[i].max(fresh[i].max(water[i]).min(1.0) * allowed[i])).collect();
    Settled { wet: paint, dry: dry_out, water: water_out }
}

/// How far (in pixels, along a ragged path) a backrun spreads from the new
/// water into half-dry paper, per pixel, and how far it can go at most.
/// None when the stroke touches no half-dry paper.
fn bloom_distance(fresh: &[f32], half: &[f32], allowed: &[f32], (w, h): (usize, usize), (x0, y0): (usize, usize), s: WaterSettle) -> Option<(Vec<f32>, f32)> {
    let n = w * h;
    let seeded = (0..n).any(|i| fresh[i] > 0.5 && half[i] > 0.1);
    if !seeded {
        return None;
    }
    let radius = s.px(14.0 + 34.0 * s.water.clamp(0.0, 1.0));
    // The cost of crossing a pixel: cheap where the noise is high, so the
    // front runs ahead there and lags elsewhere (the cauliflower edge).
    let cost: Vec<f32> = (0..n)
        .map(|i| if half[i] > 0.05 && allowed[i] > 0.0 { 1.0 / (0.35 + 0.65 * value_noise(x0 + i % w, y0 + i / w, s.px(5.0))) } else { f32::INFINITY })
        .collect();
    let mut dist: Vec<f32> = (0..n).map(|i| if fresh[i] > 0.5 { 0.0 } else { f32::INFINITY }).collect();
    // Two-pass chamfer distance (forward, then backward), twice for a better path.
    let diag = std::f32::consts::SQRT_2;
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let c = cost[i];
                if !c.is_finite() {
                    continue;
                }
                let mut best = dist[i];
                if x > 0 {
                    best = best.min(dist[i - 1] + c);
                }
                if y > 0 {
                    best = best.min(dist[i - w] + c);
                    if x > 0 {
                        best = best.min(dist[i - w - 1] + c * diag);
                    }
                    if x + 1 < w {
                        best = best.min(dist[i - w + 1] + c * diag);
                    }
                }
                dist[i] = best;
            }
        }
        for y in (0..h).rev() {
            for x in (0..w).rev() {
                let i = y * w + x;
                let c = cost[i];
                if !c.is_finite() {
                    continue;
                }
                let mut best = dist[i];
                if x + 1 < w {
                    best = best.min(dist[i + 1] + c);
                }
                if y + 1 < h {
                    best = best.min(dist[i + w] + c);
                    if x + 1 < w {
                        best = best.min(dist[i + w + 1] + c * diag);
                    }
                    if x > 0 {
                        best = best.min(dist[i + w - 1] + c * diag);
                    }
                }
                dist[i] = best;
            }
        }
    }
    Some((dist, radius))
}

/// Smooth random values 0..=1 that change over about `scale` pixels
/// (the same for the same pixel every time).
fn value_noise(x: usize, y: usize, scale: f32) -> f32 {
    let (fx, fy) = (x as f32 / scale, y as f32 / scale);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let corner = |dx: u32, dy: u32| (hash2(x0 as u32 + dx, (y0 as u32 + dy).wrapping_mul(7919)) & 0xffff) as f32 / 65535.0;
    let (sx, sy) = (tx * tx * (3.0 - 2.0 * tx), ty * ty * (3.0 - 2.0 * ty));
    let top = corner(0, 0) + (corner(1, 0) - corner(0, 0)) * sx;
    let bottom = corner(0, 1) + (corner(1, 1) - corner(0, 1)) * sx;
    top + (bottom - top) * sy
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A box blur of radius `r` (two passes, rows then columns).
fn box_blur(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    let pass = |src: &[f32], horizontal: bool| -> Vec<f32> {
        let mut out = vec![0.0f32; w * h];
        let (outer, inner) = if horizontal { (h, w) } else { (w, h) };
        let at = |o: usize, k: usize| if horizontal { o * w + k } else { k * w + o };
        for o in 0..outer {
            let mut sum = 0.0;
            let mut count = 0usize;
            // Running window [k - r, k + r].
            for k in 0..r.min(inner) {
                sum += src[at(o, k)];
                count += 1;
            }
            for k in 0..inner {
                if k + r < inner {
                    sum += src[at(o, k + r)];
                    count += 1;
                }
                if k > r {
                    sum -= src[at(o, k - r - 1)];
                    count -= 1;
                }
                out[at(o, k)] = sum / count as f32;
            }
        }
        out
    };
    pass(&pass(src, true), false)
}
