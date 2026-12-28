#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// The shell of an app: a list of links in the sidebar of an HSplitView, and the page of the route beside it. The sidebar
// slides out and in, and its divider sizes and closes it. A page is a VSplitView with a pane of notes that closes when
// its divider is dragged well past its smallest size, and opens again from a button.

use std::process::ExitCode;

use eleganceui::prelude::*;

#[derive(Clone, PartialEq, Route)]
#[layout(Shell)]
enum Library {
    #[route("/")]
    #[redirect(Library::Game { id: 1 })]
    Home,

    #[route("/games/:id", view: GamePage)]
    #[title("Library")]
    Game { id: i64 },
}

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

/// A link that fills its row, and is marked while its page shows.
struct SidebarLinkStyle;

impl LinkStyle for SidebarLinkStyle {
    fn make_body(&self, link: LinkConfiguration) -> View {
        let label = link.label();
        let marked = link.clone();
        let filled = link;

        elg! {
            HStack { { label } }
                .frame(max_width: .infinity, alignment: .leading)
                .padding(horizontal: 10, vertical: 7)
                .foreground_style(move || if marked.is_active() { ThemeColor::Accent } else { ThemeColor::Primary })
                .background_in(
                    Prop::from_environment(move |env| {
                        ShapeStyle::Color(if filled.is_active() {
                            env.color(ThemeColor::Accent).with_opacity(0.14)
                        } else if filled.is_hovered() {
                            env.color(ThemeColor::SurfaceRaised)
                        } else {
                            Color::CLEAR
                        })
                    }),
                    RoundedRectangle(8),
                )
        }
        .into_view()
    }
}

#[component]
#[derive(LayoutExt, StyleExt)]
fn Sidebar() -> impl IntoView {
    elg! {
        ScrollView {
            LazyVStack(spacing: 2) {
                ForEach(games(), id: |g| g.id) { game in
                    Link(game.name, to: Library::Game { id: game.id }).style(SidebarLinkStyle)
                }
            }
            .padding(8)
        }
    }
}

#[component]
fn Shell() -> impl IntoView {
    let sidebar_visible = State::new(true);

    elg! {
        HSplitView {
            Sidebar()
                .frame(min_width: 160, ideal_width: 200, max_width: 300, max_height: .infinity)
                .background(.surface)
                .pane_visible(sidebar_visible)
            VStack(alignment: .leading, spacing: 0) {
                Button(Image("sidebar"), move || {
                    with_animation(Animation::smooth(0.25), || sidebar_visible.toggle());
                })
                .style(PlainButtonStyle)
                .accessibility_label("Toggle sidebar")
                .padding(12)
                Slot()
            }
            // Spare room goes here first.
            .layout_priority(1)
        }
    }
}

#[component]
fn GamePage(id: i64) -> impl IntoView {
    let notes_visible = State::new(true);
    let notes_height = State::new(Some(130.0_f32));

    elg! {
        VSplitView {
            GameInfo(id: id, notes_visible: notes_visible)
                // Without this, spare room goes to the last pane, whatever size that was given.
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
fn GameInfo(id: i64, notes_visible: State<bool>) -> impl IntoView {
    let game = games().into_iter().find(|game| game.id == id);
    let name = game.as_ref().map_or("No such game", |game| game.name);
    let mods = game.as_ref().map_or(0, |game| game.mods);

    elg! {
        VStack(alignment: .leading, spacing: 8) {
            Text(name).font(.title)
            Text("{mods} mods installed").foreground_style(.secondary)
            Button("Toggle notes", move || {
                with_animation(Animation::smooth(0.25), || notes_visible.toggle());
            })
            .style(BorderedButtonStyle)
        }
        .padding(horizontal: 24, vertical: 8)
        .frame(max_width: .infinity, max_height: .infinity, alignment: .top_leading)
    }
}

#[component]
fn LibraryWindow() -> impl IntoView {
    elg! { Router::<Library>() }
}

fn main() -> Result<ExitCode, Error> {
    App::new()
        .window(WindowDesc::new("Library").size(720, 420), LibraryWindow)
        .run()
}
