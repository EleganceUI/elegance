//! A list of views that follows a list of items: which views are made, kept and ended when the items
//! change, and where they are in the layout around.

mod common;

use common::{Window, square};
use elg_geometry::{ProposedSize, Rect, Size};
use elg_reactive::State;
use elg_render::display::Command;
use elg_ui::{
    AccessRole, Component, ContainerLayout, ForEach, HStack, IntoView, Layout, LayoutChild,
    LayoutExt, LazyVStack, Spacer, Text, VStack, build_accessibility_tree,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The tops of the rectangles that are drawn, in the order they are drawn.
fn tops(window: &Window) -> Vec<f32> {
    window
        .tree
        .paint(window.root, 1.0)
        .commands
        .iter()
        .filter_map(|command| match command {
            Command::Rect(rect) => Some(rect.rect.y),
            _ => None,
        })
        .collect()
}

fn refresh(window: &mut Window) {
    window.frame();
    window.relayout();
}

/// The texts the window shows, as a screen reader is told them, in order.
fn texts(window: &Window) -> Vec<String> {
    let tree = build_accessibility_tree(
        &window.tree,
        window.root,
        "Test",
        elg_geometry::Size::new(100.0, 100.0),
        None,
    );

    tree.nodes
        .iter()
        .filter(|node| node.info.role == AccessRole::Label)
        .map(|node| node.info.label.clone())
        .collect()
}

/// The elements of the rows of the list at the top of the window.
fn rows(window: &Window) -> Vec<elg_ui::ElementId> {
    window.tree.children(window.tree.children(window.root)[0])
}

#[test]
fn a_view_is_made_for_each_item_and_laid_out_in_the_stack_around_as_its_children() {
    let items = State::new(vec![1, 2, 3]);
    let window = Window::fill(VStack::new().spacing(10.0).child(ForEach::new(
        items,
        |item| *item,
        |_| square().frame(20.0, 20.0),
    )));

    assert_eq!(tops(&window), [0.0, 30.0, 60.0]);
    assert_eq!(window.tree.frame(window.root).unwrap().height, 80.0);
}

#[test]
fn an_empty_list_takes_no_room_between_the_views_around_it() {
    let items = State::new(Vec::<i32>::new());
    let mut window = Window::fill(
        VStack::new()
            .spacing(10.0)
            .child(square().frame(20.0, 20.0))
            .child(ForEach::new(
                items,
                |item| *item,
                |_| square().frame(20.0, 20.0),
            ))
            .child(square().frame(20.0, 20.0)),
    );

    assert_eq!(window.tree.frame(window.root).unwrap().height, 50.0);

    items.set(vec![1]);
    refresh(&mut window);
    assert_eq!(window.tree.frame(window.root).unwrap().height, 80.0);
}

#[test]
fn views_are_kept_for_the_items_that_stay_and_made_for_new_ones_and_follow_the_order() {
    let items = State::new(vec![1, 2, 3]);
    let made = Rc::new(RefCell::new(Vec::new()));
    let log = made.clone();
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        items,
        |item| *item,
        move |item| {
            log.borrow_mut().push(*item);

            Text::new(format!("{item}"))
        },
    )));
    let ids = |window: &Window| window.tree.children(window.tree.children(window.root)[0]);

    assert_eq!(*made.borrow(), [1, 2, 3]);

    let before = ids(&window);

    // Reordered, and one added and one gone: only the new one is made.
    items.set(vec![3, 4, 1]);
    refresh(&mut window);

    assert_eq!(*made.borrow(), [1, 2, 3, 4]);

    let after = ids(&window);

    assert_eq!(after.len(), 3);
    assert_eq!(
        after[0], before[2],
        "3 moved to the front, the same element"
    );
    assert_eq!(after[2], before[0], "and 1 to the back");
    assert!(!window.tree.contains(before[1]), "2 is gone");
}

