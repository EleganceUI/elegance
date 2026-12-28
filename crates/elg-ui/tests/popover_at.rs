//! A popover at a place in the text of an input.

mod common;

use common::{Window, square};
use elg_animation::{
    Animation, LayoutAnimationScope, set_frame_time, take_flush_animation, with_animation,
};
use elg_platform::Key;
use elg_reactive::State;
use elg_render::display::{Command, GlyphRun};
use elg_ui::{
    AnyPopoverStyle, EffectsExt, EnvironmentExt, ForEach, IntoView, PlainPopoverStyle,
    PopoverStyleKey, Prop, ShapeExt, TextArea, TextField, VStack, View, ViewExt, ZStack,
    window_layer,
};

const SPACING: f32 = 4.0;

/// A window of 400 by 300 points with `input` 20 points from its left, and `top` from its top.
fn window(input: impl IntoView, height: f32, top: f32) -> Window {
    let input: View = input
        .into_view()
        .frame(300.0, height)
        .offset(20.0, top)
        .environment::<PopoverStyleKey>(AnyPopoverStyle::new(PlainPopoverStyle));

    Window::sized(
        window_layer(
            ZStack::new()
                .alignment(elg_geometry::Alignment::TOP_LEADING)
                .child(elg_ui::Rectangle.fill(elg_paint::Color::new(1.0, 1.0, 1.0, 1.0)))
                .child(input),
        ),
        400.0,
        300.0,
    )
}

/// An area with a panel of 80 by 40 points at the place `at` of `text`.
fn area(text: State<String>, at: State<Option<usize>>) -> TextArea {
    TextArea::new("Message", text).popover_at_with(
        at,
        || square().frame(80.0, 40.0),
        |options| options.spacing(SPACING),
    )
}

fn layout(window: &mut Window) -> Vec<Command> {
    window.frame();
    window.relayout();

    window.tree.paint(window.root, 1.0).commands
}

fn runs(commands: &[Command], found: &mut Vec<GlyphRun>) {
    for command in commands {
        match command {
            Command::Glyphs(run) => found.push(run.clone()),
            Command::Clip(clip) => runs(&clip.children, found),
            _ => {}
        }
    }
}

/// Where the character after `before` is drawn, which is what the text begins with.
fn glyph(commands: &[Command], before: &str) -> (f32, f32) {
    let mut found = Vec::new();

    runs(commands, &mut found);

    // A space has no glyph.
    let index = before.split_whitespace().map(str::len).sum();
    let glyph = found.iter().flat_map(|run| &run.glyphs).nth(index).unwrap();

    (glyph.x, glyph.y)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.5
}

/// What is last in the layer is what the window shows, when nothing is open.
fn is_open(window: &Window) -> bool {
    window.floats_at().width == 80.0
}

#[test]
fn a_panel_is_below_the_line_that_has_the_place_and_begins_at_its_character() {
    let (text, at) = (
        State::new("hey @ada\nand @bob".to_owned()),
        State::new(None),
    );
    let mut window = window(area(text, at), 120.0, 20.0);

    layout(&mut window);
    assert!(!is_open(&window));

    at.set(Some(4));

    let commands = layout(&mut window);
    let first = window.floats_at();
    let (x, baseline) = glyph(&commands, "hey ");

    assert!(near(first.x, x), "{first:?} {x}");
    assert!(first.y > baseline + SPACING && first.y < baseline + 20.0);

    // The place is another one while it is open: it goes there.
    at.set(Some("hey @ada\nand ".len()));

    let commands = layout(&mut window);
    let second = window.floats_at();
    let (x, below) = glyph(&commands, "hey @ada\nand ");

    assert!(below > baseline, "{below} {baseline}");
    assert!(near(second.x, x), "{second:?} {x}");
    assert!(near(second.y - first.y, below - baseline));

    at.set(None);
    layout(&mut window);
    assert!(!is_open(&window));
}

#[test]
fn a_panel_at_a_character_that_a_line_wrapped_at_is_below_that_character() {
    let before = "a line that is as long as the area is ";
    let (text, at) = (State::new(format!("{before}@ada")), State::new(None));
    let mut window = window(area(text, at).frame(270.0, 120.0), 120.0, 20.0);

    at.set(Some(before.len()));

    let commands = layout(&mut window);
    let panel = window.floats_at();
    let (first, second) = (glyph(&commands, ""), glyph(&commands, before));

    assert!(second.1 > first.1, "{first:?} {second:?}");
    assert!(near(panel.x, second.0), "{panel:?} {second:?}");
    assert!(panel.y > second.1 + SPACING);
}

#[test]
fn a_panel_that_has_no_room_below_is_above_the_line_and_does_not_cover_it() {
    let (text, at) = (State::new("hey @ada".to_owned()), State::new(Some(4)));
    let mut window = window(
        TextField::new("Name", text).popover_at_with(
            at,
            || square().frame(80.0, 40.0),
            |options| options.spacing(SPACING),
        ),
        32.0,
        260.0,
    );
    let commands = layout(&mut window);
    let panel = window.floats_at();
    let (_, baseline) = glyph(&commands, "hey ");

    // Letters are about 11 points above the baseline.
    assert!(panel.max_y() < baseline - 11.0, "{panel:?} {baseline}");
    assert!(panel.max_y() > baseline - 30.0, "{panel:?} {baseline}");
}

