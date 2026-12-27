//! URL-path routing example: `cargo run -p eleganceui-examples --example router`.
//!
//! Demonstrates `#[derive(Route)]`, `Router`, persistent stacked layouts with `Slot`,
//! `#[layout(none)]` breakout routes, typed path params (`:id`), reactive query params (`#[query]`),
//! catch-all rest paths (`/..rest`), declarative `#[redirect]`, `#[fallback]` 404 pages,
//! `Link::to`, `Navigator` history + editable URL bar, directional route transitions, window title
//! syncing, and an unsaved-changes navigation guard with a confirmation alert.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
struct ProjectInfo {
    id: u64,
    name: &'static str,
    summary: &'static str,
    status: &'static str,
    open_tasks: usize,
}

const PROJECTS: &[ProjectInfo] = &[
    ProjectInfo {
        id: 1,
        name: "Renderer Pipeline",
        summary: "Batched MSDF glyphs, rounded rectangles, and backdrop blur passes.",
        status: "Active",
        open_tasks: 4,
    },
    ProjectInfo {
        id: 2,
        name: "Declarative Router",
        summary: "Typed URL routing with stacked layouts, query sync, guards, and web history.",
        status: "Shipped",
        open_tasks: 1,
    },
    ProjectInfo {
        id: 3,
        name: "Design System Tokens",
        summary: "Semantic colors, elevation shadows, and light/dark theme synchronization.",
        status: "In Review",
        open_tasks: 3,
    },
];

fn find_project(id: u64) -> Option<ProjectInfo> {
    PROJECTS.iter().copied().find(|p| p.id == id)
}

#[derive(Route, Clone, PartialEq, Debug)]
#[layout(SettingsLayout)]
enum SettingsRoute {
    #[route("/general", view: SettingsGeneralPage)]
    #[title("General Settings")]
    General,

    #[route("/appearance", view: SettingsAppearancePage)]
    #[title("Appearance Settings")]
    Appearance,

    #[route("/profile", view: SettingsProfilePage)]
    #[title("Profile Settings")]
    Profile,

    #[route("/focus", view: FocusModePage)]
    #[layout(none)]
    #[title("Focus Mode")]
    Focus,
}

#[derive(Route, Clone, PartialEq, Debug)]
#[layout(AppShell)]
enum AppRoute {
    #[route("/", view: OverviewPage)]
    #[title("Overview")]
    Overview,

    #[route("/projects", view: ProjectsPage)]
    #[title("Projects")]
    Projects {
        #[query(default)]
        q: String,
    },

    #[route("/projects/:id", view: ProjectDetailPage)]
    #[title(format!("Project #{id}"))]
    Project {
        id: u64,
        #[query(default)]
        tab: String,
    },

    #[route("/files/..rest", view: FilesPage)]
    #[title("File Browser")]
    Files { rest: Vec<String> },

    #[nest("/settings")]
    Settings {
        #[child]
        section: SettingsRoute,
    },

    #[route("/legacy")]
    #[redirect(AppRoute::Projects { q: String::new() })]
    Legacy,

    #[fallback]
    #[route("/..path", view: NotFoundPage)]
    #[title("Not Found")]
    NotFound { path: String },
}

#[component]
fn NavItem(
    label: String,
    icon: &'static str,
    route: AppRoute,
    match_path_only: bool,
) -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let check_route = route.clone();
    let nav_active = nav.clone();
    let is_active = Computed::new(move || {
        if match_path_only {
            nav_active.is_path_active(&check_route)
        } else {
            nav_active.is_active(&check_route)
        }
    });

    elg! {
        Button(action: move || nav.push(route.clone())) {
            HStack(alignment: .center, spacing: 8) {
                Image(icon)
                    .foreground_style(Prop::from_environment(move |env| {
                        let token = if is_active.get() {
                            ThemeColor::Accent
                        } else {
                            ThemeColor::Secondary
                        };
                        ShapeStyle::Color(env.color(token))
                    }))
                Text(label)
                    .font(Font::platform(13.5, .medium))
                    .foreground_style(Prop::from_environment(move |env| {
                        let token = if is_active.get() {
                            ThemeColor::Primary
                        } else {
                            ThemeColor::Secondary
                        };
                        ShapeStyle::Color(env.color(token))
                    }))
                Spacer()
            }
            .padding(horizontal: 10, vertical: 7)
            .frame(max_width: .infinity, alignment: .leading)
            .background_in(
                Prop::from_environment(move |env| {
                    if is_active.get() {
                        ShapeStyle::Color(env.color(ThemeColor::Accent).with_opacity(0.14))
                    } else {
                        ShapeStyle::Color(Color::CLEAR)
                    }
                }),
                RoundedRectangle(8),
            )
        }
        .style(PlainButtonStyle)
    }
}

