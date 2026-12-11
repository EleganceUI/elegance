//! What the inspector window shows and reads: the rows of the tree of the window it inspects, which
//! of them are folded, which is selected.

use elg_reactive::{State, without_scope};
use elg_ui::{ElementId, InspectRow, InspectedTree, ScrollPosition};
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
    pub collapsed: State<Vec<ElementId>>,
    /// Where the list of rows is scrolled to.
    pub scroll: ScrollPosition,
}

impl Model {
    pub fn new(title: &str, tree: InspectedTree) -> Rc<Self> {
        let rows = tree.rows();
        let (rows, selected, collapsed) =
            without_scope(|| (State::new(rows), State::new(None), State::new(Vec::new())));

        Rc::new(Self {
            tree,
            title: title.to_owned(),
            rows,
            selected,
            collapsed,
            scroll: ScrollPosition::new(),
        })
    }

    /// Reads the tree again. What was selected or folded and is gone is forgotten: an element is
    /// named by its id, which says that it is not there any more.
    pub fn refresh(&self) {
        let rows = self.tree.rows();

        if let Some(selected) = self.selected.peek()
            && !rows.iter().any(|row| row.id == selected)
        {
            self.selected.set(None);
        }

        let collapsed = self.collapsed.peek();
        let still: Vec<ElementId> = collapsed
            .iter()
            .copied()
            .filter(|id| rows.iter().any(|row| row.id == *id))
            .collect();

        if still.len() != collapsed.len() {
            self.collapsed.set(still);
        }

        self.rows.set(rows);
    }

    pub fn select(&self, id: Option<ElementId>) {
        self.selected.set(id);
    }

    /// Folds the element, or unfolds it.
    pub fn toggle(&self, id: ElementId) {
        let mut collapsed = self.collapsed.peek();

        if let Some(at) = collapsed.iter().position(|folded| *folded == id) {
            collapsed.remove(at);
        } else {
            collapsed.push(id);
        }

        self.collapsed.set(collapsed);
    }

    pub fn is_collapsed(&self, id: ElementId) -> bool {
        self.collapsed.get().contains(&id)
    }

    /// The row of the element that is selected.
    pub fn selected_row(&self) -> Option<InspectRow> {
        let selected = self.selected.get()?;

        self.rows.get().into_iter().find(|row| row.id == selected)
    }
}

impl Drop for Model {
    fn drop(&mut self) {
        self.rows.dispose();
        self.selected.dispose();
        self.collapsed.dispose();
    }
}

/// The rows that are shown: all of them but what is inside an element that is folded.
pub fn visible_rows(rows: &[InspectRow], collapsed: &[ElementId]) -> Vec<InspectRow> {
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
        let shown = visible_rows(&rows, &[inner]);
        let details: Vec<&str> = shown.iter().map(|row| row.info.detail.as_str()).collect();

        assert_eq!(details, ["", "", "c"]);

        // Folding the root hides everything under it.
        assert_eq!(visible_rows(&rows, &[rows[0].id]).len(), 1);
        assert_eq!(visible_rows(&rows, &[]).len(), 5);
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
