//! In-place `ViewNode::update` regression tests for wrappers, graphics, and view-flow primitives.

mod common;

use common::{Window, square};
use elg_animation::Animation;
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle, UnitPoint};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    AccessRole, AccessibilityExt, AnimationExt, Component, ContainerLayout, Environment,
    EnvironmentExt, EnvironmentKey, EnvironmentValues, EventExt, ForEach, HSplitView, HStack, If,
    IntoView, Layout, LayoutChild, LayoutExt, LayoutKey, LazyVStack, Length, LifecycleExt, Match,
    Menu, MenuItem, ModifierExt, Navigator, OverlayExt, Placement, Prop, Router, RouterKey,
    ScrollFit, ScrollPosition, ScrollView, Spacer, StyleExt, Text, TokenSet, UntypedRoute, VStack,
    View, ViewModifier, build_accessibility_tree, canvas, when, window_layer,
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
        .into_view()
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
fn a_text_with_a_view_in_it_and_a_canvas_update_in_place() {
    let version = State::new(0_u32);
    let mut window = updatable(version, |v| {
        let color = if v == 0 { red() } else { blue() };
        let styled = Text::new("")
            .child(Text::new(if v == 0 { "hello" } else { "world" }).foreground_style(color))
            .child(square().frame(10.0, 10.0));
        let drawn = canvas(move |ctx| {
            ctx.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), color);
        })
        .frame(10.0, 10.0);

        VStack::new().child(styled).child(drawn).into_view()
    });

    let stack_id = first_row(&window);
    let styled_id = window.tree.children(stack_id)[0];
    let views_id = window.tree.children(styled_id)[0];
    let square_id = window.tree.children(views_id)[1];
    let frame_id = window.tree.children(stack_id)[1];
    let canvas_id = window.tree.children(frame_id)[0];

    version.set(1);
    refresh(&mut window);

    assert_eq!(window.tree.children(stack_id)[0], styled_id);
    assert_eq!(window.tree.children(styled_id)[0], views_id);
    assert_eq!(window.tree.children(views_id)[1], square_id);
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
            .into_view()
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

#[test]
fn scroll_view_and_lazy_stack_preserve_scroll_offset_and_rows_across_updates() {
    let version = State::new(0_u32);
    let position = ScrollPosition::new();
    let items = State::new((0_u32..40).collect::<Vec<_>>());
    let pos_in = position.clone();

    let mut window = updatable(version, move |v| {
        ScrollView::new(LazyVStack::new(ForEach::signals(
            items,
            |item| *item,
            move |item| {
                Text::new(move || format!("row-{}-v{v}", item.get()))
                    .frame_with(|o| o.min_height(30.0))
            },
        )))
        .position(pos_in.clone())
        .frame(200.0, 120.0)
    });

    let frame_id = first_row(&window);
    let scroll_id = window.tree.children(frame_id)[0];
    let lazy_id = window.tree.children(scroll_id)[0];

    position.scroll_to_offset(Point::new(0.0, 300.0));
    refresh(&mut window);
    let scrolled_y = position.offset().y;
    assert!(
        scrolled_y > 200.0,
        "expected scroll offset > 200, got {scrolled_y}"
    );

    let rows_before = window.tree.children(lazy_id);
    assert!(!rows_before.is_empty());

    version.set(1);
    refresh(&mut window);

    assert_eq!(window.tree.children(frame_id)[0], scroll_id);
    assert_eq!(window.tree.children(scroll_id)[0], lazy_id);
    assert_eq!(
        window.tree.children(lazy_id),
        rows_before,
        "realized lazy rows kept in place"
    );
    assert!(
        (position.offset().y - scrolled_y).abs() < 0.5,
        "scroll offset preserved across parent update"
    );
    assert!(
        labels(&window).iter().any(|l| l.ends_with("-v1")),
        "lazy rows updated with new parent closure"
    );
}