#[component]
fn AppShell() -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let mut shell_clicks = State::new(0_i32);
    let url_input = State::new(nav.current_url().to_string());

    let nav_sync = nav.clone();
    effect(move || {
        let current = nav_sync.current_url().to_string();
        if url_input.peek() != current {
            url_input.set(current);
        }
    });

    let nav_back = nav.clone();
    let nav_can_back = nav.clone();
    let nav_fwd = nav.clone();
    let nav_can_fwd = nav.clone();
    let nav_submit = nav.clone();
    let nav_legacy = nav.clone();
    let nav_missing = nav.clone();

    let submit_url = move || {
        let raw = url_input.get();
        let trimmed = raw.trim();
        let normalized = if trimmed.is_empty() {
            "/".to_owned()
        } else if trimmed.starts_with('/') {
            trimmed.to_owned()
        } else {
            format!("/{trimmed}")
        };
        nav_submit.push_url(normalized);
    };

    elg! {
        VStack(alignment: .leading, spacing: 0) {
            // Browser-style navigation & URL bar
            HStack(alignment: .center, spacing: 8) {
                Button(Image("arrow-left"), move || {
                    nav_back.back();
                })
                .style(BorderedButtonStyle)
                .disabled(move || !nav_can_back.can_go_back())
                .accessibility_label("Go back")

                Button(Image("arrow-right"), move || {
                    nav_fwd.forward();
                })
                .style(BorderedButtonStyle)
                .disabled(move || !nav_can_fwd.can_go_forward())
                .accessibility_label("Go forward")

                TextField("/path?query=value", url_input)
                    .on_submit(submit_url.clone())
                    .frame(max_width: .infinity)

                Button("Go", submit_url)
                    .style(BorderedButtonStyle)

                Button("/legacy", move || nav_legacy.push_url("/legacy"))
                    .style(PlainButtonStyle)
                    .tooltip("Triggers #[redirect] to /projects")

                Button("404", move || nav_missing.push_url("/does/not/exist"))
                    .style(PlainButtonStyle)
                    .tooltip("Triggers #[fallback] NotFoundPage")
            }
            .padding(horizontal: 14, vertical: 10)
            .background_in(.surface, Rectangle())

            Separator()

            // Persistent sidebar + route Slot
            HStack(alignment: .top, spacing: 0) {
                VStack(alignment: .leading, spacing: 4) {
                    Text("WORKSPACE")
                        .font(.caption)
                        .foreground_style(.secondary)
                        .padding(horizontal: 10, vertical: 4)

                    NavItem(
                        label: "Overview",
                        icon: "house",
                        route: AppRoute::Overview,
                        match_path_only: false,
                    )
                    NavItem(
                        label: "Projects",
                        icon: "folders",
                        route: AppRoute::Projects { q: String::new() },
                        match_path_only: true,
                    )
                    NavItem(
                        label: "Files",
                        icon: "file-code",
                        route: AppRoute::Files {
                            rest: vec!["crates".into(), "elg-ui".into(), "router.rs".into()],
                        },
                        match_path_only: true,
                    )

                    Text("SETTINGS")
                        .font(.caption)
                        .foreground_style(.secondary)
                        .padding(top: 12, bottom: 4, leading: 10, trailing: 10)

                    NavItem(
                        label: "General",
                        icon: "gear",
                        route: AppRoute::Settings {
                            section: SettingsRoute::General,
                        },
                        match_path_only: false,
                    )
                    NavItem(
                        label: "Appearance",
                        icon: "palette",
                        route: AppRoute::Settings {
                            section: SettingsRoute::Appearance,
                        },
                        match_path_only: false,
                    )
                    NavItem(
                        label: "Profile (Guard)",
                        icon: "user",
                        route: AppRoute::Settings {
                            section: SettingsRoute::Profile,
                        },
                        match_path_only: false,
                    )
                    NavItem(
                        label: "Focus Mode",
                        icon: "arrows-out",
                        route: AppRoute::Settings {
                            section: SettingsRoute::Focus,
                        },
                        match_path_only: false,
                    )

                    Spacer()

                    // Proves AppShell stays mounted across route changes
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Shell state: {shell_clicks}")
                            .font(.caption)
                            .foreground_style(.secondary)
                        Button("Bump shell state", move || shell_clicks += 1)
                            .style(BorderedButtonStyle)
                    }
                    .padding(10)
                    .frame(max_width: .infinity, alignment: .leading)
                    .background_in(.background, RoundedRectangle(8))
                }
                .padding(12)
                .frame(width: 215, max_height: .infinity, alignment: .top_leading)
                .background_in(.surface, Rectangle())

                Separator()

                ScrollView {
                    Slot()
                        .transition_for(|dir| match dir {
                            NavigationDirection::Forward | NavigationDirection::Back => {
                                Transition::opacity()
                            }
                            NavigationDirection::Replace => Transition::identity(),
                        })
                        .animation(Animation::smooth(0.18))
                        .padding(24)
                        .frame(max_width: .infinity, alignment: .top_leading)
                }
                .frame(max_width: .infinity, max_height: .infinity)
            }
            .frame(max_width: .infinity, max_height: .infinity)
        }
        .frame(max_width: .infinity, max_height: .infinity)
    }
}

