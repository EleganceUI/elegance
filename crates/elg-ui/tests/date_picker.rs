//! `DatePicker`, its calendar, and the keys that move in it.

mod common;

use common::{Clock, Window};
use elg_core::{Date, Weekday};
use elg_geometry::{Alignment, LayoutDirection};
use elg_platform::{Key, Modifiers};
use elg_reactive::{Binding, State};
use elg_ui::{
    AccessNode, CalendarDatePickerStyle, DatePicker, DatePickerConfiguration, DatePickerStyle,
    EnvironmentExt, EventExt, ForEach, IntoView, LayoutExt, Prop, Text, VStack, View, ZStack,
    window_layer,
};
use std::ops::Bound;

fn date(text: &str) -> Date {
    text.parse().unwrap()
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

/// The labels of the days, which is what a screen reader says of them.
fn days(window: &Window) -> Vec<AccessNode> {
    let mut days = window.accessibility_tree().nodes;

    days.retain(|node| {
        Weekday::ALL
            .iter()
            .any(|day| node.info.label.starts_with(&format!("{}, ", day.name())))
    });

    days
}

fn first_day(window: &Window) -> String {
    days(window)[0].info.label.clone()
}

fn month(window: &Window) -> String {
    let labels = window.text_labels();

    labels
        .into_iter()
        .find(|label| label.contains(" 20"))
        .expect("the name of the month")
}

fn is_enabled(window: &Window, label: &str) -> bool {
    !window
        .find_by_label(label)
        .unwrap_or_else(|| panic!("no {label}"))
        .info
        .disabled
}

#[test]
fn a_calendar_shows_the_weeks_around_the_month_and_chooses_a_day() {
    let _clock = clock();
    let due = State::new(None::<Date>);
    let mut window = window(DatePicker::new("Due", due).style(CalendarDatePickerStyle));

    assert_eq!(month(&window), "December 2026");
    assert_eq!(days(&window).len(), 42);
    assert_eq!(first_day(&window), "Monday, 30 November 2026");

    assert!(window.click_by_label("Thursday, 24 December 2026"));
    assert_eq!(due.get(), Some(date("2026-12-24")));

    let chosen: Vec<_> = days(&window)
        .into_iter()
        .filter(|day| day.info.selected)
        .map(|day| day.info.label)
        .collect();

    assert_eq!(chosen, ["Thursday, 24 December 2026"]);

    // A day of the next month turns the page.
    assert!(window.click_by_label("Friday, 1 January 2027"));
    assert_eq!(due.get(), Some(date("2027-01-01")));
    assert_eq!(month(&window), "January 2027");
}

#[test]
fn a_picker_edits_a_day_that_is_always_there_or_one_that_can_be_cleared() {
    let _clock = clock();
    let due = State::new(Some(date("2026-12-24")));
    let start = State::new(date("2026-12-01"));
    let mut optional = window(DatePicker::unlabeled(due));
    let mut always = window(DatePicker::unlabeled(start));

    assert!(optional.click_by_label("24 Dec 2026"));
    assert!(optional.click_by_label("Clear"));
    assert_eq!(due.get(), None);
    optional.settle(60);
    assert!(optional.find_by_label("No date").is_some());

    assert!(always.click_by_label("1 Dec 2026"));
    assert!(always.find_by_label("Clear").is_none());
    assert!(always.click_by_label("Today"));
    assert_eq!(start.get(), date("2026-12-30"));
}

#[test]
fn choosing_a_day_closes_the_calendar_that_the_button_opened() {
    let _clock = clock();
    let due = State::new(None::<Date>);
    let mut window = window(DatePicker::new("Due", due));

    assert!(days(&window).is_empty());
    assert!(window.click_by_label("No date"));
    assert_eq!(days(&window).len(), 42);
    // The keys are at today from the start.
    window.press_key(Key::Up);
    window.press_key(Key::Enter);
    assert_eq!(due.get(), Some(date("2026-12-23")));

    for _ in 0..30 {
        window.advance(0.05);
    }

    assert!(days(&window).is_empty());
    assert!(window.find_by_label("23 Dec 2026").is_some());
}

#[test]
fn the_keys_go_by_days_weeks_months_and_years() {
    let _clock = clock();
    let due = State::new(date("2026-12-30"));
    let mut window = window(DatePicker::unlabeled(due).style(CalendarDatePickerStyle));
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };

    let title = month(&window);

    assert!(window.focus_by_label(&title));

    for (key, modifiers, expected) in [
        (Key::Left, Modifiers::default(), "2026-12-29"),
        (Key::Down, Modifiers::default(), "2027-01-05"),
        (Key::Right, Modifiers::default(), "2027-01-06"),
        (Key::Home, Modifiers::default(), "2027-01-04"),
        (Key::End, Modifiers::default(), "2027-01-10"),
        (Key::PageUp, Modifiers::default(), "2026-12-10"),
        (Key::PageDown, shift, "2027-12-10"),
        (Key::Up, Modifiers::default(), "2027-12-03"),
    ] {
        window.press_key_with(key, modifiers);
        window.press_key(Key::Space);
        assert_eq!(due.get(), date(expected), "{key:?}");
    }

    // A screen reader hears the day that the keys are at.
    let days_node = window.focused_node().expect("the days have focus");
    let active = days_node.info.active_descendant;
    let day = days(&window)
        .into_iter()
        .find(|day| Some(day.id) == active)
        .expect("a day");

    assert_eq!(day.info.label, "Friday, 3 December 2027");
    // Tab goes on to what is after it, and not from day to day.
    window.press_key(Key::Tab);
    assert_eq!(
        window.focused_node().map(|node| node.info.label),
        Some("Previous year".into())
    );
}

