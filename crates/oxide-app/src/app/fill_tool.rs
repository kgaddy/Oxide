//! The Fill tool: click an area to fill it with the current color.

use oxide_commands::command::FillArgs;

use super::OxideApp;
use crate::tools::Tool;

impl OxideApp {
    /// Fill the area around canvas point (x, y) on the current layer.
    pub(super) fn fill_click(&mut self, x: f32, y: f32) {
        let options = self.tool_states[Tool::Fill.index()].fill_options();
        if self.document.fill_at(x, y, self.color, options) {
            self.remember_color(self.color);
            self.record(oxide_commands::Command::Fill(FillArgs {
                x: x.floor(),
                y: y.floor(),
                tolerance: Some(options.tolerance),
                grow: Some(options.grow),
                wet: Some(options.wet),
                opacity: Some(options.opacity),
            }));
        } else if x >= 0.0 && y >= 0.0 && (x as usize) < self.document.width() && (y as usize) < self.document.height() {
            self.info("Nothing to fill there: click inside the selection.");
        }
    }
}
