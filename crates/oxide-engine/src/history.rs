//! Undo/redo history.
//!
//! Every change to a document is recorded as an [`Edit`]. The trick that
//! keeps this simple: undoing an edit *produces its opposite edit*. Undo
//! pops from the undo stack, applies the edit's inverse, and pushes that
//! inverse onto the redo stack; redo does the same in the other direction.
//! (The actual applying lives in `Document::flip`, which can reach the layers.)

use std::collections::VecDeque;

use crate::{Color, Layer, PaperSettings, Region};

use crate::canvas::PaintChange;

pub(crate) enum Edit {
    /// Paint on one layer changed: a stroke, a paste, ... Holds the *other*
    /// paint where it differs; flipping swaps it.
    Tiles {
        layer: usize,
        change: PaintChange,
    },
    /// Whole layers' paint was replaced (Dry layer / Dry all / Rewet / Merge).
    /// Holds the *other* paint for each layer; flipping swaps it.
    Wetness {
        layers: Vec<(usize, PaintChange)>,
        label: &'static str,
    },
    /// A layer was inserted at `index`.
    AddLayer {
        index: usize,
    },
    /// A layer was removed from `index`; we keep it so it can come back.
    RemoveLayer {
        index: usize,
        layer: Box<Layer>,
    },
    /// The layer at `from` was taken out and put back in at `to` (the
    /// layers in between shift by one).
    MoveLayer {
        from: usize,
        to: usize,
    },
    /// A layer's visibility was toggled.
    Visibility {
        layer: usize,
    },
    Opacity {
        layer: usize,
        before: f32,
        after: f32,
    },
    /// Layer groups or which group layers belong to changed. Holds the *other*
    /// state; flipping swaps it in.
    Groups {
        other: crate::document::GroupState,
        label: &'static str,
    },
    /// A layer's mask was added, removed or replaced. Holds the *other* one.
    LayerMask {
        layer: usize,
        other: Option<crate::document::LayerMask>,
        label: &'static str,
    },
    /// A layer's mask was switched on or off.
    MaskEnabled {
        layer: usize,
    },
    /// Painting on a layer's mask changed `region`.
    MaskPixels {
        layer: usize,
        region: Region,
        before: Vec<f32>,
        after: Vec<f32>,
    },
    /// The selection changed inside `region` (outside it, both are empty).
    /// None = nothing selected.
    Selection {
        region: Region,
        before: Option<Vec<f32>>,
        after: Option<Vec<f32>>,
    },
    /// A layer's blend mode changed.
    LayerBlend {
        layer: usize,
        before: crate::BlendMode,
        after: crate::BlendMode,
    },
    /// A layer's own impasto depth changed (None = uses the painting's).
    LayerImpasto {
        layer: usize,
        before: Option<f32>,
        after: Option<f32>,
    },
    Rename {
        layer: usize,
        before: String,
        after: String,
    },
    Paper {
        before: Color,
        after: Color,
    },
    /// The paper texture changed.
    Surface {
        before: PaperSettings,
        after: PaperSettings,
    },
    /// A layer's lock / lock-transparency / tracing flags changed (holds the *other* flags).
    LayerFlags {
        layer: usize,
        flags: LayerFlagSet,
    },
    /// The painting was cropped or its canvas resized (or that undone): its size, every layer and
    /// the selection changed at once. Holds the *other* size, layers and
    /// selection; flipping swaps them in.
    Resize {
        width: usize,
        height: usize,
        layers: Vec<Layer>,
        selection: Option<std::sync::Arc<Vec<f32>>>,
        label: &'static str,
    },
    /// Several edits done as one step (e.g. Merge Down). Undone in reverse order.
    Batch {
        edits: Vec<Edit>,
        label: &'static str,
    },
}

/// The per-layer switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerFlagSet {
    pub locked: bool,
    pub lock_transparency: bool,
    pub tracing: bool,
}

impl Edit {
    /// Rough memory use, so old history can be dropped when it gets large.
    fn bytes(&self) -> usize {
        match self {
            Edit::Tiles { change, .. } => change.bytes(),
            Edit::Wetness { layers, .. } => layers.iter().map(|(_, b)| b.bytes()).sum(),
            Edit::Batch { edits, .. } => edits.iter().map(Edit::bytes).sum(),
            Edit::Selection { before, after, .. } => (before.as_ref().map_or(0, Vec::len) + after.as_ref().map_or(0, Vec::len)) * 4,
            Edit::LayerMask { other, .. } => other.as_ref().map_or(0, |m| m.data.len() * 4),
            Edit::MaskPixels { before, after, .. } => (before.len() + after.len()) * 4,
            Edit::RemoveLayer { layer, .. } => layer_bytes(layer),
            Edit::Resize { layers, .. } => layers.iter().map(layer_bytes).sum(),
            _ => 64,
        }
    }

    pub(crate) fn description(&self) -> &'static str {
        match self {
            Edit::Tiles { .. } => "Paint",
            Edit::Wetness { label, .. } => label,
            Edit::AddLayer { .. } => "New layer",
            Edit::RemoveLayer { .. } => "Delete layer",
            Edit::MoveLayer { .. } => "Move layer",
            Edit::Visibility { .. } => "Show/hide layer",
            Edit::Opacity { .. } => "Layer opacity",
            Edit::LayerImpasto { .. } => "Layer impasto depth",
            Edit::LayerBlend { .. } => "Blend mode",
            Edit::Selection { .. } => "Selection",
            Edit::LayerMask { label, .. } => label,
            Edit::MaskEnabled { .. } => "Mask on/off",
            Edit::MaskPixels { .. } => "Paint on mask",
            Edit::Groups { label, .. } => label,
            Edit::Rename { .. } => "Rename layer",
            Edit::Paper { .. } => "Paper color",
            Edit::Surface { .. } => "Paper texture",
            Edit::LayerFlags { .. } => "Layer lock",
            Edit::Resize { label, .. } => label,
            Edit::Batch { label, .. } => label,
        }
    }
}