#[test]
fn left_is_the_next_day_where_the_text_runs_from_right_to_left() {
    let _clock = clock();
    let due = State::new(date("2026-12-16"));
    let mut window = window(
        DatePicker::unlabeled(due)
            .style(CalendarDatePickerStyle)
            .into_view()
            .layout_direction(LayoutDirection::RightToLeft),
    );

    let title = month(&window);

    assert!(window.focus_by_label(&title));
    window.press_key(Key::Left);
    window.press_key(Key::Space);
    assert_eq!(due.get(), date("2026-12-17"));
}

#[test]
fn only_the_days_of_the_range_can_be_chosen() {
    let _clock = clock();
    let due = State::new(None::<Date>);
    let (first, last) = (State::new(date("2026-12-10")), date("2027-01-20"));
    let picker = DatePicker::unlabeled(due)
        .range(move || first.get()..=last)
        .style(CalendarDatePickerStyle);
    let mut window = window(picker);

    assert!(!is_enabled(&window, "Wednesday, 9 December 2026"));
    assert!(is_enabled(&window, "Thursday, 10 December 2026"));
    window.click_by_label("Wednesday, 9 December 2026");
    assert_eq!(due.get(), None);

    // There is nothing to choose before this month, and nothing in the year after.
    assert!(!is_enabled(&window, "Previous month"));
    assert!(!is_enabled(&window, "Next year"));
    assert!(window.click_by_label("Next month"));
    assert_eq!(month(&window), "January 2027");
    assert!(!is_enabled(&window, "Next month"));

    // The keys stop at the ends of the range.
    let title = month(&window);

    assert!(window.focus_by_label(&title));
    window.press_key(Key::PageDown);
    window.press_key(Key::Space);
    assert_eq!(due.get(), Some(last));

    // The range follows the state it reads.
    first.set(date("2026-01-01"));
    window.step();
    window.click_by_label("Previous month");
    assert!(is_enabled(&window, "Previous month"));
    assert!(is_enabled(&window, "Wednesday, 9 December 2026"));
}

