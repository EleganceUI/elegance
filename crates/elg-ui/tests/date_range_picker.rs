//! `DateRangePicker`: choosing the two ends of a range in the calendar of the date picker.

mod common;

use common::{Clock, Window};
use elg_core::Date;
use elg_geometry::Alignment;
use elg_platform::Key;
use elg_reactive::State;
use elg_ui::{
    Button, CalendarDatePickerStyle, DatePicker, DatePickerConfiguration, DatePickerStyle,
    DateRangePicker, EventExt, HStack, IntoView, LayoutExt, Prop, Text, VStack, View, ZStack,
    window_layer,
};
use std::ops::RangeInclusive;

type Days = RangeInclusive<Date>;

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

fn days(first: &str, last: &str) -> Days {
    date(first)..=date(last)
}

/// A clock that says it is 2026-12-30, a Wednesday.
fn clock() -> Clock {
    let clock = Clock::start();

    clock.set_today(date("2026-12-30"));

    clock
}

fn window(view: impl IntoView) -> Window {
    let view = ZStack::new().alignment(Alignment::TOP_LEADING).child(view);
    let mut window = Window::sized(
        window_layer(view.into_view().frame(400.0, 480.0)),
        400.0,
        480.0,
    );

    window.step();

    window
}

fn calendar(stay: State<Option<Days>>) -> DateRangePicker {
    DateRangePicker::unlabeled(stay).style(CalendarDatePickerStyle)
}

/// The first and the last day that are marked, and how many there are.
fn marked(window: &Window) -> Option<(String, String, usize)> {
    let days: Vec<_> = window
        .accessibility_tree()
        .nodes
        .into_iter()
        .filter(|node| node.info.selected)
        .map(|node| node.info.label)
        .collect();

    Some((days.first()?.clone(), days.last()?.clone(), days.len()))
}

/// Moves the pointer onto the middle of what has this label.
fn point_at(window: &mut Window, label: &str) {
    let frame = window.find_by_label(label).expect(label).bounds;

    window.move_to(frame.x + frame.width * 0.5, frame.y + frame.height * 0.5);
    window.step();
}

fn finish_animations(window: &mut Window) {
    for _ in 0..30 {
        window.advance(0.05);
    }
}

#[test]
fn a_range_is_chosen_by_its_two_ends_in_either_order() {
    let _clock = clock();
    let stay = State::new(None::<Days>);
    let mut window = window(calendar(stay));

    assert_eq!(marked(&window), None);
    assert!(window.click_by_label("Thursday, 10 December 2026"));
    // The app hears of it when it has both ends.
    assert_eq!(stay.get(), None);
    assert!(window.click_by_label("Monday, 14 December 2026"));
    assert_eq!(stay.get(), Some(days("2026-12-10", "2026-12-14")));
    assert_eq!(
        marked(&window),
        Some((
            "Thursday, 10 December 2026".into(),
            "Monday, 14 December 2026".into(),
            5
        ))
    );

    // The next one begins anew, here with its last day.
    assert!(window.click_by_label("Sunday, 20 December 2026"));
    assert_eq!(stay.get(), Some(days("2026-12-10", "2026-12-14")));
    assert_eq!(marked(&window).expect("the one end").2, 1);
    assert!(window.click_by_label("Friday, 18 December 2026"));
    assert_eq!(stay.get(), Some(days("2026-12-18", "2026-12-20")));

    // The same day twice is a range of one day.
    assert!(window.click_by_label("Tuesday, 1 December 2026"));
    assert!(window.click_by_label("Tuesday, 1 December 2026"));
    assert_eq!(stay.get(), Some(days("2026-12-01", "2026-12-01")));
}

#[test]
fn a_range_goes_on_into_another_month_and_the_calendar_stays_there() {
    let _clock = clock();
    let stay = State::new(None::<Days>);
    let mut window = window(calendar(stay));

    assert!(window.click_by_label("Tuesday, 29 December 2026"));
    assert!(window.click_by_label("Next month"));
    assert!(window.click_by_label("Next month"));
    assert!(window.click_by_label("Wednesday, 10 February 2027"));
    assert_eq!(stay.get(), Some(days("2026-12-29", "2027-02-10")));
    assert!(window.find_by_label("February 2027").is_some());

    // What the app chooses is shown, if it is not on the page already.
    stay.set(Some(days("2025-06-05", "2025-08-01")));
    window.step();
    assert!(window.find_by_label("June 2025").is_some());
}