fn layer_bytes(layer: &Layer) -> usize {
    layer.canvas.bytes() + layer.mask.as_ref().map_or(0, |m| m.data.len() * 4)
}

struct Entry {
    /// Identifies the document state *after* this edit, so we can tell
    /// whether the document matches what was last saved.
    id: u64,
    edit: Edit,
    /// The memory `edit` takes.
    bytes: usize,
}

impl Entry {
    fn new(id: u64, edit: Edit) -> Self {
        Entry { id, bytes: edit.bytes(), edit }
    }
}

pub(crate) struct History {
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
    next_id: u64,
    /// The state before the oldest step still in `undo`.
    first_id: u64,
    /// The most memory `undo` and `redo` may take together.
    limit: usize,
    /// While true, small repeated edits (dragging an opacity slider) merge
    /// into one undo step. Sealed when the mouse button is released.
    open: bool,
}

/// How much history to keep, unless [`History::set_limit`] says otherwise.
const DEFAULT_LIMIT: usize = 1 << 30; // 1 GiB
const MAX_STEPS: usize = 200;

impl History {
    pub(crate) fn new() -> Self {
        History { undo: VecDeque::new(), redo: Vec::new(), next_id: 1, first_id: 0, limit: DEFAULT_LIMIT, open: false }
    }

    /// Record a new edit. Clears the redo stack (you can't redo after
    /// doing something new).
    pub(crate) fn record(&mut self, edit: Edit) {
        self.redo.clear();
        if self.open && self.try_merge(&edit) {
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push_back(Entry::new(id, edit));
        self.open = true;
        self.trim();
    }

    pub(crate) fn set_limit(&mut self, bytes: usize) {
        self.limit = bytes;
        self.trim();
    }

    /// Drop steps until the rest fits: the oldest undo steps first, then the
    /// redo steps furthest away. The nearest step each way always stays.
    fn trim(&mut self) {
        // (At most a few hundred steps, so adding them up is instant.)
        let mut bytes: usize = self.undo.iter().chain(&self.redo).map(|e| e.bytes).sum();
        while self.undo.len() > MAX_STEPS || (bytes > self.limit && self.undo.len() > 1) {
            let Some(old) = self.undo.pop_front() else { break };
            bytes -= old.bytes;
            self.first_id = old.id;
        }
        while bytes > self.limit && self.redo.len() > 1 {
            bytes -= self.redo.remove(0).bytes;
        }
    }

    /// Merge `edit` into the last step if it continues the same change.
    fn try_merge(&mut self, edit: &Edit) -> bool {
        let Some(last) = self.undo.back_mut() else { return false };
        match (&mut last.edit, edit) {
            (Edit::Opacity { layer: a, after, .. }, Edit::Opacity { layer: b, after: new, .. }) if a == b => {
                *after = *new;
                true
            }
            // A group-opacity slider drag: keep the state from before the drag.
            (Edit::Groups { label: a, .. }, Edit::Groups { label: b, .. }) if *a == "Group opacity" && *b == "Group opacity" => true,
            (Edit::LayerImpasto { layer: a, after, .. }, Edit::LayerImpasto { layer: b, after: new, .. }) if a == b => {
                *after = *new;
                true
            }
            (Edit::Paper { after, .. }, Edit::Paper { after: new, .. }) => {
                *after = *new;
                true
            }
            (Edit::Surface { after, .. }, Edit::Surface { after: new, .. }) => {
                *after = *new;
                true
            }
            _ => false,
        }
    }

    /// Stop merging: the next edit starts a new undo step.
    pub(crate) fn seal(&mut self) {
        self.open = false;
    }

    pub(crate) fn pop_undo(&mut self) -> Option<(u64, Edit)> {
        self.open = false;
        let entry = self.undo.pop_back()?;
        Some((entry.id, entry.edit))
    }

    pub(crate) fn pop_redo(&mut self) -> Option<(u64, Edit)> {
        self.open = false;
        let entry = self.redo.pop()?;
        Some((entry.id, entry.edit))
    }

    pub(crate) fn push_undo(&mut self, id: u64, edit: Edit) {
        self.undo.push_back(Entry::new(id, edit));
        self.trim();
    }

    pub(crate) fn push_redo(&mut self, id: u64, edit: Edit) {
        self.redo.push(Entry::new(id, edit));
        self.trim();
    }

    /// Rename the most recent step (e.g. an AddLayer that was really a Duplicate).
    pub(crate) fn relabel_last(&mut self, label: &'static str) {
        if let Some(entry) = self.undo.pop_back() {
            let edit = match entry.edit {
                Edit::Batch { edits, .. } => Edit::Batch { edits, label },
                other => Edit::Batch { edits: vec![other], label },
            };
            self.undo.push_back(Entry { id: entry.id, edit, bytes: entry.bytes });
        }
    }

    pub(crate) fn undo_description(&self) -> Option<&'static str> {
        self.undo.back().map(|e| e.edit.description())
    }

    pub(crate) fn redo_description(&self) -> Option<&'static str> {
        self.redo.last().map(|e| e.edit.description())
    }

    /// An id for the current state: equal ids mean "same document contents".
    pub(crate) fn state_id(&self) -> u64 {
        self.undo.back().map_or(self.first_id, |e| e.id)
    }
}