#[component]
fn OverviewPage() -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let nav_profile = nav.clone();

    elg! {
        VStack(alignment: .leading, spacing: 18) {
            VStack(alignment: .leading, spacing: 6) {
                Text("Elegance URL Router")
                    .font(.large_title)
                Text("Explore typed routes, persistent stacked layouts, live query syncing, catch-all paths, redirects, and navigation guards.")
                    .foreground_style(.secondary)
            }

            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("Typed Path & Query Params").font(.headline)
                    Text("Jump directly into Project #2 on its Tasks tab, then switch tabs in place without remounting.")
                        .font(.caption)
                        .foreground_style(.secondary)
                    Link(
                        "Open Project #2 (Tasks)",
                        to: AppRoute::Project {
                            id: 2,
                            tab: "tasks".into(),
                        },
                    )
                }
                .padding(16)
                .frame(max_width: .infinity, alignment: .top_leading)
                .background_in(.surface, RoundedRectangle(12))

                VStack(alignment: .leading, spacing: 8) {
                    Text("Unsaved-Changes Guard").font(.headline)
                    Text("Edit your profile bio without saving, then try navigating away to see the confirmation dialog.")
                        .font(.caption)
                        .foreground_style(.secondary)
                    Button("Try Profile Guard", move || {
                        nav_profile.push(AppRoute::Settings {
                            section: SettingsRoute::Profile,
                        });
                    })
                }
                .padding(16)
                .frame(max_width: .infinity, alignment: .top_leading)
                .background_in(.surface, RoundedRectangle(12))
            }

            VStack(alignment: .leading, spacing: 8) {
                Text("Quick Links to Try").font(.headline)
                HFlow(spacing: 10, line_spacing: 8) {
                    Link(
                        "Projects filtered by 'router'",
                        to: AppRoute::Projects { q: "router".into() },
                    )
                    Link(
                        "Catch-all /files/docs/router.md",
                        to: AppRoute::Files {
                            rest: vec!["docs".into(), "router.md".into()],
                        },
                    )
                    Link(
                        "Focus Mode (#[layout(none)])",
                        to: AppRoute::Settings {
                            section: SettingsRoute::Focus,
                        },
                    )
                }
            }
            .padding(16)
            .frame(max_width: .infinity, alignment: .leading)
            .background_in(.surface, RoundedRectangle(12))
        }
    }
}

