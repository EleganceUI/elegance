//! What is dragged in from outside the app: the view under the pointer that takes it is the target,
//! and takes the drop when it ends.

mod common;

use common::Window;
use elg_platform::{DropEvent, InputEvent};
use elg_ui::{DropExt, DropOptions, EventExt, ViewExt};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

fn drop_event(window: &mut Window, event: DropEvent) {
    window.events.input(&InputEvent::Drop(event));
    window.frame();
}

fn drag(window: &mut Window, at: (f32, f32), files: &[&str]) {
    drop_event(window, DropEvent::Begin);
    drop_event(window, DropEvent::Position(at));

    for file in files {
        drop_event(window, DropEvent::File(PathBuf::from(file)));
    }
}

fn takes_files(log: &Log, name: &'static str) -> DropOptions {
    let (taken, hovered) = (log.clone(), log.clone());

    DropOptions::new()
        .files(move |files, at| {
            let names: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();

            taken.borrow_mut().push(format!(
                "{name} took {} at {:.0},{:.0}",
                names.join("+"),
                at.x,
                at.y
            ));
        })
        .targeted(move |on| hovered.borrow_mut().push(format!("{name} targeted {on}")))
}

#[test]
fn files_dropped_on_a_view_are_given_to_it_with_the_place_in_its_own_coordinates() {
    let log = Log::default();
    // The view is 50 by 50 at (25, 25).
    let mut window = Window::new(common::square().on_drop(takes_files(&log, "view")));

    drag(&mut window, (40.0, 60.0), &["a.txt", "b.txt"]);
    drop_event(&mut window, DropEvent::Complete);

    assert_eq!(
        *log.borrow(),
        [
            "view targeted true",
            "view targeted false",
            "view took a.txt+b.txt at 15,35"
        ]
    );
}

#[test]
fn the_view_is_told_when_it_stops_being_the_target_and_nothing_is_taken_when_the_drag_is_given_up()
{
    let log = Log::default();
    let mut window = Window::new(common::square().on_drop(takes_files(&log, "view")));

    drag(&mut window, (40.0, 60.0), &["a.txt"]);
    // Out of the view, and back in.
    drop_event(&mut window, DropEvent::Position((5.0, 5.0)));
    drop_event(&mut window, DropEvent::Position((40.0, 60.0)));
    drop_event(&mut window, DropEvent::Cancelled);

    assert_eq!(
        *log.borrow(),
        [
            "view targeted true",
            "view targeted false",
            "view targeted true",
            "view targeted false"
        ]
    );
}

#[test]
fn a_drop_beside_every_view_that_takes_it_is_taken_by_none() {
    let log = Log::default();
    let mut window = Window::new(common::square().on_drop(takes_files(&log, "view")));

    drag(&mut window, (5.0, 5.0), &["a.txt"]);
    drop_event(&mut window, DropEvent::Complete);

    assert!(log.borrow().is_empty());
}

#[test]
fn the_innermost_view_that_takes_files_gets_them_and_text_goes_to_the_one_that_takes_text() {
    let log = Log::default();
    let text = log.clone();
    let inner = common::square().on_drop(takes_files(&log, "inner"));
    let outer = inner.frame(50.0, 50.0).on_drop(
        DropOptions::new().text(move |t, _| text.borrow_mut().push(format!("outer took {t}"))),
    );
    let mut window = Window::new(outer);

    // Files: the outer view takes no files, so the inner view has them.
    drag(&mut window, (40.0, 60.0), &["a.txt"]);
    drop_event(&mut window, DropEvent::Complete);

    // Text: the inner view takes none, so the outer has it.
    drop_event(&mut window, DropEvent::Begin);
    drop_event(&mut window, DropEvent::Position((40.0, 60.0)));
    drop_event(&mut window, DropEvent::Text("hello".into()));
    drop_event(&mut window, DropEvent::Complete);

    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("inner took a.txt"))
    );
    assert!(log.borrow().contains(&"outer took hello".to_owned()));
}

#[test]
fn a_view_that_is_disabled_takes_nothing_and_the_one_around_it_may() {
    let log = Log::default();
    let inner = common::square()
        .on_drop(takes_files(&log, "inner"))
        .disabled(true);
    let mut window = Window::new(inner.on_drop(takes_files(&log, "outer")));

    drag(&mut window, (40.0, 60.0), &["a.txt"]);
    drop_event(&mut window, DropEvent::Complete);

    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("outer took")),
        "{:?}",
        log.borrow()
    );
    assert!(log.borrow().iter().all(|line| !line.starts_with("inner")));
}

#[test]
fn options_that_take_neither_files_nor_text_are_a_usage_error() {
    let result = std::panic::catch_unwind(|| common::square().on_drop(DropOptions::new()));

    assert!(result.is_err());
}

#[test]
fn when_both_take_files_the_innermost_is_the_one_that_has_them() {
    let log = Log::default();
    let inner = common::square().on_drop(takes_files(&log, "inner"));
    let mut window = Window::new(inner.frame(50.0, 50.0).on_drop(takes_files(&log, "outer")));

    drag(&mut window, (40.0, 60.0), &["a.txt"]);
    drop_event(&mut window, DropEvent::Complete);

    assert!(
        log.borrow()
            .iter()
            .any(|line| line.starts_with("inner took"))
    );
    assert!(log.borrow().iter().all(|line| !line.starts_with("outer")));
}
