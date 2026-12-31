//! One tab of a bar: a control that selects it, around any views, the controls among which keep their presses.

use super::bar::{Bar, BarTab, Page, TabBarKey};
use super::style::{AnyTabStyle, TabConfiguration, TabStyle};
use super::{TabTarget, TabValue};
use crate::accessibility::{AccessRole, AccessibilitySpec, wrap_element};
use crate::controls::button::IntoLabel;
use crate::controls::control::{ControlOptions, PressAction, lower_control_with, update_control};
use crate::environment::EnvironmentValues;
use crate::events::callback;
use crate::ext::BasicView;
use crate::router::{Routable, RouteTarget, UrlPath};
use crate::tree::ElementId;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::throw_usage;
use elg_reactive::{on_scope_end, untrack};
use std::any::Any;
use std::rc::Rc;

/// A tab of a [`TabBar`](super::TabBar) that stands for a value of its selection, or for a route of the router that the
/// bar is in. It holds any views; a button or another control among them takes the presses on it, and the rest of the
/// tab selects it.
///
/// `TabItem(doc.id) { Image(doc.icon) Text(doc.title) Button("×", move || close(doc.id)) }`
///
/// `TabItem(to: AppRoute::Tasks { id }) { Text("Tasks") }`
#[derive(Default)]
pub struct TabItem {
    target: Option<TabTarget>,
    label: View,
    on_close: Option<Rc<dyn Fn()>>,
    style: Option<AnyTabStyle>,
}

#[crate::dot_helpers]
impl TabItem {
    pub fn new<T: PartialEq + 'static>(value: T) -> Self {
        Self {
            target: Some(TabTarget::Value(TabValue::new(value))),
            ..Self::default()
        }
    }

    /// Has the tab go to `route`, as a [`Link`](crate::Link) does: it is selected while the router shows the route or
    /// a page below it, unless another tab of the bar is closer.
    pub fn to<R: Routable>(self, route: R) -> Self {
        self.leading_to(RouteTarget::to_route(route))
    }

    /// Has the tab go to a URL of the router, such as `"/settings?tab=audio"`.
    pub fn path(self, path: impl Into<UrlPath>) -> Self {
        self.leading_to(RouteTarget::to_url(path.into()))
    }

    fn leading_to(mut self, mut target: RouteTarget) -> Self {
        if let Some(TabTarget::Route(before)) = &self.target {
            target.replace = before.replace;
        }

        self.target = Some(TabTarget::Route(target));

        self
    }

    /// Whether a tab that goes to a route takes the place of the current history entry, for Back not to go through
    /// the tabs.
    pub fn replace(mut self, replace: bool) -> Self {
        if let Some(TabTarget::Route(target)) = &mut self.target {
            target.replace = replace;
        }

        self
    }

    /// What the tab shows: a title or any view.
    pub fn label(mut self, label: impl IntoLabel) -> Self {
        self.label = label.into_label();

        self
    }

    /// What closes the tab, for one that can be closed: a middle click on it does it, and Delete while it has focus.
    /// The tab goes away when it is no longer among those of the bar. A style may draw a button for it
    /// ([`TabConfiguration::is_closable`]), as [`CardTabStyle`](super::CardTabStyle) does.
    pub fn on_close(mut self, close: impl FnMut() + 'static) -> Self {
        self.on_close = Some(callback::action(close));

        self
    }

    /// Overrides the style of the bar for this tab.
    pub fn style(mut self, style: impl TabStyle) -> Self {
        self.style = Some(AnyTabStyle::new(style));

        self
    }
}

impl IntoView for TabItem {
    fn into_view(self) -> View {
        View::new(TabItemNode {
            target: self.target,
            label: self.label,
            page: None,
            on_close: self.on_close,
            style: self.style,
        })
    }
}

impl BasicView for TabItem {}

/// A tab of a [`TabView`](super::TabView): a value of its selection, a label, and the content that is shown while it
/// is selected.
pub struct Tab<T: 'static> {
    value: T,
    label: View,
    content: View,
    on_close: Option<Rc<dyn Fn()>>,
    style: Option<AnyTabStyle>,
}

#[crate::dot_helpers]
impl<T: PartialEq + 'static> Tab<T> {
    pub fn new(value: T, label: impl IntoLabel) -> Self {
        Self {
            value,
            label: label.into_label(),
            content: View::empty(),
            on_close: None,
            style: None,
        }
    }

    /// Sets the content shown while this tab is selected.
    pub fn content(mut self, content: impl IntoView) -> Self {
        self.content = content.into_view();

        self
    }

    /// What closes the tab (see [`TabItem::on_close`]).
    pub fn on_close(mut self, close: impl FnMut() + 'static) -> Self {
        self.on_close = Some(callback::action(close));

        self
    }

    /// Overrides the style of the bar for this tab.
    pub fn style(mut self, style: impl TabStyle) -> Self {
        self.style = Some(AnyTabStyle::new(style));

        self
    }
}

impl<T: PartialEq + 'static> IntoView for Tab<T> {
    fn into_view(self) -> View {
        View::new(TabItemNode {
            target: Some(TabTarget::Value(TabValue::new(self.value))),
            label: self.label,
            page: Some(self.content),
            on_close: self.on_close,
            style: self.style,
        })
    }
}

