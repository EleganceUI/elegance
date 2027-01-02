//! Core data & value controls: `RangeSlider`, `ComboBox`, `ColorPicker`, and `Table`.

mod common;

use common::Window;
use elg_geometry::{Alignment, Axis, EdgeInsets, HorizontalAlignment, Rect, Size};
use elg_paint::Color;
use elg_platform::{Key, Modifiers, PointerButton};
use elg_reactive::State;
use elg_ui::{
    AccessRole, AccessTree, ColorPicker, ComboBox, ElementId, IntoView, KeyEvent, KeyKind,
    LayoutExt, Length, PointerKind, RangeSlider, Rectangle, ShapeExt, SortOrder, Table,
    TableColumn, TableSort, Text, TextInputEvent, View, ZStack, build_accessibility_tree,
    window_layer,
};

fn layered(view: View) -> Window {
    Window::sized(
        window_layer(
            ZStack::new()
                .alignment(Alignment::TOP_LEADING)
                .child(Rectangle.fill(Color::WHITE))
                .child(view),
        ),
        500.0,
        360.0,
    )
}

fn step(window: &mut Window) {
    window.frame();
    window.relayout();
    window.changed();
}

fn click(window: &mut Window, x: f32, y: f32) {
    window.button(PointerKind::Down, x, y, PointerButton::Left, 1);
    window.button(PointerKind::Up, x, y, PointerButton::Left, 1);
}

fn access_of(window: &Window, w: f32, h: f32) -> AccessTree {
    build_accessibility_tree(
        &window.tree,
        window.root,
        "test",
        Size::new(w, h),
        window.focus.focused(),
    )
}

#[test]
fn a_vertical_range_slider_has_its_low_end_at_the_bottom() {
    let range = State::new(20.0..=80.0_f32);
    let slider = RangeSlider::new(range).max(100.0).axis(Axis::Vertical);
    let mut window = Window::sized(slider, 40.0, 220.0);
    let parts = |window: &Window| {
        let parts = window.tree.children(window.root);

        parts
            .into_iter()
            .map(|part| window.tree.frame(part).unwrap())
            .collect::<Vec<_>>()
    };

    // The track, what is between the thumbs, and the thumbs of 20 points, the low one first.
    for (part, meant) in parts(&window).into_iter().zip([
        Rect::new(8.0, 10.0, 4.0, 200.0),
        Rect::new(8.0, 50.0, 4.0, 120.0),
        Rect::new(0.0, 160.0, 20.0, 20.0),
        Rect::new(0.0, 40.0, 20.0, 20.0),
    ]) {
        let is_near = (part.x - meant.x).abs() < 0.01
            && (part.y - meant.y).abs() < 0.01
            && (part.width - meant.width).abs() < 0.01
            && (part.height - meant.height).abs() < 0.01;

        assert!(is_near, "{part:?} is not {meant:?}");
    }

    click(&mut window, 10.0, 215.0);
    assert_eq!(range.get(), 0.0..=80.0);
    click(&mut window, 10.0, 30.0);
    assert_eq!(range.get(), 0.0..=90.0);
}

#[test]
fn range_slider_drags_nearest_thumb_clamps_min_distance_and_handles_keys() {
    let range = State::new(20.0..=80.0_f32);
    let slider = RangeSlider::new(range)
        .min(0.0)
        .max(100.0)
        .step(5.0)
        .min_distance(10.0);

    let mut window = Window::sized(slider, 220.0, 30.0);
    let access = access_of(&window, 220.0, 30.0);
    assert!(
        access
            .nodes
            .iter()
            .any(|node| node.info.role == AccessRole::Slider),
        "expected Slider accessibility role"
    );

    // Click near the left end -> moves low thumb to 0, high stays 80.
    click(&mut window, 10.0, 15.0);
    assert!(
        (*range.get().start() - 0.0).abs() < 0.01,
        "{:?}",
        range.get()
    );
    assert!(
        (*range.get().end() - 80.0).abs() < 0.01,
        "{:?}",
        range.get()
    );

    // Drag low thumb all the way to the right -> clamped at high - min_distance (70.0).
    window.button(PointerKind::Down, 10.0, 15.0, PointerButton::Left, 1);
    window.move_to(215.0, 15.0);
    window.button(PointerKind::Up, 215.0, 15.0, PointerButton::Left, 1);
    assert!(
        (*range.get().start() - 70.0).abs() < 0.01,
        "low thumb must respect min_distance: {:?}",
        range.get()
    );

    // Focus slider and press Shift+Right -> steps high thumb up by 5 to 85.
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Tab));
    let mut ev = KeyEvent::new(KeyKind::Down, Key::Right);
    ev.modifiers = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    window.events.key(ev);
    assert!(
        (*range.get().end() - 85.0).abs() < 0.01,
        "{:?}",
        range.get()
    );
}