#[test]
fn the_days_up_to_the_pointer_are_marked_until_the_range_has_its_other_end() {
    let _clock = clock();
    let stay = State::new(Some(days("2026-12-01", "2026-12-03")));
    let mut window = window(calendar(stay));

    point_at(&mut window, "Monday, 14 December 2026");
    assert_eq!(marked(&window).expect("the range").2, 3);

    assert!(window.click_by_label("Thursday, 10 December 2026"));
    point_at(&mut window, "Monday, 14 December 2026");
    assert_eq!(marked(&window).expect("up to the pointer").2, 5);
    point_at(&mut window, "Tuesday, 8 December 2026");
    assert_eq!(
        marked(&window),
        Some((
            "Tuesday, 8 December 2026".into(),
            "Thursday, 10 December 2026".into(),
            3
        ))
    );

    // Away from the days, there is only the end that was chosen.
    window.move_to(399.0, 479.0);
    window.step();
    assert_eq!(marked(&window).expect("the one end").2, 1);
    assert_eq!(stay.get(), Some(days("2026-12-01", "2026-12-03")));
}

#[test]
fn the_keys_choose_a_range_and_escape_gives_up_one_that_has_begun() {
    let _clock = clock();
    let stay = State::new(None::<Days>);
    let mut window = window(calendar(stay));

    assert!(window.focus_by_label("December 2026"));
    window.press_key(Key::Up);
    window.press_key(Key::Enter);
    window.press_key(Key::Right);
    window.press_key(Key::Right);
    assert_eq!(marked(&window).expect("up to the keys").2, 3);
    window.press_key(Key::Escape);
    assert_eq!(marked(&window), None);
    assert_eq!(stay.get(), None);

    window.press_key(Key::Space);
    window.press_key(Key::Down);
    window.press_key(Key::Space);
    assert_eq!(stay.get(), Some(days("2026-12-25", "2027-01-01")));
}

#[test]
fn the_button_shows_the_range_and_closes_the_calendar_with_its_other_end() {
    let _clock = clock();
    let stay = State::new(None::<Days>);
    let mut window = window(DateRangePicker::new("Stay", stay));

    assert!(window.click_by_label("No dates"));
    assert!(window.click_by_label("Thursday, 24 December 2026"));
    finish_animations(&mut window);
    assert!(window.click_by_label("Thursday, 31 December 2026"));
    finish_animations(&mut window);
    assert!(window.find_by_label("December 2026").is_none());
    assert!(window.click_by_label("24 \u{2013} 31 Dec 2026"));

    // One that is left with a single end is as if it had not begun.
    assert!(window.click_by_label("Tuesday, 1 December 2026"));
    window.click(5.0, 5.0);
    finish_animations(&mut window);
    assert_eq!(stay.get(), Some(days("2026-12-24", "2026-12-31")));
    assert!(window.click_by_label("24 \u{2013} 31 Dec 2026"));
    assert_eq!(marked(&window).expect("the range").2, 8);

    // The first Escape gives up the end that was chosen, and the next closes the calendar.
    window.press_key(Key::Enter);
    window.press_key(Key::Down);
    assert_eq!(
        marked(&window).expect("up to the keys").0,
        "Thursday, 24 December 2026"
    );
    assert_eq!(marked(&window).expect("up to the keys").2, 8);
    window.press_key(Key::Left);
    assert_eq!(marked(&window).expect("up to the keys").2, 7);
    window.press_key(Key::Escape);
    finish_animations(&mut window);
    assert_eq!(marked(&window).expect("the range").2, 8);
    window.press_key(Key::Escape);
    finish_animations(&mut window);
    assert!(window.find_by_label("December 2026").is_none());
    assert_eq!(stay.get(), Some(days("2026-12-24", "2026-12-31")));

    assert!(window.click_by_label("24 \u{2013} 31 Dec 2026"));
    assert!(window.click_by_label("Clear"));
    assert_eq!(stay.get(), None);
}