impl<T: PartialEq + 'static> BasicView for Tab<T> {}

pub(super) struct TabItemNode {
    target: Option<TabTarget>,
    label: View,
    /// The content of a [`Tab`].
    page: Option<View>,
    on_close: Option<Rc<dyn Fn()>>,
    style: Option<AnyTabStyle>,
}

/// What a tab keeps with its element, for a view that updates it.
struct Mounted {
    bar: Rc<Bar>,
    tab: Rc<BarTab>,
    label: ViewSlot,
    control: ElementId,
}

impl TabItemNode {
    pub(super) fn key(&self) -> Option<TabValue> {
        self.target.as_ref().map(TabTarget::key)
    }

    /// The bar the tab is in, and what it stands for there. A tab that is in none, or in one that it does not go with, is a
    /// mistake of the app.
    fn place(&self, context: &LowerContext) -> (Rc<Bar>, TabTarget) {
        let Some(bar) = untrack(|| context.environment().get::<TabBarKey>()) else {
            if self.page.is_some() {
                throw_usage("Tab must be placed inside a TabView");
            }

            throw_usage("TabItem must be placed inside a TabBar or a TabView");
        };

        if self.page.is_some() && !bar.shows_pages {
            throw_usage("Tab has content, which a TabBar does not show: use a TabItem");
        }

        let Some(target) = self.target.clone() else {
            throw_usage("a TabItem needs a value, or a route to go to");
        };

        if !bar.takes(&target) {
            throw_usage("the value of a tab must be of the type of the selection of its bar");
        }

        (bar, target)
    }

    fn options(bar: &Rc<Bar>, tab: &Rc<BarTab>, environment: &EnvironmentValues) -> ControlOptions {
        let on_close = tab.on_close.borrow().is_some().then(|| {
            let (bar, tab) = (bar.clone(), tab.clone());

            Rc::new(move || bar.close(&tab)) as Rc<dyn Fn()>
        });

        let on_modified_click = match &*tab.target.borrow() {
            TabTarget::Route(target) => Some(target.open_elsewhere(environment)),
            TabTarget::Value(_) => None,
        };

        ControlOptions {
            on_close,
            on_modified_click,
            holds_controls: true,
            ..ControlOptions::default()
        }
    }

    fn select(bar: &Rc<Bar>, tab: &Rc<BarTab>) -> PressAction {
        let (bar, tab) = (bar.clone(), tab.clone());

        Rc::new(move |_| bar.select(&tab))
    }
}

impl ViewNode for TabItemNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let (bar, target) = self.place(context);
        let tab = Rc::new(BarTab::new(target, self.page.clone()));

        *tab.on_close.borrow_mut() = self.on_close.clone();
        bar.add(tab.clone());

        let (leaving, id) = (bar.clone(), tab.id);

        on_scope_end(move || leaving.remove(id));

        let label = ViewSlot::new(self.label.clone());
        let style = self.style.clone().unwrap_or_else(|| bar.style.clone());
        let control = lower_control_with(
            context,
            "Tab",
            Self::select(&bar, &tab),
            Self::options(&bar, &tab, context.environment()),
            |state| {
                bar.limited(style.0.make_body(TabConfiguration::new(
                    label.view(),
                    state,
                    bar.clone(),
                    tab.clone(),
                )))
            },
        );

        tab.control.set(Some(control));

        let chosen = bar.clone();
        let element = wrap_element(
            context,
            control,
            AccessibilitySpec {
                role: Some(AccessRole::Tab),
                selected: Some(Rc::new(move || chosen.chosen() == Some(id))),
                ..AccessibilitySpec::default()
            },
        );

        context.tree().keep_binding(
            element,
            "tab",
            Rc::new(Mounted {
                bar,
                tab,
                label,
                control,
            }),
        );

        element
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
            .and_then(|old| old.downcast_ref::<TabItemNode>())
            .is_some_and(|old| {
                old.page.is_some() == self.page.is_some()
                    // What a style draws for a tab that can be closed is made once.
                    && old.on_close.is_some() == self.on_close.is_some()
            });
        let Some(mounted) = context
            .tree()
            .binding(id, "tab")
            .and_then(|mounted| mounted.downcast::<Mounted>().ok())
            .filter(|_| same_kind)
        else {
            return false;
        };
        let (bar, tab) = (&mounted.bar, &mounted.tab);
        let Some(target) = self.target.clone().filter(|target| bar.takes(target)) else {
            return false;
        };

        *tab.target.borrow_mut() = target;
        *tab.on_close.borrow_mut() = self.on_close.clone();

        if let Some(view) = self.page.clone() {
            let mut page = tab.page.borrow_mut();
            let revision = page.as_ref().map_or(0, |page| page.revision + 1);

            *page = Some(Page { view, revision });
        }

        let updated = update_control(
            context,
            mounted.control,
            "Tab",
            Self::select(bar, tab),
            Self::options(bar, tab, context.environment()),
        );

        if !updated {
            return false;
        }

        mounted.label.update(&self.label);
        bar.changed();

        true
    }
}
