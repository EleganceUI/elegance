//! The toggle: the switch of the classic theme drawn from the tokens, what a click and the keys do,
//! and what the style sees.

mod common;

use common::{Window, test_fonts};
use elg_geometry::{ProposedSize, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::State;
use elg_render::display::{BoxShadowCommand, Command, RectCommand};
use elg_ui::{
    EnvironmentValues, EventExt, FontsKey, IntoView, KeyKind, Mount, SwitchToggleStyle, Text,
    ThemeColor, TintKey, Toggle, ToggleConfiguration, ToggleExt, ToggleStyle, TreeRef, View,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn rects(window: &Window) -> Vec<RectCommand> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect),
            _ => None,
        })
        .collect()
}

fn color_of(rect: &RectCommand) -> Color {
    match rect.fill {
        ShapeStyle::Color(color) => color,
        _ => panic!("not a colour: {rect:?}"),
    }
}

/// The track, then the knob, as the switch draws them.
fn switch(window: &Window) -> (RectCommand, RectCommand) {
    let all = rects(window);
    let track = all
        .iter()
        .find(|rect| near(rect.rect.width, 40.0) && near(rect.rect.height, 24.0))
        .expect("a track")
        .clone();
    let knob = all
        .iter()
        .find(|rect| near(rect.rect.width, 20.0) && near(rect.rect.height, 20.0))
        .expect("a knob")
        .clone();

    (track, knob)
}

fn tint() -> Color {
    EnvironmentValues::new().get::<TintKey>()
}

fn outline() -> Color {
    EnvironmentValues::new().color(ThemeColor::Outline)
}

fn close(a: Color, b: Color) -> bool {
    near(a.r, b.r) && near(a.g, b.g) && near(a.b, b.b) && near(a.a, b.a)
}

fn label_width() -> f32 {
    let tree = TreeRef::new();
    let mut environment = EnvironmentValues::new();

    environment.set::<FontsKey>(Some(test_fonts()));

    let mount = Mount::new(&tree, &Text::new("Wi-Fi").into_view(), environment);

    tree.size_that_fits(mount.root(), ProposedSize::default())
        .width
}

#[test]
fn a_switch_is_a_track_of_40_by_24_with_a_knob_of_20_that_slides() {
    let on = State::new(false);
    let window = Window::fill(Toggle::unlabeled(on));
    let (track, knob) = switch(&window);

    assert_eq!(
        window.tree.frame(window.root).map(|f| f.size()),
        Some(Size::new(40.0, 24.0))
    );
    assert!(near(track.radii.top_left, 12.0));
    assert!(close(color_of(&track), outline()));
    assert!(near(knob.radii.top_left, 10.0));
    assert!(close(color_of(&knob), Color::new(1.0, 1.0, 1.0, 1.0)));

    // Off: at the leading end, 2 points in. On: at the trailing end.
    assert!(near(knob.rect.x - track.rect.x, 2.0), "{knob:?}");

    // The knob is placed by the layout of the next frame, and glides there: when it has, it is at
    // the trailing end.
    elg_animation::set_frame_time(100.0);

    let mut window = window;

    on.set(true);
    frame(&mut window);
    elg_animation::set_frame_time(102.0);

    let (track, knob) = switch(&window);

    assert!(close(color_of(&track), tint()));
    assert!(
        near(track.rect.max_x() - knob.rect.max_x(), 2.0),
        "{knob:?}"
    );
    assert!(near(knob.rect.y - track.rect.y, 2.0));

    elg_animation::set_frame_time(0.0);
}

#[test]
fn the_knob_has_the_shadow_of_the_token() {
    let window = Window::fill(Toggle::unlabeled(State::new(true)));
    let shadows: Vec<BoxShadowCommand> = window
        .tree
        .paint(window.root, 1.0)
        .commands
        .into_iter()
        .filter_map(|command| match command {
            Command::BoxShadow(shadow) => Some(shadow),
            _ => None,
        })
        .collect();

    assert_eq!(shadows.len(), 1);
    assert!(near(shadows[0].radius, 3.0));
    assert!(near(shadows[0].color.a, 0.25));
    assert!(near(shadows[0].rect.y - switch(&window).1.rect.y, 1.0));
}

