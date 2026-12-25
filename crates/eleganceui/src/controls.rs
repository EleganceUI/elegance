//! The controls, shapes and menus as elements of `elg!`: `Toggle("Wi-Fi", wifi)`, `Slider(volume)`,
//! `TextField("Name", name)`, `Image("star")` and the rest, made from their positional arguments.

use crate::dsl::{ElgChildren, ElgNew, single};
use crate::images::IntoImage;
use elg_animation::{KeyframeProperty, KeyframeTimeline};
use elg_core::throw_usage;
use elg_geometry::{Axis, HorizontalAlignment, VerticalAlignment};
use elg_media::{Camera, VideoFeed, VideoPlayer};
use elg_paint::Color;
use elg_reactive::{Binding, State};
use elg_ui::GpuImageView;
use elg_ui::GraphicsContext;
use elg_ui::{
    CameraView, Capsule, Checkbox, Circle, ColorPicker, ComboBox, CubicKeyframe, DisclosureGroup,
    Grid, GridItem, GridRow, HGrid, HSplitView, Image, IntoBinding, IntoItemKey, IntoLabel,
    IntoProp, IntoView, KeyframeTrack, Label, LazyHStack, LazyVStack, LinearKeyframe, Link, Menu,
    MenuBarView, MenuButton, MenuItem, MoveKeyframe, NavigationSplitView, NavigationStack, Number,
    NumberInput, Picker, Progress, RangeSlider, ScrollView, Separator, Slider, SpringKeyframe,
    StackSeparators, Stepper, Submenu, Tab, TabView, Table, TableColumn, TextArea, TextField,
    Toggle, VGrid, VSplitView, VideoControls, VideoFeedView, VideoView, View, WindowControls,
    canvas, keyframe_tracks_from_views,
};
use std::ops::RangeInclusive;

/// `WindowControls()` of the DSL: the buttons of a custom title bar, with the options of the
/// builder (`WindowControls::new().minimize(false)`) where they are wanted.
impl ElgNew<()> for WindowControls {
    type Out = WindowControls;

    fn elg_new((): ()) -> WindowControls {
        WindowControls::new()
    }
}

/// `MenuBarView()` of the DSL: the menu bar of the app, at the place that it is given.
impl ElgNew<()> for MenuBarView {
    type Out = MenuBarView;

    fn elg_new((): ()) -> MenuBarView {
        MenuBarView::new()
    }
}

impl ElgNew<()> for Capsule {
    type Out = Capsule;

    fn elg_new((): ()) -> Capsule {
        Capsule
    }
}

impl ElgNew<()> for Circle {
    type Out = Circle;

    fn elg_new((): ()) -> Circle {
        Circle
    }
}

/// `Canvas { |context| ... }` of the DSL: a view that draws with a closure.
pub struct Canvas {
    _private: (),
}

impl<F: Fn(&mut GraphicsContext) + 'static> ElgNew<(F,)> for Canvas {
    type Out = View;

    fn elg_new((draw,): (F,)) -> View {
        canvas(draw)
    }
}

impl<L: IntoLabel, B: IntoBinding<bool>> ElgNew<(L, B)> for Toggle {
    type Out = Toggle;

    fn elg_new((label, is_on): (L, B)) -> Toggle {
        Toggle::new(label, is_on)
    }
}

impl<B: IntoBinding<bool>> ElgNew<(B,)> for Toggle {
    type Out = Toggle;

    fn elg_new((is_on,): (B,)) -> Toggle {
        Toggle::unlabeled(is_on)
    }
}

impl<L: IntoLabel, B: IntoBinding<bool>> ElgNew<(L, B)> for Checkbox {
    type Out = Checkbox;

    fn elg_new((label, is_checked): (L, B)) -> Checkbox {
        Checkbox::new(label, is_checked)
    }
}

impl<B: IntoBinding<bool>> ElgNew<(B,)> for Checkbox {
    type Out = Checkbox;

    fn elg_new((is_checked,): (B,)) -> Checkbox {
        Checkbox::unlabeled(is_checked)
    }
}

