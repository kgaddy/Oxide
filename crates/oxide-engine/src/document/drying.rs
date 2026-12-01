//! Watercolor dries over time: the paper's water evaporates, and where it's
//! gone the wet paint on it dries (see [`Canvas::evaporate`]).

use super::*;

impl Document {
    /// Let every layer's paper dry by `amount` (soaked paper is dry after
    /// `amount` 1, half-wet paper after 0.5). Not an undo step. Returns
    /// whether any layer still had water.
    pub fn evaporate(&mut self, amount: f32) -> bool {
        let mut any = false;
        for layer in &mut self.layers {
            any |= layer.canvas.evaporate(amount);
        }
        any
    }

    /// Does any layer still have wet paper (watercolor that hasn't dried)?
    pub fn has_water(&self) -> bool {
        self.layers.iter().any(|l| l.canvas.has_water())
    }
}