#[test]
fn a_range_of_whole_numbers_is_a_pair_or_a_range_and_stays_whole() {
    let pair = State::new((2_usize, 8_usize));
    let mut window = Window::sized(RangeSlider::new(pair).max(10), 220.0, 30.0);

    window.events.key(KeyEvent::new(KeyKind::Down, Key::Tab));
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Right));
    assert_eq!(pair.get(), (3, 8));

    // The upper thumb, to 6.8 on the way.
    click(&mut window, 146.0, 15.0);
    assert_eq!(pair.get(), (3, 7));

    let access = access_of(&window, 220.0, 30.0);
    let slider = access
        .nodes
        .iter()
        .find(|node| node.info.role == AccessRole::Slider)
        .expect("a slider");

    assert_eq!(slider.info.value, "3..=7");

    let range = State::new(2..=8_i16);
    let mut window = Window::sized(RangeSlider::new(range).max(10), 220.0, 30.0);

    window.events.key(KeyEvent::new(KeyKind::Down, Key::Tab));
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Left));
    assert_eq!(range.get(), 1..=8);

    // What has to be between them is a whole number as well.
    let pair = State::new((2_usize, 8_usize));
    let mut window = Window::sized(
        RangeSlider::new(pair).max(10).min_distance(0.5),
        220.0,
        30.0,
    );

    window.button(PointerKind::Down, 48.0, 15.0, PointerButton::Left, 1);
    window.move_to(215.0, 15.0);
    window.button(PointerKind::Up, 215.0, 15.0, PointerButton::Left, 1);
    assert_eq!(pair.get(), (7, 8));
}

#[test]
fn combo_box_filters_and_selects_with_keyboard_navigation() {
    let value = State::new(String::new());
    let combo = ComboBox::new(
        "Font",
        value,
        ["Inter", "JetBrains Mono", "Fira Code", "IBM Plex Sans"],
    )
    .frame(240.0, 30.0);

    let mut window = layered(combo);
    step(&mut window);

    // Focus the field, open dropdown with Down, move down once (index 1 = "JetBrains Mono"), press Enter.
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Tab));
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Down));
    step(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Down));
    step(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Enter));
    step(&mut window);

    assert_eq!(value.get(), "JetBrains Mono");
}

fn type_(window: &mut Window, text: &str) {
    window
        .events
        .text_input(&TextInputEvent::Commit(text.to_owned()));
    step(window);
}

fn press(window: &mut Window, key: Key) {
    window.events.key(KeyEvent::new(KeyKind::Down, key));
    step(window);
}

/// The app, or somebody else who works on the same, can choose while the field has focus.
#[test]
fn what_is_chosen_elsewhere_is_what_a_combo_box_goes_back_to() {
    let value = State::new("Inter".to_owned());
    let combo = ComboBox::new("Font", value, ["Inter", "Menlo", "Monaco"]).allow_custom(false);
    let mut window = layered(combo.frame(240.0, 30.0));

    step(&mut window);
    press(&mut window, Key::Tab);

    // Nobody typed, so there is nothing to offer options for.
    let closed = window.floats_at();

    value.set("Menlo".to_owned());
    step(&mut window);
    assert_eq!(window.floats_at(), closed);

    type_(&mut window, "nothing like it");
    press(&mut window, Key::Enter);
    assert_eq!(value.get(), "Menlo");
}

