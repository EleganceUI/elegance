//! The check box: the box of the classic theme drawn from the tokens, what a click and the keys do
//! to what it is bound to, and the mixed state.

mod common;

use common::{Window, test_fonts};
use elg_geometry::{ProposedSize, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::State;
use elg_render::display::{Command, PathCommand, RectCommand};
use elg_ui::{
    BoxCheckboxStyle, Checkbox, CheckboxExt, EnvironmentValues, EventExt, FontsKey, IntoView,
    KeyKind, Mount, Text, ThemeColor, TintKey, TreeRef,
};

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn commands(window: &Window) -> Vec<Command> {
    window.tree.paint(window.root, 1.0).commands
}

fn rects(window: &Window) -> Vec<RectCommand> {
    commands(window)
        .into_iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect),
            _ => None,
        })
        .collect()
}

fn paths(window: &Window) -> Vec<PathCommand> {
    commands(window)
        .into_iter()
        .filter_map(|command| match command {
            Command::Path(path) => Some(path),
            _ => None,
        })
        .collect()
}

fn fill(rect: &RectCommand) -> Color {
    match rect.fill {
        ShapeStyle::Color(color) => color,
        _ => panic!("not a colour: {rect:?}"),
    }
}

fn close(a: Color, b: Color) -> bool {
    near(a.r, b.r) && near(a.g, b.g) && near(a.b, b.b) && near(a.a, b.a)
}

fn tint() -> Color {
    EnvironmentValues::new().get::<TintKey>()
}

fn raised() -> Color {
    EnvironmentValues::new().color(ThemeColor::SurfaceRaised)
}

fn outline() -> Color {
    EnvironmentValues::new().color(ThemeColor::Outline)
}

fn label_width() -> f32 {
    let tree = TreeRef::new();
    let mut environment = EnvironmentValues::new();

    environment.set::<FontsKey>(Some(test_fonts()));

    let mount = Mount::new(&tree, &Text::new("Agree").into_view(), environment);

    tree.size_that_fits(mount.root(), ProposedSize::default())
        .width
}

#[test]
fn an_empty_box_is_18_points_with_a_radius_of_5_a_raised_fill_and_an_outline() {
    let window = Window::fill(Checkbox::unlabeled(State::new(false)));
    let drawn = rects(&window);

    assert_eq!(
        window.tree.frame(window.root).map(|frame| frame.size()),
        Some(Size::new(18.0, 18.0))
    );
    assert_eq!(drawn.len(), 2, "a fill and a border, and no mark");
    assert!(near(drawn[0].radii.top_left, 5.0));
    assert!(close(fill(&drawn[0]), raised()));
    assert!(close(drawn[1].border, outline()));
    assert!(near(drawn[1].border_width, 1.5));
    assert!(paths(&window).is_empty());
}

#[test]
fn a_checked_box_is_the_tint_with_a_check_mark_inside_it() {
    let window = Window::fill(Checkbox::unlabeled(State::new(true)));
    let drawn = rects(&window);

    assert!(close(fill(&drawn[0]), tint()));
    assert!(close(drawn[1].border, tint()));

    let marks = paths(&window);

    assert_eq!(marks.len(), 1);
    assert_eq!(
        marks[0].fill,
        ShapeStyle::Color(Color::new(1.0, 1.0, 1.0, 1.0))
    );

    let bounds = marks[0].bounds;

    assert!(
        bounds.x >= 0.0 && bounds.y >= 0.0 && bounds.max_x() <= 18.0 && bounds.max_y() <= 18.0,
        "{bounds:?}"
    );
    assert!(bounds.width > 6.0 && bounds.height > 4.0, "{bounds:?}");
}

