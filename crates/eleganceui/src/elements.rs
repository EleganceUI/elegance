//! The views as elements of `elg!`: how each is made from the positional arguments of the DSL, and
//! what its trailing block is.

use crate::dsl::{Children, ChildrenExt, ElgNew, elements};
use elg_ui::{
    Button, GeometryProxy, GeometryReader, Grid, GridRow, HFlow, HStack, IntoLabel, IntoProp,
    IntoView, LayoutAxes, Rectangle, Section, Spacer, Svg, SvgSource, Text, VFlow, VStack, View,
    ViewThatFits, ZStack,
};

elements!(
    Button,
    GeometryReader,
    Grid,
    GridRow,
    HFlow,
    HStack,
    Rectangle,
    Section,
    Spacer,
    Svg,
    Text,
    VFlow,
    VStack,
    ViewThatFits,
    ZStack,
);

#[cfg(feature = "webview")]
elements!(elg_ui::WebView);

impl<S: Into<SvgSource>> ElgNew<(S,)> for Svg {
    fn elg_new((source,): (S,)) -> Svg {
        Svg::new(source)
    }
}

impl<S: IntoProp<String>> ElgNew<(S,)> for Text {
    fn elg_new((content,): (S,)) -> Text {
        Text::new(content)
    }
}

/// `Text { Text("Build ") Link("output", open_log) }`: what is written is the block.
impl ElgNew<()> for Text {
    fn elg_new((): ()) -> Text {
        Text::new("")
    }
}

impl ChildrenExt for Text {
    fn children(self, children: Children) -> Text {
        self.children(children)
    }
}

/// `Button(action: save) { Label("Save", "floppy-disk") }`: the label and the action are named
/// arguments or the block.
impl ElgNew<()> for Button {
    fn elg_new((): ()) -> Button {
        Button::default()
    }
}

impl ChildrenExt for Button {
    fn children(self, children: Children) -> Button {
        self.label(children.into_view())
    }
}

impl<L: IntoLabel, F: FnMut() + 'static> ElgNew<(L, F)> for Button {
    fn elg_new((label, action): (L, F)) -> Button {
        Button::new(label, action)
    }
}

impl ElgNew<()> for Spacer {
    fn elg_new((): ()) -> Spacer {
        Spacer::new()
    }
}

impl ElgNew<()> for Rectangle {
    fn elg_new((): ()) -> Rectangle {
        Rectangle
    }
}

macro_rules! container_views {
    ($($container:ident),*) => {$(
        impl ElgNew<()> for $container {
            fn elg_new((): ()) -> $container {
                $container::new()
            }
        }

        impl ChildrenExt for $container {
            fn children(self, children: Children) -> $container {
                self.children(children)
            }
        }
    )*};
}

container_views!(
    VStack,
    HStack,
    ZStack,
    HFlow,
    VFlow,
    Grid,
    GridRow,
    Section,
    ViewThatFits
);

/// `ViewThatFits(.horizontal) { ... }` of the DSL: constrained to the given axes.
impl<A: Into<LayoutAxes>> ElgNew<(A,)> for ViewThatFits {
    fn elg_new((axes,): (A,)) -> ViewThatFits {
        ViewThatFits::in_axes(axes)
    }
}

/// `GeometryReader { geo in ... }` of the DSL: the block is its content.
impl ElgNew<()> for GeometryReader {
    fn elg_new((): ()) -> GeometryReader {
        GeometryReader::new(|_| View::empty())
    }
}

/// `GeometryReader(|geo| ...)` of the DSL: direct closure form.
impl<F: Fn(GeometryProxy) -> V + 'static, V: IntoView> ElgNew<(F,)> for GeometryReader {
    fn elg_new((content,): (F,)) -> GeometryReader {
        GeometryReader::new(content)
    }
}

#[cfg(feature = "webview")]
impl<F: Fn() -> String + 'static> elg_ui::IntoWebViewSource for crate::dsl::Interpolated<F> {
    fn into_webview_source(self) -> elg_ui::Prop<elg_ui::WebViewSource> {
        elg_ui::Prop::from_fn(move || elg_ui::WebViewSource::Url((self.0)()))
    }
}

#[cfg(feature = "webview")]
impl<S: elg_ui::IntoWebViewSource> ElgNew<(S,)> for elg_ui::WebView {
    fn elg_new((source,): (S,)) -> elg_ui::WebView {
        elg_ui::WebView::new(source)
    }
}

#[cfg(feature = "webview")]
impl ElgNew<()> for elg_ui::WebView {
    fn elg_new((): ()) -> elg_ui::WebView {
        elg_ui::WebView::blank()
    }
}