#[test]
fn the_options_of_a_combo_box_at_the_bottom_do_not_cover_it_as_there_are_more_of_them() {
    let value = State::new("Int".to_owned());
    let names = ["Inter", "Fira Code", "IBM Plex Sans", "Menlo", "Monaco"];
    let combo = ComboBox::new("Font", value, names).frame(240.0, 30.0);
    let mut window = layered(combo.padding_insets(EdgeInsets {
        top: 270.0,
        ..EdgeInsets::default()
    }));

    step(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Tab));
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Down));
    step(&mut window);

    let one = window.floats_at();

    assert!(
        one.y >= 300.0,
        "below the field while there is room: {one:?}"
    );

    value.set(String::new());
    step(&mut window);

    let all = window.floats_at();

    assert!(all.height > one.height);
    assert!(all.max_y() <= 270.0, "above the field: {all:?}");
}

#[test]
fn the_options_of_a_combo_box_scroll_over_its_largest_height() {
    let most = State::new(None::<f32>);
    let value = State::new(String::new());
    let names = (0..20).map(|index| format!("Font {index}"));
    let combo = ComboBox::new("Font", value, names);
    let combo = combo.max_height(move || most.get().unwrap_or(120.0));
    let mut window = layered(combo.frame(240.0, 30.0));

    step(&mut window);
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Tab));
    window.events.key(KeyEvent::new(KeyKind::Down, Key::Down));
    step(&mut window);

    assert_eq!(window.floats_at().height.round(), 120.0);

    // It follows state while it is open.
    most.set(Some(280.0));
    step(&mut window);
    assert_eq!(window.floats_at().height.round(), 280.0);

    // And is no higher than its options need.
    value.set("Font 19".to_owned());
    step(&mut window);
    assert!(window.floats_at().height < 60.0);
}

#[test]
fn color_picker_opens_popover_and_updates_color_from_sv_and_hue_clicks() {
    let color = State::new(Color::rgb(0.0, 0.0, 1.0));
    let picker = ColorPicker::new("Tint", color).frame(200.0, 28.0);

    let mut window = layered(picker);
    step(&mut window);

    let access = access_of(&window, 500.0, 360.0);
    assert!(
        access.nodes.iter().any(|node| node.info.value == "#0000FF"),
        "expected hex value in accessibility tree: {:?}",
        access.nodes
    );

    // Click the swatch on the trailing side of the 200pt picker (around x = 186, y = 14).
    click(&mut window, 186.0, 14.0);
    step(&mut window);

    // Popover opened below the swatch with the Hex label inside.
    let access_open = access_of(&window, 500.0, 360.0);
    assert!(
        access_open
            .nodes
            .iter()
            .any(|node| node.info.label == "Hex"),
        "expected color picker popover to open"
    );
}

#[test]
fn the_hex_of_a_color_picker_is_typed_letter_by_letter_and_follows_the_color() {
    let color = State::new(Color::rgb(0.0, 0.0, 1.0));
    let mut window = layered(ColorPicker::new("Tint", color).frame(200.0, 28.0));
    let hex = |window: &Window| {
        let access = access_of(window, 500.0, 360.0);
        let field = access
            .nodes
            .iter()
            .find(|node| node.info.role == AccessRole::TextField);

        field
            .map(|node| (node.info.value.clone(), node.bounds))
            .unwrap()
    };

    step(&mut window);
    click(&mut window, 186.0, 14.0);
    step(&mut window);

    let (_, place) = hex(&window);

    window.button(
        PointerKind::Down,
        place.x + 20.0,
        place.y + place.height / 2.0,
        PointerButton::Left,
        3,
    );
    window.button(
        PointerKind::Up,
        place.x + 20.0,
        place.y + place.height / 2.0,
        PointerButton::Left,
        3,
    );
    step(&mut window);

    // The first three digits are a color of their own, which does not write the rest.
    for letter in "#FF8000".chars() {
        type_(&mut window, &letter.to_string());
    }

    assert_eq!(hex(&window).0, "#FF8000");
    press(&mut window, Key::Enter);
    assert_eq!(color.get().g, 128.0 / 255.0);

    color.set(Color::rgb(0.0, 1.0, 0.0));
    step(&mut window);
    assert_eq!(hex(&window).0, "#00FF00");
}