#[test]
fn a_mixed_box_is_marked_with_a_dash_and_not_a_check() {
    let window = Window::fill(Checkbox::unlabeled(State::new(true)).mixed(true));

    assert!(paths(&window).is_empty());

    let drawn = rects(&window);
    let dash = drawn
        .iter()
        .find(|rect| near(rect.rect.width, 9.0))
        .expect("a dash");

    assert!(near(dash.rect.height, 2.0));
    assert!(near(dash.rect.x, 4.5) && near(dash.rect.y, 8.0));
    assert!(close(fill(&drawn[0]), tint()));

    // Mixed with nothing checked is marked in the same way.
    let window = Window::fill(Checkbox::unlabeled(State::new(false)).mixed(true));

    assert!(rects(&window).iter().any(|rect| near(rect.rect.width, 9.0)));
}

#[test]
fn a_label_goes_after_the_box_with_8_points_between() {
    let window = Window::fill(Checkbox::new("Agree", State::new(false)));
    let frame = window.tree.frame(window.root).expect("a frame");

    assert!(near(frame.width, 18.0 + 8.0 + label_width()), "{frame:?}");
}

#[test]
fn a_click_checks_and_unchecks_and_so_do_space_and_enter() {
    let checked = State::new(false);
    let mut window = Window::fill(Checkbox::new("Agree", checked));

    window.click(5.0, 9.0);
    assert!(checked.get());

    // On the label.
    window.click(40.0, 9.0);
    assert!(!checked.get());

    window.press(Key::Tab);
    window.press(Key::Enter);
    assert!(checked.get());

    window.key(KeyKind::Down, Key::Space);
    assert!(checked.get());
    window.key(KeyKind::Up, Key::Space);
    assert!(!checked.get());
}

#[test]
fn checking_a_box_that_is_mixed_checks_it_whether_it_was_or_not() {
    for before in [false, true] {
        let checked = State::new(before);
        let mut window = Window::fill(Checkbox::unlabeled(checked).mixed(true));

        window.click(9.0, 9.0);

        assert!(checked.get(), "{before}");
    }
}

#[test]
fn what_makes_a_box_mixed_can_change_and_the_box_follows() {
    let mixed = State::new(false);
    let window = Window::fill(Checkbox::unlabeled(State::new(true)).mixed(mixed));

    assert_eq!(paths(&window).len(), 1);

    mixed.set(true);
    elg_reactive::flush_effects();

    assert!(paths(&window).is_empty());
    assert!(rects(&window).iter().any(|rect| near(rect.rect.width, 9.0)));
}

#[test]
fn a_pressed_box_is_darker_and_a_disabled_one_faint() {
    let mut window = Window::fill(Checkbox::unlabeled(State::new(true)));

    window.move_to(9.0, 9.0);
    window.down(9.0, 9.0);
    window.frame();

    let pressed = fill(&rects(&window)[0]);

    assert!(near(pressed.r, tint().r * 0.85), "{pressed:?}");
    assert!(near(pressed.g, tint().g * 0.85), "{pressed:?}");

    window.up(9.0, 9.0);

    let checked = State::new(true);
    let mut window = Window::fill(Checkbox::unlabeled(checked).into_view().disabled(true));
    let drawn = rects(&window);

    assert!(near(fill(&drawn[0]).a, 0.4), "{:?}", drawn[0]);
    assert!(near(drawn[1].border.a, 0.4));

    window.click(9.0, 9.0);

    assert!(checked.get());
}

#[test]
fn a_box_that_is_empty_and_disabled_is_faint_in_its_own_colours() {
    let window = Window::fill(
        Checkbox::unlabeled(State::new(false))
            .into_view()
            .disabled(true),
    );
    let drawn = rects(&window);

    assert!(near(fill(&drawn[0]).a, 0.4));
    assert!(near(drawn[1].border.a, 0.4));
}

#[test]
fn style_options_win_over_the_tokens() {
    let green = Color::new(0.0, 1.0, 0.0, 1.0);
    let window = Window::fill(
        Checkbox::unlabeled(State::new(true))
            .into_view()
            .checkbox_style(
                BoxCheckboxStyle::new()
                    .size(30.0)
                    .corner_radius(2.0)
                    .fill(green)
                    .border_width(3.0),
            ),
    );
    let drawn = rects(&window);

    assert!(near(drawn[0].rect.width, 30.0));
    assert!(near(drawn[0].radii.top_left, 2.0));
    assert_eq!(fill(&drawn[0]), green);
    assert!(near(drawn[1].border_width, 3.0));
}

