//! In-place `ViewNode::update` regression tests for wrappers, graphics, and view-flow primitives.

mod common;

use common::{Window, square};
use elg_animation::Animation;
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    AccessRole, AccessibilityExt, Component, ContainerLayout, DecorationExt, EffectsExt,
    EnvironmentExt, EnvironmentKey, EnvironmentValues, EventExt, ForEach, HStack, If,
    ImplicitAnimationExt, IntoView, Layout, LayoutAnimationExt, LayoutChild, LayoutKey,
    LayoutValueExt, LifecycleExt, RunStyle, SizeObserverExt, StyledText, Text, TextRun, TokenSet,
    TokensExt, VStack, View, ViewExt, ViewModifier, ViewModifierExt, build_accessibility_tree,
    canvas, when,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn red() -> Color {
    Color::rgb(1.0, 0.0, 0.0)
}

fn blue() -> Color {
    Color::rgb(0.0, 0.0, 1.0)
}

fn refresh(window: &mut Window) {
    window.frame();
    elg_reactive::run_lifecycle_actions();
    window.relayout();
}

/// Mounts a single-row `ForEach` driven by `version` so updating `version` reconciles the row in place.
fn updatable(version: State<u32>, make: impl Fn(u32) -> View + 'static) -> Window {
    let items = elg_ui::Prop::from_fn(move || vec![(1_u32, version.get())]);

    Window::sized(
        VStack::new().spacing(0.0).child(ForEach::new(
            items,
            |item| item.0,
            move |item| make(item.1),
        )),
        200.0,
        200.0,
    )
}

fn first_row(window: &Window) -> elg_ui::ElementId {
    let fragment = window.tree.children(window.root)[0];
    let slot = window.tree.children(fragment)[0];

    if window.tree.name(slot) == Some("Transition") {
        window.tree.children(slot)[0]
    } else {
        slot
    }
}

fn labels(window: &Window) -> Vec<String> {
    let tree = build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        Size::new(200.0, 200.0),
        None,
    );

    tree.nodes
        .iter()
        .filter(|node| node.info.role == AccessRole::Label)
        .map(|node| node.info.label.clone())
        .collect()
}

#[test]
fn accessibility_decoration_and_effects_update_in_place_keeping_element_ids() {
    let version = State::new(0_u32);
    let mut window = updatable(version, |v| {
        Text::new(if v == 0 { "one" } else { "two" })
            .accessibility_label(if v == 0 { "first" } else { "second" })
            .background(if v == 0 { red() } else { blue() })
            .opacity(if v == 0 { 0.5 } else { 1.0 })
    });

    let effect_id = first_row(&window);
    let deco_id = window.tree.children(effect_id)[0];
    let access_id = window.tree.children(deco_id)[0];
    let bg_id = window.tree.children(deco_id)[1];
    let text_id = window.tree.children(access_id)[0];

    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), effect_id);
    assert_eq!(window.tree.children(effect_id)[0], deco_id);
    assert_eq!(window.tree.children(deco_id)[0], access_id);
    assert_eq!(window.tree.children(deco_id)[1], bg_id);
    assert_eq!(window.tree.children(access_id)[0], text_id);
    assert_eq!(labels(&window), ["second"]);
}

#[test]
fn handled_on_click_swaps_callback_without_cancelling_active_press() {
    let version = State::new(0_u32);
    let fired = Rc::new(RefCell::new(Vec::<u32>::new()));
    let fired_in = fired.clone();

    let mut window = updatable(version, move |v| {
        let fired = fired_in.clone();

        square().frame(40.0, 40.0).on_click(move |_| {
            fired.borrow_mut().push(v);
        })
    });

    let event_id = first_row(&window);

    // Begin press on version 0, then update parent to version 1 before releasing.
    window.move_to(10.0, 10.0);
    window.down(10.0, 10.0);
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), event_id, "EventElement kept in place");

    window.up(10.0, 10.0);

    assert_eq!(
        *fired.borrow(),
        vec![1],
        "active press completed with the updated callback"
    );
}