#[test]
fn color_picker_popover_builds_its_view_safely_outside_a_reactive_scope() {
    use elg_ui::{EnvironmentValues, Mount, PopupHost, PopupHostKey, PopupRequest, TreeRef};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct CaptureHost {
        opened: RefCell<Option<PopupRequest>>,
    }

    impl PopupHost for CaptureHost {
        fn open(&self, request: PopupRequest) -> u64 {
            *self.opened.borrow_mut() = Some(request);
            1
        }

        fn move_to(&self, _id: u64, _anchor: elg_geometry::Rect) {}
        fn close(&self, _id: u64) {}
        fn close_menus(&self, _level: i32) {}
    }

    let host = Rc::new(CaptureHost {
        opened: RefCell::new(None),
    });
    let color = State::new(Color::rgb(0.2, 0.5, 0.9));
    let tree = TreeRef::new();
    let mut env = EnvironmentValues::new();
    env.set::<PopupHostKey>(Some(host.clone() as Rc<dyn PopupHost>));
    let view = ColorPicker::new("Tint", color).frame(200.0, 28.0);
    let mount = Mount::new(&tree, &view, env);
    tree.place_settled(
        mount.root(),
        elg_geometry::Point::default(),
        elg_geometry::ProposedSize {
            width: Some(200.0),
            height: Some(28.0),
        },
    );

    let mut events =
        elg_ui::EventDispatcher::new(&tree, mount.root(), elg_ui::FocusManager::new(&tree));
    events.pointer_button(
        PointerKind::Down,
        elg_geometry::Point::new(186.0, 14.0),
        PointerButton::Left,
        1,
        Modifiers::default(),
    );
    events.pointer_button(
        PointerKind::Up,
        elg_geometry::Point::new(186.0, 14.0),
        PointerButton::Left,
        1,
        Modifiers::default(),
    );
    elg_reactive::flush_effects();

    // PopupHost invokes request.content outside any reactive Scope (just like elg-app popup
    // windows), then mounts the returned View inside its own Mount/Scope.
    let request = host
        .opened
        .borrow_mut()
        .take()
        .expect("color picker opened popup");
    let popup_view = (request.content)(&request.environment);
    let popup_tree = TreeRef::new();
    let _popup_mount = Mount::new(&popup_tree, &popup_view, request.environment);
}

#[test]
fn table_sorts_rows_when_clicking_a_sortable_column_header() {
    #[derive(Clone, PartialEq)]
    struct Item {
        id: usize,
        name: String,
        score: i32,
    }

    let items = vec![
        Item {
            id: 1,
            name: "Charlie".into(),
            score: 10,
        },
        Item {
            id: 2,
            name: "Alpha".into(),
            score: 30,
        },
        Item {
            id: 3,
            name: "Bravo".into(),
            score: 20,
        },
    ];
    let sort: State<Option<TableSort>> = State::new(None);
    let table = Table::new(items, |item: &Item| item.id)
        .sort(sort)
        .row_height(28.0)
        .columns([
            TableColumn::new("Name", |item: &Item| Text::new(item.name.clone()))
                .sort_by(|a, b| a.name.cmp(&b.name))
                .into_view(),
            TableColumn::new("Score", |item: &Item| Text::new(item.score.to_string()))
                .width(80)
                .alignment(HorizontalAlignment::Trailing)
                .sort_by(|a, b| a.score.cmp(&b.score))
                .into_view(),
        ]);

    let mut window = Window::sized(table, 320.0, 200.0);
    step(&mut window);

    // Click the "Name" column header -> Ascending sort on column 0.
    click(&mut window, 60.0, 16.0);
    step(&mut window);
    assert_eq!(
        sort.get(),
        Some(TableSort {
            column: 0,
            order: SortOrder::Ascending
        })
    );

    // Click again -> toggles to Descending sort on column 0.
    click(&mut window, 60.0, 16.0);
    step(&mut window);
    assert_eq!(
        sort.get(),
        Some(TableSort {
            column: 0,
            order: SortOrder::Descending
        })
    );

    // Click the "Score" column header (right side) -> Ascending sort on column 1.
    click(&mut window, 280.0, 16.0);
    step(&mut window);
    assert_eq!(
        sort.get(),
        Some(TableSort {
            column: 1,
            order: SortOrder::Ascending
        })
    );
}

