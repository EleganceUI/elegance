//! A view that is built once and mounted again after it went keeps working: what it made when it was
//! built or mounted is not what the first mount's end took away.

mod common;

use common::{Window, square};
use elg_reactive::State;
use elg_ui::{
    Environment, EventExt, ForEach, If, IntoView, LayoutExt, Navigator, NumberInput, Router,
    RouterKey, Text, UntypedRoute, VStack,
};
use std::cell::RefCell;
use std::rc::Rc;

fn refresh(window: &mut Window) {
    window.frame();
    window.relayout();
    window.changed();
}

#[test]
fn rows_pages_and_number_inputs_work_after_the_branch_they_are_in_went_and_came_back() {
    let on = State::new(true);
    let chosen = State::new(None::<i32>);
    let navigator: Rc<RefCell<Navigator>> = Rc::default();
    let found = navigator.clone();
    let size = State::new(1.0_f32);
    let rows = ForEach::new(
        State::new(vec![1, 2, 3]),
        |row| *row,
        |_| square().frame(100.0, 20.0),
    );
    let content = VStack::new()
        .spacing(0.0)
        .child(VStack::new().spacing(0.0).child(rows).selection(chosen))
        .child(Router::<UntypedRoute>::local("/").render(move |route| {
            *found.borrow_mut() = Environment::<RouterKey>::new().get();

            Text::new(route.url().path()).into_view()
        }))
        .child(NumberInput::float(size).step(0.5));
    let mut window = Window::fill(If::new(on, content));

    navigator.borrow().push_url("/left/at");
    refresh(&mut window);
    on.set(false);
    refresh(&mut window);
    on.set(true);
    refresh(&mut window);

    // What the second mount made reads and writes the state that the first one's end did not take.
    window.click(10.0, 10.0);
    refresh(&mut window);

    let navigator = navigator.borrow().clone();

    assert_eq!(navigator.current_url().path(), "/", "it starts again");
    navigator.push_url("/page/7");
    refresh(&mut window);
    assert!(navigator.back());
    refresh(&mut window);
    size.set(2.0);
    refresh(&mut window);

    assert_eq!(chosen.peek(), Some(1));
}