impl<B: IntoBinding<f32>> ElgNew<(B,)> for Slider {
    type Out = Slider;

    fn elg_new((value,): (B,)) -> Slider {
        Slider::new(value)
    }
}

impl ElgNew<()> for Progress {
    type Out = Progress;

    fn elg_new((): ()) -> Progress {
        Progress::indeterminate()
    }
}

impl<P: IntoProp<f32>> ElgNew<(P,)> for Progress {
    type Out = Progress;

    fn elg_new((fraction,): (P,)) -> Progress {
        Progress::new(fraction)
    }
}

impl<T, B, I, S> ElgNew<(B, I)> for Picker<T>
where
    T: PartialEq + Clone + 'static,
    B: IntoBinding<T>,
    I: IntoIterator<Item = (T, S)>,
    S: Into<String>,
{
    type Out = Picker<T>;

    fn elg_new((selection, options): (B, I)) -> Picker<T> {
        Picker::new(selection, options)
    }
}

impl ElgNew<()> for ScrollView {
    type Out = ScrollView;

    fn elg_new((): ()) -> ScrollView {
        ScrollView::new(View::empty())
    }
}

impl<V: IntoView> ElgNew<(V,)> for ScrollView {
    type Out = ScrollView;

    fn elg_new((content,): (V,)) -> ScrollView {
        ScrollView::new(content)
    }
}

/// What the block of a `ScrollView` makes is its content: the view itself, or a column of several.
impl ElgChildren for ScrollView {
    type Out = ScrollView;

    fn elg_children(self, children: Vec<View>) -> ScrollView {
        self.content(single(children))
    }
}

impl ElgNew<()> for Separator {
    type Out = Separator;

    fn elg_new((): ()) -> Separator {
        Separator::horizontal()
    }
}

impl<A: Into<Axis>> ElgNew<(A,)> for Separator {
    type Out = Separator;

    fn elg_new((axis,): (A,)) -> Separator {
        match axis.into() {
            Axis::Horizontal => Separator::horizontal(),
            Axis::Vertical => Separator::vertical(),
        }
    }
}

/// `Image("star")`, `Image(asset!("logo.png"))`, `Image(path)`: the picture of anything that is one
/// (see [`IntoImage`]).
impl<I: IntoImage> ElgNew<(I,)> for Image {
    type Out = Image;

    fn elg_new((source,): (I,)) -> Image {
        source.into_image()
    }
}

impl<S: IntoProp<String>, I: IntoImage> ElgNew<(S, I)> for Label {
    type Out = Label;

    fn elg_new((title, icon): (S, I)) -> Label {
        Label::new(title, icon.into_image())
    }
}

impl<P: IntoProp<String>, B: IntoBinding<String>> ElgNew<(P, B)> for TextField {
    type Out = TextField;

    fn elg_new((placeholder, text): (P, B)) -> TextField {
        TextField::new(placeholder, text)
    }
}

impl<P: IntoProp<String>, B: IntoBinding<String>> ElgNew<(P, B)> for TextArea {
    type Out = TextArea;

    fn elg_new((placeholder, text): (P, B)) -> TextArea {
        TextArea::new(placeholder, text)
    }
}

impl<S: IntoProp<String>, F: FnMut() + 'static> ElgNew<(S, F)> for MenuItem {
    type Out = MenuItem;

    fn elg_new((title, action): (S, F)) -> MenuItem {
        MenuItem::new(title, action)
    }
}

impl<S: IntoProp<String>, V: IntoView, F: Fn() -> V + 'static> ElgNew<(S, F)> for Submenu {
    type Out = Submenu;

    fn elg_new((title, menu): (S, F)) -> Submenu {
        Submenu::new(title, move || menu().into_view())
    }
}

impl ElgNew<()> for Menu {
    type Out = Menu;

    fn elg_new((): ()) -> Menu {
        Menu::new()
    }
}

impl ElgChildren for Menu {
    type Out = Menu;

    fn elg_children(self, children: Vec<View>) -> Menu {
        self.children(children)
    }
}