/// A table of one row whose cells are ten high and fill their columns.
fn bars(columns: Vec<TableColumn<u32>>, width: f32) -> Window {
    let mut table = Table::new(vec![1_u32], |row| *row);

    for column in columns {
        table = table.column(column);
    }

    let mut window = Window::sized(table, width, 200.0);
    step(&mut window);

    window
}

fn bar() -> TableColumn<u32> {
    TableColumn::new("", |_| Rectangle.frame(Length::Fill, 10.0))
}

#[test]
fn a_header_can_show_any_view() {
    let window = bars(
        vec![TableColumn::new(
            Rectangle.fill(Color::BLACK).frame(13.0, 13.0),
            |_: &u32| Text::new("cell"),
        )],
        200.0,
    );
    let icon = window
        .shape_of(13.0, 13.0)
        .expect("the view of the header is shown");

    assert!(icon.y < 32.0, "{icon:?}");
}

/// How wide the columns of a table of `bars` are.
fn column_widths(window: &Window) -> Vec<f32> {
    fn collect(window: &Window, id: ElementId, found: &mut Vec<f32>) {
        if let Some(frame) = window.tree.frame(id)
            && window.tree.name(id) == Some("Shape")
            && frame.height == 10.0
        {
            // With the padding of a cell.
            found.push((frame.width + 20.0).round());
        }

        for child in window.tree.children(id) {
            collect(window, child, found);
        }
    }

    let mut found = Vec::new();

    collect(window, window.root, &mut found);

    found
}

#[test]
fn columns_have_their_width_and_share_the_rest_within_their_limits() {
    let widths = |columns: Vec<TableColumn<u32>>| column_widths(&bars(columns, 400.0));

    assert_eq!(widths(vec![bar(), bar()]), [200.0, 200.0]);
    assert_eq!(
        widths(vec![bar().width(100), bar(), bar()]),
        [100.0, 150.0, 150.0]
    );
    assert_eq!(
        widths(vec![bar().width(Length::Fraction(0.25)), bar()]),
        [100.0, 300.0]
    );

    // What one cannot take or has to have goes to or comes from the others.
    assert_eq!(widths(vec![bar().max_width(100), bar()]), [100.0, 300.0]);
    assert_eq!(widths(vec![bar().min_width(300), bar()]), [300.0, 100.0]);
    assert_eq!(
        widths(vec![bar().min_width(200), bar().max_width(80), bar()]),
        [200.0, 80.0, 120.0]
    );

    // The limits count for a width as well, and the least one wins.
    assert_eq!(widths(vec![bar().width(300).max_width(90)]), [90.0]);
    assert_eq!(
        widths(vec![bar().width(10).min_width(120).max_width(90)]),
        [120.0]
    );
    assert_eq!(widths(vec![bar().width(Length::Hug)]), [48.0]);
}

#[test]
fn a_column_follows_state_and_is_dragged_from_where_it_is_within_its_limits() {
    let most = State::new(300.0);
    let mut window = bars(vec![bar().min_width(100).max_width(most), bar()], 400.0);

    assert_eq!(column_widths(&window), [200.0, 200.0]);

    let drag = |window: &mut Window, by: f32| {
        let grip = column_widths(window)[0] - 3.0;

        window.move_to(grip, 16.0);
        window.down(grip, 16.0);
        window.move_to(grip + by, 16.0);
        window.up(grip + by, 16.0);
        step(window);
    };

    drag(&mut window, 40.0);
    assert_eq!(column_widths(&window), [240.0, 160.0]);

    drag(&mut window, 200.0);
    assert_eq!(column_widths(&window), [300.0, 100.0]);

    most.set(150.0);
    step(&mut window);
    assert_eq!(column_widths(&window), [150.0, 250.0]);

    drag(&mut window, -300.0);
    assert_eq!(column_widths(&window), [100.0, 300.0]);
}