#[component]
fn ProjectsPage(q: String) -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let query_text = State::new(q.clone());
    let has_query = !q.is_empty();
    let empty_message = format!("No projects match \"{q}\".");

    let query_for_filter = q.to_lowercase();
    let matches: Vec<ProjectInfo> = PROJECTS
        .iter()
        .copied()
        .filter(|p| {
            query_for_filter.is_empty()
                || p.name.to_lowercase().contains(&query_for_filter)
                || p.summary.to_lowercase().contains(&query_for_filter)
        })
        .collect();
    let no_matches = matches.is_empty();

    let nav_search = nav.clone();
    let nav_clear = nav.clone();

    let apply_query = move || {
        let value = query_text.get();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            nav_search.remove_query("q");
        } else {
            nav_search.replace_query("q", trimmed);
        }
    };

    elg! {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Projects").font(.title)
                Text("Query parameter ?q= stays synced with the URL bar and updates this page in place.")
                    .font(.caption)
                    .foreground_style(.secondary)
            }

            HStack(spacing: 8) {
                TextField("Filter projects (press Enter)...", query_text)
                    .on_submit(apply_query.clone())
                    .frame(width: 280)
                Button("Filter", apply_query)
                if has_query {
                    Button("Clear", move || {
                        query_text.set(String::new());
                        nav_clear.remove_query("q");
                    })
                    .style(BorderedButtonStyle)
                }
            }

            if no_matches {
                Text(empty_message.clone())
                    .foreground_style(.secondary)
                    .padding(16)
                    .background_in(.surface, RoundedRectangle(10))
            } else {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(matches.clone(), id: |p| p.id) { project in
                        HStack(alignment: .center, spacing: 12) {
                            VStack(alignment: .leading, spacing: 4) {
                                Text(project.name).font(.headline)
                                Text(project.summary)
                                    .font(.caption)
                                    .foreground_style(.secondary)
                            }
                            Spacer()
                            Text(project.status)
                                .font(.caption)
                                .padding(horizontal: 8, vertical: 3)
                                .background_in(.background, Capsule())
                            Link(
                                "Open",
                                to: AppRoute::Project {
                                    id: project.id,
                                    tab: "overview".into(),
                                },
                            )
                        }
                        .padding(14)
                        .frame(max_width: .infinity, alignment: .leading)
                        .background_in(.surface, RoundedRectangle(10))
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectTab {
    Overview,
    Tasks,
    Activity,
}

impl ProjectTab {
    fn from_query(tab: &str) -> Self {
        match tab {
            "tasks" => Self::Tasks,
            "activity" => Self::Activity,
            _ => Self::Overview,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "overview",
            Self::Tasks => "tasks",
            Self::Activity => "activity",
        }
    }
}

#[component]
fn ProjectDetailPage(id: u64, tab: String) -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let mut local_notes = State::new(0_i32);

    let active_tab = ProjectTab::from_query(&tab);
    let active_tab_label = active_tab.label();

    let nav_overview = nav.clone();
    let nav_tasks = nav.clone();
    let nav_activity = nav.clone();

    let Some(project) = find_project(id) else {
        return elg! {
            VStack(alignment: .leading, spacing: 12) {
                Text("Project #{id} was not found").font(.title2)
                Link("Back to Projects", to: AppRoute::Projects { q: String::new() })
            }
        }
        .into_view();
    };

    elg! {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .center, spacing: 8) {
                Link("Projects", to: AppRoute::Projects { q: String::new() })
                Text("/").foreground_style(.secondary)
                Text(project.name).font(.headline)
            }

            VStack(alignment: .leading, spacing: 4) {
                Text(project.name).font(.title)
                Text(project.summary).foreground_style(.secondary)
            }

            // Tab buttons update ?tab= in place without remounting ProjectDetailPage
            HStack(spacing: 8) {
                Button("Overview", move || nav_overview.replace_query("tab", "overview"))
                    .style(BorderedButtonStyle)
                Button("Tasks ({project.open_tasks})", move || {
                    nav_tasks.replace_query("tab", "tasks");
                })
                .style(BorderedButtonStyle)
                Button("Activity", move || nav_activity.replace_query("tab", "activity"))
                    .style(BorderedButtonStyle)
            }

            VStack(alignment: .leading, spacing: 10) {
                match active_tab {
                    ProjectTab::Tasks => VStack(alignment: .leading, spacing: 6) {
                        Text("Open Tasks ({project.open_tasks})").font(.headline)
                        Text("- Verify route transitions across tabs")
                        Text("- Keep local component state intact on ?tab= changes")
                    },
                    ProjectTab::Activity => VStack(alignment: .leading, spacing: 6) {
                        Text("Recent Activity").font(.headline)
                        Text("Status: {project.status} (Project ID #{project.id})")
                            .foreground_style(.secondary)
                    },
                    ProjectTab::Overview => VStack(alignment: .leading, spacing: 6) {
                        Text("Overview").font(.headline)
                        Text("URL path param `:id` parsed as `u64` = {project.id}, active `?tab=` = `{active_tab_label}`.")
                            .foreground_style(.secondary)
                    },
                }

                Separator()

                HStack(alignment: .center, spacing: 10) {
                    Text("Local page state (persists across ?tab= swaps): {local_notes}")
                        .font(.caption)
                        .foreground_style(.secondary)
                    Button("+1", move || local_notes += 1)
                        .style(BorderedButtonStyle)
                }
            }
            .padding(16)
            .frame(max_width: .infinity, alignment: .leading)
            .background_in(.surface, RoundedRectangle(12))
        }
    }
    .into_view()
}

