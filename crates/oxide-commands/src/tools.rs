//! Tools (each painting tool is a *medium*), the brush shape each tool
//! uses, and the starter color swatches.
//!
//! A **brush shape** (size, hardness, roundness, angle, spacing) says what
//! the tip looks like. A **medium** (oils & acrylics, ink, pencil, ...) says
//! how the paint behaves. Any medium can use any brush preset.

use oxide_engine::{Bristles, Brush, Color, ColorNoise, FillOptions, PaintMode, Rotation, TaperEnds, Tip, WaterSettle};

/// How thick Oils & Acrylics paint is at Thickness 1 (the brush's impasto build).
pub const OIL_THICKNESS_MAX: f32 = 0.13;

/// The tool that the left mouse button / pen uses on the canvas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    OilsAcrylics,
    /// Transparent washes that settle when the stroke ends: pigment spreads
    /// through the water, darkens at the edges and bleeds into wet paint.
    Watercolor,
    Ink,
    Pencil,
    Marker,
    Airbrush,
    Eraser,
    Smudge,
    /// Palette knife: spreads thick, smooth paint, or scrapes wet paint off.
    Knife,
    /// Engraving-style hatching: draw two guide curves and evenly spaced,
    /// tapered lines fill the space between them (ink, dry).
    Hatch,
    /// Paint bucket: fills the connected area around a click with the
    /// current color, bounded by everything you see.
    Fill,
    /// Make selections (rectangle, ellipse, lasso); painting stays inside them.
    Select,
    Picker,
}

impl Tool {
    pub const COUNT: usize = 13;
    pub const ALL: [Tool; Tool::COUNT] = [
        Tool::OilsAcrylics,
        Tool::Watercolor,
        Tool::Ink,
        Tool::Pencil,
        Tool::Marker,
        Tool::Airbrush,
        Tool::Eraser,
        Tool::Smudge,
        Tool::Knife,
        Tool::Hatch,
        Tool::Fill,
        Tool::Select,
        Tool::Picker,
    ];