#[test]
fn focused_modifier_preserves_focus_and_rebinds_in_place() {
    let version = State::new(0_u32);
    let focus_a = State::new(false);
    let focus_b = State::new(false);

    let mut window = updatable(version, move |v| {
        let binding = if v == 0 {
            focus_a.binding()
        } else {
            focus_b.binding()
        };

        square().frame(40.0, 40.0).focusable(true).focused(binding)
    });

    let scope_id = first_row(&window);
    let target_id = window.tree.children(scope_id)[0];

    window.click(10.0, 10.0);
    refresh(&mut window);

    assert!(focus_a.get());
    assert_eq!(window.focus.focused(), Some(target_id));

    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), scope_id);
    assert_eq!(window.tree.children(scope_id)[0], target_id);
    // Focus stays intact and setting focus_b false now clears focus.
    focus_b.set(false);
    refresh(&mut window);

    assert_eq!(window.focus.focused(), None);
}

#[test]
fn lifecycle_swaps_disappear_callback_without_refiring_appear() {
    let show = State::new(true);
    let version = State::new(0_u32);
    let appears = Rc::new(Cell::new(0_u32));
    let disappears = Rc::new(RefCell::new(Vec::<u32>::new()));
    let appears_in = appears.clone();
    let disappears_in = disappears.clone();

    let mut window = updatable(version, move |v| {
        let appears = appears_in.clone();
        let disappears = disappears_in.clone();

        If::new(
            show,
            Text::new(if v == 0 { "a" } else { "b" })
                .on_appear(move || appears.set(appears.get() + 1))
                .on_disappear(move || disappears.borrow_mut().push(v)),
        )
        .into_view()
    });

    refresh(&mut window);
    assert_eq!(appears.get(), 1);
    assert!(disappears.borrow().is_empty());

    version.set(1);
    refresh(&mut window);

    assert_eq!(appears.get(), 1, "on_appear must not re-fire on update");
    assert!(disappears.borrow().is_empty());

    show.set(false);
    refresh(&mut window);

    assert_eq!(
        *disappears.borrow(),
        vec![1],
        "on_disappear runs the latest swapped closure"
    );
}

#[test]
fn size_observer_swaps_callback_without_spurious_refire() {
    let version = State::new(0_u32);
    let calls = Rc::new(RefCell::new(Vec::<(u32, u32)>::new()));
    let calls_in = calls.clone();

    let mut window = updatable(version, move |v| {
        let calls = calls_in.clone();
        let side = if v < 2 { 40.0 } else { 80.0 };

        square().frame(side, side).on_size_change(move |size| {
            calls.borrow_mut().push((v, size.width));
        })
    });

    window.tree.notify_render_size(1.0);
    assert_eq!(*calls.borrow(), vec![(0, 40)]);

    // Same size, new callback version: must not re-fire.
    version.set(1);
    refresh(&mut window);
    window.tree.notify_render_size(1.0);
    assert_eq!(*calls.borrow(), vec![(0, 40)]);

    // Size changes: must fire the new version 2 callback.
    version.set(2);
    refresh(&mut window);
    window.tree.notify_render_size(1.0);
    assert_eq!(*calls.borrow(), vec![(0, 40), (2, 80)]);
}

struct RankKey;

impl LayoutKey for RankKey {
    type Value = u32;
    const NAME: &'static str = "test.rank";

    fn default_value() -> u32 {
        0
    }
}

struct ReadRank(Rc<Cell<u32>>);

impl ContainerLayout for ReadRank {
    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        if let Some(child) = children.first() {
            self.0.set(child.value::<RankKey>(layout));
            child.size_that_fits(layout, proposal)
        } else {
            Size::default()
        }
    }

    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) {
        if let Some(child) = children.first() {
            child.place(layout, Point::new(bounds.x, bounds.y), proposal);
        }
    }
}

