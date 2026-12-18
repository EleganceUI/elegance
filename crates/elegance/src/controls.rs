//! The controls, shapes and menus as elements of `elg!`: `Toggle("Wi-Fi", wifi)`, `Slider(volume)`,
//! `TextField("Name", name)`, `Image("star")` and the rest, made from their positional arguments.

use crate::dsl::{ElgChildren, ElgNew, single};
use elg_core::throw_usage;
use elg_geometry::{Axis, HorizontalAlignment, VerticalAlignment};
use elg_media::{Camera, VideoFeed, VideoPlayer};
use elg_reactive::{Binding, State};
use elg_ui::GpuImageView;
use elg_ui::GraphicsContext;
use elg_ui::{
    CameraView, Capsule, Checkbox, Circle, Grid, GridItem, GridRow, HGrid, HSplitView, Image,
    IntoBinding, IntoLabel, IntoProp, IntoView, Label, LazyHStack, LazyVStack, Menu, MenuButton,
    MenuItem, NavigationSplitView, NavigationSplitViewOptions, NavigationStack, Number,
    NumberInput, Picker, Progress, ScrollView, Separator, Shape, Slider, StackSeparators, Submenu,
    TextArea, TextField, Toggle, VGrid, VSplitView, VideoControls, VideoFeedView, VideoView, View,
    WindowControls, canvas,
};

/// `WindowControls()` of the DSL: the buttons of a custom title bar, with the options of the
/// builder (`WindowControls::new().minimize(false)`) where they are wanted.
impl ElgNew<()> for WindowControls {
    type Out = WindowControls;

    fn elg_new((): ()) -> WindowControls {
        WindowControls::new()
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

/// `RoundedRectangle(8)` of the DSL: a rectangle with rounded corners, which is a [`Shape`].
pub struct RoundedRectangle;

impl<R: Number> ElgNew<(R,)> for RoundedRectangle {
    type Out = Shape;

    fn elg_new((radius,): (R,)) -> Shape {
        Shape::rounded_rectangle(radius.to_f32())
    }
}

/// `Canvas { |context| ... }` of the DSL: a view that draws with a closure.
pub struct Canvas;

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

/// `Image("star")`: the icon of that name, as [`Image::system`].
impl ElgNew<(&str,)> for Image {
    type Out = Image;

    fn elg_new((name,): (&str,)) -> Image {
        Image::system(name)
    }
}

/// `Image(asset!("logo.png"))`: the picture of a source, as [`Image::source`].
impl ElgNew<(elg_ui::ImageSource,)> for Image {
    type Out = Image;

    fn elg_new((source,): (elg_ui::ImageSource,)) -> Image {
        Image::source(source)
    }
}

impl<S: IntoProp<String>> ElgNew<(S, Image)> for Label {
    type Out = Label;

    fn elg_new((title, icon): (S, Image)) -> Label {
        Label::new(title, icon)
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
                children.into_iter().fold(self, |split, pane| split.child(pane))
            }
        }
    )*};
}

split_views!(HSplitView, VSplitView);

/// `NavigationStack(path, root) { route in ... }` of the DSL: the pages that a path of routes puts on
/// the root.
impl<R, B, V, F> ElgNew<(B, V, F)> for NavigationStack<R>
where
    R: Clone + PartialEq + 'static,
    B: IntoBinding<Vec<R>>,
    V: IntoView,
    F: Fn(&R) -> View + 'static,
{
    type Out = NavigationStack<R>;

    fn elg_new((path, root, destination): (B, V, F)) -> NavigationStack<R> {
        NavigationStack::new(path, root, destination)
    }
}

/// `NavigationSplitView { sidebar detail }`, or with a content column between: the views of the
/// block are its columns.
#[derive(Default)]
pub struct NavigationSplitViewBuilder {
    options: NavigationSplitViewOptions,
}

impl NavigationSplitViewBuilder {
    pub fn options(mut self, options: NavigationSplitViewOptions) -> Self {
        self.options = options;

        self
    }
}

impl ElgNew<()> for NavigationSplitView {
    type Out = NavigationSplitViewBuilder;

    fn elg_new((): ()) -> NavigationSplitViewBuilder {
        NavigationSplitViewBuilder::default()
    }
}

impl ElgChildren for NavigationSplitViewBuilder {
    type Out = View;

    /// Two views are the sidebar and the detail, three are the sidebar, the content and the detail;
    /// any other number is a usage error.
    fn elg_children(self, mut children: Vec<View>) -> View {
        match children.len() {
            2 => {
                let detail = children.remove(1);
                let sidebar = children.remove(0);

                NavigationSplitView::two(sidebar, detail, self.options)
            }
            3 => {
                let detail = children.remove(2);
                let content = children.remove(1);
                let sidebar = children.remove(0);

                NavigationSplitView::three(sidebar, content, detail, self.options)
            }
            other => throw_usage(format!(
                "NavigationSplitView takes two or three views, not {other}"
            )),
        }
    }
}

/// `EmptyView()` of the DSL: a view that shows nothing.
pub struct EmptyView;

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