    /// Position in [`Tool::ALL`], used to index per-tool settings.
    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Tool::OilsAcrylics => "Oils & Acrylics",
            Tool::Watercolor => "Watercolor",
            Tool::Ink => "Ink",
            Tool::Pencil => "Pencil",
            Tool::Marker => "Marker",
            Tool::Airbrush => "Airbrush",
            Tool::Eraser => "Eraser",
            Tool::Smudge => "Smudge",
            Tool::Knife => "Knife",
            Tool::Hatch => "Hatch",
            Tool::Fill => "Fill",
            Tool::Select => "Select",
            Tool::Picker => "Picker",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            Tool::OilsAcrylics => "B",
            Tool::Watercolor => "W",
            Tool::Ink => "N",
            Tool::Pencil => "P",
            Tool::Marker => "M",
            // (A toggles Erase mode for oils.)
            Tool::Airbrush => "U",
            Tool::Eraser => "E",
            Tool::Smudge => "S",
            Tool::Knife => "K",
            Tool::Hatch => "H",
            Tool::Fill => "F",
            Tool::Select => "L",
            Tool::Picker => "I",
        }
    }

    /// Tools that put the current color on the canvas.
    pub fn paints(self) -> bool {
        matches!(self, Tool::OilsAcrylics | Tool::Watercolor | Tool::Ink | Tool::Pencil | Tool::Marker | Tool::Airbrush | Tool::Knife | Tool::Hatch)
    }

    /// Tools whose paint is wet (picks up and drags paint, can run dry).
    pub fn is_wet_medium(self) -> bool {
        matches!(self, Tool::OilsAcrylics | Tool::Knife)
    }

    /// Watercolor: wet washes that settle when the stroke ends.
    pub fn is_watercolor(self) -> bool {
        self == Tool::Watercolor
    }

    /// What each tool starts with.
    pub fn default_state(self) -> ToolState {
        // `grain` = how much the medium feels the paper texture.
        let shape = |radius, hardness, spacing, grain| BrushShape { radius, hardness, spacing, grain, ..BrushShape::default() };
        let (shape, opacity, loading, oiliness) = match self {
            // Oils start with a natural, slightly worn brush that paints evenly
            // and tapers at both ends, the ends breaking up a
            // little into dry bristle marks, instead of fading out.
            Tool::OilsAcrylics => {
                let natural = BrushShape { roughness: 0.35, streaks: 0.45, taper: 0.2, rough_ends: 0.6, ..shape(14.0, 0.6, 0.04, 0.6) };
                (natural, 1.0, 0.85, 0.4)
            }
            // A soft round brush laying a half-strength wash, barely picking up.
            // (The Wash Round preset: tapered ends and a slightly ragged edge.)
            Tool::Watercolor => (BrushShape { taper: 0.3, roughness: 0.15, ..shape(22.0, 0.75, 0.04, 0.4) }, 0.5, 1.0, 0.15),
            Tool::Ink => (shape(3.0, 0.95, 0.05, 0.2), 1.0, 1.0, 0.0),
            Tool::Pencil => (shape(1.5, 0.5, 0.1, 0.9), 0.6, 1.0, 0.0),
            Tool::Marker => (shape(12.0, 0.85, 0.05, 0.3), 0.35, 1.0, 0.0),
            Tool::Airbrush => (shape(40.0, 0.0, 0.05, 0.1), 0.06, 1.0, 0.0),
            Tool::Eraser => (shape(16.0, 0.8, 0.08, 0.0), 1.0, 1.0, 0.0),
            // Smudge keeps its strength in `oiliness`.
            Tool::Smudge => (shape(14.0, 0.5, 0.05, 0.0), 1.0, 0.0, 0.8),
            // A long, thin, hard blade that stays square to the stroke; oily so it drags paint.
            Tool::Knife => {
                let blade = BrushShape { roundness: 0.15, rotation: Rotation::FollowStroke, ..shape(22.0, 1.0, 0.03, 0.5) };
                (blade, 1.0, 0.9, 0.7)
            }
            // Hatch lines: crisp engraver lines that taper at both ends.
            Tool::Hatch => (BrushShape { taper: 0.6, ..shape(2.0, 1.0, 0.05, 0.2) }, 1.0, 1.0, 0.0),
            Tool::Picker | Tool::Select | Tool::Fill => (shape(1.0, 1.0, 0.1, 0.0), 1.0, 1.0, 0.0),
        };
        // How each medium responds to pen pressure (size, opacity), like the
        // real thing: ink and oils thicken, pencil and airbrush darken.
        let (size_pressure, opacity_pressure) = match self {
            Tool::OilsAcrylics => (0.6, 0.3),
            Tool::Watercolor => (0.5, 0.4),
            // Ink: a light touch thins the line right down (to 10%), for tapers.
            Tool::Ink => (1.0, 0.0),
            // Hatch: pressure carries the Fade toward the second rail.
            Tool::Hatch => (1.0, 0.0),
            Tool::Pencil => (0.3, 0.8),
            Tool::Marker => (0.2, 0.4),
            Tool::Airbrush => (0.0, 1.0),
            Tool::Eraser => (0.6, 0.3),
            Tool::Smudge => (0.4, 0.6),
            Tool::Knife => (0.2, 0.0),
            Tool::Picker | Tool::Select | Tool::Fill => (0.0, 0.0),
        };
        let shape = BrushShape { size_pressure, opacity_pressure, ..shape };
        // Oils go on with some body, knife paint thick; other media are flat.
        let thickness = match self {
            Tool::OilsAcrylics => 0.5,
            Tool::Knife => 0.9,
            _ => 0.0,
        };
        let fill = FillOptions::default();
        let settle = WaterSettle::default();
        ToolState {
            shape,
            opacity,
            loading,
            oiliness,
            paint_mode: PaintMode::PaintMix,
            erase: false,
            thickness,
            flat: false,
            scrape: false,
            tolerance: fill.tolerance,
            grow: fill.grow,
            wet_fill: fill.wet,
            water: settle.water,
            edges: settle.edges,
            granulation: settle.granulation,
            water_mode: WaterMode::Paint,
            drying: DEFAULT_DRYING,
        }
    }
}