#[test]
fn layout_value_updates_in_place_and_invalidates_layout() {
    let version = State::new(1_u32);
    let seen = Rc::new(Cell::new(0_u32));
    let seen_in = seen.clone();

    let mut window = updatable(version, move |v| {
        ReadRank(seen_in.clone()).view(vec![
            square().frame(20.0, 20.0).layout_value::<RankKey>(v * 10),
        ])
    });

    let container_id = first_row(&window);
    let child_id = window.tree.children(container_id)[0];

    assert_eq!(seen.get(), 10);

    version.set(3);
    refresh(&mut window);

    assert_eq!(window.tree.children(container_id)[0], child_id);
    assert_eq!(seen.get(), 30);
}

#[test]
fn when_and_if_update_children_in_place() {
    let version = State::new(0_u32);
    let show_when = State::new(false);
    let show_if = State::new(true);

    let mut window = updatable(version, move |v| {
        let label = if v == 0 { "a" } else { "b" };

        VStack::new()
            .child(when(show_when, Text::new(label)))
            .child(If::new(show_if, Text::new(label)).otherwise(Text::new("off")))
            .into_view()
    });

    let stack_id = first_row(&window);
    let when_id = window.tree.children(stack_id)[0];
    let when_child = window.tree.children(when_id)[0];
    let if_id = window.tree.children(stack_id)[1];
    let if_child = window.tree.children(if_id)[0];

    version.set(1);
    refresh(&mut window);

    assert_eq!(window.tree.children(stack_id)[0], when_id);
    assert_eq!(window.tree.children(when_id)[0], when_child);
    assert_eq!(window.tree.children(stack_id)[1], if_id);
    assert_eq!(window.tree.children(if_id)[0], if_child);
    assert_eq!(labels(&window), ["b"]);

    show_when.set(true);
    refresh(&mut window);
    assert_eq!(labels(&window), ["b", "b"]);
}

#[test]
fn foreach_new_and_signals_update_in_place_preserving_rows_and_signals() {
    let version = State::new(0_u32);
    let list_a = State::new(vec![(1_u32, "alpha"), (2, "beta")]);
    let list_b = State::new(vec![(1_u32, "one"), (2, "two")]);

    let mut window = updatable(version, move |v| {
        VStack::new()
            .child(ForEach::new(
                list_a,
                |item| item.0,
                move |item| Text::new(format!("{}-{v}", item.1)),
            ))
            .child(ForEach::signals(
                list_b,
                |item| item.0,
                move |item| Text::new(move || format!("{}-{v}", item.get().1)),
            ))
            .into_view()
    });

    let stack_id = first_row(&window);
    let frag_a = window.tree.children(stack_id)[0];
    let frag_b = window.tree.children(stack_id)[1];
    let rows_a_before = window.tree.children(frag_a);
    let rows_b_before = window.tree.children(frag_b);

    assert_eq!(labels(&window), ["alpha-0", "beta-0", "one-0", "two-0"]);

    version.set(1);
    refresh(&mut window);

    assert_eq!(window.tree.children(frag_a), rows_a_before);
    assert_eq!(window.tree.children(frag_b), rows_b_before);
    assert_eq!(labels(&window), ["alpha-1", "beta-1", "one-1", "two-1"]);

    // Verify `ForEach::signals` kept live `State<T>` handles (no use-after-dispose).
    list_b.set(vec![(1, "uno"), (2, "dos")]);
    refresh(&mut window);

    assert_eq!(window.tree.children(frag_b), rows_b_before);
    assert_eq!(labels(&window), ["alpha-1", "beta-1", "uno-1", "dos-1"]);
}

struct StatefulCard {
    suffix: u32,
}

impl ViewModifier for StatefulCard {
    fn body(&self, content: View) -> View {
        let counter = State::new(42_u32);
        let suffix = self.suffix;

        HStack::new()
            .child(content)
            .child(Text::new(move || format!("{}:{suffix}", counter.get())))
            .into_view()
    }
}