#[test]
fn an_item_whose_value_changed_is_made_again_and_one_that_did_not_is_not() {
    let items = State::new(vec![(1, "a"), (2, "b")]);
    let made = Rc::new(Cell::new(0));
    let counted = made.clone();
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        items,
        |item: &(i32, &'static str)| item.0,
        move |item| {
            counted.set(counted.get() + 1);

            Text::new(item.1)
        },
    )));

    assert_eq!(made.get(), 2);

    items.set(vec![(1, "a"), (2, "c")]);
    refresh(&mut window);

    assert_eq!(made.get(), 3, "only the one whose value changed");
}

#[test]
fn the_effects_of_a_view_end_with_its_item_and_its_state_is_new_when_the_key_comes_back() {
    let items = State::new(vec![1, 2]);
    let shown = State::new(0);
    let reads = Rc::new(Cell::new(0));
    let counted = reads.clone();
    let value = shown;
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        items,
        |item| *item,
        move |item| {
            let (counted, value) = (counted.clone(), value);
            let item = *item;

            Text::new(elg_ui::Prop::from_fn(move || {
                if item == 2 {
                    counted.set(counted.get() + 1);
                }

                format!("{}", value.get())
            }))
        },
    )));

    refresh(&mut window);

    items.set(vec![1]);
    refresh(&mut window);

    let before = reads.get();

    shown.set(5);
    refresh(&mut window);

    assert_eq!(
        reads.get(),
        before,
        "the effects of the item that went have ended"
    );
}

#[test]
fn an_item_with_a_repeated_key_has_a_view_of_its_own_and_the_later_ones_are_made_again_each_time() {
    let items = State::new(vec![1, 1, 2]);
    let made = Rc::new(Cell::new(0));
    let counted = made.clone();
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        items,
        |item| *item,
        move |_| {
            counted.set(counted.get() + 1);

            square().frame(20.0, 20.0)
        },
    )));

    assert_eq!(made.get(), 3);
    assert_eq!(tops(&window), [0.0, 20.0, 40.0]);

    let first = window.tree.children(window.tree.children(window.root)[0])[0];

    items.set(vec![1, 1, 2, 3]);
    refresh(&mut window);

    // The repeated one is made again, and the new one: two more.
    assert_eq!(made.get(), 5);
    assert_eq!(
        window.tree.children(window.tree.children(window.root)[0])[0],
        first,
        "the first with the key is kept"
    );
}

#[test]
fn a_list_with_views_that_follow_signals_keeps_each_key_s_view_which_follows_its_item() {
    #[derive(Clone, PartialEq)]
    struct Item {
        id: i32,
        value: i32,
    }

    let items = State::new(vec![Item { id: 1, value: 10 }, Item { id: 2, value: 20 }]);
    let mounts = Rc::new(Cell::new(0));
    let signals = Rc::new(RefCell::new(Vec::new()));
    let (counted, kept) = (mounts.clone(), signals.clone());
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::signals(
        items,
        |item: &Item| item.id,
        move |item| {
            counted.set(counted.get() + 1);
            kept.borrow_mut().push(item);

            square().frame(10.0, 10.0)
        },
    )));

    assert_eq!(mounts.get(), 2);

    // 2 changed and moved, 3 is new.
    items.set(vec![
        Item { id: 2, value: 21 },
        Item { id: 1, value: 10 },
        Item { id: 3, value: 30 },
    ]);
    refresh(&mut window);

    assert_eq!(mounts.get(), 3, "only the new key is made");
    assert_eq!(signals.borrow()[1].get().value, 21);
    assert_eq!(signals.borrow()[0].get().value, 10);

    // A key that goes and comes back is made again.
    items.set(vec![Item { id: 1, value: 10 }]);
    refresh(&mut window);
    items.set(vec![Item { id: 1, value: 10 }, Item { id: 2, value: 22 }]);
    refresh(&mut window);

    assert_eq!(mounts.get(), 4);
    assert_eq!(tops(&window).len(), 2);
}