impl<L: IntoLabel, V: IntoView, F: Fn() -> V + 'static> ElgNew<(L, F)> for MenuButton {
    type Out = MenuButton;

    fn elg_new((label, menu): (L, F)) -> MenuButton {
        MenuButton::new(label, move || menu().into_view())
    }
}

macro_rules! split_views {
    ($($split:ident),*) => {$(
        impl ElgNew<()> for $split {
            type Out = $split;

            fn elg_new((): ()) -> $split {
                $split::new()
            }
        }

        /// The views of the block are the panes, from the first.
        impl ElgChildren for $split {
            type Out = $split;

            fn elg_children(self, children: Vec<View>) -> $split {
                children.into_iter().fold(self, |split, pane| split.pane(pane))
            }
        }
    )*};
}

split_views!(HSplitView, VSplitView);

/// `NavigationStack(path, root, destination)` of the DSL: the pages that a path of routes puts on the
/// root.
impl<R, B, V, W, F> ElgNew<(B, V, F)> for NavigationStack<R>
where
    R: Clone + PartialEq + 'static,
    B: IntoBinding<Vec<R>>,
    V: IntoView,
    W: IntoView,
    F: Fn(&R) -> W + 'static,
{
    type Out = NavigationStack<R>;

    fn elg_new((path, root, destination): (B, V, F)) -> NavigationStack<R> {
        NavigationStack::new(path, root, destination)
    }
}

/// `NavigationStack(path, destination: |route| ..) { root }` of the DSL: the root is the view of the
/// block, the destination and the rest are named arguments.
impl<R, B> ElgNew<(B,)> for NavigationStack<R>
where
    R: Clone + PartialEq + 'static,
    B: IntoBinding<Vec<R>>,
{
    type Out = NavigationStack<R>;

    fn elg_new((path,): (B,)) -> NavigationStack<R> {
        NavigationStack::with_path(path)
    }
}

impl<R: Clone + PartialEq + 'static> ElgChildren for NavigationStack<R> {
    type Out = NavigationStack<R>;

    fn elg_children(self, children: Vec<View>) -> NavigationStack<R> {
        self.root(single(children))
    }
}

/// `NavigationSplitView { sidebar detail }`, or with a content column between: the views of the
/// block are its columns, and the named arguments are its builder methods.
impl ElgNew<()> for NavigationSplitView {
    type Out = NavigationSplitView;

    fn elg_new((): ()) -> NavigationSplitView {
        NavigationSplitView::default()
    }
}

impl ElgChildren for NavigationSplitView {
    type Out = NavigationSplitView;

    fn elg_children(self, children: Vec<View>) -> NavigationSplitView {
        self.columns(children)
    }
}

/// `EmptyView()` of the DSL: a view that shows nothing.
pub struct EmptyView {
    _private: (),
}

impl ElgNew<()> for EmptyView {
    type Out = View;

    fn elg_new((): ()) -> View {
        View::empty()
    }
}

/// What a `NumberInput` of the DSL edits: a state or binding of a whole number or one of floating
/// point.
pub trait NumberSource {
    fn into_number_input(self) -> NumberInput;
}

macro_rules! number_sources {
    ($($ty:ty => $make:ident),*) => {$(
        impl NumberSource for State<$ty> {
            fn into_number_input(self) -> NumberInput {
                NumberInput::$make(self)
            }
        }

        impl NumberSource for Binding<$ty> {
            fn into_number_input(self) -> NumberInput {
                NumberInput::$make(self)
            }
        }
    )*};
}

number_sources!(f64 => new, f32 => float, i32 => integer);

impl<S: NumberSource> ElgNew<(S,)> for NumberInput {
    type Out = NumberInput;

    fn elg_new((value,): (S,)) -> NumberInput {
        value.into_number_input()
    }
}

