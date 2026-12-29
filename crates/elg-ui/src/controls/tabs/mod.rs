//! Tabs: a bar of tabs ([`TabBar`]) over a selection, whose tabs ([`TabItem`]) hold any views, and a view of the bar
//! together with the content of the tab that is selected ([`TabView`]).

mod bar;
mod item;
mod pages;
mod style;

pub use bar::TabBar;
pub use item::{Tab, TabItem};
pub use style::{
    AnyTabStyle, CardTabStyle, PillTabStyle, TabBarConfiguration, TabConfiguration, TabStyle,
    TabStyleKey, UnderlineTabStyle,
};

use crate::controls::button::IntoLabel;
use crate::controls::control::IntoBinding;
use crate::environment::prop::Number;
use crate::ext::{BasicView, LayoutExt, StyleExt};
use crate::graphics::shapes::{Rectangle, ShapeExt};
use crate::layout::modifiers::FlexibleFrameOptions;
use crate::router::RouteTarget;
use crate::scroll::ScrollFit;
use crate::stacks::{HStack, VStack};
use crate::styles::theme::ThemeColor;
use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use bar::{Bar, TabSelection, bar_view};
use elg_geometry::{Alignment, HorizontalAlignment, VerticalAlignment};
use elg_reactive::{Binding, untrack};
use pages::pages_view;
use std::any::Any;
use std::rc::Rc;

/// The gap between the tabs of a bar that says no other.
const DEFAULT_TAB_SPACING: f32 = 2.0;

/// Which side of the content the tab bar is placed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabPlacement {
    #[default]
    Top,
    Bottom,
    Leading,
    Trailing,
}

impl TabPlacement {
    /// Whether tabs are laid out side-by-side in a horizontal bar.
    pub fn is_horizontal(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
}

/// The value that a tab stands for, whatever its type is.
#[derive(Clone)]
pub(super) struct TabValue {
    value: Rc<dyn Any>,
    eq: fn(&dyn Any, &dyn Any) -> bool,
}

impl TabValue {
    pub(super) fn new<T: PartialEq + 'static>(value: T) -> Self {
        Self {
            value: Rc::new(value),
            eq: |a, b| match (a.downcast_ref::<T>(), b.downcast_ref::<T>()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        }
    }

    pub(super) fn downcast<T: 'static>(&self) -> Option<&T> {
        self.value.downcast_ref::<T>()
    }
}

impl PartialEq for TabValue {
    fn eq(&self, other: &Self) -> bool {
        (self.eq)(self.value.as_ref(), other.value.as_ref())
    }
}

/// What selecting a tab does, and so what says that it is selected.
#[derive(Clone)]
pub(super) enum TabTarget {
    /// Sets the selection of the bar.
    Value(TabValue),
    /// Goes to a route of the router that the bar is in.
    Route(RouteTarget),
}

impl TabTarget {
    /// What tells the tab from the others of its bar.
    fn key(&self) -> TabValue {
        match self {
            Self::Value(value) => value.clone(),
            Self::Route(target) => TabValue::new(target.url.clone()),
        }
    }
}

/// A [`TabBar`] with the content of the tab that is selected, which is the only one that is mounted.
///
/// Its block holds [`Tab`]s, by themselves or from a `ForEach`; what else is in it goes into the bar among them. For a
/// bar that is not beside what it selects, or a look that puts them together in another way, use a [`TabBar`] and show
/// the content yourself.
pub struct TabView<T: 'static> {
    selection: Binding<T>,
    placement: TabPlacement,
    spacing: f32,
    fit: ScrollFit,
    items: Vec<View>,
    style: Option<AnyTabStyle>,
}