#[test]
fn split_view_preserves_dragged_divider_position_and_active_drag_across_updates() {
    let version = State::new(0_u32);

    let mut window = updatable(version, |v| {
        HSplitView::new()
            .pane(
                Text::new(if v == 0 { "left-0" } else { "left-1" }).frame_with(|o| {
                    o.width(Length::Fill)
                        .min_width(40.0)
                        .ideal_width(100.0)
                        .max_width(160.0)
                }),
            )
            .pane(
                Text::new(if v == 0 { "right-0" } else { "right-1" })
                    .frame_with(|o| o.width(Length::Fill).min_width(40.0)),
            )
            .frame(200.0, 100.0)
    });

    refresh(&mut window);

    let frame_id = first_row(&window);
    let split_id = window.tree.children(frame_id)[0];
    let left_id = window.tree.children(split_id)[0];
    let left_before = window.tree.frame(left_id).unwrap().width;
    assert!((left_before - 100.0).abs() < 2.0, "got {left_before}");

    // Start dragging the divider at x = 100, move to x = 130, update parent mid-drag, then move to x = 140.
    window.move_to(100.0, 50.0);
    window.down(100.0, 50.0);
    window.move_to(130.0, 50.0);
    refresh(&mut window);

    let mid_width = window.tree.frame(left_id).unwrap().width;
    assert!(
        mid_width > 120.0,
        "expected mid-drag width > 120, got {mid_width}"
    );

    version.set(1);
    refresh(&mut window);

    assert_eq!(window.tree.children(frame_id)[0], split_id);
    assert_eq!(window.tree.children(split_id)[0], left_id);
    assert_eq!(labels(&window), ["left-1", "right-1"]);

    // Continue active drag after parent update.
    window.move_to(140.0, 50.0);
    window.up(140.0, 50.0);
    refresh(&mut window);

    let final_width = window.tree.frame(left_id).unwrap().width;
    assert!(
        final_width > mid_width,
        "active divider drag continued after update: mid={mid_width}, final={final_width}"
    );
}

#[test]
fn a_router_keeps_its_history_and_the_state_of_its_pages_across_updates() {
    let version = State::new(0_u32);
    let navigator: Rc<RefCell<Navigator>> = Rc::default();
    let found = navigator.clone();

    let mut window = updatable(version, move |v| {
        let found = found.clone();

        // The history of a local router is made with it: the first one goes on.
        Router::<UntypedRoute>::local("/root")
            .render(move |route| {
                *found.borrow_mut() = Environment::<RouterKey>::new().get();

                let label = match (route.url().path().as_str(), v) {
                    ("/root", 0) => "root-0",
                    ("/root", _) => "root-1",
                    (_, 0) => "detail-0",
                    _ => "detail-1",
                };

                KeptChild { label }.into_view()
            })
            .into_view()
            .frame(200.0, 150.0)
    });

    refresh(&mut window);

    // Each page counts the clicks on it.
    window.click(100.0, 75.0);
    refresh(&mut window);
    assert_eq!(labels(&window), ["root-0:1"]);

    let navigator = navigator.borrow().clone();

    navigator.push_url("/detail");
    refresh(&mut window);
    window.click(100.0, 75.0);
    refresh(&mut window);
    window.click(100.0, 75.0);
    refresh(&mut window);
    assert_eq!(labels(&window), ["detail-0:2"]);

    // Re-render parent: the page stays mounted, keeps its count, and shows the updated label.
    version.set(1);
    refresh(&mut window);
    assert_eq!(labels(&window), ["detail-1:2"]);

    // So is the page that was covered meanwhile, once Back shows it.
    assert!(navigator.back());
    refresh(&mut window);
    assert_eq!(labels(&window), ["root-1:1"]);
}