macro_rules! lazy_stacks {
    ($($stack:ident($builder:ident, $alignment:ty)),*) => {$(
        /// `LazyVStack`/`LazyHStack` of the DSL: its block is one `ForEach`.
        #[derive(Default)]
        pub struct $builder {
            spacing: Option<f32>,
            alignment: Option<$alignment>,
            separators: Option<StackSeparators>,
        }

        #[eleganceui_macros::dot_helpers]
        impl $builder {
            /// The space between the items.
            pub fn spacing(mut self, spacing: impl Number) -> Self {
                self.spacing = Some(spacing.to_f32());

                self
            }

            /// Where an item is in the room across the stack.
            pub fn alignment(mut self, alignment: impl Into<$alignment>) -> Self {
                self.alignment = Some(alignment.into());

                self
            }

            /// Lines between the items.
            pub fn separators(mut self, separators: StackSeparators) -> Self {
                self.separators = Some(separators);

                self
            }
        }

        impl ElgNew<()> for $stack {
            type Out = $builder;

            fn elg_new((): ()) -> $builder {
                $builder::default()
            }
        }

        impl ElgChildren for $builder {
            type Out = $stack;

            /// The one view of the block must be a `ForEach`; anything else is a usage error.
            fn elg_children(self, mut children: Vec<View>) -> $stack {
                let list = (children.len() == 1)
                    .then(|| children.remove(0).as_for_each())
                    .flatten();
                let Some(list) = list else {
                    throw_usage(concat!(stringify!($stack), " takes one ForEach as its block"));
                };

                let mut stack = $stack::new(list);

                if let Some(spacing) = self.spacing {
                    stack = stack.spacing(spacing);
                }

                if let Some(alignment) = self.alignment {
                    stack = stack.alignment(alignment);
                }

                if let Some(separators) = self.separators {
                    stack = stack.separators(separators);
                }

                stack
            }
        }
    )*};
}

lazy_stacks!(
    LazyVStack(LazyVStackBuilder, HorizontalAlignment),
    LazyHStack(LazyHStackBuilder, VerticalAlignment)
);

macro_rules! line_grids {
    ($($grid:ident),*) => {$(
        /// `VGrid`/`HGrid` of the DSL: the sizes of the tracks, and the views of the block flow into them.
        impl<I: IntoIterator<Item = GridItem>> ElgNew<(I,)> for $grid {
            type Out = $grid;

            fn elg_new((items,): (I,)) -> $grid {
                $grid::new(items)
            }
        }

        impl ElgChildren for $grid {
            type Out = $grid;

            fn elg_children(self, children: Vec<View>) -> $grid {
                self.children(children)
            }
        }
    )*};
}

line_grids!(VGrid, HGrid);

macro_rules! tables {
    ($($table:ident),*) => {$(
        impl ElgNew<()> for $table {
            type Out = $table;

            fn elg_new((): ()) -> $table {
                $table::new()
            }
        }

        /// The views of the block are the rows of a `Grid` and the cells of a `GridRow`.
        impl ElgChildren for $table {
            type Out = $table;

            fn elg_children(self, children: Vec<View>) -> $table {
                self.children(children)
            }
        }
    )*};
}

tables!(Grid, GridRow);

impl ElgNew<(&Camera,)> for CameraView {
    type Out = CameraView;

    fn elg_new((camera,): (&Camera,)) -> CameraView {
        CameraView::new(camera)
    }
}

impl ElgNew<(Camera,)> for CameraView {
    type Out = CameraView;

    fn elg_new((camera,): (Camera,)) -> CameraView {
        CameraView::new(&camera)
    }
}

impl ElgNew<(&elg_media::GpuImage,)> for GpuImageView {
    type Out = GpuImageView;

    fn elg_new((image,): (&elg_media::GpuImage,)) -> GpuImageView {
        GpuImageView::new(image)
    }
}

impl ElgNew<(&VideoFeed,)> for VideoFeedView {
    type Out = VideoFeedView;

    fn elg_new((feed,): (&VideoFeed,)) -> VideoFeedView {
        VideoFeedView::new(feed)
    }
}

impl ElgNew<(VideoFeed,)> for VideoFeedView {
    type Out = VideoFeedView;

    fn elg_new((feed,): (VideoFeed,)) -> VideoFeedView {
        VideoFeedView::new(&feed)
    }
}

