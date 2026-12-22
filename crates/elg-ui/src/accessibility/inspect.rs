//! What a tool that shows a tree is told of it: a name, a detail and some properties for each
//! element, and where it is.

use crate::accessibility::{AccessSnapshot, build_accessibility_tree, element_of_access_id};
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use elg_geometry::{Axis, CornerRadii, EdgeInsets, Point, ProposedSize, Rect, Size};
use elg_paint::Color;

/// Category badges shown on rows in the inspector tree and usable as quick filters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InspectBadges {
    pub stack: bool,
    pub grid: bool,
    pub scroll: bool,
    pub clip: bool,
    pub layer: bool,
    pub interactive: bool,
    pub animating: bool,
    pub leaving: bool,
}

/// Container layout metadata used to draw live stack or grid guides over the inspected window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LayoutGuideKind {
    Stack { axis: Axis, spacing: f32 },
    Grid { h_spacing: f32, v_spacing: f32 },
}

/// Structured box-model and transform metrics reported by an element for the inspector's Layout
/// and Properties panels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BoxMetrics {
    pub padding: Option<EdgeInsets>,
    pub border_width: Option<f32>,
    pub corner_radii: Option<CornerRadii>,
    pub offset: Option<Point>,
    pub scale: Option<(f32, f32)>,
    pub rotation_deg: Option<f32>,
    pub opacity: Option<f32>,
    pub guide: Option<LayoutGuideKind>,
}