#[test]
fn a_selectable_text_in_the_label_of_a_check_box_does_not_select() {
    let checked = State::new(false);
    let mut window = Window::fill(Checkbox::new(Text::new("Agree").selectable(true), checked));

    window.click(40.0, 9.0);

    assert!(checked.get());
    assert_eq!(window.focus.selection().copy_text(), None);
}

/// The colour of the rectangles of the commands, whatever they are in.
fn fills(commands: &[Command], found: &mut Vec<Color>) {
    for command in commands {
        match command {
            Command::Rect(rect) => {
                if let ShapeStyle::Color(color) = rect.fill {
                    found.push(color);
                }
            }
            Command::Layer(layer) => fills(&layer.children, found),
            Command::Clip(clip) => fills(&clip.children, found),
            _ => {}
        }
    }
}

#[test]
fn a_check_and_a_dash_of_the_style_are_shown_in_place_of_the_marks_while_checked_and_mixed() {
    use elg_ui::{ShapeExt, ViewExt};

    let red = Color::new(1.0, 0.0, 0.0, 1.0);
    let blue = Color::new(0.0, 0.0, 1.0, 1.0);
    let mark = |color: Color| elg_ui::Rectangle.fill(color).into_view().frame(6.0, 6.0);
    let style = BoxCheckboxStyle::new().check(mark(red)).dash(mark(blue));
    let is_checked = State::new(false);
    let mixed = State::new(false);
    let window = Window::fill(
        Checkbox::unlabeled(is_checked)
            .mixed(mixed)
            .into_view()
            .checkbox_style(style),
    );
    let seen = |window: &Window| {
        let mut colours = Vec::new();

        fills(&commands(window), &mut colours);

        (colours.contains(&red), colours.contains(&blue))
    };

    // Neither while the box is empty.
    assert_eq!(seen(&window), (false, false));

    is_checked.set(true);
    elg_reactive::flush_effects();

    assert_eq!(seen(&window), (true, false));

    mixed.set(true);
    elg_reactive::flush_effects();

    assert_eq!(seen(&window), (false, true));
}

/// What the app does for a frame: the effects, then the layout under the animation they ran in.
fn frame(window: &mut Window) {
    window.frame();

    let scope = elg_animation::LayoutAnimationScope::new(elg_animation::take_flush_animation());

    window.relayout();
    drop(scope);

    elg_reactive::end_update();
}

/// The opacity of the red square that a style gives as its check mark, none while it is not drawn.
fn red_alpha(window: &Window) -> Option<f32> {
    commands(window).iter().find_map(|command| match command {
        Command::Rect(rect) => match rect.fill {
            ShapeStyle::Color(color) if color.r > 0.9 && color.b < 0.1 => Some(color.a),
            _ => None,
        },
        _ => None,
    })
}

fn clicked(style: BoxCheckboxStyle) -> Window {
    use elg_ui::{ShapeExt, ViewExt};

    elg_animation::set_frame_time(100.0);

    let red = Color::new(1.0, 0.0, 0.0, 1.0);
    let mark = elg_ui::Rectangle.fill(red).into_view().frame(6.0, 6.0);
    let mut window = Window::fill(
        Checkbox::unlabeled(State::new(false))
            .into_view()
            .checkbox_style(style.check(mark)),
    );

    frame(&mut window);
    window.click(5.0, 5.0);
    frame(&mut window);

    window
}

#[test]
fn the_check_mark_fades_in_when_the_box_is_clicked_with_the_animation_of_the_style() {
    let window = clicked(BoxCheckboxStyle::new().animation(elg_animation::Animation::linear(1.0)));

    assert_eq!(red_alpha(&window), None, "not drawn yet");

    elg_animation::set_frame_time(100.5);

    assert!(red_alpha(&window).is_some_and(|alpha| near(alpha, 0.5)));
    assert!(window.tree.paint(window.root, 1.0).animating);

    elg_animation::set_frame_time(101.0);

    assert!(red_alpha(&window).is_some_and(|alpha| near(alpha, 1.0)));

    elg_animation::set_frame_time(0.0);
}

