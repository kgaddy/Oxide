use crate::Color;
use crate::paint::Mixing;

/// How the brush tip turns while you paint (rotation modes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Rotation {
    /// The tip keeps its angle (e.g. a calligraphy nib).
    #[default]
    None,
    /// The tip turns to follow the direction of the stroke (e.g. a flat brush).
    FollowStroke,
    /// The tip turns toward the direction the pen is tilted.
    PenTilt,
    /// The tip turns with the pen's barrel rotation (needs a pen that reports it).
    PenRotation,
}

impl Rotation {
    pub const ALL: [Rotation; 4] = [Rotation::None, Rotation::FollowStroke, Rotation::PenTilt, Rotation::PenRotation];

    pub fn label(self) -> &'static str {
        match self {
            Rotation::None => "None",
            Rotation::FollowStroke => "Follow stroke",
            Rotation::PenTilt => "Pen tilt",
            Rotation::PenRotation => "Pen rotation",
        }
    }

    /// Does this mode use pen data (and act like `None` with a mouse)?
    pub fn needs_pen(self) -> bool {
        matches!(self, Rotation::PenTilt | Rotation::PenRotation)
    }
}

/// Which ends of a stroke the [taper](Brush::taper) points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TaperEnds {
    /// Both ends come to a point (an engraved line).
    #[default]
    Both,
    /// Starts at a point and ends at full size.
    Start,
    /// Starts at full size and ends at a point.
    End,
}

impl TaperEnds {
    pub fn tapers_start(self) -> bool {
        matches!(self, TaperEnds::Both | TaperEnds::Start)
    }

    pub fn tapers_end(self) -> bool {
        matches!(self, TaperEnds::Both | TaperEnds::End)
    }
}

/// How a wet brush treats the paint already on the canvas (paint modes
/// for oils & acrylics). Pressure matters: with a mouse it's 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum PaintMode {
    /// Lay the color down without mixing it with what's on the canvas.
    Paint,
    /// Firm pressure paints; light pressure mixes with the wet paint underneath.
    #[default]
    PaintMix,
    /// Firm pressure paints; light pressure only blends (no fresh paint).
    PaintBlend,
    /// No paint of its own: light pressure blends softly, firm pressure smudges.
    Blend,
}

impl PaintMode {
    pub const ALL: [PaintMode; 4] = [PaintMode::Paint, PaintMode::PaintMix, PaintMode::PaintBlend, PaintMode::Blend];

    pub fn label(self) -> &'static str {
        match self {
            PaintMode::Paint => "Paint",
            PaintMode::PaintMix => "Paint & Mix",
            PaintMode::PaintBlend => "Paint & Blend",
            PaintMode::Blend => "Blend",
        }
    }
}

/// A bristle brush: the tip is made of separate hairs instead of one
/// stamped shape. Each bristle lags the brush,
/// carries its own paint, runs dry on its own, and leaves its own ridge.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Bristles {
    /// How many hairs (4–300).
    pub count: u32,
    /// How thick each hair is, 0..=1: 0 = thin hairs with gaps between their
    /// lines (scratchy dry brush), 0.5 = solid with fine streaks, 1 = fat hairs.
    pub thickness: f32,
    /// How much the hairs splay apart under pressure, 0..=1.
    pub spread: f32,
    /// 1 = stiff hairs that follow the brush exactly; low = soft hairs that
    /// lag and fan out on curves.
    pub stiffness: f32,
}

impl Default for Bristles {
    fn default() -> Self {
        Bristles { count: 48, thickness: 0.5, spread: 0.5, stiffness: 0.6 }
    }
}

