//! Modifiers of an app's own: one made of others, and one that sets the environment.

mod common;

use common::Window;
use elg_geometry::{Alignment, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_render::display::Command;
use elg_ui::{
    DecorationModifier, DecorationPlacement, EffectModifier, Effects, EnvironmentExt,
    EnvironmentModifier, EnvironmentValues, EventHandler, EventModifier, EventResult,
    ForegroundKey, Handler, IntoProp, ModifierProtocolsExt, Mount, Rectangle, ShapeExt, TreeRef,
    View, ViewExt, ViewModifier, ViewModifierExt,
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

/// A red square of 4 behind, in front of or masking the content, and in the corner.
struct Corner(DecorationPlacement);

impl DecorationModifier for Corner {
    fn decoration(&self) -> View {
        Rectangle
            .fill(Color::new(1.0, 0.0, 0.0, 1.0))
            .frame(4.0, 4.0)
    }

    fn placement(&self) -> DecorationPlacement {
        self.0
    }

    fn alignment(&self) -> Alignment {
        Alignment::TOP_LEADING
    }
}

fn rect_commands(window: &Window) -> Vec<(Color, Rect)> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => match rect.fill {
                ShapeStyle::Color(color) => Some((color, rect.rect)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn a_modifier_that_adds_a_view_puts_it_behind_or_in_front_in_the_place_it_names() {
    let white = Color::new(1.0, 1.0, 1.0, 1.0);
    let content = || Rectangle.fill(white).frame(20.0, 20.0);
    let red = Color::new(1.0, 0.0, 0.0, 1.0);

    let behind = Window::fill(content().decoration_modifier(Corner(DecorationPlacement::Behind)));
    let fills = rect_commands(&behind);

    // Red first, then the content, in the corner of it.
    assert_eq!(fills.len(), 2, "{fills:?}");
    assert_eq!(fills[0].0, red);
    assert_eq!(fills[0].1, Rect::new(0.0, 0.0, 4.0, 4.0));

    let in_front =
        Window::fill(content().decoration_modifier(Corner(DecorationPlacement::InFront)));
    let fills = rect_commands(&in_front);

    assert_eq!(fills.last().map(|fill| fill.0), Some(red), "{fills:?}");

    // A mask is not drawn: what is outside it is cut from the content, in a layer.
    let masked = Window::fill(content().decoration_modifier(Corner(DecorationPlacement::Mask)));
    let drawn = masked.tree.paint(masked.root, 1.0).commands;

    assert!(
        drawn
            .iter()
            .any(|command| matches!(command, Command::Layer(_))),
        "{drawn:?}"
    );
    assert!(rect_commands(&masked).iter().all(|fill| fill.0 != red));
}

/// Half the opacity.
struct Half;

impl EffectModifier for Half {
    fn apply(&self, effects: &mut Effects) {
        effects.opacity = Some(0.5.into_prop());
    }
}

#[test]
fn a_modifier_that_sets_effects_changes_how_the_content_is_drawn() {
    let window = Window::fill(
        Rectangle
            .fill(Color::new(0.0, 0.0, 1.0, 1.0))
            .frame(10.0, 10.0)
            .effect_modifier(Half),
    );
    let fills = rect_commands(&window);

    assert_eq!(fills.len(), 1);
    assert!((fills[0].0.a - 0.5).abs() < 1e-4, "{:?}", fills[0].0);
}

/// Counts the pointer events that come to its view, and how many views it was made for.
struct Counting {
    made: Rc<Cell<u32>>,
    events: Rc<Cell<u32>>,
}

struct CountingHandler(Rc<Cell<u32>>);

impl EventHandler for CountingHandler {
    fn pointer(&mut self, _: &elg_ui::PointerEvent, _: Rect) -> EventResult {
        self.0.set(self.0.get() + 1);

        EventResult::NONE
    }
}

impl EventModifier for Counting {
    fn make_handler(&self) -> Handler {
        self.made.set(self.made.get() + 1);

        Handler::new(CountingHandler(self.events.clone()))
    }
}

#[test]
fn a_modifier_that_handles_events_gets_a_handler_for_each_mounted_view_and_its_events() {
    let (made, events) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
    let mut window = Window::new(
        Rectangle
            .fill(Color::new(0.0, 0.0, 1.0, 1.0))
            .frame(30.0, 30.0)
            .event_modifier(Counting {
                made: made.clone(),
                events: events.clone(),
            }),
    );

    assert_eq!(made.get(), 1);
    assert_eq!(events.get(), 0);

    window.click(50.0, 50.0);

    assert!(events.get() >= 2, "a press and a release: {}", events.get());
}
