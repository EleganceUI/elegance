//! Core elements showcase: `TabView`, `HFlow`, `VFlow`, `DisclosureGroup`, `Stepper`,
//! `RadioPickerStyle`, `Link`, `.sheet(...)`, and `.alert(...)`.
//!
//! Run with: `cargo run -p eleganceui-examples --example core-elements`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eleganceui::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DemoTab {
    Controls,
    Pickers,
    Table,
    Flow,
    Modals,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quality {
    Fast,
    Balanced,
    Ultra,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channel {
    Stable,
    Beta,
    Nightly,
}

#[component]
fn ControlsTab() -> impl IntoView {
    let copies = State::new(3i32);
    let wheel = State::new(1i32);
    let quality = State::new(Quality::Balanced);
    let channel = State::new(Channel::Stable);
    let advanced = State::new(true);
    let verbose = State::new(false);
    let trace = State::new(false);
    let mut link_clicks = State::new(0u32);

    elg! {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 10) {
                    Text("Stepper").font(.headline)
                    Stepper("Copies (0..=10)", copies).min(0).max(10).step(1)
                    Text("Current copies: {copies}").font(.caption).foreground_style(.secondary)
                    Stepper("Wrap-around (1..=5)", wheel).min(1).max(5).step(1).wrap(true)
                    Text("Wheel position: {wheel}").font(.caption).foreground_style(.secondary)
                }

                Separator()

                VStack(alignment: .leading, spacing: 10) {
                    Text("RadioPickerStyle").font(.headline)
                    Picker(quality, [
                        (Quality::Fast, "Fast (lower latency)"),
                        (Quality::Balanced, "Balanced (recommended)"),
                        (Quality::Ultra, "Ultra (highest fidelity)"),
                    ])
                    .style(RadioPickerStyle::new())

                    Text("Horizontal radio group:").font(.caption).foreground_style(.secondary)
                    Picker(channel, [
                        (Channel::Stable, "Stable"),
                        (Channel::Beta, "Beta"),
                        (Channel::Nightly, "Nightly"),
                    ])
                    .style(RadioPickerStyle::horizontal())
                }

                Separator()

                VStack(alignment: .leading, spacing: 10) {
                    Text("DisclosureGroup").font(.headline)
                    DisclosureGroup("Advanced diagnostics (controlled)", advanced) {
                        VStack(alignment: .leading, spacing: 8) {
                            Toggle("Verbose logging", verbose)
                            Toggle("Frame timing trace", trace)
                        }
                    }
                    DisclosureGroup("Release notes (uncontrolled)") {
                        Text("Collapsed content is not mounted until the section opens.")
                            .foreground_style(.secondary)
                    }
                }

                Separator()

                VStack(alignment: .leading, spacing: 8) {
                    Text("Link").font(.headline)
                    HStack(spacing: 16) {
                        Link("Elegance documentation", move || link_clicks += 1)
                        Link("Plain link style", move || link_clicks += 1)
                            .style(PlainLinkStyle)
                    }
                    Text("Link activations: {link_clicks}").font(.caption).foreground_style(.secondary)
                }
            }
            .padding(20)
        }
    }
}