#[test]
fn keys_that_come_and_go_over_and_over_leave_no_state_behind() {
    let items = State::new(vec![0]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::signals(
        items,
        |item: &i32| *item,
        |_| square().frame(10.0, 10.0),
    )));

    items.set(vec![1]);
    refresh(&mut window);

    let before = elg_reactive::live_handles();

    for key in 2..100 {
        items.set(vec![key]);
        refresh(&mut window);
    }

    assert_eq!(elg_reactive::live_handles(), before);
}

#[test]
fn what_follows_the_list_in_a_stack_is_laid_out_after_what_it_has_now() {
    let items = State::new(vec![1]);
    let mut window = Window::fill(
        VStack::new()
            .spacing(0.0)
            .child(ForEach::new(
                items,
                |item| *item,
                |_| square().frame(20.0, 10.0),
            ))
            .child(square().frame(20.0, 30.0)),
    );

    assert_eq!(tops(&window), [0.0, 10.0]);

    items.set(vec![1, 2, 3]);
    refresh(&mut window);

    assert_eq!(tops(&window), [0.0, 10.0, 20.0, 30.0]);
}

#[test]
fn a_list_of_its_own_is_a_column() {
    let window = Window::fill(
        ForEach::new(vec![1, 2], |item| *item, |_| square().frame(20.0, 15.0)).into_view(),
    );

    assert_eq!(tops(&window), [0.0, 15.0]);
}

#[test]
fn a_list_that_follows_signals_works_again_after_the_branch_it_is_in_goes_and_comes_back() {
    let on = State::new(true);
    let items = State::new(vec![1, 2]);
    let seen = Rc::new(RefCell::new(Vec::new()));
    let kept = seen.clone();
    let list = ForEach::signals(
        items,
        |item: &i32| *item,
        move |item| {
            kept.borrow_mut().push(item);

            square().frame(10.0, 10.0)
        },
    );
    let mut window = Window::fill(elg_ui::If::new(on, VStack::new().spacing(0.0).child(list)));

    on.set(false);
    refresh(&mut window);
    on.set(true);
    refresh(&mut window);
    items.set(vec![1, 5]);
    refresh(&mut window);

    let last = seen.borrow().len();

    // The views made after it came back follow their items.
    assert_eq!(
        last, 5,
        "two, two again after it came back, and the new one"
    );
    assert_eq!(seen.borrow()[last - 1].get(), 5);
    assert_eq!(seen.borrow()[last - 3].get(), 1);
}

/// The row of a task, which shows only its title, and counts the runs of its body.
struct TaskRow {
    title: &'static str,
    runs: Rc<Cell<u32>>,
}

impl Component for TaskRow {
    fn body(&self) -> impl IntoView {
        self.runs.set(self.runs.get() + 1);

        Text::new(self.title)
    }

    fn same_as(&self, other: &Self) -> bool {
        self.title == other.title
    }
}