#[test]
fn popover_stays_open_and_updates_live_content_across_parent_updates() {
    let version = State::new(0_u32);
    let open = State::new(true);

    let mut window = Window::sized(
        window_layer(VStack::new().spacing(0.0).child(ForEach::new(
            elg_ui::Prop::from_fn(move || vec![(1_u32, version.get())]),
            |item| item.0,
            move |item| {
                let v = item.1;

                Text::new(format!("anchor-{v}"))
                    .frame(60.0, 24.0)
                    .popover(open, move || Text::new(format!("pop-{v}")).into_view())
            },
        ))),
        200.0,
        200.0,
    );

    refresh(&mut window);
    assert!(open.get());
    assert_eq!(labels(&window), ["anchor-0", "pop-0"]);

    version.set(1);
    refresh(&mut window);

    assert!(open.get(), "popover must stay open across parent updates");
    assert_eq!(labels(&window), ["anchor-1", "pop-1"]);
}

#[test]
fn tooltip_stays_open_and_updates_content_across_parent_updates() {
    let _clock = common::Clock::start();
    let version = State::new(0_u32);

    let mut window = Window::sized(
        window_layer(VStack::new().spacing(0.0).child(ForEach::new(
            elg_ui::Prop::from_fn(move || vec![(1_u32, version.get())]),
            |item| item.0,
            move |item| {
                let v = item.1;

                Text::new(format!("target-{v}"))
                    .frame(60.0, 24.0)
                    .tooltip(if v == 0 { "tip-0" } else { "tip-1" })
            },
        ))),
        200.0,
        200.0,
    );

    window.move_to(10.0, 10.0);
    _clock.advance(1.0);
    window.events.tick();
    refresh(&mut window);
    assert_eq!(labels(&window), ["target-0", "tip-0"]);

    version.set(1);
    refresh(&mut window);

    assert_eq!(labels(&window), ["target-1", "tip-1"]);
}

#[test]
fn menu_button_stays_open_and_updates_items_preserving_focus() {
    let version = State::new(0_u32);

    let mut window = Window::sized(
        window_layer(VStack::new().spacing(0.0).child(ForEach::new(
            elg_ui::Prop::from_fn(move || vec![(1_u32, version.get())]),
            |item| item.0,
            move |item| {
                let v = item.1;

                common::menu_button(format!("menu-{v}"), move || {
                    Menu::new()
                        .child(MenuItem::new(format!("first-{v}"), || {}))
                        .child(MenuItem::new(format!("second-{v}"), || {}))
                        .into_view()
                })
            },
        ))),
        200.0,
        200.0,
    );

    let all_labels = |window: &Window| -> Vec<String> {
        build_accessibility_tree(
            &window.tree,
            window.root,
            "Test",
            Size::new(200.0, 200.0),
            None,
        )
        .nodes
        .into_iter()
        .map(|node| node.info.label)
        .collect()
    };

    refresh(&mut window);
    window.click(20.0, 12.0);
    refresh(&mut window);

    assert!(all_labels(&window).iter().any(|l| l == "first-0"));
    assert!(all_labels(&window).iter().any(|l| l == "second-0"));

    // Highlight first item via keyboard navigation.
    window.events.key(elg_ui::KeyEvent {
        kind: elg_ui::KeyKind::Down,
        key: elg_platform::Key::Down,
        modifiers: elg_platform::Modifiers::default(),
        repeat: false,
    });
    refresh(&mut window);
    let highlighted_before = window.focus.focused();
    assert!(highlighted_before.is_some());

    version.set(1);
    refresh(&mut window);

    assert!(all_labels(&window).iter().any(|l| l == "first-1"));
    assert!(all_labels(&window).iter().any(|l| l == "second-1"));
    assert_eq!(
        window.focus.focused(),
        highlighted_before,
        "highlighted menu item kept its focus across parent update"
    );
}

#[test]
fn on_change_updates_in_place_without_leaking_effects_or_refiring_initial() {
    let version = State::new(0_u32);
    let fired: Rc<RefCell<Vec<(u32, u32, u32)>>> = Rc::default();
    let fired_in = fired.clone();

    let mut window = updatable(version, move |v| {
        let fired = fired_in.clone();

        Text::new(format!("v{v}")).on_change_with(
            v,
            move |old, new| fired.borrow_mut().push((v, old, new)),
            |options| options.initial(true),
        )
    });

    let text_id = first_row(&window);
    assert_eq!(*fired.borrow(), [(0, 0, 0)]);

    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), text_id, "element kept in place");
    assert_eq!(*fired.borrow(), [(0, 0, 0), (1, 0, 1)]);

    version.set(2);
    refresh(&mut window);

    assert_eq!(first_row(&window), text_id);
    assert_eq!(*fired.borrow(), [(0, 0, 0), (1, 0, 1), (2, 1, 2)]);
}

