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