#[test]
fn a_range_has_the_ends_that_it_is_written_with() {
    let _clock = clock();
    let due = State::new(date("2026-12-15"));
    let enabled = |picker: DatePicker| {
        let window = window(picker.style(CalendarDatePickerStyle));
        let days: Vec<_> = days(&window)
            .into_iter()
            .filter(|day| !day.info.disabled)
            .map(|day| day.info.label)
            .collect();

        (days[0].clone(), days[days.len() - 1].clone())
    };
    let picker = || DatePicker::unlabeled(due);
    let (first, last) = (date("2026-12-10"), date("2026-12-20"));
    let (begin, end) = ("Monday, 30 November 2026", "Sunday, 10 January 2027");
    let (tenth, before) = ("Thursday, 10 December 2026", "Saturday, 19 December 2026");
    let twentieth = "Sunday, 20 December 2026";

    for (days, expected) in [
        (enabled(picker()), (begin, end)),
        (enabled(picker().range(first..)), (tenth, end)),
        (enabled(picker().range(..last)), (begin, before)),
        (enabled(picker().range(..=last)), (begin, twentieth)),
        (enabled(picker().range(first..last)), (tenth, before)),
        (enabled(picker().range(first..=last)), (tenth, twentieth)),
    ] {
        assert_eq!((days.0.as_str(), days.1.as_str()), expected);
    }
}

#[test]
fn weeks_begin_on_the_day_that_the_app_says() {
    let _clock = clock();
    let due = State::new(None::<Date>);
    let window = window(
        DatePicker::unlabeled(due)
            .first_weekday(Weekday::Sunday)
            .style(CalendarDatePickerStyle),
    );

    assert_eq!(first_day(&window), "Sunday, 29 November 2026");
}

#[test]
fn a_calendar_follows_the_day_that_the_app_sets_and_stays_at_the_month_of_the_user_otherwise() {
    let _clock = clock();
    let due = State::new(Some(date("2026-12-24")));
    let other = State::new(0);
    let items = Prop::from_fn(move || vec![(1_u32, other.get())]);
    let mut window = window(ForEach::new(
        items,
        |item| item.0,
        move |item| {
            DatePicker::new(format!("Due {}", item.1), due)
                .style(CalendarDatePickerStyle)
                .into_view()
        },
    ));

    window.click_by_label("Next month");
    assert_eq!(month(&window), "January 2027");

    other.set(1);
    window.step();
    assert_eq!(month(&window), "January 2027");

    due.set(Some(date("2025-06-05")));
    window.step();
    assert_eq!(month(&window), "June 2025");
}

#[test]
fn a_disabled_picker_opens_and_chooses_nothing() {
    let _clock = clock();
    let due = State::new(None::<Date>);
    let mut button = window(DatePicker::unlabeled(due).into_view().disabled(true));
    let calendar = DatePicker::unlabeled(due).style(CalendarDatePickerStyle);
    let mut calendar = window(calendar.into_view().disabled(true));

    button.click(20.0, 10.0);
    assert!(days(&button).is_empty());
    calendar.click_by_label("Thursday, 24 December 2026");
    assert_eq!(due.get(), None);
    assert!(days(&calendar).iter().all(|day| day.info.disabled));

    for label in ["Previous month", "Next month", "Previous year", "Next year"] {
        assert!(!is_enabled(&calendar, label), "{label}");
        calendar.click_by_label(label);
        assert_eq!(month(&calendar), "December 2026", "{label}");
    }
}

#[test]
fn a_picker_that_is_disabled_while_its_calendar_is_open_has_nothing_to_press_there() {
    let _clock = clock();
    let due = State::new(Some(date("2026-12-24")));
    let disabled = State::new(false);
    let mut window = window(DatePicker::unlabeled(due).into_view().disabled(disabled));

    window.click_by_label("24 Dec 2026");

    let actions = ["Next month", "Friday, 25 December 2026", "Today", "Clear"];

    for label in actions {
        assert!(is_enabled(&window, label), "{label}");
    }

    disabled.set(true);
    window.step();

    for label in actions {
        // It may close instead of showing what cannot be pressed.
        assert!(
            window.find_by_label(label).is_none() || !is_enabled(&window, label),
            "{label}"
        );
    }

    window.press_key(Key::PageDown);
    window.press_key(Key::Enter);
    assert_eq!(due.get(), Some(date("2026-12-24")));
    assert!(window.find_by_label("January 2027").is_none());
}