#[component]
fn FlowTab() -> impl IntoView {
    let flow_width = State::new(360.0f32);
    let align = State::new(HorizontalAlignment::Leading);
    let items: Vec<(&'static str, f32)> = vec![
        ("Geometry", 92.0),
        ("Reactive", 88.0),
        ("Animation", 96.0),
        ("Text Shaping", 114.0),
        ("GPU Renderer", 118.0),
        ("Accessibility", 112.0),
        ("Windowing", 100.0),
        ("Flow Layout", 106.0),
        ("Modals", 78.0),
    ];
    let vflow_items = items.clone();

    let align_value = align;
    let width_value = flow_width;

    elg! {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Text("HFlow (resize width to see wrapping)").font(.headline)

                HStack(spacing: 12) {
                    Text("Width: {width_value:.0} pt").frame(width: 110, alignment: .leading)
                    Slider(flow_width).min(160.0).max(620.0)
                }

                Picker(align, [
                    (HorizontalAlignment::Leading, "Leading"),
                    (HorizontalAlignment::Center, "Center"),
                    (HorizontalAlignment::Trailing, "Trailing"),
                ])

                match (align_value.get(), width_value.get().round() as i32) {
                    (row_align, w) => HFlow(spacing: 8, line_spacing: 8, line_alignment: row_align) {
                        ForEach(items.clone(), id: |item| item.0) { item in
                            Text(item.0)
                                .frame(width: item.1, height: 30)
                                .background_in(.surface_raised, Shape::rounded_rectangle(6.0))
                                .overlay(Shape::rounded_rectangle(6.0).stroke_border(.outline, 1.0))
                        }
                    }
                    .padding(12)
                    .frame(
                        width: w as f32,
                        alignment: match row_align {
                            HorizontalAlignment::Leading => Alignment::TOP_LEADING,
                            HorizontalAlignment::Center => Alignment::TOP,
                            HorizontalAlignment::Trailing => Alignment::TOP_TRAILING,
                        },
                    )
                    .background_in(.surface, Shape::rounded_rectangle(8.0))
                    .overlay(Shape::rounded_rectangle(8.0).stroke_border(.outline, 1.0)),
                }

                Separator()

                Text("VFlow (wraps into columns at 110 pt height)").font(.headline)
                VFlow(spacing: 6, line_spacing: 10) {
                    ForEach(vflow_items, id: |item| item.0) { item in
                        Text(item.0)
                            .frame(width: 110, height: 28)
                            .background_in(.surface_raised, Shape::rounded_rectangle(6.0))
                            .overlay(Shape::rounded_rectangle(6.0).stroke_border(.outline, 1.0))
                    }
                }
                .padding(12)
                .frame(height: 134, alignment: .top_leading)
                .background_in(.surface, Shape::rounded_rectangle(8.0))
                .overlay(Shape::rounded_rectangle(8.0).stroke_border(.outline, 1.0))
            }
            .padding(20)
        }
    }
}

#[component]
fn ModalsTab() -> impl IntoView {
    let show_sheet = State::new(false);
    let show_locked_sheet = State::new(false);
    let show_alert = State::new(false);
    let sheet_name = State::new(String::from("Elegance"));
    let status = State::new(String::from("No modal action taken yet."));

    let status_confirm = status;
    let status_cancel = status;

    elg! {
        VStack(alignment: .leading, spacing: 16) {
            Text("Window-Modal Overlays").font(.headline)
            Text("Sheets and alerts render over a dimmed scrim inside the window, block background input, and support Escape dismissal.")
                .foreground_style(.secondary)

            HFlow(spacing: 10, line_spacing: 10) {
                Button("Open Sheet", move || show_sheet.set(true))
                Button("Open Locked Sheet", move || show_locked_sheet.set(true))
                    .style(BorderedButtonStyle)
                Button("Show Destructive Alert", move || show_alert.set(true))
                    .style(BorderedButtonStyle)
            }

            Text("Status: {status}")
                .font(.caption)
                .foreground_style(.secondary)
            Spacer()
        }
        .padding(20)
        .sheet(show_sheet, move || {
            elg! {
                VStack(alignment: .leading, spacing: 14) {
                    Text("Project Settings").font(.headline)
                    Text("Click the dimmed backdrop or press Escape to dismiss.")
                        .foreground_style(.secondary)
                    TextField("Project name", sheet_name)
                    HStack(spacing: 8) {
                        Spacer()
                        Button("Reset", move || sheet_name.set(String::from("Elegance")))
                            .style(BorderedButtonStyle)
                        Button("Done", move || {
                            status.set(format!("Saved sheet with name '{}'", sheet_name.get()));
                            show_sheet.set(false);
                        })
                    }
                }
                .frame(width: 340)
            }
        })
        .sheet_with(
            show_locked_sheet,
            move || {
                elg! {
                    VStack(alignment: .leading, spacing: 14) {
                        Text("Required Action").font(.headline)
                        Text("Clicking outside on the scrim will not close this sheet.")
                            .foreground_style(.secondary)
                        HStack {
                            Spacer()
                            Button("Close", move || {
                                status.set(String::from("Closed locked sheet explicitly."));
                                show_locked_sheet.set(false);
                            })
                        }
                    }
                    .frame(width: 320)
                }
            },
            |options| options.dismiss_on_scrim(false),
        )
        .alert(
            show_alert,
            "Delete all cached data?",
            "This removes temporary build outputs and cannot be undone.",
            [
                AlertAction::cancel_with("Cancel", move || {
                    status_cancel.set(String::from("Alert cancelled."));
                }),
                AlertAction::destructive("Delete", move || {
                    status_confirm.set(String::from("Destructive alert action confirmed."));
                }),
            ],
        )
    }
}