#[test]
fn the_text_says_the_month_and_the_year_once_where_they_are_the_same() {
    let _clock = clock();

    for (first, last, expected) in [
        ("2026-12-24", "2026-12-24", "24 Dec 2026"),
        ("2026-12-24", "2026-12-30", "24 \u{2013} 30 Dec 2026"),
        ("2026-11-24", "2026-12-30", "24 Nov \u{2013} 30 Dec 2026"),
        (
            "2026-12-24",
            "2027-01-03",
            "24 Dec 2026 \u{2013} 3 Jan 2027",
        ),
        (
            "2025-12-24",
            "2026-12-30",
            "24 Dec 2025 \u{2013} 30 Dec 2026",
        ),
        ("2026-12-30", "2026-12-24", "No dates"),
    ] {
        let window = window(DateRangePicker::unlabeled(State::new((
            date(first),
            date(last),
        ))));

        assert!(window.find_by_label(expected).is_some(), "{expected}");
    }

    let of_the_app = window(
        DateRangePicker::unlabeled(State::new(days("2026-12-24", "2026-12-30")))
            .format(|first, last| format!("{} nights", last.days_since(first))),
    );

    assert!(of_the_app.find_by_label("6 nights").is_some());
}

#[test]
fn both_ends_are_days_that_there_are_to_choose_from() {
    let _clock = clock();
    let stay = State::new((date("2026-12-12"), date("2026-12-13")));
    let first = State::new(date("2026-12-10"));
    let picker = DateRangePicker::unlabeled(stay)
        .range(move || first.get()..)
        .style(CalendarDatePickerStyle);
    let mut window = window(picker);

    assert!(window.click_by_label("Tuesday, 15 December 2026"));
    window.click_by_label("Wednesday, 9 December 2026");
    assert_eq!(stay.get(), (date("2026-12-12"), date("2026-12-13")));

    // The end that was chosen is not on offer any more.
    first.set(date("2026-12-16"));
    window.step();
    assert!(window.click_by_label("Friday, 18 December 2026"));
    assert_eq!(stay.get(), (date("2026-12-12"), date("2026-12-13")));
    assert!(window.click_by_label("Friday, 18 December 2026"));
    assert!(window.click_by_label("Saturday, 19 December 2026"));
    assert_eq!(stay.get(), (date("2026-12-18"), date("2026-12-19")));
}

#[test]
fn a_style_chooses_days_at_once_and_does_for_both_pickers() {
    #[derive(Clone, Copy)]
    struct WithLastWeek;

    impl DatePickerStyle for WithLastWeek {
        fn make_body(&self, picker: DatePickerConfiguration) -> View {
            let (text, choose) = (picker.clone(), picker.clone());
            let title = if picker.is_range() {
                "Last week"
            } else {
                "A week ago"
            };
            let today = Date::today();

            HStack::new()
                .child(Text::new(Prop::from_fn(move || text.text())))
                .child(Button::new(title, move || {
                    choose.select_days(today.add_days(-6)..=today);
                }))
                .into_view()
        }
    }

    let _clock = clock();
    let stay = State::new(None::<Days>);
    let due = State::new(None::<Date>);
    let mut window = window(
        VStack::new()
            .child(DateRangePicker::unlabeled(stay).style(WithLastWeek))
            .child(DatePicker::unlabeled(due).style(WithLastWeek)),
    );

    assert!(window.click_by_label("Last week"));
    assert_eq!(stay.get(), Some(days("2026-12-24", "2026-12-30")));
    assert!(window.click_by_label("A week ago"));
    assert_eq!(due.get(), Some(date("2026-12-24")));
}

#[test]
fn a_disabled_picker_begins_no_range() {
    let _clock = clock();
    let stay = State::new(None::<Days>);
    let mut window = window(calendar(stay).into_view().disabled(true));

    window.click_by_label("Thursday, 10 December 2026");
    window.click_by_label("Monday, 14 December 2026");
    assert_eq!(marked(&window), None);
    assert_eq!(stay.get(), None);
}