/// Settings for a brush tip.
#[derive(Clone, Debug, PartialEq)]
pub struct Brush {
    pub color: Color,
    /// Radius in canvas pixels (along the tip's long axis).
    pub radius: f32,
    /// 0.0 = very soft, fuzzy edge; 1.0 = crisp, hard edge.
    pub hardness: f32,
    /// How strongly each dab covers what's underneath (0..=1).
    pub opacity: f32,
    /// Distance between dabs, as a fraction of the diameter.
    /// Smaller = smoother strokes but more work.
    pub spacing: f32,
    /// 1.0 = round tip; smaller = flatter ellipse, like a chisel or
    /// calligraphy nib.
    pub roundness: f32,
    /// Rotation of the tip in degrees (only visible when roundness < 1).
    /// With [`Rotation::FollowStroke`], this is relative to the stroke:
    /// 0 = broad side across the stroke (a wide mark), 90 = edge-on (thin).
    pub angle: f32,
    /// How the tip turns while painting.
    pub rotation: Rotation,
    /// How much paint the brush lays down (0..=1).
    pub loading: f32,
    /// Always paint wet (oils & acrylics), even with settings that would
    /// otherwise count as a dry brush.
    pub wet_medium: bool,
    /// How the brush treats paint already on the canvas (wet brushes only).
    pub paint_mode: PaintMode,
    /// How much the brush picks up and drags the paint already on the
    /// canvas (0..=1). 0 = plain paint; higher = wet, blending, oily paint.
    pub oiliness: f32,
    /// Ragged, grainy edges instead of a perfect outline (0..=1).
    pub roughness: f32,
    /// Bristle streaks running along the stroke (0..=1).
    pub streaks: f32,
    /// How much the end of a stroke thins, fades, and breaks up when the
    /// brush lifts off the canvas (0..=1).
    pub lift_off: f32,
    /// Both ends of every stroke come to a clean point, like an engraved line
    /// (0..=1; 1 = the longest taper). Unlike lift-off it doesn't fade or break up.
    pub taper: f32,
    /// Which ends the taper points.
    pub taper_ends: TaperEnds,
    /// How much the ends of a stroke break up into dry, streaky bristle marks
    /// (0..=1; 0 = clean ends), over the taper if there is one, or a few
    /// brush widths if not. The [taper ends](Brush::taper_ends) setting picks the ends.
    pub rough_ends: f32,
    /// Pick up dry paint as well as wet (the Smudge tool works on dry paint).
    pub pickup_dry: bool,
    /// How much pen pressure controls the size (0 = not at all, 1 = a light
    /// touch makes a tiny mark).
    pub size_pressure: f32,
    /// How much pen pressure controls the opacity.
    pub opacity_pressure: f32,
    /// How picked-up paint mixes into the brush: like real pigment or like light.
    pub mixing: Mixing,
    /// Wet media: how thick the paint goes on (impasto), 0 = flat, 1 = thick.
    pub impasto: f32,
    /// Some = a bristle brush (separate hairs); None = a stamped tip.
    pub bristles: Option<Bristles>,
    /// A palette knife: flat-topped paint with crisp edges, plows hard
    /// through wet paint; with no paint loaded it scrapes wet paint off.
    pub knife: bool,
    /// Watercolor: how wet the brush leaves the paper (0 = not at all; 1 =
    /// soaked). Each dab raises the layer's water to this times its coverage.
    pub water: f32,
    /// Watercolor lifting (with [`crate::DabMode::Erase`]): a damp brush takes
    /// pigment off, wet paint easily and dried paint about a third as much, and leaves
    /// the paint's thickness alone.
    pub lift: bool,
    /// Wet media: flat paint. Adds no thickness whatever `impasto` says, and
    /// levels the paint it covers (wet or dried) flat, so going over an area
    /// again and again never builds it up.
    pub flat: bool,
    /// MultiColored brush: two or more colors loaded side by side across the
    /// tip (empty = just `color`).
    pub colors: Vec<Color>,
    /// The tip's shape: a smooth ellipse or a texture (sponge, chalk, ...).
    pub tip: crate::Tip,
    /// Which frame of a multi-frame imported tip this dab uses (any number; wraps).
    pub tip_frame: u32,
    /// Per-dab randomness, 0..=1: rotation (up to a full turn), size (down
    /// to 30%), and scatter (up to one radius off the stroke's path).
    pub jitter_angle: f32,
    pub jitter_size: f32,
    pub scatter: f32,
    /// Color noise: the brush shifts its color a little per stroke, bristle
    /// or stamp (off with a MultiColored brush).
    pub color_noise: crate::ColorNoise,
    /// How strongly the paper texture affects this brush (0..=1): high =
    /// catches the tooth and skips valleys (pencil, dry brush); 0 = ignores it.
    pub grain: f32,
}

