//! What a tool that shows a tree is told of it: a name, a detail and some properties for each
//! element, and where it is.

use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use elg_geometry::{Point, ProposedSize, Rect};

/// What an element says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inspection {
    /// What it is: the name of its view.
    pub name: String,
    /// One line that tells it from the others of its kind: the text of a text.
    pub detail: String,
    /// What else there is to know, as names and values.
    pub properties: Vec<(&'static str, String)>,
}

impl Inspection {
    pub fn property(&mut self, name: &'static str, value: impl ToString) {
        self.properties.push((name, value.to_string()));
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