#[test]
fn a_toggle_with_a_label_puts_the_switch_after_it_with_8_points_between() {
    let window = Window::fill(Toggle::new("Wi-Fi", State::new(false)));
    let (track, _) = switch(&window);
    let frame = window.tree.frame(window.root).expect("a frame");
    let label = label_width();

    assert!(near(frame.width, label + 8.0 + 40.0), "{frame:?} {label}");
    assert!(near(track.rect.x, label + 8.0), "{track:?}");
    assert!(near(frame.height, 24.0));
}

#[test]
fn a_switch_that_fills_the_width_has_the_label_at_one_edge_and_the_switch_at_the_other() {
    let window = Window::fill(
        Toggle::new("Wi-Fi", State::new(false))
            .into_view()
            .toggle_style(SwitchToggleStyle::new().fills_width(true)),
    );
    let (track, _) = switch(&window);

    assert!(near(track.rect.max_x(), 100.0), "{track:?}");
}

#[test]
fn a_click_flips_what_it_is_bound_to_and_so_do_space_and_enter() {
    let on = State::new(false);
    let mut window = Window::fill(Toggle::new("Wi-Fi", on));

    // On the label, too.
    window.click(5.0, 12.0);
    assert!(on.get());

    let track = switch(&window).0.rect;

    window.click(track.x + 20.0, 12.0);
    assert!(!on.get());

    // The press must end over it.
    window.move_to(5.0, 12.0);
    window.down(5.0, 12.0);
    window.move_to(90.0, 90.0);
    window.up(90.0, 90.0);
    assert!(!on.get());

    window.events.focus().focus(
        window.targets_at(5.0, 12.0).first().map(|t| t.id()),
        true,
        true,
    );
    window.press(Key::Enter);
    assert!(on.get());

    // Space acts when it comes up.
    window.key(KeyKind::Down, Key::Space);
    assert!(on.get());
    window.key(KeyKind::Up, Key::Space);
    assert!(!on.get());
}

#[test]
fn a_pressed_switch_is_darker_and_one_the_pointer_is_over_is_lighter() {
    let on = State::new(true);
    let mut window = Window::fill(Toggle::unlabeled(on));

    window.move_to(20.0, 12.0);
    window.frame();

    let hovered = color_of(&switch(&window).0);

    assert!(near(hovered.r, tint().r * 0.9 + 0.1), "{hovered:?}");

    window.down(20.0, 12.0);
    window.frame();

    let pressed = color_of(&switch(&window).0);

    assert!(near(pressed.r, tint().r * 0.85), "{pressed:?}");
    assert!(near(pressed.g, tint().g * 0.85), "{pressed:?}");

    window.up(20.0, 12.0);

    assert!(!on.get());
}

#[test]
fn a_disabled_toggle_does_not_flip_and_shows_faint() {
    let on = State::new(true);
    let mut window = Window::fill(Toggle::unlabeled(on).into_view().disabled(true));
    let (track, _) = switch(&window);

    assert!(near(color_of(&track).a, 0.4), "{track:?}");

    window.click(20.0, 12.0);

    assert!(on.get());
}

#[test]
fn a_toggle_takes_focus_by_tab_and_shows_the_ring() {
    let mut window = Window::fill(Toggle::unlabeled(State::new(false)));
    let before = window.tree.paint(window.root, 1.0).commands.len();

    window.press(Key::Tab);

    assert!(window.focus.focused().is_some());
    assert_eq!(
        window.tree.paint(window.root, 1.0).commands.len(),
        before + 1
    );
}

struct Dots(Rc<Cell<u32>>);

impl ToggleStyle for Dots {
    fn make_body(&self, toggle: ToggleConfiguration) -> View {
        self.0.set(self.0.get() + 1);

        let label = toggle.label();

        assert!(label.is_some());

        let on = toggle.is_on();
        let _ = on;

        Text::new(elg_reactive::untrack(|| "x")).into_view()
    }
}