impl Default for Brush {
    fn default() -> Self {
        Brush {
            color: Color::BLACK,
            radius: 8.0,
            hardness: 0.9,
            opacity: 1.0,
            spacing: 0.1,
            roundness: 1.0,
            angle: 0.0,
            rotation: Rotation::None,
            loading: 1.0,
            wet_medium: false,
            paint_mode: PaintMode::PaintMix,
            oiliness: 0.0,
            roughness: 0.0,
            streaks: 0.0,
            lift_off: 0.0,
            taper: 0.0,
            taper_ends: TaperEnds::Both,
            rough_ends: 0.0,
            pickup_dry: false,
            size_pressure: 0.0,
            opacity_pressure: 0.0,
            mixing: Mixing::Pigment,
            impasto: 0.0,
            bristles: None,
            knife: false,
            water: 0.0,
            lift: false,
            flat: false,
            colors: Vec::new(),
            tip: crate::Tip::Round,
            tip_frame: 0,
            jitter_angle: 0.0,
            jitter_size: 0.0,
            scatter: 0.0,
            color_noise: crate::ColorNoise::default(),
            grain: 0.0,
        }
    }
}

impl Brush {
    /// How much paint a pixel gets at offset (dx, dy) from the dab center:
    /// 1.0 in the solid core, fading to 0.0 at the edge.
    pub fn coverage(&self, dx: f32, dy: f32) -> f32 {
        self.coverage_turned(self.angle.to_radians().sin_cos(), dx, dy)
    }

    /// [`Brush::coverage`] with the tip angle's `(sin, cos)` worked out
    /// already (once per dab, instead of once per pixel).
    #[inline]
    pub(crate) fn coverage_turned(&self, (sin, cos): (f32, f32), dx: f32, dy: f32) -> f32 {
        let r = self.radius.max(0.5);

        // Rotate the offset into the tip's own frame, then stretch the short
        // axis so the ellipse becomes a circle we can measure distance in.
        let u = dx * cos + dy * sin;
        let v = (-dx * sin + dy * cos) / self.roundness.clamp(0.05, 1.0);
        // A texture tip: the image, in the tip's own frame.
        if let Some(mask) = self.tip.mask(self.tip_frame) {
            return mask.sample(u / r, v / r);
        }
        let dist = (u * u + v * v).sqrt();
        if dist >= r {
            return 0.0;
        }

        // The solid core is `hardness` of the radius; the rest is the soft edge.
        // Keep at least ~1px of fade so even hard brushes are antialiased.
        let core = (r * self.hardness.clamp(0.0, 1.0)).min(r - 1.0).max(0.0);
        if dist <= core {
            return 1.0;
        }
        let t = (dist - core) / (r - core);
        // Smoothstep gives a gentle, natural-looking falloff.
        1.0 - t * t * (3.0 - 2.0 * t)
    }

    /// The tip's actual angle (degrees) for a stroke moving in direction
    /// `dir` (a unit vector), or `None` if the direction isn't known yet.
    pub fn tip_angle(&self, dir: Option<(f32, f32)>) -> f32 {
        match (self.rotation, dir) {
            // Broad side across the stroke: the tip's long axis is
            // perpendicular to the direction of travel.
            (Rotation::FollowStroke, Some((dx, dy))) => self.angle + dy.atan2(dx).to_degrees() + 90.0,
            // Pen modes get their angle from the pen (see `StrokePoint`);
            // without pen data they behave like a fixed tip.
            _ => self.angle,
        }
    }