#[component]
fn FilesPage(rest: Vec<String>) -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let full_path = rest.join("/");
    let segments: Vec<(usize, String, Vec<String>)> = rest
        .iter()
        .enumerate()
        .map(|(idx, seg)| (idx, seg.clone(), rest[..=idx].to_vec()))
        .collect();

    elg! {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text("File Browser").font(.title)
                Text("Matched by catch-all route `/files/..rest` into `Vec<String>`.")
                    .font(.caption)
                    .foreground_style(.secondary)
            }

            HFlow(spacing: 6, line_spacing: 6) {
                Text("/files").font(Font::mono(13.0, .medium)).foreground_style(.secondary)
                ForEach(segments, id: |(idx, _, _)| *idx) { (_, seg, prefix) in
                    HStack(spacing: 6) {
                        Text("/").foreground_style(.secondary)
                        Button(seg.clone(), {
                            let nav = nav.clone();
                            let prefix = prefix.clone();
                            move || nav.push(AppRoute::Files { rest: prefix.clone() })
                        })
                        .style(PlainButtonStyle)
                    }
                }
            }
            .padding(12)
            .frame(max_width: .infinity, alignment: .leading)
            .background_in(.surface, RoundedRectangle(10))

            VStack(alignment: .leading, spacing: 8) {
                Text("Selected path: {full_path}").font(Font::mono(13.5, .medium))
                Text("Click any breadcrumb segment above or edit `/files/...` in the URL bar.")
                    .font(.caption)
                    .foreground_style(.secondary)
            }
            .padding(16)
            .frame(max_width: .infinity, alignment: .leading)
            .background_in(.surface, RoundedRectangle(12))
        }
    }
}

#[component]
fn SettingsLayout() -> impl IntoView {
    elg! {
        VStack(alignment: .leading, spacing: 16) {
            VStack(alignment: .leading, spacing: 4) {
                Text("Settings").font(.title)
                Text("Nested #[layout(SettingsLayout)] stays mounted while switching sub-routes.")
                    .font(.caption)
                    .foreground_style(.secondary)
            }

            HStack(spacing: 12) {
                Link(
                    "General",
                    to: AppRoute::Settings {
                        section: SettingsRoute::General,
                    },
                )
                Link(
                    "Appearance",
                    to: AppRoute::Settings {
                        section: SettingsRoute::Appearance,
                    },
                )
                Link(
                    "Profile",
                    to: AppRoute::Settings {
                        section: SettingsRoute::Profile,
                    },
                )
                Link(
                    "Focus Mode",
                    to: AppRoute::Settings {
                        section: SettingsRoute::Focus,
                    },
                )
            }

            Separator()

            Slot()
        }
    }
}

#[component]
fn SettingsGeneralPage() -> impl IntoView {
    let auto_save = State::new(true);
    let telemetry = State::new(false);

    elg! {
        VStack(alignment: .leading, spacing: 12) {
            Text("General Preferences").font(.headline)
            Toggle("Enable automatic workspace save", auto_save)
            Toggle("Share anonymous performance metrics", telemetry)
        }
        .padding(16)
        .frame(max_width: .infinity, alignment: .leading)
        .background_in(.surface, RoundedRectangle(12))
    }
}

#[component]
fn SettingsAppearancePage() -> impl IntoView {
    let compact = State::new(false);

    elg! {
        VStack(alignment: .leading, spacing: 12) {
            Text("Appearance").font(.headline)
            Toggle("Compact spacing", compact)
            Text(move || {
                if compact.get() {
                    "Using compact layout density."
                } else {
                    "Using standard layout density."
                }
            })
            .font(.caption)
            .foreground_style(.secondary)
        }
        .padding(16)
        .frame(max_width: .infinity, alignment: .leading)
        .background_in(.surface, RoundedRectangle(12))
    }
}

