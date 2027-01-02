//! The number input: the box and arrows of the C++ golden dump, what typing, the keys, the arrows and
//! scrubbing do to the number, and how it is formatted and parsed.

mod common;

use common::Window;
use elg_geometry::Size;
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, Modifiers};
use elg_reactive::{Binding, State};
use elg_render::display::{Clip, Command, PathCommand, RectCommand};
use elg_ui::{
    BoxNumberInputStyle, EnvironmentValues, EventExt, IntoView, KeyEvent, KeyKind, LayoutExt,
    NumberInput, PlainNumberInputStyle, PointerStyle, Text, TextInputEvent, ThemeColor, TintKey,
    build_accessibility_tree, default_format, default_parse,
};
use std::cell::RefCell;
use std::rc::Rc;

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn window(input: NumberInput) -> Window {
    Window::sized(input.into_view().frame(120.0, 32.0), 200.0, 60.0)
}

fn commands(window: &mut Window) -> Vec<Command> {
    window.frame();
    window.relayout();

    window.tree.paint(window.root, 1.0).commands
}

fn clip(commands: &[Command]) -> Clip {
    commands
        .iter()
        .find_map(|command| match command {
            Command::Clip(clip) => Some(clip.clone()),
            _ => None,
        })
        .expect("the text is in a clip")
}

