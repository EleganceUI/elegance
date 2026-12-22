//! What the inspector window shows and reads: the rows of the tree of the window it inspects, which
//! of them are folded, which is selected.

use super::stats::FrameStats;
use crate::window::WindowHandle;
use elg_reactive::{State, without_scope};
use elg_ui::{ElementId, InspectRow, InspectedTree, ScrollPosition};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// The state of an inspector. Its states belong to no scope, as the window that reads them is not
/// made in one, and end with it.
pub(crate) struct Model {
    tree: InspectedTree,
    /// The title of the window that is inspected.
    pub title: String,
    /// Every element, as it was when it was last read.
    pub rows: State<Vec<InspectRow>>,
    /// The element that is selected, if it is still there.
    pub selected: State<Option<ElementId>>,
    /// The elements whose insides are folded.
    pub collapsed: State<HashSet<ElementId>>,
    /// Where the list of rows is scrolled to.
    pub scroll: ScrollPosition,
    /// What the last frame of the window cost.
    pub stats: State<FrameStats>,
    /// The element that the pointer is over, while one is being picked.
    pub hovered: State<Option<ElementId>>,
    /// Whether the next press in the inspected window picks the element that it is on.
    pub picking: State<bool>,
    /// The window that is inspected, which is asked for a frame when what is marked in it changes.
    target: RefCell<Option<WindowHandle>>,
}

impl Model {
    pub fn new(title: &str, tree: InspectedTree) -> Rc<Self> {
        let rows = tree.rows();
        let (rows, selected, collapsed, stats, hovered, picking) = without_scope(|| {
            (
                State::new(rows),
                State::new(None),
                State::new(HashSet::new()),
                State::new(FrameStats::default()),
                State::new(None),
                State::new(false),
            )
        });

        Rc::new(Self {
            tree,
            title: title.to_owned(),
            rows,
            selected,
            collapsed,
            scroll: ScrollPosition::new(),
            stats,
            hovered,
            picking,
            target: RefCell::new(None),
        })
    }

    /// The tree that is inspected.
    pub fn tree(&self) -> &InspectedTree {
        &self.tree
    }

    /// Says which window is inspected, which is drawn again when what is marked in it changes.
    pub fn set_target(&self, window: WindowHandle) {
        *self.target.borrow_mut() = Some(window);
    }

    fn redraw_target(&self) {
        if let Some(window) = self.target.borrow().as_ref() {
            window.request_frame();
        }
    }

    /// Reads the tree again. What was selected or folded and is gone is forgotten: an element is
    /// named by its id, which says that it is not there any more.
    pub fn refresh(&self) {
        let rows = self.tree.rows();
        let live_ids: HashSet<ElementId> = rows.iter().map(|row| row.id).collect();

        if let Some(selected) = self.selected.peek()
            && !live_ids.contains(&selected)
        {
            self.selected.set(None);
        }

        let prune = self
            .collapsed
            .peek_with(|collapsed| collapsed.iter().any(|id| !live_ids.contains(id)));

        if prune {
            self.collapsed.update(|collapsed| {
                collapsed.retain(|id| live_ids.contains(id));
            });
        }

        // Skip notifying subscribers when nothing in the inspected tree changed.
        if self.rows.peek_with(|prev| *prev != rows) {
            self.rows.set(rows);
        }
    }

    /// Starts picking, or stops it. What was hovered is let go.
    pub fn set_picking(&self, picking: bool) {
        self.picking.set(picking);
        self.hover(None);
    }

    /// The element that the pointer is over, if it changed.
    pub fn hover(&self, id: Option<ElementId>) {
        if self.hovered.peek() != id {
            self.hovered.set(id);
            self.redraw_target();
        }
    }

    /// Makes the element visible in the tree: what it is inside is unfolded, and the list is
    /// scrolled to it.
    pub fn reveal(&self, id: ElementId) {
        let above = self.tree.ancestors(id);
        let needs_unfold = self
            .collapsed
            .peek_with(|collapsed| above.iter().any(|ancestor| collapsed.contains(ancestor)));

        if needs_unfold {
            self.collapsed.update(|collapsed| {
                for ancestor in &above {
                    collapsed.remove(ancestor);
                }
            });
        }

        self.scroll.scroll_to(id);
    }

    pub fn select(&self, id: Option<ElementId>) {
        self.selected.set(id);
        self.redraw_target();
    }

    /// Folds the element, or unfolds it.
    pub fn toggle(&self, id: ElementId) {
        self.collapsed.update(|collapsed| {
            if !collapsed.remove(&id) {
                collapsed.insert(id);
            }
        });
    }

    pub fn is_collapsed(&self, id: ElementId) -> bool {
        self.collapsed.with(|collapsed| collapsed.contains(&id))
    }

    /// The row of the element that is selected.
    pub fn selected_row(&self) -> Option<InspectRow> {
        let selected = self.selected.get()?;

        self.rows
            .with(|rows| rows.iter().find(|row| row.id == selected).cloned())
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        self.rows.dispose();
        self.selected.dispose();
        self.collapsed.dispose();
        self.stats.dispose();
        self.hovered.dispose();
        self.picking.dispose();
    }
}

