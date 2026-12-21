//! A component is the same as another where its props are, as `#[component]` compares them: what keeps the row of a
//! list whose item changed.

use eleganceui::prelude::*;
use elg_ui::Component;

#[component]
fn TaskRow(id: i64, title: String, tasks: State<Vec<i64>>, note: Prop<String>) -> impl IntoView {
    let _ = (id, tasks, note);

    elg! { Text("{title}") }
}

/// What has no `==`.
#[derive(Clone)]
struct Opaque;

#[component]
fn WithOpaque(opaque: Opaque) -> impl IntoView {
    let _ = opaque;

    elg! { Text("opaque") }
}

#[test]
fn a_component_is_the_same_as_one_with_props_that_are_the_same() {
    let tasks = State::new(vec![1]);
    let row = |title: &str, note: &str| {
        TaskRow::new()
            .id(1)
            .title(title.to_string())
            .tasks(tasks)
            .note(note.to_string())
    };

    assert!(row("Read", "a").same_as(&row("Read", "a")));
    assert!(!row("Read", "a").same_as(&row("Write", "a")), "a title");
    assert!(
        !row("Read", "a").same_as(&row("Read", "b")),
        "a prop's value"
    );
    assert!(
        !row("Read", "a").same_as(&row("Read", "a").tasks(State::new(vec![1]))),
        "another state, which holds the same"
    );
}

#[test]
fn a_prop_that_cannot_be_compared_is_never_the_same() {
    let one = WithOpaque::new().opaque(Opaque);

    assert!(!one.same_as(&WithOpaque::new().opaque(Opaque)));
}