impl ElgNew<(&VideoPlayer,)> for VideoView {
    type Out = VideoView;

    fn elg_new((player,): (&VideoPlayer,)) -> VideoView {
        VideoView::new(player)
    }
}

impl ElgNew<(VideoPlayer,)> for VideoView {
    type Out = VideoView;

    fn elg_new((player,): (VideoPlayer,)) -> VideoView {
        VideoView::new(&player)
    }
}

impl ElgNew<(&VideoPlayer,)> for VideoControls {
    type Out = VideoControls;

    fn elg_new((player,): (&VideoPlayer,)) -> VideoControls {
        VideoControls::new(player)
    }
}

impl ElgNew<(VideoPlayer,)> for VideoControls {
    type Out = VideoControls;

    fn elg_new((player,): (VideoPlayer,)) -> VideoControls {
        VideoControls::new(&player)
    }
}

/// `If(condition, then)` of the DSL: `then` while the condition is true, and nothing while it is not.
impl<C: IntoProp<bool>, T: IntoView> ElgNew<(C, T)> for elg_ui::If {
    type Out = View;

    fn elg_new((condition, then): (C, T)) -> View {
        elg_ui::If::new(condition, then).into_view()
    }
}

/// `If(condition, then, otherwise)` of the DSL.
impl<C: IntoProp<bool>, T: IntoView, E: IntoView> ElgNew<(C, T, E)> for elg_ui::If {
    type Out = View;

    fn elg_new((condition, then, otherwise): (C, T, E)) -> View {
        elg_ui::If::new(condition, then)
            .otherwise(otherwise)
            .into_view()
    }
}

/// `Link(action: ..) { .. }` of the DSL.
impl ElgNew<()> for Link {
    type Out = Link;

    fn elg_new((): ()) -> Link {
        Link::default()
    }
}

impl<L: IntoLabel, F: FnMut() + 'static> ElgNew<(L, F)> for Link {
    type Out = Link;

    fn elg_new((label, action): (L, F)) -> Link {
        Link::new(label, action)
    }
}

impl ElgChildren for Link {
    type Out = Link;

    fn elg_children(self, children: Vec<View>) -> Link {
        self.label(single(children))
    }
}

/// What a `Stepper` of the DSL edits: a state or binding of `f64`, `f32`, or `i32`.
pub trait StepperSource {
    fn into_stepper(self) -> Stepper;
}

macro_rules! stepper_sources {
    ($($ty:ty => $make:ident),*) => {$(
        impl StepperSource for State<$ty> {
            fn into_stepper(self) -> Stepper {
                Stepper::$make(self)
            }
        }

        impl StepperSource for Binding<$ty> {
            fn into_stepper(self) -> Stepper {
                Stepper::$make(self)
            }
        }
    )*};
}

stepper_sources!(f64 => new, f32 => float, i32 => integer);

impl<S: StepperSource> ElgNew<(S,)> for Stepper {
    type Out = Stepper;

    fn elg_new((value,): (S,)) -> Stepper {
        value.into_stepper()
    }
}

impl<L: IntoLabel, S: StepperSource> ElgNew<(L, S)> for Stepper {
    type Out = Stepper;

    fn elg_new((label, value): (L, S)) -> Stepper {
        value.into_stepper().label(label)
    }
}

/// `DisclosureGroup("Title") { ... }` (uncontrolled) of the DSL.
impl<L: IntoLabel> ElgNew<(L,)> for DisclosureGroup {
    type Out = DisclosureGroup;

    fn elg_new((label,): (L,)) -> DisclosureGroup {
        DisclosureGroup::uncontrolled(label)
    }
}

/// `DisclosureGroup("Title", is_expanded) { ... }` (controlled) of the DSL.
impl<L: IntoLabel, B: IntoBinding<bool>> ElgNew<(L, B)> for DisclosureGroup {
    type Out = DisclosureGroup;

    fn elg_new((label, is_expanded): (L, B)) -> DisclosureGroup {
        DisclosureGroup::new(label, is_expanded)
    }
}