#[derive(Clone, PartialEq)]
struct FileRow {
    id: usize,
    name: String,
    kind: String,
    bytes: u64,
    size_label: String,
}

#[component]
fn PickersTab() -> impl IntoView {
    let price = State::new(20.0..=80.0_f32);
    let font_choice = State::new(String::from("Inter"));
    let strict_choice = State::new(String::from("Vulkan"));
    let accent = State::new(Color::new(0.22, 0.56, 0.98, 0.85));
    let opaque = State::new(Color::rgb(0.92, 0.36, 0.24));
    let start = State::new(Date::today());
    let due = State::new(None::<Date>);
    let stay = State::new(Some(Date::today()..=Date::today().add_days(6)));

    let range_text = Computed::new(move || {
        let r = price.get();
        format!("Selected range: {:.0} ..= {:.0}", r.start(), r.end())
    });
    let accent_text = Computed::new(move || {
        let c = accent.get();
        format!("RGBA: ({:.2}, {:.2}, {:.2}, {:.2})", c.r, c.g, c.b, c.a)
    });

    elg! {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                VStack(alignment: .leading, spacing: 10) {
                    Text("RangeSlider").font(.headline)
                    RangeSlider(price)
                        .min(0.0)
                        .max(100.0)
                        .step(5.0)
                        .min_distance(10.0)
                    Text("{range_text}").font(.caption).foreground_style(.secondary)
                }

                Separator()

                VStack(alignment: .leading, spacing: 10) {
                    Text("ComboBox").font(.headline)
                    Text("Type to filter; Up/Down/Enter/Escape navigate the popup.")
                        .font(.caption)
                        .foreground_style(.secondary)
                    ComboBox("Choose or type a font…", font_choice, [
                        "Inter",
                        "JetBrains Mono",
                        "Fira Code",
                        "IBM Plex Sans",
                        "Source Sans 3",
                        "Cascadia Code",
                        "SF Pro",
                        "Segoe UI",
                    ])
                    .frame(width: 280)
                    Text("Font value: {font_choice}").font(.caption).foreground_style(.secondary)

                    Text("Strict mode (allow_custom: false):").font(.caption).foreground_style(.secondary)
                    ComboBox("Graphics backend…", strict_choice, [
                        "Vulkan",
                        "Direct3D 12",
                        "Metal",
                        "WebGPU",
                        "WebGL",
                    ])
                    .allow_custom(false)
                    .frame(width: 280)
                    Text("Backend: {strict_choice}").font(.caption).foreground_style(.secondary)
                }

                Separator()

                VStack(alignment: .leading, spacing: 10) {
                    Text("ColorPicker").font(.headline)
                    ColorPicker("Accent color (with opacity)", accent).frame(width: 300)
                    Text("{accent_text}").font(.caption).foreground_style(.secondary)
                    ColorPicker("Opaque tint", opaque)
                        .supports_opacity(false)
                        .frame(width: 300)
                }

                Separator()

                VStack(alignment: .leading, spacing: 10) {
                    Text("DatePicker and DateRangePicker").font(.headline)
                    DatePicker("Start", start).frame(width: 300)
                    DatePicker("Due, not before the start", due, range: move || start.get()..)
                        .frame(width: 300)
                    DateRangePicker("Stay", stay, range: Date::today()..).frame(width: 300)
                    HStack(alignment: .top, spacing: 32) {
                        DatePicker(start).style(CalendarDatePickerStyle)
                        DateRangePicker(stay).style(CalendarDatePickerStyle)
                    }
                }
            }
            .padding(20)
        }
    }
}