/// What the Watercolor tool does: paint, clear water, or lift color.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterMode {
    /// Pigment and water.
    #[default]
    Paint,
    /// Clear water: no pigment. Re-wets dried paint (softening it), spreads
    /// and lightens wet paint, and makes backruns in half-dry washes.
    Water,
    /// A damp brush that takes color off: wet paint easily, dried paint gently.
    Lift,
}

impl WaterMode {
    pub const ALL: [WaterMode; 3] = [WaterMode::Paint, WaterMode::Water, WaterMode::Lift];

    pub fn label(self) -> &'static str {
        match self {
            WaterMode::Paint => "Paint",
            WaterMode::Water => "Water",
            WaterMode::Lift => "Lift",
        }
    }
}

/// How long a soaked watercolor wash takes to dry, in seconds, by default.
pub const DEFAULT_DRYING: f32 = 30.0;

/// Tools shown in the panel but not built yet, so the roadmap is visible.
pub const FUTURE_TOOLS: [&str; 2] = ["Pastel", "Blend"];

/// What the brush tip looks like. Brush presets are shapes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrushShape {
    /// Radius in canvas pixels.
    pub radius: f32,
    /// 0 = soft, fuzzy edge; 1 = crisp edge.
    pub hardness: f32,
    /// Distance between dabs, as a fraction of the brush width.
    pub spacing: f32,
    /// 1 = round; lower = flat, like a chisel or calligraphy nib.
    pub roundness: f32,
    /// Rotation of the tip in degrees.
    pub angle: f32,
    /// Ragged, grainy edges (0 = perfect outline).
    pub roughness: f32,
    /// Bristle streaks along the stroke (0 = smooth).
    pub streaks: f32,
    /// How much the stroke end thins and breaks up as the brush lifts (0 = off).
    pub lift_off: f32,
    /// Both ends of every stroke come to a clean point, like an engraved line (0 = off).
    pub taper: f32,
    /// Which ends the taper points (both, or just the start or the end).
    pub taper_ends: TaperEnds,
    /// How much the stroke's ends break up into dry bristle marks (0 = clean ends), with or without a taper.
    pub rough_ends: f32,
    /// How much the paper texture shows in the stroke (0 = ignores the paper).
    pub grain: f32,
    /// How the tip turns while painting (fixed, follow the stroke, pen...).
    pub rotation: Rotation,
    /// How much pen pressure changes the size (0 = not at all).
    pub size_pressure: f32,
    /// How much pen pressure changes the opacity (0 = not at all).
    pub opacity_pressure: f32,
    /// Some = a bristle brush (separate hairs); None = a stamped tip.
    pub bristles: Option<Bristles>,
    /// The stamped tip: a smooth ellipse or a texture (sponge, chalk, ...).
    pub tip: Tip,
    /// Per-dab randomness 0..=1: rotation, size, scatter off the path.
    pub jitter_angle: f32,
    pub jitter_size: f32,
    pub scatter: f32,
    /// Color noise: the brush shifts its color a little per stroke, bristle or stamp.
    pub color_noise: ColorNoise,
}

impl Default for BrushShape {
    fn default() -> Self {
        BrushShape {
            radius: 12.0,
            hardness: 0.7,
            spacing: 0.05,
            roundness: 1.0,
            angle: 0.0,
            roughness: 0.0,
            streaks: 0.0,
            lift_off: 0.0,
            taper: 0.0,
            taper_ends: TaperEnds::Both,
            rough_ends: 0.0,
            grain: 0.0,
            rotation: Rotation::None,
            size_pressure: 0.0,
            opacity_pressure: 0.0,
            bristles: None,
            tip: Tip::Round,
            jitter_angle: 0.0,
            jitter_size: 0.0,
            scatter: 0.0,
            color_noise: ColorNoise::default(),
        }
    }
}