/// The glyphs the field shows, by their numbers in the font.
fn shown(window: &mut Window) -> Vec<u32> {
    clip(&commands(window))
        .children
        .iter()
        .filter_map(|command| match command {
            Command::Glyphs(run) => Some(run.glyphs.iter().map(|g| g.glyph).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The glyphs that `text` is drawn with, as a `Text` of the same size draws it.
fn glyphs_of(text: &str) -> Vec<u32> {
    let window = Window::fill(Text::new(text.to_owned()));

    window.relayout();
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Glyphs(run) => Some(run.glyphs.iter().map(|g| g.glyph).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn rects(commands: &[Command]) -> Vec<RectCommand> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.clone()),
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

fn paths(commands: &[Command]) -> Vec<PathCommand> {
    commands
        .iter()
        .filter_map(|command| match command {
            Command::Path(path) => Some(path.clone()),
            _ => None,
        })
        .collect()
}

fn focus_field(window: &mut Window) {
    window.press(Key::Tab);
    window.frame();
}

fn blur(window: &mut Window) {
    window.events.focus().focus(None, false, false);
    window.frame();
}

/// Selects everything and types over it, as a person does.
fn type_(window: &mut Window, text: &str) {
    let mut select = KeyEvent::new(KeyKind::Down, Key::Letter('A'));

    select.modifiers = elg_platform::primary_modifier();
    window.events.key(select);
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
    window.frame();
}

fn key(window: &mut Window, key: Key, modifiers: Modifiers) {
    let mut event = KeyEvent::new(KeyKind::Down, key);

    event.modifiers = modifiers;
    window.events.key(event);
    window.frame();
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

#[test]
fn the_default_format_has_no_trailing_zeros_and_never_a_minus_zero() {
    assert_eq!(default_format(1.5, None), "1.5");
    assert_eq!(default_format(42.0, None), "42");
    assert_eq!(default_format(0.1 + 0.2, None), "0.3");
    assert_eq!(default_format(1.0 / 3.0, None), "0.333333");
    assert_eq!(default_format(-0.0, None), "0");
    assert_eq!(default_format(-0.0000001, None), "0");
    assert_eq!(default_format(1.0, Some(2)), "1.00");
    assert_eq!(default_format(-0.001, Some(2)), "0.00");
    assert_eq!(default_format(-0.0, Some(1)), "0.0");
    assert_eq!(default_format(2.5, Some(0)), "2");
    assert_eq!(default_format(-12.345, Some(1)), "-12.3");
}

#[test]
fn the_default_parse_takes_a_whole_number_with_spaces_around_it_and_nothing_else() {
    assert_eq!(default_parse(" 42 "), Some(42.0));
    assert_eq!(default_parse("\t-1.5"), Some(-1.5));
    assert_eq!(default_parse("1."), Some(1.0));
    assert_eq!(default_parse(".5"), Some(0.5));
    assert_eq!(default_parse("1e3"), Some(1000.0));
    assert_eq!(default_parse("+3"), Some(3.0));

    for text in ["", "  ", "lots", "1 2", "12px", "nan", "inf", "-infinity"] {
        assert_eq!(default_parse(text), None, "{text:?}");
    }
}

#[test]
fn the_box_and_the_arrows_are_the_ones_of_the_golden_dump() {
    let value = State::new(42.0_f64);
    let mut window = window(NumberInput::new(value).min(0.0).max(100.0));
    let drawn = commands(&mut window);
    let boxes = rects(&drawn);

    // The box: 120 wide, and the line and the padding of 5 above and below it.
    assert!(near(boxes[0].rect.width, 120.0) && near(boxes[0].rect.height, 30.43));
    assert!(near(boxes[0].rect.y, 0.785));
    assert!(near(boxes[0].radii.top_left, 6.0));
    assert!(near(
        fill(&boxes[0]).r,
        EnvironmentValues::new().color(ThemeColor::SurfaceRaised).r
    ));

    // The field: 8 from the left and 5 from the top, 85 wide.
    let inside = clip(&drawn);

    assert!(near(inside.rect.x, 6.5) && near(inside.rect.y, 5.785));
    assert!(near(inside.rect.width, 88.0) && near(inside.rect.height, 20.43));
    assert_eq!(shown(&mut window), glyphs_of("42"));

    // Two arrows of 15 by 9, stacked at the end, 8 from it.
    let arrows: Vec<_> = boxes
        .iter()
        .filter(|rect| near(rect.rect.width, 15.0))
        .collect();

    assert_eq!(arrows.len(), 2);
    assert!(near(arrows[0].rect.x, 97.0) && near(arrows[0].rect.y, 7.0));
    assert!(near(arrows[1].rect.x, 97.0) && near(arrows[1].rect.y, 16.0));
    assert!(near(arrows[0].rect.height, 9.0) && near(arrows[0].radii.top_left, 3.0));
    assert_eq!(paths(&drawn).len(), 2, "a chevron on each");

    // The outline is last.
    let outline = boxes.last().unwrap();

    assert!(near(outline.border_width, 1.0));
    assert_eq!(
        outline.border.r,
        EnvironmentValues::new().color(ThemeColor::Outline).r
    );
}

#[test]
fn the_box_style_takes_the_width_the_radius_the_padding_and_the_arrow_size_it_is_given() {
    let input = NumberInput::new(State::new(42.0_f64))
        .min(0.0)
        .max(100.0)
        .style(
            BoxNumberInputStyle::new()
                .border_width(3.0)
                .corner_radius(10.0)
                .padding(elg_geometry::EdgeInsets::symmetric(20.0, 2.0))
                .arrow_size(7.0),
        )
        .frame(120.0, 32.0);
    let mut window = Window::sized(input, 200.0, 60.0);
    let drawn = commands(&mut window);
    let boxes = rects(&drawn);

    assert!(near(boxes[0].radii.top_left, 10.0));
    // The line, and 2 above and below it.
    assert!(near(boxes[0].rect.height, 24.43), "{:?}", boxes[0]);
    assert!(near(boxes.last().unwrap().border_width, 3.0));

    // The arrows are 7 high now, and the field is 20 from the left.
    let arrows: Vec<_> = boxes
        .iter()
        .filter(|rect| near(rect.rect.height, 7.0) && rect.rect.width > 10.0)
        .collect();

    assert_eq!(arrows.len(), 2, "{boxes:?}");
    assert!(
        near(clip(&drawn).rect.x - boxes[0].rect.x, 20.0 - 1.5),
        "{:?}",
        clip(&drawn).rect
    );
}

#[test]
fn the_plain_style_is_the_field_and_the_arrows_with_no_box() {
    let mut window = Window::sized(
        NumberInput::new(State::new(1.5_f64))
            .step(0.5)
            .decimals(1)
            .style(PlainNumberInputStyle)
            .frame(120.0, 32.0),
        200.0,
        60.0,
    );
    let drawn = commands(&mut window);

    assert!(
        rects(&drawn)
            .iter()
            .all(|rect| !near(rect.radii.top_left, 6.0))
    );
    assert_eq!(shown(&mut window), glyphs_of("1.5"));

    let arrows: Vec<_> = rects(&drawn)
        .into_iter()
        .filter(|rect| near(rect.rect.width, 15.0))
        .collect();

    assert_eq!(arrows.len(), 2);
}

#[test]
fn the_buttons_can_be_left_out() {
    let mut window = window(NumberInput::new(State::new(3.0_f64)).shows_buttons(false));
    let drawn = commands(&mut window);

    assert!(
        rects(&drawn)
            .iter()
            .all(|rect| !near(rect.rect.width, 15.0))
    );
    assert!(paths(&drawn).is_empty());
}

#[test]
fn a_number_input_follows_its_value_while_it_is_not_edited() {
    let value = State::new(1.0_f64);
    let mut window = window(NumberInput::new(value).decimals(2));

    assert_eq!(shown(&mut window), glyphs_of("1.00"));

    value.set(2.5);
    window.frame();
    assert_eq!(shown(&mut window), glyphs_of("2.50"));

    focus_field(&mut window);
    type_(&mut window, "9");
    value.set(3.0);
    window.frame();

    // The edit is not overwritten.
    assert_eq!(shown(&mut window), glyphs_of("9"));

    blur(&mut window);
    assert_eq!(value.get(), 9.0);
    assert_eq!(shown(&mut window), glyphs_of("9.00"));
}

#[test]
fn a_number_input_with_focus_follows_its_value_until_something_is_typed() {
    let value = State::new(1.0_f64);
    let mut window = window(NumberInput::new(value).live(true));

    focus_field(&mut window);
    value.set(2.5);
    window.frame();
    assert_eq!(shown(&mut window), glyphs_of("2.5"));

    // Typing holds the text, and a commit lets go of it.
    type_(&mut window, "7.0");
    assert_eq!(value.get(), 7.0);
    assert_eq!(shown(&mut window), glyphs_of("7.0"));

    key(&mut window, Key::Enter, Modifiers::default());
    value.set(3.0);
    window.frame();
    assert_eq!(shown(&mut window), glyphs_of("3"));

    blur(&mut window);
    assert_eq!(value.get(), 3.0);
}

#[test]
fn typing_applies_on_enter_and_on_blur_and_text_that_is_not_a_number_goes_back() {
    let amount = State::new(1.5_f64);
    let mut window = window(NumberInput::new(amount).max(100.0));

    focus_field(&mut window);
    type_(&mut window, "42");
    assert_eq!(amount.get(), 1.5, "not yet");

    key(&mut window, Key::Enter, Modifiers::default());
    assert_eq!(amount.get(), 42.0);

    type_(&mut window, "250");
    blur(&mut window);
    assert_eq!(amount.get(), 100.0);
    assert_eq!(shown(&mut window), glyphs_of("100"));

    focus_field(&mut window);
    type_(&mut window, "lots");
    blur(&mut window);
    assert_eq!(amount.get(), 100.0);
    assert_eq!(shown(&mut window), glyphs_of("100"));
}

#[test]
fn a_live_number_input_applies_valid_numbers_in_range_as_they_are_typed() {
    let amount = State::new(0.0_f64);
    let mut window = window(NumberInput::new(amount).min(0.0).max(10.0).live(true));

    focus_field(&mut window);
    type_(&mut window, "7");
    assert_eq!(amount.get(), 7.0);

    // Out of range waits for the commit, which holds it in range.
    type_(&mut window, "70");
    assert_eq!(amount.get(), 7.0);

    blur(&mut window);
    assert_eq!(amount.get(), 10.0);
}

#[test]
fn up_and_down_step_from_what_is_typed_and_shift_makes_ten_steps() {
    let size = State::new(12.0_f32);
    let mut window = window(NumberInput::new(size).step(0.5));

    focus_field(&mut window);
    key(&mut window, Key::Up, Modifiers::default());
    assert_eq!(size.get(), 12.5);

    key(&mut window, Key::Down, shift());
    assert_eq!(size.get(), 7.5);

    type_(&mut window, "3");
    key(&mut window, Key::Up, Modifiers::default());
    assert_eq!(size.get(), 3.5);
    assert_eq!(shown(&mut window), glyphs_of("3.5"));

    // Text that is not a number steps from the number.
    type_(&mut window, "x");
    key(&mut window, Key::Down, Modifiers::default());
    assert_eq!(size.get(), 3.0);
}

#[test]
fn a_whole_number_input_steps_and_clamps_to_its_range_and_holds_whole_numbers() {
    let guests = State::new(7_i32);
    let mut window = window(NumberInput::new(guests).min(1.0).max(8.0));

    focus_field(&mut window);
    key(&mut window, Key::Up, Modifiers::default());
    assert_eq!(guests.get(), 8);
    key(&mut window, Key::Up, Modifiers::default());
    assert_eq!(guests.get(), 8);

    key(&mut window, Key::Down, shift());
    assert_eq!(guests.get(), 1);
    assert_eq!(shown(&mut window), glyphs_of("1"));

    // A fraction is rounded, and shows no decimals whatever is said.
    type_(&mut window, "4.6");
    key(&mut window, Key::Enter, Modifiers::default());
    assert_eq!(guests.get(), 5);
    assert_eq!(shown(&mut window), glyphs_of("5"));
}

#[test]
fn a_number_input_takes_any_number_and_stays_in_what_its_type_holds() {
    let count = State::new(3_u32);
    let mut window_ = window(NumberInput::new(count));

    focus_field(&mut window_);
    type_(&mut window_, "-5");
    key(&mut window_, Key::Enter, Modifiers::default());
    assert_eq!(count.get(), 0);
    assert_eq!(shown(&mut window_), glyphs_of("0"));

    let small = State::new(3_i8);
    let mut window_ = window(NumberInput::new(small));

    focus_field(&mut window_);
    type_(&mut window_, "500");
    key(&mut window_, Key::Enter, Modifiers::default());
    assert_eq!(small.get(), 127);
}

#[test]
fn the_arrows_step_the_number_and_one_that_cannot_is_disabled() {
    let value = State::new(7.0_f64);
    let mut window = window(NumberInput::new(value).min(0.0).max(8.0));

    // The arrows are at x 104, at y 11 and 20.
    window.click(104.0, 11.0);
    assert_eq!(value.get(), 8.0);

    window.click(104.0, 11.0);
    assert_eq!(value.get(), 8.0);

    window.click(104.0, 20.0);
    window.click(104.0, 20.0);
    assert_eq!(value.get(), 6.0);

    let low = State::new(0.0_f64);
    let mut at_floor = window_of(&low);

    at_floor.click(104.0, 20.0);
    assert_eq!(low.get(), 0.0);
}

fn window_of(value: &State<f64>) -> Window {
    window(NumberInput::new(*value).min(0.0).max(8.0))
}

#[test]
fn a_hovered_arrow_is_lit_at_half_and_a_pressed_one_in_full() {
    let mut window = window(NumberInput::new(State::new(5.0_f64)));
    let arrow = |window: &mut Window| {
        rects(&commands(window))
            .into_iter()
            .find(|rect| near(rect.rect.width, 15.0) && near(rect.rect.y, 7.0))
            .expect("an arrow")
    };

    assert_eq!(fill(&arrow(&mut window)), Color::CLEAR);

    window.move_to(104.0, 11.0);
    window.frame();
    assert!(near(fill(&arrow(&mut window)).a, 0.5));

    window.down(104.0, 11.0);
    window.frame();
    assert!(near(fill(&arrow(&mut window)).a, 1.0));

    window.up(104.0, 11.0);
}

#[test]
fn dragging_sideways_on_the_field_scrubs_the_number_and_a_click_edits_it() {
    let value = State::new(10.0_f64);
    let mut window = window(NumberInput::new(value).step(2.0));

    window.move_to(40.0, 16.0);
    assert_eq!(
        window.events.pointer_style(),
        PointerStyle::ResizeHorizontal
    );

    window.down(40.0, 16.0);
    // Less than 3 points is not a scrub.
    window.move_to(42.0, 16.0);
    assert_eq!(value.get(), 10.0);

    // Beyond it, a step for each 4 points from the press.
    window.move_to(48.0, 16.0);
    assert_eq!(value.get(), 14.0);
    window.move_to(32.0, 16.0);
    assert_eq!(value.get(), 6.0);
    window.up(32.0, 16.0);

    assert_eq!(window.focus.focused(), None, "scrubbing does not edit");

    // A click edits: the field has focus, and scrubbing is not there while it does.
    window.click(40.0, 16.0);
    window.frame();
    assert!(window.focus.focused().is_some());
    assert_ne!(
        window.events.pointer_style(),
        PointerStyle::ResizeHorizontal
    );

    let before = value.get();

    window.down(40.0, 16.0);
    window.move_to(80.0, 16.0);
    window.up(80.0, 16.0);
    assert_eq!(value.get(), before, "now the press is the field's");
}

#[test]
fn scrubbing_can_be_turned_off_and_the_number_stays_in_range() {
    let value = State::new(3.0_f64);
    let mut window = window(NumberInput::new(value).min(0.0).max(5.0).scrubs(false));

    window.move_to(40.0, 16.0);
    assert_ne!(
        window.events.pointer_style(),
        PointerStyle::ResizeHorizontal
    );

    let scrubbing = State::new(3.0_f64);
    let mut window = window_of(&scrubbing);

    window.move_to(40.0, 16.0);
    window.down(40.0, 16.0);
    window.move_to(140.0, 16.0);
    assert_eq!(scrubbing.get(), 8.0);
    window.move_to(-100.0, 16.0);
    assert_eq!(scrubbing.get(), 0.0);
    window.up(-100.0, 16.0);
}

#[test]
fn a_format_and_a_parse_of_the_app_are_used_for_units() {
    let size = State::new(12.0_f64);
    let mut window = window(NumberInput::new(size).format(
        |value| format!("{value:.0} px"),
        |text| text.trim().trim_end_matches("px").trim().parse().ok(),
    ));

    assert_eq!(shown(&mut window), glyphs_of("12 px"));

    focus_field(&mut window);
    type_(&mut window, "30 px");
    blur(&mut window);

    assert_eq!(size.get(), 30.0);
    assert_eq!(shown(&mut window), glyphs_of("30 px"));
}

#[test]
fn a_format_alone_shows_numbers_its_way_and_still_reads_plain_numbers_and_a_parse_alone_reads_more()
{
    let size = State::new(12.0_f64);
    let mut shows = window(NumberInput::new(size).formatter(|value| format!("{value:.0} px")));

    assert_eq!(shown(&mut shows), glyphs_of("12 px"));

    focus_field(&mut shows);
    type_(&mut shows, "30");
    blur(&mut shows);

    assert_eq!(size.get(), 30.0);

    // What the default format writes, and a parse that reads a suffix.
    let other = State::new(12.0_f64);
    let mut reads = window(
        NumberInput::new(other)
            .parser(|text| text.trim().trim_end_matches('%').trim().parse().ok()),
    );

    assert_eq!(shown(&mut reads), glyphs_of("12"));

    focus_field(&mut reads);
    type_(&mut reads, "40 %");
    blur(&mut reads);

    assert_eq!(other.get(), 40.0);
    assert_eq!(shown(&mut reads), glyphs_of("40"));
}

#[test]
fn the_outline_is_the_tint_while_the_field_has_focus_and_the_whole_is_faint_while_disabled() {
    let mut window = window(NumberInput::new(State::new(5.0_f64)));

    focus_field(&mut window);

    let outline = rects(&commands(&mut window)).pop().expect("an outline");

    assert_eq!(
        outline.border.g,
        EnvironmentValues::new().get::<TintKey>().g
    );

    let mut off = Window::sized(
        NumberInput::new(State::new(5.0_f64))
            .into_view()
            .frame(120.0, 32.0)
            .disabled(true),
        200.0,
        60.0,
    );
    let drawn = commands(&mut off);

    // The whole of it is faded: in a layer at half.
    assert!(
        drawn.iter().any(|command| matches!(
            command,
            Command::Layer(layer) if near(layer.opacity, 0.5)
        )) || rects(&drawn).iter().any(|rect| near(fill(rect).a, 0.5))
    );
}

#[test]
fn leaving_a_field_that_was_not_typed_in_leaves_the_number_as_it_is() {
    // The text shows 2 for 2.5, and it is not what is written when nothing was typed.
    let value = State::new(2.5_f64);
    let mut window = window(NumberInput::new(value).decimals(0));

    focus_field(&mut window);
    blur(&mut window);

    assert_eq!(value.get(), 2.5);
}

#[test]
fn a_live_input_does_not_apply_a_number_below_the_range_either() {
    let value = State::new(5.0_f64);
    let mut window = window(NumberInput::new(value).min(0.0).max(10.0).live(true));

    focus_field(&mut window);
    type_(&mut window, "-3");

    assert_eq!(value.get(), 5.0);
}

#[test]
fn a_disabled_number_input_is_not_scrubbed_and_a_click_does_not_edit_it() {
    let value = State::new(10.0_f64);
    let mut window = Window::sized(
        NumberInput::new(value)
            .into_view()
            .frame(120.0, 32.0)
            .disabled(true),
        200.0,
        60.0,
    );

    window.move_to(40.0, 16.0);
    window.down(40.0, 16.0);
    window.move_to(80.0, 16.0);
    window.up(80.0, 16.0);
    assert_eq!(value.get(), 10.0);

    window.click(40.0, 16.0);
    assert_eq!(window.focus.focused(), None);
}

#[test]
fn a_whole_number_stays_inside_a_range_that_has_a_fraction_at_its_end() {
    let value = State::new(1_i32);
    let mut window = window(NumberInput::new(value).min(0.5).max(2.6));

    focus_field(&mut window);
    type_(&mut window, "9");
    key(&mut window, Key::Enter, Modifiers::default());
    assert_eq!(value.get(), 2);

    type_(&mut window, "-4");
    key(&mut window, Key::Enter, Modifiers::default());
    assert_eq!(value.get(), 1);
}

#[test]
fn a_step_that_is_not_a_number_or_not_finite_is_a_step_of_one() {
    for step in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let value = State::new(5.0_f64);
        let mut window = window(NumberInput::new(value).step(step));

        focus_field(&mut window);
        key(&mut window, Key::Up, Modifiers::default());
        assert_eq!(value.get(), 6.0, "{step}");

        window.move_to(40.0, 16.0);
        window.down(40.0, 16.0);
        window.move_to(48.0, 16.0);
        assert!(value.get().is_finite(), "{step}");
        window.up(48.0, 16.0);
    }
}

#[test]
fn a_huge_number_of_decimals_is_held_to_a_number_that_fits() {
    let value = State::new(1.0_f64);
    let mut window = window(NumberInput::new(value).decimals(i32::MAX));

    assert!(shown(&mut window).len() <= 40);
}

#[test]
fn a_mixed_number_is_a_dash_until_a_number_is_typed_which_is_set_even_if_it_is_the_one_it_had() {
    let mixed = State::new(true);
    let set = Rc::new(RefCell::new(Vec::new()));
    let told = set.clone();
    let value = Binding::new(
        || 10.0_f64,
        move |number| {
            told.borrow_mut().push(number);
            mixed.set(false);
        },
    );
    let mut window = window(NumberInput::new(value).mixed(mixed));

    assert_eq!(shown(&mut window), glyphs_of("–"));

    // There is no number to step or scrub from: not with the arrows, the pointer or the keys.
    window.click(104.0, 11.0);
    window.down(40.0, 16.0);
    window.move_to(80.0, 16.0);
    window.up(80.0, 16.0);
    focus_field(&mut window);
    key(&mut window, Key::Up, Modifiers::default());
    blur(&mut window);
    assert!(set.borrow().is_empty());

    focus_field(&mut window);
    type_(&mut window, "10");
    blur(&mut window);
    assert_eq!(*set.borrow(), [10.0]);
    assert_eq!(shown(&mut window), glyphs_of("10"));

    // Mixed again, as when something else is selected too.
    mixed.set(true);
    assert_eq!(shown(&mut window), glyphs_of("–"));
}

#[test]
fn what_is_typed_over_a_mixed_number_is_stepped_from() {
    let mixed = State::new(true);
    let value = State::new(1.0_f64);
    let mut window = window(NumberInput::new(value).mixed(mixed));

    focus_field(&mut window);
    type_(&mut window, "20");
    key(&mut window, Key::Up, Modifiers::default());

    assert_eq!(value.get(), 21.0);
}

#[test]
fn a_mixed_number_is_no_number_to_a_screen_reader_which_can_set_it() {
    let mixed = State::new(true);
    let window = window(NumberInput::new(State::new(1.0_f64)).mixed(mixed));
    let told = || {
        let tree = build_accessibility_tree(
            &window.tree,
            window.root,
            "test",
            Size::new(200.0, 60.0),
            window.focus.focused(),
        );
        let info = &tree
            .nodes
            .iter()
            .find(|node| node.info.role == elg_ui::AccessRole::Stepper)
            .expect("the number input")
            .info;

        (info.numeric, info.can_adjust, info.can_set_value)
    };

    assert_eq!(told(), (None, false, true));

    mixed.set(false);
    assert_eq!(told(), (Some(1.0), true, true));
}
