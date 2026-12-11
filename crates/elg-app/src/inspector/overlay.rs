//! The rectangles that mark elements of the inspected window, drawn over its content.

use elg_geometry::CornerRadii;
use elg_paint::{Color, ShapeStyle};
use elg_render::display::{Command, RectCommand};
use elg_ui::{ElementId, InspectedTree};

/// The colour of the element that is selected.
const SELECTED: Color = Color::new(0.24, 0.56, 1.0, 1.0);

/// The colour of the element that the pointer is over while picking.
const HOVERED: Color = Color::new(1.0, 0.55, 0.2, 1.0);

/// How much of the colour is the fill of the mark.
const FILL: f32 = 0.12;

/// The marks for the elements that are selected and hovered, where they are drawn in the window:
/// those that are gone, or not placed, have none.
pub fn commands(
    tree: &InspectedTree,
    selected: Option<ElementId>,
    hovered: Option<ElementId>,
) -> Vec<Command> {
    [(hovered, HOVERED), (selected, SELECTED)]
        .into_iter()
        .filter_map(|(id, color)| {
            let rect = tree.window_frame(id?)?;

            Some(Command::Rect(RectCommand {
                rect,
                radii: CornerRadii::default(),
                fill: ShapeStyle::Color(color.with_opacity(FILL)),
                border: color,
                border_width: 1.5,
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::{Point, ProposedSize};
    use elg_ui::{EnvironmentValues, IntoView, Mount, Text, TreeRef, VStack};

    #[test]
    fn a_mark_is_where_the_element_is_drawn_and_what_is_gone_has_none() {
        let tree = TreeRef::new();
        let view = VStack::new()
            .child(Text::new("a"))
            .child(Text::new("b"))
            .into_view();
        let mount = Mount::new(&tree, &view, EnvironmentValues::new());

        tree.place_settled(mount.root(), Point::default(), ProposedSize::default());

        let inspected = InspectedTree::new(&tree, mount.root());
        let rows = inspected.rows();
        let second = rows[2].id;
        let marks = commands(&inspected, Some(second), None);

        assert_eq!(marks.len(), 1);

        let Command::Rect(mark) = &marks[0] else {
            panic!("{marks:?}");
        };

        assert_eq!(Some(mark.rect), inspected.window_frame(second));
        assert_eq!(mark.border, SELECTED);
        assert_eq!(mark.border_width, 1.5);

        // The hovered one is marked first, in its own colour, and the selected over it.
        let both = commands(&inspected, Some(second), Some(rows[1].id));

        assert_eq!(both.len(), 2);
        assert!(matches!(&both[0], Command::Rect(m) if m.border == HOVERED));
        assert!(commands(&inspected, None, None).is_empty());

        drop(mount);

        assert!(commands(&inspected, Some(second), None).is_empty());
    }
}