/// Everything a tool remembers: its brush shape and medium settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToolState {
    pub shape: BrushShape,
    pub opacity: f32,
    /// Wet media only: how much paint the brush lays down.
    pub loading: f32,
    /// Wet media: how much paint gets picked up and dragged.
    /// Smudge: how strongly it drags.
    pub oiliness: f32,
    /// Wet media: Paint / Paint & Mix / Paint & Blend / Blend (keys 1–4).
    pub paint_mode: PaintMode,
    /// Wet media: Erase mode (key 5, or A).
    pub erase: bool,
    /// Wet media: how thick the paint goes on (impasto), 0 = flat.
    pub thickness: f32,
    /// Wet media: flat paint. No thickness at all, and thick paint the brush
    /// goes over is leveled, so an area never builds up however often it's painted.
    pub flat: bool,
    /// Knife: scrape wet paint off instead of spreading paint.
    pub scrape: bool,
    /// Fill: how different a color may be and still be filled, 0..=1.
    pub tolerance: f32,
    /// Fill: grow the area by this many pixels, to tuck under line edges.
    pub grow: u32,
    /// Fill: the color goes on as wet paint (blendable) instead of dry.
    pub wet_fill: bool,
    /// Watercolor: how far pigment spreads and bleeds, 0..=1.
    pub water: f32,
    /// Watercolor: how much pigment gathers at the wash's edges, 0..=1.
    pub edges: f32,
    /// Watercolor: how much pigment settles into the paper's grain, 0..=1.
    pub granulation: f32,
    /// Watercolor: paint, clear water or lift.
    pub water_mode: WaterMode,
    /// Watercolor: seconds for a soaked wash to dry (0 = never dries by itself).
    pub drying: f32,
}

impl ToolState {
    /// The Fill tool's settings as engine fill options.
    pub fn fill_options(&self) -> FillOptions {
        FillOptions { tolerance: self.tolerance, grow: self.grow, wet: self.wet_fill, opacity: self.opacity }
    }

    /// Does `tool` with these settings take paint off (Eraser, oils' Erase
    /// mode, watercolor Lift)?
    pub fn erases(&self, tool: Tool) -> bool {
        tool == Tool::Eraser || (tool.is_wet_medium() && self.erase) || (tool == Tool::Watercolor && self.water_mode == WaterMode::Lift)
    }

    /// Should a stroke with these settings settle when it ends (watercolor
    /// paint or clear water; lifting doesn't)?
    pub fn settles(&self, tool: Tool) -> bool {
        tool == Tool::Watercolor && self.water_mode != WaterMode::Lift
    }

    /// The Watercolor tool's settling settings.
    pub fn water_settle(&self) -> WaterSettle {
        WaterSettle {
            water: self.water,
            edges: self.edges,
            granulation: self.granulation,
            clear_water: self.water_mode == WaterMode::Water,
            // The effects grow with the brush (sized for the 18 px default).
            scale: self.shape.radius / 18.0,
        }
    }