impl ElgChildren for DisclosureGroup {
    type Out = DisclosureGroup;

    fn elg_children(self, children: Vec<View>) -> DisclosureGroup {
        self.content(single(children))
    }
}

/// `TabView(selection) { Tab(id, "Label") { ... } }` of the DSL.
impl<T, B> ElgNew<(B,)> for TabView<T>
where
    T: PartialEq + Clone + 'static,
    B: IntoBinding<T>,
{
    type Out = TabView<T>;

    fn elg_new((selection,): (B,)) -> TabView<T> {
        TabView::new(selection)
    }
}

impl<T: PartialEq + Clone + 'static> ElgChildren for TabView<T> {
    type Out = TabView<T>;

    fn elg_children(self, children: Vec<View>) -> TabView<T> {
        self.tabs(children)
    }
}

/// `Tab(value, "Label") { ... }` inside a `TabView`.
impl<T: 'static, L: IntoLabel> ElgNew<(T, L)> for Tab<T> {
    type Out = Tab<T>;

    fn elg_new((value, label): (T, L)) -> Tab<T> {
        Tab::new(value, label)
    }
}

impl<T: 'static> ElgChildren for Tab<T> {
    type Out = Tab<T>;

    fn elg_children(self, children: Vec<View>) -> Tab<T> {
        self.content(single(children))
    }
}

/// What a `RangeSlider` of the DSL edits: a state or binding of `RangeInclusive<f32>` or `(f32, f32)`.
pub trait RangeSliderSource {
    fn into_range_slider(self) -> RangeSlider;
}

impl RangeSliderSource for State<RangeInclusive<f32>> {
    fn into_range_slider(self) -> RangeSlider {
        RangeSlider::new(self)
    }
}

impl RangeSliderSource for Binding<RangeInclusive<f32>> {
    fn into_range_slider(self) -> RangeSlider {
        RangeSlider::new(self)
    }
}

impl RangeSliderSource for State<(f32, f32)> {
    fn into_range_slider(self) -> RangeSlider {
        RangeSlider::tuple(self)
    }
}

impl RangeSliderSource for Binding<(f32, f32)> {
    fn into_range_slider(self) -> RangeSlider {
        RangeSlider::tuple(self)
    }
}

impl<S: RangeSliderSource> ElgNew<(S,)> for RangeSlider {
    type Out = RangeSlider;

    fn elg_new((range,): (S,)) -> RangeSlider {
        range.into_range_slider()
    }
}

/// `ComboBox("Placeholder", value, options)` of the DSL.
impl<P, B, I, S> ElgNew<(P, B, I)> for ComboBox
where
    P: IntoProp<String>,
    B: IntoBinding<String>,
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    type Out = ComboBox;

    fn elg_new((placeholder, value, options): (P, B, I)) -> ComboBox {
        ComboBox::new(placeholder, value, options)
    }
}

/// `ColorPicker(color)` and `ColorPicker("Label", color)` of the DSL.
impl<B: IntoBinding<Color>> ElgNew<(B,)> for ColorPicker {
    type Out = ColorPicker;

    fn elg_new((color,): (B,)) -> ColorPicker {
        ColorPicker::unlabeled(color)
    }
}

impl<L: IntoLabel, B: IntoBinding<Color>> ElgNew<(L, B)> for ColorPicker {
    type Out = ColorPicker;

    fn elg_new((label, color): (L, B)) -> ColorPicker {
        ColorPicker::new(label, color)
    }
}

/// `Table(items, id) { TableColumn(...) }` of the DSL.
impl<T, P, K, F> ElgNew<(P, F)> for Table<T>
where
    T: Clone + PartialEq + 'static,
    P: IntoProp<Vec<T>>,
    K: IntoItemKey,
    F: Fn(&T) -> K + 'static,
{
    type Out = Table<T>;

    fn elg_new((items, id): (P, F)) -> Table<T> {
        Table::new(items, id)
    }
}

