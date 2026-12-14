//! Modifiers of an app's own: one made of others, and one that sets the environment.

mod common;

use common::Window;
use elg_geometry::{ProposedSize, Size};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::Command;
use elg_ui::{
    EnvironmentExt, EnvironmentModifier, EnvironmentValues, ForegroundKey, Mount, Rectangle,
    TreeRef, View, ViewExt, ViewModifier, ViewModifierExt,
};
use std::cell::Cell;
use std::rc::Rc;

/// Space of 5 around the content, and a count of how often it was made.
struct Margin(Rc<Cell<u32>>);

impl ViewModifier for Margin {
    fn body(&self, content: View) -> View {
        self.0.set(self.0.get() + 1);

        content.padding(5.0)
    }
}

fn size_of(view: &View) -> Size {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, view, EnvironmentValues::new());

    tree.size_that_fits(
        mount.root(),
        ProposedSize {
            width: None,
            height: None,
        },
    )
}

#[test]
fn a_modifier_made_of_others_wraps_the_view_each_time_it_is_mounted() {
    let made = Rc::new(Cell::new(0));
    let view = Rectangle.frame(10.0, 10.0).modifier(Margin(made.clone()));

    // Not before it is mounted.
    assert_eq!(made.get(), 0);
    assert_eq!(size_of(&view), Size::new(20.0, 20.0));
    assert_eq!(made.get(), 1);

    size_of(&view);

    assert_eq!(made.get(), 2);
}

/// The foreground red for what is inside.
struct Red;

impl EnvironmentModifier for Red {
    fn apply(&self, values: &mut EnvironmentValues) {
        values.set::<ForegroundKey>(Color::new(1.0, 0.0, 0.0, 1.0));
    }
}

#[test]
fn a_modifier_of_the_environment_sets_it_for_what_is_inside() {
    let window = Window::fill(Rectangle.frame(10.0, 10.0).environment_modifier(Red));
    let fills: Vec<ShapeStyle> = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.fill),
            _ => None,
        })
        .collect();

    assert_eq!(fills, [ShapeStyle::Color(Color::new(1.0, 0.0, 0.0, 1.0))]);
}
