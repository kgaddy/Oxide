//! Color noise: a brush shifts its own color a little as it paints (hue,
//! saturation and lightness), once per stroke, per bristle or per stamp, so
//! strokes don't look like flat digital color.
//!
//! The shift is made in OKLCH (a perceptual space: a lightness step looks
//! the same size for every hue) and goes both ways around the picked color,
//! or only one way for each part ([`NoiseDir`]).
//! It's drawn from a seed, so the same stroke always gets the same colors.

use crate::Color;

/// How often a brush with [`ColorNoise`] draws a new color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseMode {
    /// One new color for each stroke (every brush).
    #[default]
    Stroke,
    /// Each hair of a bristle brush gets its own color (bristle brushes only).
    Bristle,
    /// Each dab gets its own color (stamped tips only).
    Stamp,
}

impl NoiseMode {
    pub const ALL: [NoiseMode; 3] = [NoiseMode::Stroke, NoiseMode::Bristle, NoiseMode::Stamp];

    pub fn label(self) -> &'static str {
        match self {
            NoiseMode::Stroke => "Per stroke",
            NoiseMode::Bristle => "Per bristle",
            NoiseMode::Stamp => "Per stamp",
        }
    }

    /// The name used by `set_brush` and in files.
    pub fn key(self) -> &'static str {
        match self {
            NoiseMode::Stroke => "stroke",
            NoiseMode::Bristle => "bristle",
            NoiseMode::Stamp => "stamp",
        }
    }

    pub fn from_key(key: &str) -> Option<NoiseMode> {
        NoiseMode::ALL.into_iter().find(|m| m.key() == key)
    }

    /// Does this mode do anything for a brush with (or without) bristles?
    pub fn fits(self, bristles: bool) -> bool {
        match self {
            NoiseMode::Stroke => true,
            NoiseMode::Bristle => bristles,
            NoiseMode::Stamp => !bristles,
        }
    }
}

/// Which way one part of the color (hue, saturation or lightness) may move.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoiseDir {
    /// Either way around the picked color.
    #[default]
    Both,
    /// Only up: more hue angle (red → yellow → green → blue), more colorful, lighter.
    Up,
    /// Only down: the other way round the wheel, duller, darker.
    Down,
}

impl NoiseDir {
    pub const ALL: [NoiseDir; 3] = [NoiseDir::Both, NoiseDir::Up, NoiseDir::Down];

    /// The name used in files and by `set_brush`.
    pub fn key(self) -> &'static str {
        match self {
            NoiseDir::Both => "both",
            NoiseDir::Up => "up",
            NoiseDir::Down => "down",
        }
    }

    /// Also takes the friendly names: forward / back (hue), richer / duller
    /// (saturation), lighter / darker (lightness).
    pub fn from_key(key: &str) -> Option<NoiseDir> {
        match key.trim().to_ascii_lowercase().as_str() {
            "both" => Some(NoiseDir::Both),
            "up" | "forward" | "richer" | "lighter" => Some(NoiseDir::Up),
            "down" | "back" | "duller" | "darker" => Some(NoiseDir::Down),
            _ => None,
        }
    }

    /// A random amount for this direction from `u` in 0..1: −1..1, 0..1 or −1..0.
    fn amount(self, u: f32) -> f32 {
        match self {
            NoiseDir::Both => 2.0 * u - 1.0,
            NoiseDir::Up => u,
            NoiseDir::Down => -u,
        }
    }
}

/// How much a brush varies its color, and how often.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ColorNoise {
    pub enabled: bool,
    pub mode: NoiseMode,
    /// 0..=1: up to half a turn round the color wheel either way at 1.
    pub hue: f32,
    /// 0..=1: from grey to twice as colorful at 1.
    pub saturation: f32,
    /// 0..=1: lighter and darker, up to about a third of the way to white or black at 1.
    pub lightness: f32,
    /// Which way each may move (missing in older files: both ways).
    #[serde(skip_serializing_if = "is_both")]
    pub hue_dir: NoiseDir,
    #[serde(skip_serializing_if = "is_both")]
    pub saturation_dir: NoiseDir,
    #[serde(skip_serializing_if = "is_both")]
    pub lightness_dir: NoiseDir,
}

fn is_both(d: &NoiseDir) -> bool {
    *d == NoiseDir::Both
}