    /// Combine this tool's settings with a color into an engine brush.
    pub fn brush(&self, tool: Tool, color: Color) -> Brush {
        let s = self.shape;
        let mut brush = Brush {
            color,
            radius: s.radius,
            hardness: s.hardness,
            spacing: s.spacing,
            roundness: s.roundness,
            angle: s.angle,
            rotation: s.rotation,
            size_pressure: s.size_pressure,
            opacity_pressure: s.opacity_pressure,
            roughness: s.roughness,
            streaks: s.streaks,
            lift_off: s.lift_off,
            taper: s.taper,
            taper_ends: s.taper_ends,
            rough_ends: s.rough_ends,
            grain: s.grain,
            bristles: s.bristles,
            tip: s.tip,
            jitter_angle: s.jitter_angle,
            jitter_size: s.jitter_size,
            scatter: s.scatter,
            color_noise: s.color_noise,
            opacity: self.opacity,
            ..Brush::default()
        };
        if tool.is_wet_medium() {
            brush.loading = self.loading;
            brush.oiliness = self.oiliness;
            brush.paint_mode = self.paint_mode;
            brush.wet_medium = true;
            // Oils' Thickness slider tops out at what used to be 0.13: brush
            // marks catch the light without piling up (the knife lays it on thick).
            brush.impasto = match tool {
                Tool::OilsAcrylics => self.thickness * OIL_THICKNESS_MAX,
                _ => self.thickness,
            };
            brush.flat = self.flat;
        }
        if tool == Tool::Watercolor {
            // A wet, flat wash: no thickness, little pickup, mixes like pigment.
            brush.loading = self.loading;
            brush.oiliness = self.oiliness;
            brush.paint_mode = PaintMode::PaintMix;
            brush.wet_medium = true;
            brush.impasto = 0.0;
            brush.flat = true;
            match self.water_mode {
                WaterMode::Paint => brush.water = 1.0,
                // No pigment of its own; it moves what's there.
                WaterMode::Water => {
                    brush.water = 1.0;
                    brush.loading = 0.0;
                    brush.paint_mode = PaintMode::Blend;
                }
                // A damp brush: lifts color and leaves the paper a little damp.
                // (Gently, dab by dab: going over an area again lifts more.)
                WaterMode::Lift => {
                    brush.water = 0.25;
                    brush.lift = true;
                    brush.opacity = self.opacity * 0.1;
                }
            }
        }
        if tool == Tool::Knife {
            brush.knife = true;
            if self.scrape {
                // An empty knife: no paint of its own; it scrapes and drags what's wet.
                brush.loading = 0.0;
                brush.paint_mode = PaintMode::Blend;
            }
        }
        if tool == Tool::Smudge {
            // No paint of its own, just drags what's there (wet or dry).
            brush.loading = 0.0;
            brush.oiliness = self.oiliness;
            brush.pickup_dry = true;
        }
        brush
    }
}

/// A starter palette of classic artist pigments (approximate screen colors).
pub const SWATCHES: [(&str, Color); 18] = [
    ("Titanium White", Color::rgb(0.97, 0.97, 0.95)),
    ("Ivory Black", Color::rgb(0.09, 0.09, 0.09)),
    ("Payne's Grey", Color::rgb(0.22, 0.26, 0.31)),
    ("Lemon Yellow", Color::rgb(0.98, 0.92, 0.25)),
    ("Cadmium Yellow", Color::rgb(0.99, 0.78, 0.0)),
    ("Yellow Ochre", Color::rgb(0.80, 0.60, 0.22)),
    ("Raw Sienna", Color::rgb(0.78, 0.50, 0.24)),
    ("Burnt Sienna", Color::rgb(0.55, 0.25, 0.14)),
    ("Burnt Umber", Color::rgb(0.34, 0.22, 0.15)),
    ("Cadmium Orange", Color::rgb(0.96, 0.47, 0.10)),
    ("Cadmium Red", Color::rgb(0.86, 0.13, 0.12)),
    ("Alizarin Crimson", Color::rgb(0.62, 0.08, 0.16)),
    ("Dioxazine Purple", Color::rgb(0.33, 0.16, 0.42)),
    ("Ultramarine Blue", Color::rgb(0.16, 0.20, 0.62)),
    ("Cerulean Blue", Color::rgb(0.16, 0.48, 0.73)),
    ("Phthalo Green", Color::rgb(0.0, 0.36, 0.30)),
    ("Sap Green", Color::rgb(0.31, 0.45, 0.16)),
    ("Viridian", Color::rgb(0.25, 0.51, 0.43)),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_indexes_match_all() {
        for (i, tool) in Tool::ALL.iter().enumerate() {
            assert_eq!(tool.index(), i);
        }
    }

    #[test]
    fn only_oils_are_wet_and_smudge_adds_no_paint() {
        let red = Color::rgb(1.0, 0.0, 0.0);
        let oils = Tool::OilsAcrylics.default_state().brush(Tool::OilsAcrylics, red);
        assert!(oils.is_wet());
        // Same settings on Ink stay dry: wetness comes from the medium.
        let ink = Tool::OilsAcrylics.default_state().brush(Tool::Ink, red);
        assert!(!ink.is_wet());
        let smudge = Tool::Smudge.default_state().brush(Tool::Smudge, red);
        assert_eq!(smudge.loading, 0.0);
    }
}