#[test]
fn a_calendar_takes_focus_once_and_not_when_what_the_view_before_it_reads_changes() {
    let _clock = clock();
    let due = State::new(None::<Date>);
    let (is_inside, read) = (State::new(false), State::new(0));
    let is_focused = Binding::new(
        move || is_inside.get(),
        move |inside| {
            read.get();
            is_inside.set(inside);
        },
    );
    let mut window = window(DatePicker::unlabeled(due).into_view().focused(is_focused));
    let focused = |window: &Window| window.focused_node().unwrap().info.label;

    window.click_by_label("No date");
    assert_eq!(focused(&window), "December 2026");

    window.press_key(Key::Tab);
    assert_eq!(focused(&window), "Today");

    read.set(1);
    window.step();
    assert_eq!(focused(&window), "Today");
}

#[test]
fn the_months_end_with_the_first_and_the_last_day_there_is() {
    let _clock = clock();
    let first = State::new(Date::MIN);
    let steps =
        |window: &Window| ["Previous month", "Next month"].map(|label| is_enabled(window, label));
    let shown = |day: Date| {
        let picker = DatePicker::unlabeled(State::new(day)).range(move || first.get()..);

        window(picker.style(CalendarDatePickerStyle))
    };

    assert_eq!(steps(&shown(Date::MIN)), [false, true]);
    assert_eq!(steps(&shown(Date::MAX)), [true, false]);

    // One day to choose in the next month is enough to go there.
    let mut november = shown(date("9999-11-15"));

    first.set(Date::MAX);
    november.step();
    assert_eq!(steps(&november), [false, true]);
}

#[test]
fn a_range_without_days_offers_none_and_leads_to_no_month() {
    let _clock = clock();
    let day = date("2026-12-15");
    let picker = || DatePicker::unlabeled(State::new(day));
    let (first, last) = (date("2026-12-20"), date("2026-12-10"));

    for picker in [
        picker().range(..Date::MIN),
        picker().range(Date::MIN..Date::MIN),
        picker().range(move || (Bound::Excluded(Date::MAX), Bound::Unbounded)),
        picker().range(move || first..=last),
    ] {
        let mut window = window(picker.style(CalendarDatePickerStyle));

        assert_eq!(month(&window), "December 2026");
        assert!(days(&window).iter().all(|day| day.info.disabled));

        for label in ["Previous month", "Next month", "Previous year", "Next year"] {
            assert!(!is_enabled(&window, label), "{label}");
        }

        assert!(window.focus_by_label("December 2026"));
        window.press_key(Key::PageDown);
        assert_eq!(month(&window), "December 2026");
    }
}

#[test]
fn a_style_of_the_app_has_the_text_and_the_calendar() {
    struct Bare;

    impl DatePickerStyle for Bare {
        fn make_body(&self, picker: DatePickerConfiguration) -> View {
            let text = picker.clone();

            VStack::new()
                .child(Text::new(Prop::from_fn(move || text.text())))
                .child(picker.calendar())
                .into_view()
        }
    }

    let _clock = clock();
    let due = State::new(None::<Date>);
    let mut window = window(
        DatePicker::unlabeled(due)
            .placeholder("Some day")
            .format(|date| format!("{}/{}", date.month(), date.day()))
            .style(Bare),
    );

    assert!(window.text_labels().contains(&"Some day".to_owned()));
    window.click_by_label("Thursday, 24 December 2026");
    assert!(window.text_labels().contains(&"12/24".to_owned()));
}