#[test]
fn an_instant_box_shows_the_check_mark_at_once_when_it_is_clicked() {
    let window = clicked(BoxCheckboxStyle::new().instant());

    assert!(red_alpha(&window).is_some_and(|alpha| near(alpha, 1.0)));
    assert!(!window.tree.paint(window.root, 1.0).animating);

    elg_animation::set_frame_time(0.0);
}

#[test]
fn a_box_with_no_animation_given_changes_smoothly_over_a_third_of_a_second() {
    let window = clicked(BoxCheckboxStyle::new());

    assert_eq!(red_alpha(&window), None, "not drawn yet");

    elg_animation::set_frame_time(100.15);

    assert!(red_alpha(&window).is_some_and(|alpha| alpha > 0.1 && alpha < 0.95));

    elg_animation::set_frame_time(101.0);

    assert!(red_alpha(&window).is_some_and(|alpha| near(alpha, 1.0)));

    elg_animation::set_frame_time(0.0);
}

/// A style that keeps what it was given, so that a test can flip the box as a style does.
struct Keeping(std::rc::Rc<std::cell::RefCell<Option<elg_ui::CheckboxConfiguration>>>);

impl elg_ui::CheckboxStyle for Keeping {
    fn make_body(&self, checkbox: elg_ui::CheckboxConfiguration) -> elg_ui::View {
        *self.0.borrow_mut() = Some(checkbox);

        elg_ui::Rectangle.into_view()
    }

    fn animation(&self) -> Option<elg_animation::Animation> {
        None
    }
}

#[test]
fn a_style_flips_the_box_and_a_mixed_box_becomes_checked() {
    let kept = std::rc::Rc::new(std::cell::RefCell::new(None));
    let is_checked = State::new(false);
    let mixed = State::new(false);
    let _window = Window::fill(
        Checkbox::unlabeled(is_checked)
            .mixed(mixed)
            .into_view()
            .checkbox_style(Keeping(kept.clone())),
    );
    let flip = || kept.borrow().as_ref().expect("made").toggle();

    flip();

    assert!(is_checked.get());

    flip();

    assert!(!is_checked.get());

    flip();
    mixed.set(true);
    flip();

    assert!(is_checked.get(), "a mixed box that was checked stays so");

    is_checked.set(false);
    flip();

    assert!(is_checked.get(), "a mixed box becomes checked");
}

/// A style that says nothing of animation: black while unchecked and white while checked.
struct Plain;

impl elg_ui::CheckboxStyle for Plain {
    fn make_body(&self, checkbox: elg_ui::CheckboxConfiguration) -> elg_ui::View {
        use elg_ui::{ShapeExt, ViewExt};

        elg_ui::Rectangle
            .fill(elg_ui::Prop::from_fn(move || {
                ShapeStyle::Color(if checkbox.is_checked() {
                    Color::WHITE
                } else {
                    Color::BLACK
                })
            }))
            .frame(40.0, 20.0)
    }
}

#[test]
fn a_style_that_says_nothing_of_animation_flips_the_box_smoothly() {
    elg_animation::set_frame_time(100.0);

    let mut window = Window::fill(
        Checkbox::unlabeled(State::new(false))
            .into_view()
            .checkbox_style(Plain),
    );

    frame(&mut window);
    window.click(5.0, 5.0);
    frame(&mut window);
    elg_animation::set_frame_time(100.15);

    let red = rects(&window).first().and_then(|rect| match rect.fill {
        ShapeStyle::Color(color) => Some(color.r),
        _ => None,
    });

    assert!(red.is_some_and(|red| red > 0.05 && red < 0.95), "{red:?}");

    elg_animation::set_frame_time(0.0);
}
