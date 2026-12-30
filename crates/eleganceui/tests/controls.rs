//! The controls, shapes and menus of the DSL are made from their positional arguments.

use eleganceui::prelude::*;
use elg_geometry::{Point, ProposedSize};
use elg_ui::{EnvironmentValues, Mount, TreeRef};

fn size_of(view: View) -> (f32, f32) {
    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(200.0),
        height: Some(300.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let frame = tree.frame(mount.root()).expect("it is placed");

    (frame.width, frame.height)
}

#[test]
fn shapes_are_made_by_name_and_sized_by_their_frames() {
    let view = elg! {
        VStack(spacing: 0) {
            Circle().fill(.accent).frame(30, 30)
            Capsule().fill(.accent).frame(40, 10)
            RoundedRectangle(8).fill(.accent).frame(50, 20)
            Separator()
        }
    };

    // The separator is as wide as it is offered, and the heights are the frames' and its point.
    assert_eq!(size_of(view.into_view()), (200.0, 61.0));
}

#[test]
fn a_separator_takes_its_axis_and_a_scroll_view_takes_its_block() {
    let across = elg! {
        HStack(spacing: 0) {
            Separator(.vertical)
            Rectangle().frame(20, 10)
        }
    };
    let scrolling = elg! {
        ScrollView {
            Rectangle().frame(20, 500)
        }
        .frame(width: 20, height: 100)
    };

    // The line is a point wide and as tall as it is offered.
    assert_eq!(size_of(across.into_view()), (21.0, 300.0));
    assert_eq!(size_of(scrolling.into_view()), (20.0, 100.0));
}

#[test]
fn controls_take_a_label_and_a_binding_or_just_the_binding() {
    let on = State::new(false);
    let volume = State::new(0.5_f32);
    let name = State::new(String::new());
    let choice = State::new(1);
    let view = elg! {
        VStack {
            Toggle("Wi-Fi", on)
            Toggle(on)
            Checkbox("Agree", on)
            Slider(volume)
            Progress()
            Progress(0.25)
            TextField("Name", name)
            TextArea("Notes", name, min_lines: 3)
            Picker(choice, vec![(1, "One"), (2, "Two")])
            Label("Star", Image::system("star"))
            Image("star")
        }
    };

    let (width, height) = size_of(view.into_view());

    assert!(width > 0.0 && height > 0.0, "{width} x {height}");
}

#[test]
fn menus_are_made_of_items_and_open_near_a_view() {
    let open = State::new(false);
    let file = || {
        elg! {
            Menu(max_height: 300) {
                MenuItem("New", || {})
                Submenu("Recent", || elg! { Menu { MenuItem("One", || {}) } })
            }
        }
    };
    let view = elg! {
        HStack {
            Button("File", move || open.toggle()).menu(open, file)
            Text("File").menu(open, file, edge: .top, alignment: .end, style: PlainMenuStyle)
        }
    };

    let _ = view.into_view();
}

#[test]
fn menu_items_and_submenus_accept_custom_views_and_expose_state_keys_in_the_dsl() {
    let count = State::new(2);
    let label_state = State::new(String::from("Live"));
    let saw_destructive = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = saw_destructive.clone();

    let menu = elg! {
        Menu {
            MenuItem("Plain", || {})
            MenuItem("Count {count}", || {})
            MenuItem(label_state, || {})
            MenuItem(Label("Save", "floppy-disk"), || {})
            MenuItem(elg! {
                HStack {
                    Text("Run tests")
                    Spacer()
                    Text("Ctrl+R")
                }
            }, || {})
            MenuItem(action: || {}) {
                HStack {
                    Text("Delete")
                    Spacer()
                    Rectangle()
                        .fill(Prop::from_environment(move |env| {
                            let _ = env.get::<MenuItemHighlightedKey>();
                            seen.set(env.get::<MenuItemDestructiveKey>());

                            ShapeStyle::Color(Color::rgb(1.0, 0.0, 0.0))
                        }))
                        .frame(10, 10)
                }
            }
            .destructive(true)
            Submenu(Label("Recent", "clock"), || elg! { Menu { MenuItem("One", || {}) } })
            Submenu(elg! {
                HStack {
                    Text("Export")
                    Spacer()
                    Text("3")
                }
            }, || elg! { Menu { MenuItem(elg! { Text("JSON") }, || {}) } })
        }
    };

    let (width, height) = size_of(menu.into_view());

    assert!(width >= 200.0 && height > 0.0, "{width} x {height}");
    assert!(saw_destructive.get());

    // The `Submenu(...)` constructor function also accepts any view label.
    let sub = Submenu(Label("Tools", "wrench"), || {
        elg! { Menu { MenuItem("Format", || {}) } }
    });
    let _ = sub.into_view();
}

#[test]
fn split_views_take_their_panes_from_the_block_and_a_navigation_split_view_its_columns() {
    let panes = elg! {
        HSplitView {
            Rectangle().frame(50, 20)
            Rectangle().frame(50, 20)
        }
    };

    // The panes share what is offered, which a split view takes whole.
    assert_eq!(size_of(panes.into_view()), (200.0, 300.0));

    let width = State::new(Some(80.0));
    let shown = State::new(true);
    let sized = elg! {
        HSplitView {
            Rectangle().frame(50, 20).pane_size(width, min: 40, max: 120).pane_visible(shown)
            Rectangle().frame(50, 20)
        }
    };

    assert_eq!(size_of(sized.into_view()), (200.0, 300.0));
}

#[test]
fn lazy_stacks_take_a_for_each_as_their_block_and_options_by_name() {
    let items = State::new(vec![1, 2, 3]);
    let view = elg! {
        ScrollView {
            LazyVStack(spacing: 4, alignment: .leading) {
                ForEach(items, id: |item| *item) { _item in
                    Rectangle().frame(20, 10)
                }
            }
        }
        .frame(width: 100, height: 100)
    };

    assert_eq!(size_of(view.into_view()), (100.0, 100.0));

    let made = std::panic::catch_unwind(|| {
        let _ = elg! {
            LazyHStack {
                Rectangle().frame(20, 10)
            }
        };
    });

    assert!(
        made.expect_err("a stack of one view that is not a list")
            .downcast_ref::<elg_core::Error>()
            .is_some()
    );
}

#[test]
fn number_inputs_take_a_state_or_binding_of_any_number_and_empty_views_show_nothing() {
    let float = State::new(1.5_f32);
    let whole = State::new(3);
    let wide = State::new(2.5_f64);
    let view = elg! {
        VStack(spacing: 0) {
            NumberInput(float)
            NumberInput(whole)
            NumberInput(wide)
            EmptyView()
        }
    };

    let (width, height) = size_of(view.into_view());

    assert!(width > 0.0 && height > 0.0);
}

#[test]
fn leading_dot_names_reach_blend_modes_pointer_shapes_keys_and_strokes() {
    let view = elg! {
        Rectangle()
            .frame(30, 30)
            .blend_mode(.multiply)
            .pointer_style(.crosshair)
            .accessibility_role(.button)
            .on_key_press(.enter, || {})
            .on_key_press(.a, || {})
            .on_key_press(.f5, || {})
            .on_key_press(.digit3, || {})
            .on_key_press(.slash, || {})
    };

    assert_eq!(size_of(view.into_view()), (30.0, 30.0));
}

#[test]
fn grids_and_tables_are_made_of_their_blocks_and_take_their_cells_by_name() {
    let items = State::new(vec![1, 2, 3]);
    let flowing = elg! {
        VGrid([GridItem::fixed(20), GridItem::fixed(20)], spacing: 4, alignment: .top_leading) {
            ForEach(items, id: |item| *item) { _item in
                Rectangle().frame(20, 10)
            }
        }
    };

    // Two columns of 20 with 4 between, and two lines of 10 with 4 between.
    assert_eq!(size_of(flowing.into_view()), (44.0, 24.0));

    let table = elg! {
        Grid(alignment: .leading, horizontal_spacing: 10, vertical_spacing: 2) {
            GridRow {
                Rectangle().frame(30, 10)
                Rectangle().frame(20, 10).grid_column_alignment(.trailing)
            }
            Rectangle().frame(100, 4)
            GridRow(alignment: .bottom) {
                Rectangle().frame(10, 20).grid_cell_columns(2)
            }
        }
    };

    // Columns of 30 and 20 with 10 between make it 60 wide, and the view across the whole width
    // does not widen it; rows of 10, 4 and 20 with 2 between make it 38 high.
    assert_eq!(size_of(table.into_view()), (60.0, 38.0));
}

#[test]
fn the_sizes_of_grid_tracks_take_whole_numbers_and_are_changed_by_name() {
    let adaptive = GridItem::adaptive(150).maximum(200).spacing(12);
    let flexible = GridItem::flexible().minimum(30);
    let fixed = GridItem::fixed(40).alignment(Alignment::TRAILING);

    assert_eq!(
        (adaptive.minimum, adaptive.maximum, adaptive.spacing),
        (150.0, 200.0, Some(12.0))
    );
    assert_eq!((flexible.minimum, flexible.maximum), (30.0, f32::INFINITY));
    assert_eq!(
        (fixed.minimum, fixed.alignment),
        (40.0, Some(Alignment::TRAILING))
    );
}

#[test]
fn window_controls_are_made_by_name_and_are_nothing_outside_a_window_with_no_title_bar() {
    let view = elg! {
        HStack(spacing: 0) {
            WindowControls()
        }
    };

    // The window here has the frame of the system, which has its own controls.
    assert_eq!(size_of(view.into_view()), (0.0, 0.0));
}

#[test]
fn the_menu_bar_of_the_app_is_placed_by_name() {
    let bar = || {
        elg! {
            HStack(spacing: 0) {
                MenuBarView()
            }
        }
        .into_view()
    };
    let menus = MenuBar::new();

    menus.set_standard(false);
    menus.set(vec![
        MenuBarItem::new("File").submenu([MenuBarItem::new("Open").action(|| {})]),
    ]);

    // Outside of an app there is none, and with one it has its place.
    assert_eq!(size_of(bar()), (0.0, 0.0));
    assert_ne!(
        size_of(bar().environment::<MenuBarKey>(Some(menus))),
        (0.0, 0.0)
    );
}

#[test]
fn a_text_is_made_of_a_block_of_texts_and_is_as_wide_as_the_text_it_says() {
    let bold = true;
    let styled = elg! {
        Text {
            Text("Hello ")

            if bold {
                Text("world").bold().underline(true)
            }
        }
    };
    let plain_parts = elg! {
        Text("Hel") {
            Text("lo ")
            Text("world")
        }
    };
    let plain = elg! {
        Text("Hello world")
    };
    let (styled, plain_parts, plain) = (
        size_of(styled.into_view()),
        size_of(plain_parts.into_view()),
        size_of(plain.into_view()),
    );

    // Bold is wider.
    assert_eq!(plain_parts, plain);
    assert!(
        styled.0 >= plain.0 && styled.1 == plain.1,
        "{styled:?} {plain:?}"
    );
}

#[test]
fn a_text_holds_links_and_components_and_a_format_puts_components_in_its_text() {
    #[component]
    fn UserPill(user: String) -> impl IntoView {
        elg! {
            Text("@{user}")
                .padding(horizontal: 6)
                .background_in(.surface, Capsule())
        }
    }

    fn mentions(text: &TextFormat) {
        for (at, name) in text.match_indices("@ada") {
            text.replace(
                at..at + name.len(),
                elg! { UserPill(user: "ada".to_owned()) },
            );
        }

        for (at, name) in text.match_indices("now") {
            text.style(at..at + name.len(), |t| t.highlight(ThemeColor::Accent));
        }
    }

    let sentence = elg! {
        Text {
            Text("Build ")
            Text("succeeded").bold().foreground_style(.success)
            Text(" by ")
            UserPill(user: "ada".to_owned())
            Text(". ")
            Link("Inspect output", || {})
        }
        .selectable(true)
    };
    let shown = elg! { Text("Ask @ada now").format(mentions) };
    let edited = elg! { TextArea("Message", State::new(String::new())).format(mentions) };

    let held = |view: View| {
        let tree = TreeRef::new();
        let mount = Mount::new(&tree, &view, EnvironmentValues::new());

        // One element holds the views that are in a text.
        tree.children(mount.root())
            .first()
            .map_or(0, |views| tree.children(*views).len())
    };

    assert_eq!(held(sentence.into_view()), 6);
    // Those of a format are made once the text is laid out.
    assert_eq!(held(shown.into_view()), 0);
    size_of(edited.into_view());
}

#[test]
fn core_flow_controls_and_modal_overlays_work_in_the_dsl() {
    #[derive(Clone, Copy, PartialEq)]
    enum Section {
        General,
        Advanced,
    }

    let count = State::new(2i32);
    let expanded = State::new(true);
    let tab = State::new(Section::General);
    let choice = State::new(0i32);
    let show_sheet = State::new(false);
    let show_alert = State::new(false);

    let view = elg! {
        VStack(spacing: 8) {
            HFlow(spacing: 6, line_spacing: 4, alignment: .center, line_alignment: .leading) {
                Rectangle().frame(60, 20)
                Rectangle().frame(60, 20)
                Rectangle().frame(60, 20)
            }
            VFlow(spacing: 4, line_spacing: 4) {
                Rectangle().frame(20, 20)
                Rectangle().frame(20, 20)
            }
            Link("Documentation", move || {})
            Stepper("Copies", count).min(0).max(10)
            Picker(choice, vec![(0, "Fast"), (1, "Quality")])
                .style(RadioPickerStyle::new())
            DisclosureGroup("Details", expanded) {
                Text("Expanded body")
            }
            TabView(tab, placement: .top, fit: .hug, max_tab_width: 200) {
                Tab(Section::General, "General") {
                    Text("General tab")
                }
                Tab(Section::Advanced, "Advanced") {
                    Text("Advanced tab")
                }
                Button("+", move || {})
            }
            TabBar(tab, spacing: 4, placement: .top, fit: .fill, min_tab_width: 60) {
                TabItem(Section::General, on_close: move || {}) {
                    Image("star")
                    Text("General")
                    Button("x", move || {})
                }
                ForEach(vec![Section::Advanced], id: |section| *section as usize) { section in
                    TabItem(*section, label: "Advanced", style: PillTabStyle)
                }
                Spacer()
                Button("+", move || {})
            }
        }
        .sheet(show_sheet, || Text("Sheet body"), width: 420, max_height: 300)
        .alert(show_alert, "Confirm", "Continue?", [AlertAction::cancel("Cancel")])
    };

    let (width, height) = size_of(view.into_view());
    assert!(width > 0.0 && height > 0.0, "({width}, {height})");
}

#[test]
fn range_slider_combo_box_color_picker_and_table_work_in_the_dsl() {
    #[derive(Clone, PartialEq)]
    struct Entry {
        id: usize,
        name: String,
    }

    let interval = State::new(10.0..=90.0_f32);
    let font = State::new(String::from("Inter"));
    let tint = State::new(Color::rgb(0.2, 0.5, 0.9));
    let rows = vec![
        Entry {
            id: 1,
            name: "Alpha".into(),
        },
        Entry {
            id: 2,
            name: "Beta".into(),
        },
    ];

    let view = elg! {
        VStack(spacing: 8) {
            RangeSlider(interval).min(0.0).max(100.0).step(5.0).min_distance(10.0)
            ComboBox("Font", font, ["Inter", "JetBrains Mono"], max_height: 200)
            ColorPicker("Tint", tint)
            Table(rows, |e: &Entry| e.id) {
                TableColumn("Name", |e: &Entry| Text(e.name.clone()))
                    .width(.fill)
                    .max_width(300)
                    .sort_by(|a, b| a.name.cmp(&b.name))
            }
            .frame(height: 120)
        }
    };

    let (width, height) = size_of(view.into_view());
    assert!(width > 0.0 && height > 0.0, "({width}, {height})");
}

#[test]
fn a_date_picker_takes_a_day_or_an_option_of_one_with_a_range_of_days() {
    let start = State::new(Date::today());
    let due = State::new(None::<Date>);
    let view = elg! {
        VStack(alignment: .leading, spacing: 8) {
            DatePicker("Start", start)
            DatePicker("Due", due, range: move || start.get().., first_weekday: .sunday, placeholder: "Never")
            DatePicker(due)
                .range(..=Date::today())
                .format(|date| date.to_string())
                .style(CalendarDatePickerStyle)
            DatePicker("Shown", move || start.get().add_months(1)).disabled(true)
        }
        .control_style(AnyDatePickerStyle::new(DefaultDatePickerStyle))
    };
    let (width, height) = size_of(view.into_view());

    assert!(width > 0.0 && height > 250.0, "({width}, {height})");
}

#[test]
fn a_date_range_picker_takes_a_range_a_pair_or_an_option_of_one() {
    let stay = State::new(None::<std::ops::RangeInclusive<Date>>);
    let sprint = State::new((Date::today(), Date::today().add_days(13)));
    let view = elg! {
        VStack(alignment: .leading, spacing: 8) {
            DateRangePicker("Stay", stay, range: Date::today().., placeholder: "Any time")
            DateRangePicker("Sprint", sprint, first_weekday: .sunday)
                .format(|first, last| format!("{first} to {last}"))
            DateRangePicker(stay).style(CalendarDatePickerStyle)
            DateRangePicker("Shown", move || Some(sprint.get())).disabled(true)
        }
    };
    let (width, height) = size_of(view.into_view());

    assert!(width > 0.0 && height > 250.0, "({width}, {height})");
}

#[test]
fn accessibility_live_region_supports_leading_dot_and_reactive_values_in_elg() {
    let mode = State::new(LiveRegion::Polite);
    let urgent = State::new(false);
    let view = elg! {
        VStack(spacing: 4) {
            Text("Polite status").accessibility_live_region(.polite)
            Text("Urgent alert").accessibility_live_region(.assertive)
            Text("Muted text").accessibility_live_region(.off)
            Text("State live").accessibility_live_region(mode)
            Text("Closure live").accessibility_live_region(move || {
                if urgent.get() {
                    LiveRegion::Assertive
                } else {
                    LiveRegion::Off
                }
            })
        }
    }
    .into_view();

    let tree = TreeRef::new();
    let mount = Mount::new(&tree, &view, EnvironmentValues::new());
    let proposal = ProposedSize {
        width: Some(200.0),
        height: Some(300.0),
    };

    tree.place_settled(mount.root(), Point::default(), proposal);

    let live_of = |label: &str| {
        let access = elg_ui::build_accessibility_tree(
            &tree,
            mount.root(),
            "Test",
            Size::new(200.0, 300.0),
            None,
        );

        access
            .nodes
            .iter()
            .find(|node| node.info.role == AccessRole::Label && node.info.label == label)
            .unwrap_or_else(|| panic!("missing label {label:?}"))
            .info
            .live
    };

    assert_eq!(live_of("Polite status"), Some(LiveRegion::Polite));
    assert_eq!(live_of("Urgent alert"), Some(LiveRegion::Assertive));
    assert_eq!(live_of("Muted text"), Some(LiveRegion::Off));
    assert_eq!(live_of("State live"), Some(LiveRegion::Polite));
    assert_eq!(live_of("Closure live"), Some(LiveRegion::Off));

    mode.set(LiveRegion::Assertive);
    urgent.set(true);

    assert_eq!(live_of("State live"), Some(LiveRegion::Assertive));
    assert_eq!(live_of("Closure live"), Some(LiveRegion::Assertive));
}

#[test]
fn field_driven_selection_works_in_the_dsl() {
    let query = State::new(String::new());
    let chosen = State::new(None::<i32>);
    let items = State::new(vec![1, 2, 3]);
    let controller = SelectionController::new();
    let list_controller = controller.clone();

    let view = elg! {
        VStack(spacing: 4) {
            TextField("Search...", query)
                .selection_controller(controller.clone())
            ScrollView {
                LazyVStack {
                    ForEach(items, id: |item| *item) { item in
                        Text(format!("Item {item}"))
                    }
                }
                .selection_with(chosen, |options| {
                    options
                        .controller(list_controller)
                        .on_activate(|_: &i32| {})
                })
            }
            .frame(height: 100)
        }
    };

    let (width, height) = size_of(view.into_view());
    assert!(width > 0.0 && height > 0.0, "({width}, {height})");
    assert!(!controller.is_attached(), "detached once unmounted");
}

#[test]
fn the_controls_of_numbers_say_no_type() {
    let (count, size, ratio) = (State::new(3), State::new(4_usize), State::new(0.5));
    let (span, pair) = (State::new(2..=8), State::new((0.2_f64, 0.8)));

    let view = elg! {
        VStack(spacing: 8) {
            NumberInput(count, min: 0, max: size)
            NumberInput(size)
            NumberInput(ratio, step: 0.1)
            Stepper(count, min: 0, max: 9)
            Stepper("Size", size, step: 2)
            Slider(count, min: 0, max: 9)
            Slider(ratio)
            Slider(move || count.get() + 1, max: move || size.get())
            RangeSlider(span, max: 10)
            RangeSlider(pair)
        }
    };

    let (width, height) = size_of(view.into_view());

    assert!(width > 0.0 && height > 0.0);
    assert_eq!((count.get(), size.get()), (3, 4));
}