/// What an element says of itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inspection {
    /// What it is: the name of its view.
    pub name: String,
    /// One line that tells it from the others of its kind: the text of a text.
    pub detail: String,
    /// What else there is to know, as names and values.
    pub properties: Vec<(&'static str, String)>,
    /// Category badges shown inline on the tree row.
    pub badges: InspectBadges,
    /// Structured box-model, transform, and container layout metrics.
    pub metrics: BoxMetrics,
    /// Named colour values rendered with live swatches in the Properties panel.
    pub swatches: Vec<(&'static str, Color)>,
}

impl Inspection {
    pub fn property(&mut self, name: &'static str, value: impl ToString) {
        self.properties.push((name, value.to_string()));
    }

    pub fn swatch(&mut self, name: &'static str, color: Color) {
        self.swatches.push((name, color));
    }
}

/// One element of an inspected tree, in the order a tree is read: an element, then what is in it.
#[derive(Debug, Clone, PartialEq)]
pub struct InspectRow {
    pub id: ElementId,
    /// A number that is the element's and no other's, for a list of rows to be keyed by.
    pub key: u64,
    /// How far below the root it is.
    pub depth: usize,
    /// How many elements are directly in it, those that are leaving included.
    pub children: usize,
    pub info: Inspection,
    /// Where it is drawn, in the coordinates of the window, scrolls and all; none if it was never
    /// placed.
    pub frame: Option<Rect>,
    /// Where its layout placed it to end up (differs from `frame` while an animated layout glides).
    pub target_frame: Option<Rect>,
    /// What its layout was last asked for.
    pub proposal: Option<ProposedSize>,
}

impl crate::view::foreach::IntoItemKey for ElementId {
    fn into_item_key(self) -> crate::view::foreach::ItemKey {
        crate::view::foreach::ItemKey::Number(self.number() as i64)
    }
}

/// A tree that is looked at: it is not kept alive by it.
#[derive(Clone)]
pub struct InspectedTree {
    tree: WeakTreeRef,
    root: ElementId,
}

/// The longest detail a row has, in characters.
pub const DETAIL_LIMIT: usize = 48;

/// `text` as a detail: up to [`DETAIL_LIMIT`] characters, with "…" where it was cut, and on one line.
pub fn detail_of(text: &str) -> String {
    let one_line: String = text
        .chars()
        .map(|character| if character == '\n' { ' ' } else { character })
        .collect();

    if one_line.chars().count() <= DETAIL_LIMIT {
        return one_line;
    }

    let mut cut: String = one_line.chars().take(DETAIL_LIMIT).collect();

    cut.push('…');

    cut
}

impl InspectedTree {
    pub fn new(tree: &TreeRef, root: ElementId) -> Self {
        Self {
            tree: tree.downgrade(),
            root,
        }
    }

    fn tree(&self) -> Option<TreeRef> {
        self.tree.upgrade()
    }

    /// Whether the tree is still there.
    pub fn alive(&self) -> bool {
        self.tree().is_some_and(|tree| tree.contains(self.root))
    }

    /// How many elements the tree has.
    pub fn len(&self) -> usize {
        self.tree().map_or(0, |tree| tree.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Monotonic `(structure_revision, layout_revision)` counters of the underlying tree so tools
    /// can detect changes in O(1) without polling.
    pub fn revisions(&self) -> (u64, u64) {
        self.tree().map_or((0, 0), |tree| tree.revisions())
    }

    /// Direct children of `id` in the inspected tree.
    pub fn children(&self, id: ElementId) -> Vec<ElementId> {
        self.tree()
            .map(|tree| tree.children(id))
            .unwrap_or_default()
    }

    /// Accessibility snapshot of the inspected window for the Accessibility tab.
    pub fn accessibility_snapshot(&self, title: &str, size: Size) -> Option<AccessSnapshot> {
        let tree = self.tree()?;
        if !tree.contains(self.root) {
            return None;
        }
        Some(build_accessibility_tree(&tree, self.root, title, size, None).snapshot())
    }

    /// Window-coordinate frame of the element backing `access_id`, if any.
    pub fn window_frame_of_access_id(&self, access_id: u64) -> Option<Rect> {
        let tree = self.tree()?;
        let element = element_of_access_id(access_id, &tree, self.root)?;
        self.window_frame(element)
    }

    /// Every element, an element before what is in it.
    pub fn rows(&self) -> Vec<InspectRow> {
        self.tree()
            .map(|tree| tree.inspect_rows(self.root))
            .unwrap_or_default()
    }

    /// The innermost element that a point of the window hits, if there is one. Only elements that can be
    /// hit are found: what is not drawn over, a gap in a padding or a plain container, is not.
    pub fn pick(&self, point: Point) -> Option<ElementId> {
        self.tree()?.hit_test(self.root, point).last().copied()
    }

    /// Where the element is drawn, in the coordinates of the window.
    pub fn window_frame(&self, id: ElementId) -> Option<Rect> {
        let tree = self.tree()?;
        let frame = tree.frame(id)?;
        let shift = tree.drawn_shift(id);

        Some(Rect::new(
            frame.x + shift.x,
            frame.y + shift.y,
            frame.width,
            frame.height,
        ))
    }

    /// The elements above this one, the root first.
    pub fn ancestors(&self, id: ElementId) -> Vec<ElementId> {
        let Some(tree) = self.tree() else {
            return Vec::new();
        };
        let mut above = Vec::new();
        let mut next = tree.parent(id);

        while let Some(parent) = next {
            above.push(parent);
            next = tree.parent(parent);
        }

        above.reverse();

        above
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_detail_is_one_line_and_cut_on_a_character_and_not_a_byte() {
        assert_eq!(detail_of("Hello"), "Hello");
        assert_eq!(detail_of("two\nlines"), "two lines");

        let long = "é".repeat(100);
        let cut = detail_of(&long);

        assert_eq!(cut.chars().count(), DETAIL_LIMIT + 1);
        assert!(cut.ends_with('…'));
        assert_eq!(
            detail_of(&"é".repeat(DETAIL_LIMIT)),
            "é".repeat(DETAIL_LIMIT)
        );
        assert_eq!(detail_of(""), "");
    }

    #[test]
    fn a_property_is_a_name_and_a_value() {
        let mut info = Inspection::default();

        info.property("font size", 14);
        info.property("line limit", "none");

        assert_eq!(
            info.properties,
            [
                ("font size", "14".to_owned()),
                ("line limit", "none".to_owned())
            ]
        );
    }
}
