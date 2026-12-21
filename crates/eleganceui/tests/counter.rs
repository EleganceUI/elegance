//! The DSL makes views of the elements of the framework.

use eleganceui::prelude::*;

fn counter(mut count: State<i32>) -> View {
    elg! {
        VStack(spacing: 16) {
            Text("{count}")
            HStack {
                Button("−", move || count -= 1)
                Button("+", move || count += 1)
            }
        }
    }
    .into_view()
}

#[test]
fn a_view_made_with_the_dsl_is_a_view() {
    let _ = counter(State::new(0));
}

#[component]
fn Row(title: String, #[prop(default)] _bold: bool) -> impl IntoView {
    elg! {
        HStack(alignment: .center, spacing: 8) {
            Text("{title}").font(.headline).foreground_style(.accent)
            Spacer()
        }
    }
}

#[test]
fn a_component_with_props_dot_values_and_modifiers_is_a_view() {
    let shown = State::new(true);
    let view = elg! {
        VStack(alignment: .leading, spacing: 12) {
            Text("Todos").font(.large_title)
            Row(title: "One".to_owned(), _bold: true)
            if shown.get() {
                Text("Visible").opacity(0.5)
            } else {
                Text("Hidden")
            }
        }
        .padding(24)
    };

    let _ = view.into_view();
}

#[test]
fn a_view_made_with_the_dsl_is_laid_out_as_the_views_it_names() {
    use elg_geometry::{Point, ProposedSize};
    use elg_ui::{EnvironmentValues, Mount, TreeRef};

    let view = elg! {
        VStack(spacing: 10) {
            Rectangle().fill(.accent).frame(50, 20)
            Rectangle().fill(.danger).frame(30, 10)
        }
    };
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view.into_view(), EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(200.0),
        height: Some(200.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let frame = tree.frame(mount.root()).expect("it is placed");

    // The wider of the two, and the two heights with the spacing between.
    assert_eq!((frame.width, frame.height), (50.0, 40.0));
}

#[test]
fn count_plus_equals_one_in_a_closure_changes_the_state_when_the_view_is_clicked() {
    use elg_geometry::{Point, ProposedSize};
    use elg_platform::{Modifiers, PointerButton};
    use elg_ui::{
        EnvironmentValues, EventDispatcher, FocusKey, FocusManager, Mount, PointerKind, TreeRef,
    };

    let count = State::new(0);
    let mut up = count;
    let mut down = count;
    let view = elg! {
        VStack(spacing: 0) {
            Rectangle().fill(.accent).frame(50, 20).on_click(move |_| up += 2)
            Rectangle().fill(.danger).frame(50, 20).on_click(move |_| down -= 1)
        }
    };
    let tree = TreeRef::new();
    let focus = FocusManager::new(&tree);
    let mut environment = EnvironmentValues::new();

    environment.set::<FocusKey>(Some(focus.clone()));

    let mount = Mount::new(&tree, &view.into_view(), environment);
    let proposal = ProposedSize {
        width: Some(100.0),
        height: Some(100.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let mut events = EventDispatcher::new(&tree, mount.root(), focus);
    let mut click = |y: f32| {
        let at = Point::new(10.0, y);

        events.pointer_moved(at);
        events.pointer_button(
            PointerKind::Down,
            at,
            PointerButton::Left,
            1,
            Modifiers::default(),
        );
        events.pointer_button(
            PointerKind::Up,
            at,
            PointerButton::Left,
            1,
            Modifiers::default(),
        );
    };

    click(10.0);
    click(10.0);
    click(30.0);

    assert_eq!(count.peek(), 3);
}

#[test]
fn the_library_says_its_version() {
    let version = eleganceui::version();

    assert_eq!(version.split('.').count(), 3, "{version}");
    assert!(version.split('.').all(|part| part.parse::<u32>().is_ok()));
}

/// The app of the README of the bindings, as it is written there: what it names must be in the prelude.
#[component]
fn Counter() -> impl IntoView {
    let mut count = State::new(0);

    elg! {
        VStack(spacing: 16) {
            Text("{count}").font(Font::platform(56.0, .bold))
            HStack {
                Button("−", move || count -= 1)
                Button("+", move || count += 1)
            }
        }
    }
}

fn readme_main() -> Result<std::process::ExitCode, Error> {
    App::new()
        .window(WindowDesc::new("Counter").size(360, 280), Counter)
        .run()
}

#[test]
fn the_app_of_the_readme_of_the_bindings_is_accepted_as_it_is_written() {
    // Not run: it would open a window. That it is a function of the type `main` has is the test.
    let _: fn() -> Result<std::process::ExitCode, Error> = readme_main;
}

#[test]
fn what_a_window_description_takes_is_named_from_the_prelude() {
    let desc = WindowDesc::new("Framed")
        .title_bar(TitleBar::Integrated)
        .material(WindowMaterial::None);

    assert_eq!(desc.title_bar, TitleBar::Integrated);
    assert!(!version().is_empty());

    // Not run here: it is a function that queues a task for the thread of the UI.
    let _: fn(fn()) = |task| post_to_ui_thread(task);
}
