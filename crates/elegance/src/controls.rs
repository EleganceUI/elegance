//! The controls, shapes and menus as elements of `elg!`: `Toggle("Wi-Fi", wifi)`, `Slider(volume)`,
//! `TextField("Name", name)`, `Image("star")` and the rest, made from their positional arguments.

use crate::dsl::{ElgChildren, ElgNew, single};
use elg_geometry::Axis;
use elg_ui::GraphicsContext;
use elg_ui::{
    Capsule, Checkbox, Circle, Image, IntoBinding, IntoLabel, IntoProp, IntoView, Label, Menu,
    MenuButton, MenuItem, Number, Picker, Progress, ScrollView, Separator, Shape, Slider, Submenu,
    TextArea, TextField, Toggle, View, canvas,
};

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