#[component]
fn SettingsProfilePage() -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let saved_bio = State::new(String::from("Building native & web apps in Rust."));
    let draft_bio = State::new(saved_bio.peek());
    let dirty = Computed::new(move || draft_bio.get() != saved_bio.get());

    let pending_nav: Rc<RefCell<Option<NavigateRequest>>> = Rc::new(RefCell::new(None));
    let show_confirm = State::new(false);

    // Guard is scoped to SettingsProfilePage and removed automatically on unmount.
    let pending_for_guard = pending_nav.clone();
    let _guard = nav.on_before_navigate(move |request| {
        if !dirty.peek() {
            return NavigateAnswer::Proceed;
        }
        *pending_for_guard.borrow_mut() = Some(request.clone());
        show_confirm.set(true);
        NavigateAnswer::Stay
    });

    let pending_for_stay = pending_nav.clone();
    let pending_for_discard = pending_nav.clone();

    elg! {
        VStack(alignment: .leading, spacing: 14) {
            Text("Profile Editor (Guarded Route)").font(.headline)
            Text("Change the bio below without saving, then click another route in the sidebar or Back to trigger Navigator::on_before_navigate.")
                .font(.caption)
                .foreground_style(.secondary)

            TextField("Short bio", draft_bio)
                .frame(max_width: 420)

            HStack(spacing: 10) {
                Button("Save Changes", move || {
                    saved_bio.set(draft_bio.get());
                })
                .disabled(move || !dirty.get())

                Button("Revert", move || {
                    draft_bio.set(saved_bio.get());
                })
                .style(BorderedButtonStyle)
                .disabled(move || !dirty.get())

                if dirty.get() {
                    Text("Unsaved changes")
                        .font(.caption)
                        .foreground_style(.warning)
                }
            }
        }
        .padding(16)
        .frame(max_width: .infinity, alignment: .leading)
        .background_in(.surface, RoundedRectangle(12))
        .alert(
            show_confirm,
            "Discard unsaved changes?",
            "Your profile edits have not been saved yet.",
            [
                AlertAction::cancel_with("Stay Here", move || {
                    pending_for_stay.borrow_mut().take();
                }),
                AlertAction::destructive("Discard & Leave", move || {
                    draft_bio.set(saved_bio.peek());
                    if let Some(req) = pending_for_discard.borrow_mut().take() {
                        req.proceed();
                    }
                }),
            ],
        )
    }
}

#[component]
fn FocusModePage() -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let nav_back = nav.clone();

    elg! {
        VStack(alignment: .center, spacing: 16) {
            Image("arrows-out")
                .font(Font::platform(32.0, .regular))
                .foreground_style(.accent)
            Text("Focus Mode").font(.large_title)
            Text("This route uses #[layout(none)] to break out of both AppShell and SettingsLayout.")
                .foreground_style(.secondary)
            HStack(spacing: 10) {
                Button("Go Back", move || {
                    if !nav_back.back() {
                        nav_back.push(AppRoute::Settings {
                            section: SettingsRoute::General,
                        });
                    }
                })
                Link("Overview", to: AppRoute::Overview)
            }
        }
        .padding(32)
        .frame(max_width: .infinity, max_height: .infinity, alignment: .center)
    }
}

#[component]
fn NotFoundPage(path: String) -> impl IntoView {
    let nav = Environment::<RouterKey>::new().get();
    let nav_can_back = nav.clone();

    elg! {
        VStack(alignment: .leading, spacing: 14) {
            Text("404: Page Not Found").font(.title)
            Text("No route matched `/{path}`.").foreground_style(.secondary)
            HStack(spacing: 10) {
                Button("Go Back", move || {
                    nav.back();
                })
                .style(BorderedButtonStyle)
                .disabled(move || !nav_can_back.can_go_back())

                Link("Return to Overview", to: AppRoute::Overview)
            }
        }
        .padding(20)
        .frame(max_width: .infinity, alignment: .leading)
        .background_in(.surface, RoundedRectangle(12))
    }
}

#[component]
fn RouterDemo() -> impl IntoView {
    elg! {
        Router::<AppRoute>()
            .sync_title(true)
            .title_template(|title| format!("{title} - Elegance Router"))
            .keyboard_shortcuts(true)
            .mouse_navigation(true)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(
        WindowDesc::new("Elegance Router")
            .size(960, 620)
            .min_size(680.0, 460.0),
        RouterDemo,
    );

    app.run()
}