    /// Size multiplier for a given pen pressure (0..=1).
    pub fn pressure_size(&self, pressure: f32) -> f32 {
        // Never vanish completely: the lightest touch still leaves a fine line.
        1.0 - self.size_pressure.clamp(0.0, 1.0) * (1.0 - pressure.clamp(0.0, 1.0)) * 0.9
    }

    /// Opacity multiplier for a given pen pressure (0..=1).
    pub fn pressure_opacity(&self, pressure: f32) -> f32 {
        1.0 - self.opacity_pressure.clamp(0.0, 1.0) * (1.0 - pressure.clamp(0.0, 1.0))
    }

    /// Wet brushes interact with the paint already on the canvas.
    /// Is this a MultiColored brush (two or more colors loaded)?
    pub fn is_multicolor(&self) -> bool {
        self.colors.len() >= 2
    }

    /// Is color noise on in `mode` for this brush? (Never with a
    /// MultiColored brush: its colors are already chosen.)
    pub fn noise_in(&self, mode: crate::NoiseMode) -> bool {
        !self.is_multicolor() && self.color_noise.active_in(mode, self.bristles.is_some())
    }

    pub fn is_wet(&self) -> bool {
        self.wet_medium || self.oiliness > 0.0 || self.loading < 1.0
    }

    /// Distance in pixels between dabs along a stroke.
    /// How long each end's [taper](Brush::taper) is, in canvas pixels
    /// (up to 16 brush radii, capped so big brushes don't lag far behind).
    pub fn taper_length(&self) -> f32 {
        self.taper.clamp(0.0, 1.0) * (self.radius * 16.0).min(300.0)
    }

    /// The taper's size for a dab `from_end` pixels from either end of a
    /// stroke: a point at the end, swelling quickly to full size, like a burin cut.
    pub fn taper_scale(&self, from_end: f32) -> f32 {
        taper_curve(from_end, self.taper_length())
    }

    /// The taper's size for a dab `from_start` pixels into a stroke and
    /// `from_end` pixels before its end, for the ends this brush tapers.
    pub fn taper_at(&self, from_start: f32, from_end: f32) -> f32 {
        let start = if self.taper_ends.tapers_start() { self.taper_scale(from_start) } else { 1.0 };
        let end = if self.taper_ends.tapers_end() { self.taper_scale(from_end) } else { 1.0 };
        start * end
    }

    /// Like [`Brush::taper_at`] for a whole stroke `total` pixels long: a
    /// stroke shorter than the taper gets a taper that fits it, so a short
    /// stroke still swells to a body and a tap paints a full dab.
    pub fn taper_fit(&self, from_start: f32, from_end: f32, total: f32) -> f32 {
        let length = self.taper_length().min(total.max(0.0));
        let start = if self.taper_ends.tapers_start() { taper_curve(from_start, length) } else { 1.0 };
        let end = if self.taper_ends.tapers_end() { taper_curve(from_end, length) } else { 1.0 };
        start * end
    }

    /// How long each end's [rough ends](Brush::rough_ends) zone is, in canvas
    /// pixels: the taper's length, or without a taper up to 6 brush radii
    /// (capped like the taper). Also how far the stroke's end is held back.
    pub fn ends_length(&self) -> f32 {
        if self.taper > 0.0 {
            self.taper_length()
        } else if self.rough_ends > 0.0 {
            (self.radius * 6.0).min(120.0)
        } else {
            0.0
        }
    }