#[crate::dot_helpers]
impl<T: PartialEq + Clone + 'static> TabView<T> {
    pub fn new(selection: impl IntoBinding<T>) -> Self {
        Self {
            selection: selection.into_binding(),
            placement: TabPlacement::Top,
            spacing: DEFAULT_TAB_SPACING,
            fit: ScrollFit::Fill,
            items: Vec::new(),
            style: None,
        }
    }

    /// Sets which side of the content the tab bar is placed on.
    pub fn placement(mut self, placement: impl Into<TabPlacement>) -> Self {
        self.placement = placement.into();

        self
    }

    /// The gap between what is in the bar.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.spacing = spacing.to_f32();

        self
    }

    /// How the bar and what is in it share the room along it. By default ([`ScrollFit::Fill`]) it is as long as the
    /// side of the content that it is on; with [`ScrollFit::Hug`] it is only as long as what is in it.
    pub fn fit(mut self, fit: impl Into<ScrollFit>) -> Self {
        self.fit = fit.into();

        self
    }

    /// Appends a tab with `value`, `label`, and `content`.
    pub fn tab(mut self, value: T, label: impl IntoLabel, content: impl IntoView) -> Self {
        self.items
            .push(Tab::new(value, label).content(content).into_view());

        self
    }

    /// Appends the views of the bar: [`Tab`]s, lists of them, and any other views to go among them.
    pub fn tabs(mut self, views: impl IntoIterator<Item = View>) -> Self {
        self.items.extend(views);

        self
    }

    /// Overrides the style of the tabs and their bar.
    pub fn style(mut self, style: impl TabStyle) -> Self {
        self.style = Some(AnyTabStyle::new(style));

        self
    }
}

impl<T: PartialEq + Clone + 'static> IntoView for TabView<T> {
    fn into_view(self) -> View {
        View::new(TabViewNode {
            selection: TabSelection::of(self.selection),
            placement: self.placement,
            spacing: self.spacing,
            fit: self.fit,
            items: self.items,
            style: self.style,
        })
    }
}

impl<T: PartialEq + Clone + 'static> BasicView for TabView<T> {}

struct TabViewNode {
    selection: TabSelection,
    placement: TabPlacement,
    spacing: f32,
    fit: ScrollFit,
    items: Vec<View>,
    style: Option<AnyTabStyle>,
}

impl ViewNode for TabViewNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<TabStyleKey>()));
        let bar = Bar::new(
            Some(self.selection.clone()),
            self.placement,
            self.spacing,
            style,
            true,
            context.environment(),
        );
        let id = arranged(&bar, self.items.clone(), self.fit).lower(context);

        context.tree().keep_binding(id, "tab_view", bar);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let same_kind = old
            .as_any()
            .and_then(|old| old.downcast_ref::<TabViewNode>())
            .is_some_and(|old| old.placement == self.placement && old.fit == self.fit);

        if !same_kind {
            return false;
        }

        let Some(bar) = context
            .tree()
            .binding(id, "tab_view")
            .and_then(|bar| bar.downcast::<Bar>().ok())
        else {
            return false;
        };

        bar.update(
            Some(self.selection.clone()),
            &self.items,
            self.spacing,
            context.environment(),
        );

        true
    }
}

/// The bar and the content of its selected tab, side by side as the placement says, with the line that the style may
/// have between them.
fn arranged(bar: &Rc<Bar>, items: Vec<View>, fit: ScrollFit) -> View {
    let placement = bar.placement;
    let strip = bar_view(bar, items, fit);
    let content = pages_view(bar)
        .frame_flexible(
            FlexibleFrameOptions::default()
                .max_width(f32::INFINITY)
                .max_height(f32::INFINITY)
                .alignment(Alignment::TOP_LEADING),
        )
        .clipped();
    let divider = bar.style.0.has_divider().then(|| divider(placement));

    let parts = match placement {
        TabPlacement::Top | TabPlacement::Leading => [Some(strip), divider, Some(content)],
        TabPlacement::Bottom | TabPlacement::Trailing => [Some(content), divider, Some(strip)],
    };
    let parts = parts.into_iter().flatten();

    if placement.is_horizontal() {
        VStack::new()
            .alignment(HorizontalAlignment::Leading)
            .spacing(0.0)
            .children(parts)
            .into_view()
    } else {
        HStack::new()
            .alignment(VerticalAlignment::Top)
            .spacing(0.0)
            .children(parts)
            .into_view()
    }
}

/// A hairline along a bar.
fn divider(placement: TabPlacement) -> View {
    let line = FlexibleFrameOptions::default();
    let line = if placement.is_horizontal() {
        line.max_width(f32::INFINITY)
            .min_height(1.0)
            .max_height(1.0)
    } else {
        line.min_width(1.0).max_width(1.0).max_height(f32::INFINITY)
    };

    Rectangle.fill(ThemeColor::Outline).frame_flexible(line)
}