#[test]
fn a_panel_moves_with_the_text_and_the_field_goes_on_being_typed_in() {
    let (text, at) = (State::new("@a".to_owned()), State::new(None));
    let mut window = window(area(text, at), 120.0, 20.0);

    layout(&mut window);
    window.click(60.0, 40.0);
    at.set(Some(0));
    layout(&mut window);

    let before = window.floats_at();

    window.0.type_text("da");
    layout(&mut window);

    assert_eq!(text.get(), "@ada");
    assert_eq!(window.floats_at(), before);

    // What sets the place moves it with the text before it.
    text.set("hello @ada".to_owned());
    at.set(Some(6));

    let commands = layout(&mut window);
    let after = window.floats_at();

    assert!(near(after.x, glyph(&commands, "hello ").0), "{after:?}");
    assert!(after.x > before.x + 20.0);
    assert!(near(after.y, before.y));
}

#[test]
fn escape_and_a_press_outside_close_it_and_say_so_and_the_field_keeps_focus() {
    let (text, at) = (State::new("@a".to_owned()), State::new(None));
    let mut window = window(area(text, at), 120.0, 20.0);

    layout(&mut window);
    window.click(60.0, 40.0);

    let focused = window.focus.focused();

    assert!(focused.is_some());
    at.set(Some(0));
    layout(&mut window);
    window.press(Key::Escape);
    layout(&mut window);

    assert_eq!(at.get(), None);
    assert!(!is_open(&window));
    assert_eq!(window.focus.focused(), focused);

    // It opens again, for the same place too.
    at.set(Some(0));
    layout(&mut window);
    assert!(is_open(&window));

    window.click(380.0, 290.0);
    layout(&mut window);

    assert_eq!(at.get(), None);
    assert!(!is_open(&window));
}

#[test]
fn it_closes_when_the_place_is_scrolled_out_of_the_area() {
    let lines = "@ada\n1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12";
    let (text, at) = (State::new(lines.to_owned()), State::new(None));
    let mut window = window(area(text, at), 80.0, 20.0);

    // It begins at its end, where the caret is.
    layout(&mut window);
    window.0.scroll(60.0, 40.0, 0.0, -500.0);
    at.set(Some(0));
    layout(&mut window);

    let before = window.floats_at();

    assert!(is_open(&window));
    window.0.scroll(60.0, 40.0, 0.0, 10.0);
    layout(&mut window);
    assert!(near(before.y - window.floats_at().y, 10.0));

    window.0.scroll(60.0, 40.0, 0.0, 150.0);
    layout(&mut window);
    layout(&mut window);

    assert_eq!(at.get(), None);
    assert!(!is_open(&window));
}

#[test]
fn a_place_that_is_not_in_the_text_is_at_its_end_or_before_the_character_it_is_in() {
    let (text, at) = (State::new("a\u{e9}b".to_owned()), State::new(Some(0)));
    let mut window = window(area(text, at), 120.0, 20.0);
    let mut place = |byte: usize| {
        at.set(Some(byte));
        layout(&mut window);

        assert!(is_open(&window));

        window.floats_at()
    };

    assert_eq!(place(99), place(4));
    // Inside the two bytes of the second character.
    assert_eq!(place(2), place(1));
    assert!(place(0).x < place(1).x && place(1).x < place(3).x);
}

#[test]
fn a_panel_goes_along_while_an_animated_layout_moves_the_field() {
    set_frame_time(100.0);

    let (text, at) = (State::new("hey @ada".to_owned()), State::new(Some(4)));
    let above = State::new(100.0_f32);
    let mut window = window(
        VStack::new()
            .spacing(0.0)
            .child(square().frame(20.0, Prop::from_fn(move || above.get())))
            .child(area(text, at).frame(300.0, 60.0))
            .child(square().frame(20.0, Prop::from_fn(move || 100.0 - above.get()))),
        200.0,
        0.0,
    );
    // As the app makes a frame: the layout is under the animation that the effects ran in.
    let frame = |window: &mut Window| {
        window.frame();

        let scope = LayoutAnimationScope::new(take_flush_animation());

        window.relayout();
        drop(scope);
        elg_reactive::end_update();
    };
    let below = |window: &mut Window| {
        let commands = window.tree.paint(window.root, 1.0).commands;
        let (_, baseline) = glyph(&commands, "hey ");

        (baseline, window.floats_at().y - baseline)
    };

    frame(&mut window);

    let (start, distance) = below(&mut window);

    with_animation(Animation::linear(1.0), || above.set(20.0));
    frame(&mut window);

    for (time, moved) in [(100.0, 0.0), (100.5, 40.0), (100.75, 60.0), (101.5, 80.0)] {
        set_frame_time(time);

        let (baseline, now) = below(&mut window);

        assert!(near(start - baseline, moved), "{time}: {start} {baseline}");
        assert!(near(now, distance), "{time}: {now} {distance}");
    }

    set_frame_time(0.0);
}

#[test]
fn a_panel_that_is_open_goes_to_the_place_that_another_binding_holds_after_an_update() {
    let text = State::new("hey @ada and @bob".to_owned());
    let (first, second) = (State::new(Some(4)), State::new(Some(13)));
    let version = State::new(0_u32);
    let items = Prop::from_fn(move || vec![(1_u32, version.get())]);
    let mut window = window(
        ForEach::new(
            items,
            |item| item.0,
            move |item| area(text, if item.1 == 0 { first } else { second }),
        ),
        120.0,
        20.0,
    );
    let commands = layout(&mut window);

    assert!(near(window.floats_at().x, glyph(&commands, "hey ").0));

    version.set(1);

    let commands = layout(&mut window);

    assert!(is_open(&window));
    assert!(near(
        window.floats_at().x,
        glyph(&commands, "hey @ada and ").0
    ));

    // The new one is what closes it, and is told of that.
    first.set(None);
    layout(&mut window);
    assert!(is_open(&window));

    window.press(Key::Escape);
    layout(&mut window);
    assert_eq!(second.get(), None);
    assert!(!is_open(&window));
}