/// How far the hue turns at full strength (degrees, either way).
const HUE_RANGE: f32 = 180.0;
/// How far OKLab lightness (0..=1) moves at full strength, either way.
const LIGHTNESS_RANGE: f32 = 0.35;

impl ColorNoise {
    /// Is it on, with something to vary?
    pub fn is_active(&self) -> bool {
        self.enabled && (self.hue > 0.0 || self.saturation > 0.0 || self.lightness > 0.0)
    }

    /// Is it on in `mode`, for a brush with (or without) bristles?
    pub fn active_in(&self, mode: NoiseMode, bristles: bool) -> bool {
        self.is_active() && self.mode == mode && mode.fits(bristles)
    }

    /// `color` shifted at random (from `seed`); alpha is kept.
    pub fn shift(&self, color: Color, seed: u32) -> Color {
        let r = |n: u32, dir: NoiseDir| dir.amount(unit(crate::tip::hash(seed ^ n.wrapping_mul(0x2545_f491))));
        let (l, c, h) = oklch(color);
        let l = (l + r(1, self.lightness_dir) * self.lightness.clamp(0.0, 1.0) * LIGHTNESS_RANGE).clamp(0.0, 1.0);
        let c = (c * (1.0 + r(2, self.saturation_dir) * self.saturation.clamp(0.0, 1.0))).max(0.0);
        let h = h + (r(3, self.hue_dir) * self.hue.clamp(0.0, 1.0) * HUE_RANGE).to_radians();
        Color { a: color.a, ..from_oklch(l, c, h) }
    }
}

fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// sRGB → OKLCH (lightness 0..=1, chroma, hue in radians).
fn oklch(color: Color) -> (f32, f32, f32) {
    let (r, g, b) = (to_linear(color.r.clamp(0.0, 1.0)), to_linear(color.g.clamp(0.0, 1.0)), to_linear(color.b.clamp(0.0, 1.0)));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let ll = 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s;
    let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    (ll, (a * a + bb * bb).sqrt(), bb.atan2(a))
}

/// OKLab → linear sRGB (may be out of gamut).
fn oklab_linear(l: f32, a: f32, b: f32) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
}