#[test]
fn a_style_of_the_environment_draws_the_toggle_and_is_made_once() {
    let made = Rc::new(Cell::new(0));
    let on = State::new(false);
    let window = Window::fill(
        Toggle::new("Wi-Fi", on)
            .into_view()
            .toggle_style(Dots(made.clone())),
    );

    on.set(true);
    elg_reactive::flush_effects();
    let _ = window.tree.paint(window.root, 1.0);

    assert_eq!(made.get(), 1);
}

#[test]
fn a_selectable_text_in_the_label_of_a_toggle_does_not_select() {
    let on = State::new(false);
    let mut window = Window::fill(Toggle::new(Text::new("Wi-Fi").selectable(true), on));

    window.click(5.0, 12.0);

    assert!(on.get());
    assert_eq!(window.focus.selection().copy_text(), None);

    window.move_to(5.0, 12.0);

    assert_ne!(window.events.pointer_style(), elg_ui::PointerStyle::Text);
}

#[test]
fn style_options_win_over_the_tokens() {
    let green = Color::new(0.0, 1.0, 0.0, 1.0);
    let window = Window::fill(
        Toggle::unlabeled(State::new(true))
            .into_view()
            .toggle_style(
                SwitchToggleStyle::new()
                    .on(green)
                    .width(60.0)
                    .height(30.0)
                    .knob_inset(5.0),
            ),
    );
    let all = rects(&window);
    let track = all
        .iter()
        .find(|rect| near(rect.rect.width, 60.0))
        .expect("a track");
    let knob = all
        .iter()
        .find(|rect| near(rect.rect.width, 20.0))
        .expect("a knob");

    assert_eq!(color_of(track), green);
    assert!(near(track.rect.height, 30.0));
    assert!(near(track.rect.max_x() - knob.rect.max_x(), 5.0));
}

/// What the app does for a frame: the effects, then the layout under the animation they ran in.
fn frame(window: &mut Window) {
    window.frame();

    let scope = elg_animation::LayoutAnimationScope::new(elg_animation::take_flush_animation());

    window.relayout();
    drop(scope);

    elg_reactive::end_update();
}

/// How far from the leading end of the track the knob is drawn.
fn knob_at(window: &Window) -> f32 {
    let (track, knob) = switch(window);

    knob.rect.x - track.rect.x
}

/// A switch in `style` that is off, and then flipped on at time 100 by a click and a frame of the
/// app.
fn flipped(style: SwitchToggleStyle) -> Window {
    elg_animation::set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(Toggle::unlabeled(on).toggle_style(style));

    frame(&mut window);
    window.click(10.0, 10.0);
    frame(&mut window);

    window
}

#[test]
fn the_knob_glides_when_the_switch_is_flipped() {
    let window = flipped(SwitchToggleStyle::new());

    // Where it was, then between, then at the other end.
    assert!(near(knob_at(&window), 2.0), "{}", knob_at(&window));

    elg_animation::set_frame_time(100.1);

    let between = knob_at(&window);

    assert!(between > 2.5 && between < 17.5, "{between}");

    elg_animation::set_frame_time(102.0);

    assert!(near(knob_at(&window), 18.0), "{}", knob_at(&window));

    elg_animation::set_frame_time(0.0);
}

#[test]
fn a_switch_that_is_instant_flips_the_knob_at_once() {
    let window = flipped(SwitchToggleStyle::new().instant());

    assert!(near(knob_at(&window), 18.0), "{}", knob_at(&window));

    elg_animation::set_frame_time(0.0);
}

#[test]
fn the_knob_moves_with_the_animation_the_style_gives() {
    let window = flipped(SwitchToggleStyle::new().animation(elg_animation::Animation::linear(1.0)));

    assert!(near(knob_at(&window), 2.0), "{}", knob_at(&window));

    // Half way through a linear second, half way along the 16 points.
    elg_animation::set_frame_time(100.5);

    assert!(near(knob_at(&window), 10.0), "{}", knob_at(&window));

    elg_animation::set_frame_time(101.0);

    assert!(near(knob_at(&window), 18.0), "{}", knob_at(&window));

    elg_animation::set_frame_time(0.0);
}