type Task = (i32, &'static str, bool);

/// The tasks, as rows that show their titles and not whether they are done.
fn task_rows(tasks: State<Vec<Task>>, runs: &Rc<Cell<u32>>) -> ForEach {
    let runs = runs.clone();

    ForEach::new(
        tasks,
        |task: &Task| task.0,
        move |task| TaskRow {
            title: task.1,
            runs: runs.clone(),
        },
    )
}

#[test]
fn a_row_whose_item_changed_runs_its_body_again_only_where_its_view_changed_and_keeps_its_elements()
{
    let tasks = State::new(vec![(1, "Read", false), (2, "Write", false)]);
    let runs = Rc::new(Cell::new(0));
    let mut window = Window::fill(VStack::new().spacing(0.0).child(task_rows(tasks, &runs)));
    let before = rows(&window);

    tasks.set(vec![(1, "Read", true), (2, "Write", false)]);
    refresh(&mut window);

    assert_eq!(rows(&window), before, "the rows are the ones they were");
    assert_eq!(runs.get(), 2, "and no body ran again");

    tasks.set(vec![(1, "Read the docs", true), (2, "Write", false)]);
    refresh(&mut window);

    assert_eq!(
        rows(&window),
        before,
        "a row whose title changed is updated in place"
    );
    assert_eq!(runs.get(), 3, "by its body, which ran again");
    assert_eq!(texts(&window), ["Read the docs", "Write"]);
}

#[test]
fn a_lazy_stack_keeps_a_row_whose_item_changed_where_the_view_it_makes_is_the_same() {
    let tasks = State::new(vec![(1, "Read", false), (2, "Write", false)]);
    let runs = Rc::new(Cell::new(0));
    let mut window = Window::fill(LazyVStack::new(task_rows(tasks, &runs)));

    assert_eq!(runs.get(), 2);

    tasks.set(vec![(1, "Read", true), (2, "Write", true)]);
    refresh(&mut window);

    assert_eq!(runs.get(), 2, "no row was made again");

    tasks.set(vec![(1, "Read", true), (2, "Write it down", true)]);
    refresh(&mut window);

    assert_eq!(runs.get(), 3, "the row whose title changed was");
}

/// Rows of tasks made of stacks, text, a spacer and padding, which show the titles and not whether the tasks are done.
fn stacked_rows(tasks: State<Vec<Task>>, made: &Rc<Cell<u32>>) -> ForEach {
    let made = made.clone();

    ForEach::new(
        tasks,
        |task: &Task| task.0,
        move |task| {
            made.set(made.get() + 1);

            HStack::new()
                .child(Text::new(task.1))
                .child(Spacer::new())
                .child(square().frame(10.0, 10.0))
                .padding(4.0)
        },
    )
}

#[test]
fn a_row_of_stacks_text_and_padding_is_kept_where_what_it_shows_is_the_same() {
    let tasks = State::new(vec![(1, "Read", false), (2, "Write", false)]);
    let made = Rc::new(Cell::new(0));
    let mut window = Window::fill(VStack::new().spacing(0.0).child(stacked_rows(tasks, &made)));
    let ids = |window: &Window| window.tree.children(window.tree.children(window.root)[0]);
    let before = ids(&window);

    tasks.set(vec![(1, "Read", true), (2, "Write", true)]);
    refresh(&mut window);

    assert_eq!(ids(&window), before, "both rows are kept");

    tasks.set(vec![(1, "Read", true), (2, "Write it down", true)]);
    refresh(&mut window);

    assert_eq!(
        ids(&window),
        before,
        "the row whose text changed is updated in place"
    );
    assert_eq!(texts(&window), ["Read", "Write it down"]);
}

/// A layout of an app's own, which says nothing of whether it is the same as another.
struct Column;

impl ContainerLayout for Column {
    fn size_that_fits(&self, _: &mut Layout<'_>, _: ProposedSize, _: &[LayoutChild]) -> Size {
        Size::default()
    }

    fn place_children(&self, _: &mut Layout<'_>, _: Rect, _: ProposedSize, _: &[LayoutChild]) {}
}

#[test]
fn a_row_laid_out_by_a_layout_of_an_apps_own_is_updated_in_place_with_the_layout_it_has_now() {
    let tasks = State::new(vec![(1, "Read", false)]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        tasks,
        |task: &Task| task.0,
        |task| Column.view(vec![Text::new(task.1).into_view()]),
    )));
    let before = rows(&window);

    tasks.set(vec![(1, "Read it", true)]);
    refresh(&mut window);

    assert_eq!(rows(&window), before);
    assert_eq!(texts(&window), ["Read it"]);
}

#[test]
fn a_row_whose_view_is_of_another_kind_now_is_made_again() {
    let tasks = State::new(vec![(1, "Read", false)]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        tasks,
        |task: &Task| task.0,
        |task| {
            if task.2 {
                square().into_view()
            } else {
                Text::new(task.1).into_view()
            }
        },
    )));
    let before = rows(&window);

    tasks.set(vec![(1, "Read", true)]);
    refresh(&mut window);

    assert_ne!(rows(&window), before);
    assert!(texts(&window).is_empty());
}