#[test]
fn task_and_task_id_update_in_place_without_leaking_or_spurious_restarts() {
    let version = State::new(0_u32);
    let task_key = State::new(1_u32);
    let plain_starts = Rc::new(Cell::new(0_usize));
    let plain_cancels = Rc::new(Cell::new(0_usize));
    let keyed_events: Rc<RefCell<Vec<String>>> = Rc::default();

    let ps = plain_starts.clone();
    let pc = plain_cancels.clone();
    let ke = keyed_events.clone();

    let mut window = updatable(version, move |v| {
        let ps = ps.clone();
        let pc = pc.clone();
        let ke = ke.clone();
        let current_key = task_key.get();

        Text::new(format!("row-{v}"))
            .task(move |task| {
                ps.set(ps.get() + 1);
                let pc = pc.clone();
                task.on_cancel(move || pc.set(pc.get() + 1));
            })
            .task_id(current_key, move |task| {
                ke.borrow_mut().push(format!("start:{current_key}:v{v}"));
                let ke_cancel = ke.clone();
                task.on_cancel(move || {
                    ke_cancel
                        .borrow_mut()
                        .push(format!("cancel:{current_key}:v{v}"))
                });
            })
    });

    let row_id = first_row(&window);
    elg_reactive::run_lifecycle_actions();

    assert_eq!(plain_starts.get(), 1);
    assert_eq!(plain_cancels.get(), 0);
    assert_eq!(*keyed_events.borrow(), ["start:1:v0"]);

    // Parent update with same task_id keeps both tasks running without restart.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), row_id, "row kept in place");
    assert_eq!(plain_starts.get(), 1);
    assert_eq!(plain_cancels.get(), 0);
    assert_eq!(*keyed_events.borrow(), ["start:1:v0"]);

    // Parent update with new task_id cancels old keyed task and starts new one, leaving `.task` alive.
    task_key.set(2);
    version.set(2);
    refresh(&mut window);

    assert_eq!(first_row(&window), row_id);
    assert_eq!(plain_starts.get(), 1);
    assert_eq!(plain_cancels.get(), 0);
    assert_eq!(
        *keyed_events.borrow(),
        ["start:1:v0", "cancel:1:v0", "start:2:v2"]
    );

    // Dropping the window cancels both tasks cleanly.
    drop(window);
    assert_eq!(plain_cancels.get(), 1);
    assert_eq!(
        *keyed_events.borrow(),
        ["start:1:v0", "cancel:1:v0", "start:2:v2", "cancel:2:v2"]
    );
}

#[test]
fn id_modifier_updates_in_place_for_same_key_and_remounts_for_new_key() {
    struct HeldState {
        label: String,
        probe: Rc<RefCell<Option<State<i32>>>>,
    }

    impl Component for HeldState {
        fn body(&self) -> impl IntoView {
            let count = State::new(0_i32);
            *self.probe.borrow_mut() = Some(count);

            Text::new(self.label.clone())
        }
    }

    let version = State::new(0_u32);
    let key = State::new(10_u32);
    let probe: Rc<RefCell<Option<State<i32>>>> = Rc::default();
    let probe_in = probe.clone();

    let mut window = updatable(version, move |v| {
        HeldState {
            label: format!("label-{v}"),
            probe: probe_in.clone(),
        }
        .id(key.get())
        .into_view()
    });

    let holder_id = first_row(&window);
    let first_state = probe.borrow().unwrap();
    first_state.set(7);

    // Update parent with same key: keeps state and updates label in place.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), holder_id);
    assert_eq!(probe.borrow().unwrap().get(), 7);
    assert_eq!(labels(&window), ["label-1"]);

    // Update parent with a different key: tears down old scope and mounts fresh state.
    key.set(20);
    version.set(2);
    refresh(&mut window);

    assert_eq!(first_row(&window), holder_id);
    assert!(!first_state.is_alive());
    assert_eq!(probe.borrow().unwrap().get(), 0);
    assert_eq!(labels(&window), ["label-2"]);
}