#[test]
fn a_change_of_the_state_that_the_app_makes_jumps_unless_it_is_made_in_an_animation() {
    elg_animation::set_frame_time(100.0);

    let on = State::new(false);
    let mut jumping = Window::fill(Toggle::unlabeled(on));

    frame(&mut jumping);
    on.set(true);
    frame(&mut jumping);

    assert!(near(knob_at(&jumping), 18.0), "{}", knob_at(&jumping));

    let off = State::new(false);
    let mut gliding = Window::fill(Toggle::unlabeled(off));

    frame(&mut gliding);
    elg_animation::with_animation(&elg_animation::Animation::linear(1.0), || off.set(true));
    frame(&mut gliding);
    elg_animation::set_frame_time(100.5);

    assert!(near(knob_at(&gliding), 10.0), "{}", knob_at(&gliding));

    elg_animation::set_frame_time(0.0);
}

/// A style that draws the state as a fill of black or white, and keeps what it was given so that a
/// test can flip the toggle as a style does.
struct Own(Rc<RefCell<Option<elg_ui::ToggleConfiguration>>>);

impl elg_ui::ToggleStyle for Own {
    fn make_body(&self, toggle: elg_ui::ToggleConfiguration) -> View {
        *self.0.borrow_mut() = Some(toggle.clone());

        use elg_ui::{ShapeExt, ViewExt};

        elg_ui::Rectangle
            .fill(elg_ui::Prop::from_fn(move || {
                elg_paint::ShapeStyle::Color(if toggle.is_on() {
                    Color::WHITE
                } else {
                    Color::BLACK
                })
            }))
            .frame(40.0, 20.0)
    }

    fn animation(&self) -> Option<elg_animation::Animation> {
        Some(elg_animation::Animation::linear(1.0))
    }
}

#[test]
fn a_style_flips_the_toggle_with_its_own_animation() {
    elg_animation::set_frame_time(100.0);

    let kept = Rc::new(RefCell::new(None));
    let on = State::new(false);
    let mut window = Window::fill(Toggle::unlabeled(on).toggle_style(Own(kept.clone())));

    frame(&mut window);
    kept.borrow().as_ref().expect("the style was made").toggle();
    frame(&mut window);
    elg_animation::set_frame_time(100.5);

    let fill = rects(&window).first().map(color_of);

    assert!(
        fill.is_some_and(|fill| close(fill, Color::new(0.5, 0.5, 0.5, 1.0))),
        "{fill:?}"
    );

    elg_animation::set_frame_time(0.0);
}

/// A style that says nothing of animation: black while off and white while on.
struct Plain;

impl elg_ui::ToggleStyle for Plain {
    fn make_body(&self, toggle: elg_ui::ToggleConfiguration) -> View {
        use elg_ui::{ShapeExt, ViewExt};

        elg_ui::Rectangle
            .fill(elg_ui::Prop::from_fn(move || {
                elg_paint::ShapeStyle::Color(if toggle.is_on() {
                    Color::WHITE
                } else {
                    Color::BLACK
                })
            }))
            .frame(40.0, 20.0)
    }
}

#[test]
fn a_style_that_says_nothing_of_animation_flips_smoothly_over_a_third_of_a_second() {
    elg_animation::set_frame_time(100.0);

    let on = State::new(false);
    let mut window = Window::fill(Toggle::unlabeled(on).toggle_style(Plain));

    frame(&mut window);
    window.click(5.0, 5.0);
    frame(&mut window);
    elg_animation::set_frame_time(100.15);

    let between = rects(&window).first().map(color_of).map(|color| color.r);

    assert!(
        between.is_some_and(|red| red > 0.05 && red < 0.95),
        "{between:?}"
    );

    elg_animation::set_frame_time(101.0);

    let end = rects(&window).first().map(color_of).map(|color| color.r);

    assert!(end.is_some_and(|red| near(red, 1.0)), "{end:?}");

    elg_animation::set_frame_time(0.0);
}