#[test]
fn a_child_that_cannot_be_updated_is_made_again_alone() {
    let tasks = State::new(vec![(1, "Read", false)]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        tasks,
        |task: &Task| task.0,
        |task| {
            let mark = if task.2 {
                square().into_view()
            } else {
                Text::new("to do").into_view()
            };

            HStack::new().child(Text::new(task.1)).child(mark)
        },
    )));
    // Each row is in an element that comes and goes, around the stack.
    let row = rows(&window)[0];
    let stack = window.tree.children(row)[0];
    let before = window.tree.children(stack);

    tasks.set(vec![(1, "Read it", true)]);
    refresh(&mut window);

    let after = window.tree.children(stack);

    assert_eq!(rows(&window), [row], "the row is kept");
    assert_eq!(after[0], before[0], "and its text, updated");
    assert_ne!(
        after[1], before[1],
        "and the child of another kind is made again"
    );
    assert_eq!(texts(&window), ["Read it"]);
}

#[test]
fn a_text_of_a_closure_follows_the_closure_of_the_view_that_updates_it() {
    let tasks = State::new(vec![(1, "Read", false)]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        tasks,
        |task: &Task| task.0,
        |task| {
            let (title, done) = (task.1, task.2);

            Text::new(move || format!("{title}{}", if done { " (done)" } else { "" }))
        },
    )));
    let before = rows(&window);

    tasks.set(vec![(1, "Read", true)]);
    refresh(&mut window);

    assert_eq!(rows(&window), before);
    assert_eq!(texts(&window), ["Read (done)"]);
}

/// The row of a task that counts how often it was opened, in a state of its own.
struct CountingRow {
    title: &'static str,
    opened: Rc<RefCell<Option<State<i32>>>>,
}

impl Component for CountingRow {
    fn body(&self) -> impl IntoView {
        let opened = State::new(0);

        self.opened.replace(Some(opened));

        Text::new(self.title)
    }
}

#[test]
fn a_body_that_runs_again_keeps_the_states_it_made() {
    let tasks = State::new(vec![(1, "Read", false)]);
    let opened = Rc::new(RefCell::new(None));
    let seen = opened.clone();
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        tasks,
        |task: &Task| task.0,
        move |task| CountingRow {
            title: task.1,
            opened: seen.clone(),
        },
    )));
    let first = opened.borrow().unwrap();

    first.set(3);
    tasks.set(vec![(1, "Read it", false)]);
    refresh(&mut window);

    let again = opened.borrow().unwrap();

    assert_eq!(texts(&window), ["Read it"], "the body ran again");
    assert_eq!(again, first, "and got back its state");
    assert_eq!(again.get(), 3);
}

/// The place of a task, in a frame once the task is done: a view of another kind, which is made again.
struct PlaceRow {
    done: bool,
    place: State<i32>,
}

impl Component for PlaceRow {
    fn body(&self) -> impl IntoView {
        let place = self.place;
        let text = Text::new(move || format!("place {}", place.get()));

        if self.done {
            text.frame(80.0, 20.0).into_view()
        } else {
            text.into_view()
        }
    }
}

#[test]
fn a_component_that_is_made_again_inside_a_row_that_stays_goes_on_following_what_it_reads() {
    let place = State::new(1);
    let tasks = State::new(vec![(1, "Read", false)]);
    let mut window = Window::fill(VStack::new().spacing(0.0).child(ForEach::new(
        tasks,
        |task: &Task| task.0,
        move |task| {
            PlaceRow {
                done: task.2,
                place,
            }
            .into_view()
            .padding(4.0)
        },
    )));
    let row = rows(&window);

    // Twice, since the component goes on in an element that it was not made in.
    for (done, now) in [(true, 2), (false, 3)] {
        tasks.set(vec![(1, "Read", done)]);
        refresh(&mut window);
        place.set(now);
        refresh(&mut window);

        assert_eq!(rows(&window), row, "the row is kept");
        assert_eq!(texts(&window), [format!("place {now}")]);
    }
}