#[test]
fn hovered_and_on_hover_position_update_in_place_preserving_live_hover() {
    type PositionLog = Rc<RefCell<Vec<(u32, Option<Point>)>>>;

    let version = State::new(0_u32);
    let hover_a = State::new(false);
    let hover_b = State::new(false);
    let positions: PositionLog = Rc::default();
    let positions_in = positions.clone();

    let mut window = updatable(version, move |v| {
        let positions = positions_in.clone();
        let target = if v == 0 { hover_a } else { hover_b };

        square()
            .frame(60.0, 60.0)
            .hovered(target)
            .on_hover_position(move |pos| positions.borrow_mut().push((v, pos)))
    });

    let outer_id = first_row(&window);

    window.move_to(15.0, 20.0);
    assert!(hover_a.get());
    assert!(!hover_b.get());
    assert_eq!(*positions.borrow(), [(0, Some(Point::new(15.0, 20.0)))]);

    // Swap bindings and callbacks while pointer remains over the view.
    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), outer_id, "EventElement kept in place");
    assert!(hover_b.get(), "new binding synced with live hover state");

    window.move_to(25.0, 30.0);
    assert_eq!(
        *positions.borrow(),
        [
            (0, Some(Point::new(15.0, 20.0))),
            (1, Some(Point::new(25.0, 30.0)))
        ]
    );

    window.move_to(180.0, 180.0);
    assert!(!hover_b.get());
    assert_eq!(
        *positions.borrow(),
        [
            (0, Some(Point::new(15.0, 20.0))),
            (1, Some(Point::new(25.0, 30.0))),
            (1, None)
        ]
    );
}

#[test]
fn redacted_and_redaction_style_update_in_place_keeping_element_ids() {
    let version = State::new(0_u32);
    let mut window = updatable(version, |v| {
        Text::new("Hello")
            .redacted(v == 1)
            .redaction_style(if v == 1 { red() } else { blue() })
    });

    let text_id = first_row(&window);

    let list0 = window.tree.paint(window.root, 1.0);
    assert!(
        list0
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Glyphs(_)))
    );

    version.set(1);
    refresh(&mut window);

    assert_eq!(first_row(&window), text_id, "TextElement kept in place");
    let list1 = window.tree.paint(window.root, 1.0);
    assert!(
        !list1
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Glyphs(_)))
    );
    assert!(
        list1
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Rect(rect) if rect.fill == ShapeStyle::Color(red())))
    );

    version.set(2);
    refresh(&mut window);

    assert_eq!(first_row(&window), text_id);
    let list2 = window.tree.paint(window.root, 1.0);
    assert!(
        list2
            .commands
            .iter()
            .any(|cmd| matches!(cmd, Command::Glyphs(_)))
    );
}

#[test]
fn a_scroll_view_that_is_updated_takes_its_new_fit() {
    let version = State::new(0_u32);
    let mut window = updatable(version, |v| {
        let content = VStack::new()
            .spacing(0.0)
            .child(square().frame(20.0, 30.0))
            .child(Spacer::new().min_length(0.0))
            .child(square().frame(20.0, 10.0));
        let fit = match v {
            0 => ScrollFit::Ideal,
            _ => ScrollFit::Fill,
        };

        ScrollView::new(content).fit(fit).frame(20.0, 100.0)
    });
    let scroll = |window: &Window| window.tree.children(first_row(window))[0];
    let content = |window: &Window| {
        let content = window.tree.children(scroll(window))[0];

        window.tree.frame(content).unwrap().height
    };
    let id = scroll(&window);

    assert_eq!(content(&window), 40.0);

    version.set(1);
    refresh(&mut window);

    assert_eq!(scroll(&window), id, "it is the same view");
    assert_eq!(content(&window), 100.0);
}