    /// How close a dab `from_start` pixels into a stroke `total` pixels long
    /// (`from_end` before its end; INFINITY while the end isn't known) is to
    /// a rough end: 1 at the end point, 0 past the [ends zone](Brush::ends_length).
    /// A stroke shorter than two zones gets zones that fit it (a tap has none).
    pub fn end_closeness(&self, from_start: f32, from_end: f32, total: f32) -> f32 {
        let length = self.ends_length().min(total.max(0.0));
        let start = if self.taper_ends.tapers_start() { end_curve(from_start, length) } else { 0.0 };
        let end = if self.taper_ends.tapers_end() { end_curve(from_end, length) } else { 0.0 };
        start.max(end)
    }

    /// How far the brush moves between dabs, as a share of its width along
    /// the stroke (so about 1 / how many dabs overlap a pixel), 0..=1.
    pub fn spacing_share(&self) -> f32 {
        let size = self.radius * 2.0 * self.roundness.clamp(0.05, 1.0).max(0.25);
        (self.step() / size.max(0.5)).clamp(0.001, 1.0)
    }

    pub fn step(&self) -> f32 {
        // Flat tips are thinner across, so space dabs by the thin side too.
        let size = self.radius * 2.0 * self.roundness.clamp(0.05, 1.0).max(0.25);
        let step = (size * self.spacing).max(0.5);
        // Bristles draw their own lines between steps, so steps can be as long
        // as a hair is thick (far fewer steps for big bristle brushes).
        match self.bristles {
            Some(_) => step.max(self.bristle_radius() * 0.7),
            None => step,
        }
    }

    /// Radius of one hair of a bristle brush, in pixels.
    pub fn bristle_radius(&self) -> f32 {
        let Some(b) = self.bristles else { return self.radius };
        let n = b.count.clamp(4, 300) as f32;
        // A moving brush sweeps each hair into a line across the stroke: n lines
        // over the brush's width. Thinnest: the lines leave gaps between them.
        let thin = (0.6 * self.radius / n).max(0.5);
        // Fattest: twice what it takes to cover the tip's area with n hairs.
        let fat = (self.radius * self.roundness.clamp(0.05, 1.0).sqrt() / n.sqrt() * 2.5).max(thin);
        thin * (fat / thin).powf(b.thickness.clamp(0.0, 1.0))
    }
}

/// A taper `length` pixels long, `from_end` pixels from its point: a point
/// at the end, swelling quickly to full size, like a burin cut.
fn taper_curve(from_end: f32, length: f32) -> f32 {
    if length <= 0.0 {
        return 1.0;
    }
    let t = (from_end / length).clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t)
}

/// How close to the point of an end `length` pixels long a dab `from_end`
/// pixels from it is: 1 at the point, 0 from `length` on. (Matches the
/// taper's shape: where the taper is at size `s`, this is `(1 − s)^0.3`.)
fn end_curve(from_end: f32, length: f32) -> f32 {
    if length <= 0.0 {
        return 0.0;
    }
    (1.0 - (from_end / length).clamp(0.0, 1.0)).powf(0.6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_is_full_at_center_and_zero_outside() {
        let brush = Brush { radius: 10.0, hardness: 0.5, ..Brush::default() };
        assert_eq!(brush.coverage(0.0, 0.0), 1.0);
        assert_eq!(brush.coverage(10.0, 0.0), 0.0);
        let mid = brush.coverage(7.5, 0.0);
        assert!(mid > 0.0 && mid < 1.0);
    }

    #[test]
    fn flat_tip_is_thin_across_and_wide_along() {
        // Roundness 0.2, angle 0: wide horizontally, thin vertically.
        let brush = Brush { radius: 10.0, roundness: 0.2, hardness: 1.0, ..Brush::default() };
        assert!(brush.coverage(8.0, 0.0) > 0.0);
        assert_eq!(brush.coverage(0.0, 4.0), 0.0);

        // Rotated 90°: now it's tall and thin.
        let rotated = Brush { angle: 90.0, ..brush };
        assert!(rotated.coverage(0.0, 8.0) > 0.0);
        assert_eq!(rotated.coverage(4.0, 0.0), 0.0);
    }
}