/// OKLCH → sRGB. A color the screen can't show keeps its hue and lightness
/// and loses chroma until it fits.
fn from_oklch(l: f32, c: f32, h: f32) -> Color {
    let (sin, cos) = h.sin_cos();
    let fits = |c: f32| oklab_linear(l, c * cos, c * sin).iter().all(|v| (-1e-4..=1.0 + 1e-4).contains(v));
    let mut c = c;
    if !fits(c) {
        let (mut lo, mut hi) = (0.0, c);
        for _ in 0..12 {
            let mid = 0.5 * (lo + hi);
            if fits(mid) { lo = mid } else { hi = mid }
        }
        c = lo;
    }
    let [r, g, b] = oklab_linear(l, c * cos, c * sin);
    Color::rgb(to_srgb(r.clamp(0.0, 1.0)), to_srgb(g.clamp(0.0, 1.0)), to_srgb(b.clamp(0.0, 1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Color, b: Color) -> bool {
        (a.r - b.r).abs() < 0.002 && (a.g - b.g).abs() < 0.002 && (a.b - b.b).abs() < 0.002
    }

    #[test]
    fn oklch_round_trips() {
        for c in [Color::rgb(0.31, 0.45, 0.16), Color::rgb(0.9, 0.1, 0.4), Color::WHITE, Color::BLACK, Color::rgb(0.2, 0.5, 0.9)] {
            let (l, ch, h) = oklch(c);
            assert!(close(from_oklch(l, ch, h), c), "{c:?}");
        }
    }

    #[test]
    fn no_strength_no_change() {
        let noise = ColorNoise { enabled: true, ..ColorNoise::default() };
        let green = Color::rgb(0.31, 0.45, 0.16);
        assert!(!noise.is_active());
        assert!(close(noise.shift(green, 7), green));
    }

    #[test]
    fn same_seed_same_color_and_seeds_differ() {
        let noise = ColorNoise { enabled: true, hue: 0.3, lightness: 0.5, ..ColorNoise::default() };
        let green = Color::rgb(0.31, 0.45, 0.16);
        assert_eq!(noise.shift(green, 42), noise.shift(green, 42));
        let colors: Vec<Color> = (0..20).map(|s| noise.shift(green, s)).collect();
        assert!(colors.windows(2).any(|w| !close(w[0], w[1])));
    }

    #[test]
    fn lightness_goes_both_ways() {
        let noise = ColorNoise { enabled: true, lightness: 0.6, ..ColorNoise::default() };
        let grey = Color::rgb(0.5, 0.5, 0.5);
        let (l0, _, _) = oklch(grey);
        let ls: Vec<f32> = (0..200).map(|s| oklch(noise.shift(grey, s)).0).collect();
        assert!(ls.iter().any(|&l| l > l0 + 0.1) && ls.iter().any(|&l| l < l0 - 0.1));
        // Lightness only: a grey stays grey.
        assert!((0..50).all(|s| oklch(noise.shift(grey, s)).1 < 0.01));
    }

    #[test]
    fn one_way_directions() {
        let grey = Color::rgb(0.5, 0.5, 0.5);
        let (l0, _, _) = oklch(grey);
        let lighter = ColorNoise { enabled: true, lightness: 0.6, lightness_dir: NoiseDir::Up, ..ColorNoise::default() };
        let darker = ColorNoise { lightness_dir: NoiseDir::Down, ..lighter };
        assert!((0..200).all(|s| oklch(lighter.shift(grey, s)).0 >= l0 - 1e-4));
        assert!((0..200).all(|s| oklch(darker.shift(grey, s)).0 <= l0 + 1e-4));
        assert!((0..200).any(|s| oklch(darker.shift(grey, s)).0 < l0 - 0.1));
        // A mid, dull green has room to get richer.
        let green = Color::rgb(0.4, 0.5, 0.35);
        let (_, c0, _) = oklch(green);
        let duller = ColorNoise { enabled: true, saturation: 0.8, saturation_dir: NoiseDir::Down, ..ColorNoise::default() };
        let richer = ColorNoise { saturation_dir: NoiseDir::Up, ..duller };
        assert!((0..200).all(|s| oklch(duller.shift(green, s)).1 <= c0 + 1e-3));
        assert!((0..200).all(|s| oklch(richer.shift(green, s)).1 >= c0 - 1e-3));
        assert!((0..200).any(|s| oklch(richer.shift(green, s)).1 > c0 * 1.3));
    }

    #[test]
    fn direction_keys() {
        for d in NoiseDir::ALL {
            assert_eq!(NoiseDir::from_key(d.key()), Some(d));
        }
        assert_eq!(NoiseDir::from_key("Darker"), Some(NoiseDir::Down));
        assert_eq!(NoiseDir::from_key("richer"), Some(NoiseDir::Up));
        assert_eq!(NoiseDir::from_key("sideways"), None);
    }

    #[test]
    fn hue_only_keeps_lightness() {
        let noise = ColorNoise { enabled: true, hue: 1.0, ..ColorNoise::default() };
        let red = Color::rgb(0.8, 0.2, 0.2);
        let (l0, _, h0) = oklch(red);
        let mut turned = false;
        for s in 0..50 {
            let (l, _, h) = oklch(noise.shift(red, s));
            assert!((l - l0).abs() < 0.01);
            turned |= (h - h0).abs() > 0.5;
        }
        assert!(turned);
    }

    #[test]
    fn modes_fit_their_brushes() {
        let noise = ColorNoise { enabled: true, hue: 0.2, mode: NoiseMode::Bristle, ..ColorNoise::default() };
        assert!(noise.active_in(NoiseMode::Bristle, true));
        assert!(!noise.active_in(NoiseMode::Bristle, false));
        assert!(!noise.active_in(NoiseMode::Stroke, true));
        assert!(NoiseMode::Stroke.fits(true) && NoiseMode::Stroke.fits(false));
        assert!(!NoiseMode::Stamp.fits(true));
        assert_eq!(NoiseMode::from_key("stamp"), Some(NoiseMode::Stamp));
    }

    use crate::{Bristles, Brush, Canvas, DabMode, Stroke};

    /// Paint a horizontal stroke at height `y` and return the colors along its middle line.
    fn stroke_colors(canvas: &mut Canvas, brush: &Brush, y: f32) -> Vec<Color> {
        let mut stroke = Stroke::begin(canvas, brush, DabMode::Paint, 20.0, y);
        stroke.line_to(canvas, brush, 380.0, y);
        stroke.finish(canvas, brush);
        (40..360).step_by(8).filter_map(|x| canvas.pixel(x, y as usize)).filter(|c| c.a > 0.9).collect()
    }

    fn spread(colors: &[Color]) -> f32 {
        let lum = |c: &Color| 0.3 * c.r + 0.6 * c.g + 0.1 * c.b;
        let (lo, hi) = colors.iter().map(lum).fold((f32::MAX, f32::MIN), |(lo, hi), l| (lo.min(l), hi.max(l)));
        hi - lo
    }

    fn noisy(mode: NoiseMode) -> Brush {
        Brush {
            radius: 8.0,
            hardness: 1.0,
            color: Color::rgb(0.31, 0.5, 0.2),
            color_noise: ColorNoise { enabled: true, mode, hue: 0.2, saturation: 0.0, lightness: 0.8, ..ColorNoise::default() },
            ..Brush::default()
        }
    }

    #[test]
    fn per_stroke_gives_each_stroke_its_own_flat_color() {
        let mut canvas = Canvas::new(400, 200, Color::TRANSPARENT);
        let brush = noisy(NoiseMode::Stroke);
        let firsts: Vec<Color> = [20.0, 60.0, 100.0, 140.0, 180.0]
            .into_iter()
            .map(|y| {
                let colors = stroke_colors(&mut canvas, &brush, y);
                assert!(spread(&colors) < 0.01, "one color along a stroke");
                colors[0]
            })
            .collect();
        assert!(spread(&firsts) > 0.05, "strokes differ: {firsts:?}");
        // The same stroke again paints the same color.
        let mut again = Canvas::new(400, 200, Color::TRANSPARENT);
        assert!(close(stroke_colors(&mut again, &brush, 20.0)[0], firsts[0]));
    }

    #[test]
    fn per_stamp_varies_inside_the_stroke_wet_and_dry() {
        for wet in [false, true] {
            let mut canvas = Canvas::new(400, 40, Color::TRANSPARENT);
            let brush = Brush { spacing: 0.6, wet_medium: wet, oiliness: if wet { 0.3 } else { 0.0 }, ..noisy(NoiseMode::Stamp) };
            let colors = stroke_colors(&mut canvas, &brush, 20.0);
            assert!(spread(&colors) > 0.05, "dabs differ (wet: {wet})");
        }
    }

    #[test]
    fn per_bristle_varies_the_hairs() {
        let mut canvas = Canvas::new(400, 60, Color::TRANSPARENT);
        let brush = Brush { radius: 20.0, bristles: Some(Bristles { count: 60, ..Bristles::default() }), wet_medium: true, ..noisy(NoiseMode::Bristle) };
        let mut stroke = Stroke::begin(&mut canvas, &brush, DabMode::Paint, 20.0, 30.0);
        stroke.line_to(&mut canvas, &brush, 380.0, 30.0);
        stroke.finish(&mut canvas, &brush);
        let across: Vec<Color> = (14..46).filter_map(|y| canvas.pixel(200, y)).filter(|c| c.a > 0.9).collect();
        assert!(spread(&across) > 0.05, "streaks of different shades across the stroke");
    }

    #[test]
    fn off_for_modes_that_dont_fit_and_for_multicolor() {
        let mut canvas = Canvas::new(400, 120, Color::TRANSPARENT);
        // Per bristle on a stamped tip does nothing.
        let colors = stroke_colors(&mut canvas, &Brush { spacing: 0.6, ..noisy(NoiseMode::Bristle) }, 20.0);
        assert!(close(colors[0], Color::rgb(0.31, 0.5, 0.2)) && spread(&colors) < 0.01);
        // A MultiColored brush keeps its colors.
        let multi = Brush { colors: vec![Color::rgb(0.31, 0.5, 0.2), Color::rgb(0.31, 0.5, 0.2)], ..noisy(NoiseMode::Stroke) };
        assert!(!multi.noise_in(NoiseMode::Stroke));
        // Turned off: plain color.
        let off = Brush { color_noise: ColorNoise { enabled: false, ..noisy(NoiseMode::Stroke).color_noise }, ..noisy(NoiseMode::Stroke) };
        assert!(close(stroke_colors(&mut canvas, &off, 80.0)[0], Color::rgb(0.31, 0.5, 0.2)));
    }
}