#[test]
fn a_match_does_not_go_on_in_what_a_view_around_it_made() {
    let version = State::new(0_u32);
    let number =
        Prop::from_environment(|environment| environment.get::<CustomNumberKey>().to_string());

    // The environment is of no element of its own: with and without one, it is that of the match.
    let mut window = updatable(version, move |version| {
        let number = number.clone();
        let arms = Match::new(|| 1, move |_| Text::new(number.clone()).into_view());

        if version == 0 {
            arms.environment::<CustomNumberKey>(5)
        } else {
            arms.into_view()
        }
    });

    refresh(&mut window);
    assert_eq!(labels(&window), ["5"]);

    version.set(1);
    refresh(&mut window);
    assert_eq!(labels(&window), ["0"]);
}

#[test]
fn a_stack_takes_other_separators_or_none_in_place() {
    for lazy in [false, true] {
        let version = State::new(0);
        let mut window = updatable(version, move |version| {
            let squares = ForEach::new(vec![1, 2, 3], |item| *item, |_| square().frame(20.0, 20.0));
            let dot = |width: f32| square().frame(width, 4.0);

            match (lazy, version) {
                (true, 2) => LazyVStack::new(squares).into_view(),
                (true, version) => LazyVStack::new(squares)
                    .separators(dot(version as f32 + 6.0))
                    .into_view(),
                (false, 2) => VStack::new().child(squares).into_view(),
                (false, version) => VStack::new()
                    .child(squares)
                    .separators(dot(version as f32 + 6.0))
                    .into_view(),
            }
        });
        let dots = |window: &Window| {
            window
                .tree
                .paint(window.root, 1.0)
                .commands
                .iter()
                .filter_map(|command| match command {
                    Command::Rect(rect) if rect.rect.height == 4.0 => Some(rect.rect.width),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let row = first_row(&window);

        assert_eq!(dots(&window), [6.0, 6.0]);

        version.set(1);
        refresh(&mut window);
        assert_eq!(dots(&window), [7.0, 7.0]);
        assert_eq!(first_row(&window), row, "it is the same stack");

        version.set(2);
        refresh(&mut window);
        assert!(dots(&window).is_empty());

        version.set(3);
        refresh(&mut window);
        assert_eq!(dots(&window), [9.0, 9.0]);
        assert!(!lazy || first_row(&window) == row);
    }
}

#[test]
fn a_scroll_view_that_is_given_another_position_goes_on_where_that_was() {
    let view = |count: i32, position: &ScrollPosition, sticks: bool| {
        let rows = ForEach::new(
            (0..count).collect::<Vec<i32>>(),
            |row| *row,
            |_| square().frame(20.0, 20.0),
        );

        ScrollView::new(LazyVStack::new(rows).spacing(0.0))
            .position(position.clone())
            .anchor(if sticks {
                UnitPoint::BOTTOM
            } else {
                UnitPoint::TOP
            })
            .frame(100.0, 100.0)
    };
    let (at_end, in_middle) = (ScrollPosition::new(), ScrollPosition::new());
    let mut window = Window::sized(view(20, &at_end, true), 100.0, 100.0);

    window.step();
    assert_eq!(at_end.offset().y, 300.0);
    window = Window::sized(view(20, &in_middle, false), 100.0, 100.0);
    in_middle.scroll_to(7);
    window.step();
    window.step();
    assert_eq!(in_middle.offset().y, 140.0);
    drop(window);

    // One that follows the end is at the end that is there now.
    let version = State::new(0);
    let positions = [ScrollPosition::new(), at_end, in_middle];
    let shown = positions.clone();
    let mut window = updatable(version, move |version| {
        view(40, &shown[version as usize], version == 1)
    });

    window.step();

    for (index, offset) in [(1, 700.0), (2, 140.0)] {
        version.set(index);
        window.step();
        window.step();
        assert_eq!(positions[index as usize].offset().y, offset);
    }
}
