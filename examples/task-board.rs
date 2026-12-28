//! Drag and drop between views: `cargo run -p eleganceui-examples --example task-board`.
//!
//! Demonstrates typed payloads (`.draggable_with`, `.drop_destination_with`): a column takes the cards and a card takes
//! the labels, because the types of what is dragged differ. A preview follows the pointer, the card that is dragged
//! is dimmed, and what would take the drop is highlighted. The menu of a card does the same without a drag.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Planned,
    Doing,
    Done,
}

impl Stage {
    const ALL: [Self; 3] = [Self::Planned, Self::Doing, Self::Done];

    fn title(self) -> &'static str {
        match self {
            Self::Planned => "Planned",
            Self::Doing => "In progress",
            Self::Done => "Done",
        }
    }

    /// The columns that a card of this one can be moved to.
    fn others(self) -> Vec<Self> {
        Self::ALL
            .into_iter()
            .filter(|stage| *stage != self)
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Label {
    Design,
    Code,
    Docs,
}

impl Label {
    const ALL: [Self; 3] = [Self::Design, Self::Code, Self::Docs];

    fn title(self) -> &'static str {
        match self {
            Self::Design => "Design",
            Self::Code => "Code",
            Self::Docs => "Docs",
        }
    }

    fn color(self) -> Color {
        match self {
            Self::Design => Color::hex(0xB4488C),
            Self::Code => Color::hex(0x2F6FDB),
            Self::Docs => Color::hex(0x2E8555),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Task {
    id: u32,
    title: &'static str,
    stage: Stage,
    label: Option<Label>,
}

/// What a card carries as it is dragged. A type of its own, so that only the columns take it.
#[derive(Clone, Copy)]
struct DraggedTask {
    id: u32,
    from: Stage,
}

fn tasks() -> Vec<Task> {
    let task = |id, title, stage, label| Task {
        id,
        title,
        stage,
        label,
    };

    vec![
        task(1, "Sketch the settings page", Stage::Planned, None),
        task(
            2,
            "Write the release notes",
            Stage::Planned,
            Some(Label::Docs),
        ),
        task(3, "Cache the thumbnails", Stage::Doing, Some(Label::Code)),
        task(4, "Pick an app icon", Stage::Done, Some(Label::Design)),
    ]
}

/// Puts the task at the end of `stage`, which moves its card there.
fn move_task(tasks: State<Vec<Task>>, id: u32, stage: Stage) {
    with_animation(Animation::smooth(0.25), || {
        let mut tasks = tasks.write();

        if let Some(at) = tasks.iter().position(|task| task.id == id) {
            let mut task = tasks.remove(at);

            task.stage = stage;
            tasks.push(task);
        }
    });
}

fn set_label(tasks: State<Vec<Task>>, id: u32, label: Option<Label>) {
    if let Some(task) = tasks.write().iter_mut().find(|task| task.id == id) {
        task.label = label;
    }
}

#[component]
#[derive(EventExt)]
fn LabelChip(label: Label) -> impl IntoView {
    elg! {
        Text(label.title())
            .font(.caption)
            .foreground_style(.white)
            .padding(horizontal: 8, vertical: 3)
            .background_in(label.color(), Capsule())
    }
}

#[component]
fn TaskCard(task: Task, tasks: State<Vec<Task>>) -> impl IntoView {
    let dragging = State::new(false);
    let targeted = State::new(false);
    let Task {
        id, title, stage, ..
    } = task;

    elg! {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
            match task.label {
                Some(label) => LabelChip(label: label),
                None => Text("No label").font(.caption).foreground_style(.secondary),
            }
        }
        .padding(12)
        .frame(max_width: .infinity, alignment: .leading)
        .background_in(.surface_raised, RoundedRectangle(8))
        .border_in(
            move || if targeted.get() { ThemeColor::Accent } else { ThemeColor::Outline },
            1.0,
            RoundedRectangle(8),
        )
        .opacity(move || if dragging.get() { 0.4 } else { 1.0 })
        .context_menu(move || {
            elg! {
                Menu {
                    ForEach(stage.others(), id: |to| to.title()) { to in
                        MenuItem(format!("Move to {}", to.title()), {
                            let to = *to;
                            move || move_task(tasks, id, to)
                        })
                    }
                    Separator()
                    MenuItem("Remove label", move || set_label(tasks, id, None))
                }
            }
            .into_view()
        })
        .drop_destination_with(
            move |label: Label, _| {
                set_label(tasks, id, Some(label));
                true
            },
            move |options| options.is_targeted(targeted),
        )
        .draggable_with(DraggedTask { id, from: stage }, move |options| {
            options.dragging(dragging).preview(move || elg! {
                Text(title)
                    .padding(12)
                    .foreground_style(.on_accent)
                    .background_in(.accent, RoundedRectangle(8))
            })
        })
    }
}

#[component]
fn Column(stage: Stage, tasks: State<Vec<Task>>) -> impl IntoView {
    let targeted = State::new(false);
    let cards = tasks.map(move |all| {
        all.iter()
            .filter(|task| task.stage == stage)
            .cloned()
            .collect::<Vec<_>>()
    });
    let count = Computed::new(move || cards.read().len());

    elg! {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(stage.title()).font(.headline)
                Spacer()
                Text("{count}").foreground_style(.secondary)
            }
            ForEach(cards, id: |task| task.id) { task in
                TaskCard(task: task.clone(), tasks: tasks)
                    .transition(Transition::opacity())
            }
        }
        .padding(12)
        .frame(max_width: .infinity, max_height: .infinity, alignment: .top_leading)
        .background_in(.surface, RoundedRectangle(12))
        .border_in(
            move || if targeted.get() { ThemeColor::Accent } else { ThemeColor::Outline },
            1.0,
            RoundedRectangle(12),
        )
        .drop_destination_with(
            move |dropped: DraggedTask, _| {
                move_task(tasks, dropped.id, stage);
                true
            },
            // A card that is over its own column has nowhere to go: the column is not highlighted.
            move |options| {
                options
                    .is_targeted(targeted)
                    .validate(move |dropped, _| dropped.from != stage)
            },
        )
    }
}

#[component]
fn TaskBoard() -> impl IntoView {
    let tasks = State::new(tasks());

    elg! {
        VStack(alignment: .leading, spacing: 16) {
            HStack(spacing: 8) {
                Text("Task board").font(.title)
                Spacer()
                Text("Drag a label onto a card:").font(.callout).foreground_style(.secondary)
                ForEach(Label::ALL.to_vec(), id: |label| label.title()) { label in
                    LabelChip(label: *label).draggable(*label)
                }
            }
            HStack(alignment: .top, spacing: 12) {
                ForEach(Stage::ALL.to_vec(), id: |stage| stage.title()) { stage in
                    Column(stage: *stage, tasks: tasks)
                }
            }
        }
        .padding(20)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    App::new()
        .window(
            WindowDesc::new("Task Board")
                .size(760, 440)
                .min_size(560.0, 360.0),
            TaskBoard,
        )
        .run()
}