/// The rows that are shown: all of them but what is inside an element that is folded.
pub fn visible_rows(rows: &[InspectRow], collapsed: &HashSet<ElementId>) -> Vec<InspectRow> {
    let mut shown = Vec::with_capacity(rows.len());
    // The depth of the folded element whose insides are being skipped.
    let mut skipping: Option<usize> = None;

    for row in rows {
        if let Some(depth) = skipping {
            if row.depth > depth {
                continue;
            }

            skipping = None;
        }

        shown.push(row.clone());

        if collapsed.contains(&row.id) {
            skipping = Some(row.depth);
        }
    }

    shown
}

/// The lines of the panel that tells of one element: what it is, where, and what it says of itself.
pub fn details_of(row: &InspectRow) -> Vec<(String, String)> {
    let mut lines = vec![("view".to_owned(), row.info.name.clone())];

    if !row.info.detail.is_empty() {
        lines.push(("detail".to_owned(), row.info.detail.clone()));
    }

    lines.push((
        "frame".to_owned(),
        row.frame.map_or_else(
            || "not placed".to_owned(),
            |frame| {
                format!(
                    "{:.1}, {:.1}  {:.1} × {:.1}",
                    frame.x, frame.y, frame.width, frame.height
                )
            },
        ),
    ));
    lines.push((
        "proposed".to_owned(),
        row.proposal.map_or_else(
            || "nothing yet".to_owned(),
            |proposal| {
                let side = |length: Option<f32>| {
                    length.map_or_else(|| "none".to_owned(), |length| format!("{length:.1}"))
                };

                format!("{} × {}", side(proposal.width), side(proposal.height))
            },
        ),
    ));
    lines.push(("children".to_owned(), row.children.to_string()));

    for (name, value) in &row.info.properties {
        lines.push(((*name).to_owned(), value.clone()));
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::{ProposedSize, Rect};
    use elg_ui::{Inspection, IntoView, Text, TreeRef, VStack};

    /// A tree of two stacks and three texts, and its rows. The mount is kept as long as they are read.
    fn rows() -> (elg_ui::Mount, Vec<InspectRow>) {
        let tree = TreeRef::new();
        let view = VStack::new()
            .child(VStack::new().child(Text::new("a")).child(Text::new("b")))
            .child(Text::new("c"))
            .into_view();
        let mount = elg_ui::Mount::new(&tree, &view, elg_ui::EnvironmentValues::new());

        tree.place_settled(
            mount.root(),
            elg_geometry::Point::default(),
            ProposedSize::default(),
        );

        let found = InspectedTree::new(&tree, mount.root()).rows();

        (mount, found)
    }

    #[test]
    fn what_is_inside_a_folded_element_is_not_shown_and_the_rest_is() {
        let (_mount, rows) = rows();
        let names: Vec<&str> = rows.iter().map(|row| row.info.detail.as_str()).collect();

        assert_eq!(names, ["", "", "a", "b", "c"]);

        // Folding the inner stack hides a and b.
        let inner = rows[1].id;
        let shown = visible_rows(&rows, &HashSet::from([inner]));
        let details: Vec<&str> = shown.iter().map(|row| row.info.detail.as_str()).collect();

        assert_eq!(details, ["", "", "c"]);

        // Folding the root hides everything under it.
        assert_eq!(visible_rows(&rows, &HashSet::from([rows[0].id])).len(), 1);
        assert_eq!(visible_rows(&rows, &HashSet::new()).len(), 5);
    }

    #[test]
    fn a_row_is_told_of_in_lines_of_what_it_is_where_it_is_and_what_it_says() {
        let mut info = Inspection {
            name: "Text".to_owned(),
            detail: "Hello".to_owned(),
            ..Inspection::default()
        };

        info.property("line limit", "none");

        let row = InspectRow {
            id: rows().1[0].id,
            key: 1,
            depth: 0,
            children: 0,
            info,
            frame: Some(Rect::new(1.0, 2.0, 30.0, 10.0)),
            proposal: Some(ProposedSize {
                width: Some(100.0),
                height: None,
            }),
        };
        let lines = details_of(&row);

        assert_eq!(lines[0], ("view".to_owned(), "Text".to_owned()));
        assert_eq!(lines[1], ("detail".to_owned(), "Hello".to_owned()));
        assert_eq!(lines[2].1, "1.0, 2.0  30.0 × 10.0");
        assert_eq!(lines[3].1, "100.0 × none");
        assert_eq!(lines[4], ("children".to_owned(), "0".to_owned()));
        assert_eq!(lines[5], ("line limit".to_owned(), "none".to_owned()));
    }

    #[test]
    fn what_is_selected_or_folded_and_is_gone_is_forgotten_by_a_refresh() {
        let tree = TreeRef::new();
        let view = VStack::new().child(Text::new("a")).into_view();
        let mount = elg_ui::Mount::new(&tree, &view, elg_ui::EnvironmentValues::new());
        let model = Model::new("T", InspectedTree::new(&tree, mount.root()));
        let rows = model.rows.get();

        model.select(Some(rows[1].id));
        model.toggle(rows[0].id);

        assert_eq!(model.selected_row().map(|row| row.id), Some(rows[1].id));
        assert!(model.is_collapsed(rows[0].id));

        // The mount ends, and its elements go.
        drop(mount);
        model.refresh();

        assert_eq!(model.selected.get(), None);
        assert!(model.collapsed.get().is_empty());
    }
}
