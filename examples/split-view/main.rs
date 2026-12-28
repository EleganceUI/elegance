#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// NavigationSplitView: a sidebar list that selects what the detail column shows. In the detail column a VSplitView has
// a pane of notes that closes when its divider is dragged well past its smallest size, and opens again from a button.

use std::process::ExitCode;

use eleganceui::prelude::*;

#[derive(Clone, PartialEq)]
struct Game {
    id: i64,
    name: &'static str,
    mods: i32,
}

fn games() -> Vec<Game> {
    vec![
        Game {
            id: 1,
            name: "Minecraft",
            mods: 42,
        },
        Game {
            id: 2,
            name: "Skyrim",
            mods: 118,
        },
        Game {
            id: 3,
            name: "Stardew Valley",
            mods: 9,
        },
    ]
}

#[component]
fn Sidebar(selected: State<i64>) -> impl IntoView {
    elg! {
        ScrollView {
            LazyVStack(spacing: 0) {
                ForEach(games(), id: |g| g.id) { game in
                    SidebarRow(game: game.clone(), selected: selected)
                }
            }
        }
    }
}

#[component]
fn SidebarRow(game: Game, selected: State<i64>) -> impl IntoView {
    let id = game.id;
    let hover = State::new(false);
    elg! {
        Text(game.name)
            .frame(max_width: .infinity, alignment: .leading)
            .content_shape(Rectangle())
            .padding(horizontal: 12, vertical: 10)
            .background(Prop::from_environment(move |env| {
                let color = if hover.get() {
                    env.color(ThemeColor::SurfaceRaised)
                } else {
                    Color::CLEAR
                };
                ShapeStyle::Color(color)
            }))
            .on_hover_change(move |e| hover.set(e))
            .on_click(move |_| selected.set(id))
            .foreground_style(move || if selected.get() == id { ThemeColor::Accent } else { ThemeColor::Primary })
    }
}

#[component]
fn Detail(selected: State<i64>, sidebar_visible: State<bool>) -> impl IntoView {
    let notes_visible = State::new(true);
    let notes_height = State::new(Some(130.0_f32));

    elg! {
        VSplitView {
            GameInfo(
                selected: selected,
                sidebar_visible: sidebar_visible,
                notes_visible: notes_visible,
            )
            // Spare room goes here first. Without this it goes to the last pane, whatever size that was given.
            .layout_priority(1)
            Notes()
                .frame(min_height: 80, max_height: 260)
                .pane_size(notes_height)
                .pane_visible(notes_visible)
        }
    }
}

#[component]
#[derive(LayoutExt)]
fn Notes() -> impl IntoView {
    let notes = State::new(String::from("Drag the divider down to close this pane."));

    elg! {
        VStack(alignment: .leading, spacing: 8) {
            Text("Notes").font(.headline)
            TextArea("Write a note...", notes)
                .frame(max_width: .infinity, max_height: .infinity)
        }
        .padding(16)
    }
}

#[component]
fn GameInfo(
    selected: State<i64>,
    sidebar_visible: State<bool>,
    notes_visible: State<bool>,
) -> impl IntoView {
    let game = move || games().into_iter().find(|g| g.id == selected.get());
    elg! {
        VStack(alignment: .leading, spacing: 8) {
            Text(move || game().map(|g| g.name).unwrap_or("Pick a game")).font(.title)
            Text(move || game().map(|g| format!("{} mods installed", g.mods)).unwrap_or_default())
                .foreground_style(.secondary)
            HStack(spacing: 8) {
                Button("Toggle sidebar", move || sidebar_visible.toggle())
                Button("Toggle notes", move || notes_visible.toggle())
                    .style(BorderedButtonStyle)
            }
        }
        .padding(24)
        .frame(max_width: .infinity, max_height: .infinity, alignment: .top_leading)
    }
}

#[component]
fn Library() -> impl IntoView {
    let selected = State::new(1_i64);
    let sidebar_visible = State::new(true);

    elg! {
        // Two views in the block: sidebar, detail. (Three: sidebar, content, detail.)
        NavigationSplitView(sidebar_visible: sidebar_visible,sidebar_width: ColumnWidth::new(160.0, 200.0, 300.0)) {
            Sidebar(selected: selected)
            Detail(selected: selected, sidebar_visible: sidebar_visible)
        }
    }
}

fn main() -> Result<ExitCode, Error> {
    App::new()
        .window(WindowDesc::new("Library").size(720, 420), Library)
        .run()
}