#[component]
fn TableTab() -> impl IntoView {
    let kinds = ["Rust", "WGSL", "TOML", "Markdown", "JSON"];
    let rows: Vec<FileRow> = (1..=200)
        .map(|i| {
            let kind = kinds[i % kinds.len()];
            let ext = match kind {
                "Rust" => "rs",
                "WGSL" => "wgsl",
                "TOML" => "toml",
                "Markdown" => "md",
                _ => "json",
            };
            let bytes = ((i as u64 * 1739) % 48_000) + 512;
            let size_label = if bytes >= 1024 {
                format!("{:.1} KB", bytes as f64 / 1024.0)
            } else {
                format!("{bytes} B")
            };
            FileRow {
                id: i,
                name: format!("module_{i:03}.{ext}"),
                kind: kind.to_string(),
                bytes,
                size_label,
            }
        })
        .collect();

    let selected: State<Option<usize>> = State::new(None);
    let sort: State<Option<TableSort>> = State::new(Some(TableSort {
        column: 0,
        order: SortOrder::Ascending,
    }));
    let status = Computed::new(move || {
        match selected.get() {
        Some(id) => format!("Selected row #{id} (200 virtualized rows; click headers to sort, drag dividers to resize)"),
        None => "Click a row to select, click headers to sort, or drag column dividers to resize (200 virtualized rows).".to_string(),
    }
    });

    elg! {
        VStack(alignment: .leading, spacing: 12) {
            Text("Virtualized Table").font(.headline)
            Text("{status}").font(.caption).foreground_style(.secondary)

            Table(rows, |r: &FileRow| r.id, sort: sort, selection: selected, row_height: 30) {
                TableColumn("Name", |r: &FileRow| Text(r.name.clone()))
                    .min_width(120)
                    .sort_by(|a, b| a.name.cmp(&b.name))
                TableColumn("Kind", |r: &FileRow| Text(r.kind.clone()).foreground_style(.secondary))
                    .width(110)
                    .sort_by(|a, b| a.kind.cmp(&b.kind))
                TableColumn("Size", |r: &FileRow| Text(r.size_label.clone()).foreground_style(.secondary))
                    .width(100)
                    .alignment(.trailing)
                    .sort_by(|a, b| a.bytes.cmp(&b.bytes))
            }
        }
        .padding(20)
    }
}

#[component]
fn CoreElementsDemo() -> impl IntoView {
    let tab = State::new(DemoTab::Controls);
    let placement = State::new(TabPlacement::Top);

    elg! {
        VStack(spacing: 0) {
            HStack(spacing: 12) {
                Text("Core Elements").font(.headline)
                Spacer()
                Text("Tab bar:").font(.caption).foreground_style(.secondary)
                Picker(placement, [
                    (TabPlacement::Top, "Top"),
                    (TabPlacement::Bottom, "Bottom"),
                    (TabPlacement::Leading, "Leading"),
                    (TabPlacement::Trailing, "Trailing"),
                ])
                .frame(width: 280)
            }
            .padding(12)
            .background(.surface)

            Separator()

            match placement.get() {
                pos => TabView(tab, placement: pos) {
                    Tab(DemoTab::Controls, "Controls") {
                        ControlsTab()
                    }
                    Tab(DemoTab::Pickers, "Pickers & Ranges") {
                        PickersTab()
                    }
                    Tab(DemoTab::Table, "Table") {
                        TableTab()
                    }
                    Tab(DemoTab::Flow, "Flow Layouts") {
                        FlowTab()
                    }
                    Tab(DemoTab::Modals, "Modals") {
                        ModalsTab()
                    }
                },
            }
        }
        .background(.background)
    }
}

fn main() -> Result<std::process::ExitCode, Error> {
    let app = App::new();

    app.window(
        WindowDesc::new("Elegance Core Elements").size(760, 620),
        CoreElementsDemo,
    );
    app.run()
}