impl<T: Clone + PartialEq + 'static> ElgChildren for Table<T> {
    type Out = Table<T>;

    fn elg_children(self, children: Vec<View>) -> Table<T> {
        self.columns(children)
    }
}

/// `TableColumn("Title", |row: &T| ...)` inside a `Table`.
impl<T: 'static, S: Into<String>, V: IntoView, F: Fn(&T) -> V + 'static> ElgNew<(S, F)>
    for TableColumn<T>
{
    type Out = TableColumn<T>;

    fn elg_new((title, cell): (S, F)) -> TableColumn<T> {
        TableColumn::new(title, cell)
    }
}

/// `KeyframeTimeline { KeyframeTrack(.offset_y) { ... } }` of the DSL.
impl ElgNew<()> for KeyframeTimeline {
    type Out = KeyframeTimeline;

    fn elg_new((): ()) -> KeyframeTimeline {
        KeyframeTimeline::new()
    }
}

impl ElgChildren for KeyframeTimeline {
    type Out = KeyframeTimeline;

    fn elg_children(self, children: Vec<View>) -> KeyframeTimeline {
        self.tracks(keyframe_tracks_from_views(children))
    }
}

/// `KeyframeTrack(.offset_y) { LinearKeyframe(...); SpringKeyframe(...) }` inside a
/// `KeyframeTimeline`.
impl<P: Into<KeyframeProperty>> ElgNew<(P,)> for KeyframeTrack {
    type Out = KeyframeTrack;

    fn elg_new((property,): (P,)) -> KeyframeTrack {
        KeyframeTrack::new(property)
    }
}

impl ElgChildren for KeyframeTrack {
    type Out = KeyframeTrack;

    fn elg_children(self, children: Vec<View>) -> KeyframeTrack {
        self.keyframes(children)
    }
}

/// `LinearKeyframe(target, duration: 0.2)` or `LinearKeyframe(target, 0.2)` inside a
/// `KeyframeTrack`.
impl<V: Number> ElgNew<(V,)> for LinearKeyframe {
    type Out = LinearKeyframe;

    fn elg_new((target,): (V,)) -> LinearKeyframe {
        LinearKeyframe::new(target, 0.25)
    }
}

impl<V: Number, D: Number> ElgNew<(V, D)> for LinearKeyframe {
    type Out = LinearKeyframe;

    fn elg_new((target, duration): (V, D)) -> LinearKeyframe {
        LinearKeyframe::new(target, duration)
    }
}

/// `CubicKeyframe(target, duration: 0.3)` or `CubicKeyframe(target, 0.3)` inside a
/// `KeyframeTrack`.
impl<V: Number> ElgNew<(V,)> for CubicKeyframe {
    type Out = CubicKeyframe;

    fn elg_new((target,): (V,)) -> CubicKeyframe {
        CubicKeyframe::new(target, 0.25)
    }
}

impl<V: Number, D: Number> ElgNew<(V, D)> for CubicKeyframe {
    type Out = CubicKeyframe;

    fn elg_new((target, duration): (V, D)) -> CubicKeyframe {
        CubicKeyframe::new(target, duration)
    }
}

/// `SpringKeyframe(target, duration: 0.4, spring: .bouncy)` or `SpringKeyframe(target, 0.4)`
/// inside a `KeyframeTrack`.
impl<V: Number> ElgNew<(V,)> for SpringKeyframe {
    type Out = SpringKeyframe;

    fn elg_new((target,): (V,)) -> SpringKeyframe {
        SpringKeyframe::new(target, 0.4)
    }
}

impl<V: Number, D: Number> ElgNew<(V, D)> for SpringKeyframe {
    type Out = SpringKeyframe;

    fn elg_new((target, duration): (V, D)) -> SpringKeyframe {
        SpringKeyframe::new(target, duration)
    }
}

/// `MoveKeyframe(target)` inside a `KeyframeTrack`.
impl<V: Number> ElgNew<(V,)> for MoveKeyframe {
    type Out = MoveKeyframe;

    fn elg_new((target,): (V,)) -> MoveKeyframe {
        MoveKeyframe::new(target)
    }
}