struct KeptChild {
    label: &'static str,
}

impl Component for KeptChild {
    fn body(&self) -> impl IntoView {
        let clicks = State::new(0_u32);
        let label = self.label;

        Text::new(move || format!("{label}:{}", clicks.get())).on_click(move |_| {
            clicks.set(clicks.peek() + 1);
        })
    }
}

#[test]
fn view_modifier_keeps_state_and_updates_in_place() {
    let version = State::new(1_u32);
    let mut window = updatable(version, |v| {
        KeptChild {
            label: if v == 1 { "hi" } else { "yo" },
        }
        .modifier(StatefulCard { suffix: v })
    });

    let stack_id = first_row(&window);
    assert_eq!(labels(&window), ["hi:0", "42:1"]);

    // Mutate state inside the modified child, then re-render parent.
    window.click(5.0, 5.0);
    refresh(&mut window);
    assert_eq!(labels(&window), ["hi:1", "42:1"]);

    version.set(2);
    refresh(&mut window);

    assert_eq!(first_row(&window), stack_id);
    assert_eq!(labels(&window), ["yo:1", "42:2"]);
}

#[test]
fn styled_text_and_canvas_update_in_place() {
    let version = State::new(0_u32);
    let mut window = updatable(version, |v| {
        let color = if v == 0 { red() } else { blue() };
        let styled = StyledText::new([
            TextRun::new(if v == 0 { "hello" } else { "world" })
                .style(RunStyle::new().color(color)),
            TextRun::new("").attachment(square().frame(10.0, 10.0)),
        ]);
        let drawn = canvas(move |ctx| {
            ctx.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), color);
        })
        .frame(10.0, 10.0);

        VStack::new().child(styled).child(drawn).into_view()
    });

    let stack_id = first_row(&window);
    let styled_id = window.tree.children(stack_id)[0];
    let attachment_id = window.tree.children(styled_id)[0];
    let frame_id = window.tree.children(stack_id)[1];
    let canvas_id = window.tree.children(frame_id)[0];

    version.set(1);
    refresh(&mut window);

    assert_eq!(window.tree.children(stack_id)[0], styled_id);
    assert_eq!(window.tree.children(styled_id)[0], attachment_id);
    assert_eq!(window.tree.children(frame_id)[0], canvas_id);
    assert_eq!(labels(&window), ["world"]);

    let list = window.tree.paint(window.root, 1.0);
    let has_blue = list.commands.iter().any(|cmd| match cmd {
        Command::Rect(rect) => rect.fill == ShapeStyle::Color(blue()),
        _ => false,
    });
    assert!(has_blue, "canvas redrew with the updated closure");
}

struct CustomNumberKey;

impl EnvironmentKey for CustomNumberKey {
    type Value = u32;
    const NAME: &'static str = "test.custom_number";

    fn default_value(_environment: &EnvironmentValues) -> u32 {
        0
    }
}

struct ReadCustomNumber;

impl Component for ReadCustomNumber {
    fn body(&self) -> impl IntoView {
        Text::new(elg_ui::Prop::from_environment(|env| {
            env.get::<CustomNumberKey>().to_string()
        }))
    }
}

#[test]
fn environment_tokens_and_animation_modifiers_update_in_place() {
    let version = State::new(0_u32);
    let watched = State::new(0_u32);

    let mut window = updatable(version, move |v| {
        let tokens = TokenSet::new().length("app.gap", if v == 0 { 4.0 } else { 12.0 });

        ReadCustomNumber
            .environment::<CustomNumberKey>(v * 5)
            .tokens(tokens)
            .animates_layout(v == 0)
            .animation(Animation::linear(0.2), watched)
    });

    let text_id = first_row(&window);
    assert_eq!(labels(&window), ["0"]);

    version.set(3);
    refresh(&mut window);

    assert_eq!(first_row(&window), text_id);
    assert_eq!(labels(&window), ["15"]);
}
