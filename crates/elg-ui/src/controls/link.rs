//! The link: a clickable label that navigates or opens a destination, announced with the Link
//! accessibility role. A style draws it; the default tints it and underlines on hover.

use crate::accessibility::{AccessRole, AccessibilitySpec, wrap_element};
use crate::controls::button::IntoLabel;
use crate::controls::control::{
    ControlOptions, ControlState, PressAction, lower_control_with, update_control,
};
use crate::environment::prop::Prop;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::PointerStyle;
use crate::events::callback;
use crate::ext::BasicView;
use crate::ext::{EnvironmentExt, LayoutExt, StyleExt, TextExt};
use crate::graphics::shapes::{Rectangle, ShapeExt};
use crate::layout::frame::Length;
use crate::router::{Routable, RouteTarget, RouterKey, UrlPath};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::InTextKey;
use crate::text::typography::UnderlineKey;
use crate::tree::ElementId;
use crate::view::update::ViewSlot;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::Alignment;
use elg_paint::{Color, ShapeStyle, TextDecoration};
use elg_reactive::{State, untrack};
use std::cell::RefCell;
use std::rc::Rc;

/// What a [`LinkStyle`] draws a link from: its label and interaction state. The state reads are
/// tracked, so use them in reactive arguments; the body of a style is made once.
#[derive(Clone)]
pub struct LinkConfiguration {
    label: View,
    state: ControlState,
    active: Rc<dyn Fn() -> bool>,
    url: Rc<dyn Fn() -> Option<String>>,
    in_text: bool,
}

impl LinkConfiguration {
    /// What the link shows.
    pub fn label(&self) -> View {
        self.label.clone()
    }

    /// Pressed, with the pointer still over it.
    pub fn is_pressed(&self) -> bool {
        self.state.pressed.get()
    }

    pub fn is_hovered(&self) -> bool {
        self.state.hovered.get()
    }

    /// False inside `.disabled(true)`.
    pub fn is_enabled(&self) -> bool {
        (self.state.enabled)()
    }

    /// Has keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.state.focused.get()
    }

    /// Whether the enclosing [`Router`](crate::Router) shows where this link leads: the path is the same, and
    /// what the link names of the query and the hash. A [`section`](Link::section) link is active on the pages below
    /// as well. Always `false` for callback links, external URL links, or links outside any router. This is a
    /// tracked reactive read.
    pub fn is_active(&self) -> bool {
        (self.active)()
    }

    /// Whether the link is in a [`Text`](crate::Text), where it is part of what is written. A style that
    /// adds nothing around the [`label`](Self::label) has it flow and wrap with the words around it; one
    /// that does makes the link one piece in its line.
    pub fn is_in_text(&self) -> bool {
        self.in_text
    }

    /// Resolved destination URL of this link (external URL for [`Link::url`], or the router's
    /// external URL including `base_path` / hash prefix for [`Link::to`]). `None` for plain
    /// callback links.
    pub fn url(&self) -> Option<String> {
        (self.url)()
    }
}

/// How a link looks. The link handles the pointer, which is a hand over it while it is enabled, keys and
/// focus itself; the style only draws.
pub trait LinkStyle: 'static {
    /// The appearance of a link, made once for it, where the environment of the link is current.
    fn make_body(&self, link: LinkConfiguration) -> View;
}

crate::environment::define_style_key! {
    any = AnyLinkStyle,
    key = LinkStyleKey,
    trait = LinkStyle,
    name = "elg.link_style",
    default = DefaultLinkStyle,
    any_doc = "A style of links as the environment holds it.",
    key_doc = "The style of the links below, which is read when a link is made.",
}

/// Custom URL opener installed via [`OpenUrlKey`] or [`EnvironmentExt::open_url_handler`](crate::EnvironmentExt::open_url_handler).
pub type OpenUrlHandler = Rc<dyn Fn(&str)>;

/// Environment key overriding how [`Link::url`] opens URLs in a view subtree.
///
/// When `None` (the default), URL links call [`elg_platform::desktop::open_url`].
pub struct OpenUrlKey;

impl EnvironmentKey for OpenUrlKey {
    type Value = Option<OpenUrlHandler>;

    const NAME: &'static str = "elg.open_url";

    fn default_value(_: &EnvironmentValues) -> Option<OpenUrlHandler> {
        None
    }
}

#[derive(Clone)]
enum LinkAction {
    Callback(Rc<dyn Fn()>),
    Url(String),
    Route(RouteTarget),
}

/// A clickable link control: runs an action or opens a URL on click or Space/Enter while focused,
/// and reports [`AccessRole::Link`] to assistive technologies.
pub struct Link {
    label: View,
    action: LinkAction,
    style: Option<AnyLinkStyle>,
}

impl Default for Link {
    fn default() -> Self {
        Self::new(View::empty(), || {})
    }
}

#[crate::dot_helpers]
impl Link {
    pub fn new(label: impl IntoLabel, action: impl FnMut() + 'static) -> Self {
        Self {
            label: label.into_label(),
            action: LinkAction::Callback(callback::action(action)),
            style: None,
        }
    }

    /// Creates a link that opens `url` via the environment's [`OpenUrlKey`] handler, or
    /// [`elg_platform::desktop::open_url`] by default.
    pub fn url(label: impl IntoLabel, url: impl Into<String>) -> Self {
        Self {
            label: label.into_label(),
            action: LinkAction::Url(url.into()),
            style: None,
        }
    }

    /// Creates a router link that navigates to typed `route` via the enclosing
    /// [`Router`](crate::Router), exposing [`LinkConfiguration::is_active`] and the resolved URL
    /// for styling, accessibility, and modifier-click (new tab / new window).
    pub fn to<R: Routable>(label: impl IntoLabel, route: R) -> Self {
        Self {
            label: label.into_label(),
            action: LinkAction::Route(RouteTarget::to_route(route)),
            style: None,
        }
    }

    /// Creates a router link that navigates to an untyped application URL path (for example
    /// `"/settings?tab=audio"`).
    pub fn to_path(label: impl IntoLabel, path: impl Into<UrlPath>) -> Self {
        Self {
            label: label.into_label(),
            action: LinkAction::Route(RouteTarget::to_url(path.into())),
            style: None,
        }
    }

    /// Replaces the label shown by the link.
    pub fn label(mut self, label: impl IntoLabel) -> Self {
        self.label = label.into_label();

        self
    }

    /// Replaces the action run when the link is activated.
    pub fn action(mut self, action: impl FnMut() + 'static) -> Self {
        self.action = LinkAction::Callback(callback::action(action));

        self
    }

    /// Sets a destination URL to open when the link is activated, replacing any previous action.
    pub fn destination(mut self, url: impl Into<String>) -> Self {
        self.action = LinkAction::Url(url.into());

        self
    }

    /// Sets a typed router destination, replacing any previous action.
    pub fn route<R: Routable>(mut self, route: R) -> Self {
        let mut target = RouteTarget::to_route(route);

        if let LinkAction::Route(before) = &self.action {
            target.replace = before.replace;
            target.section = before.section;
        }

        self.action = LinkAction::Route(target);

        self
    }

    /// When `true` on a router link, it is active on the pages below its own as well: a link to `/projects` is on
    /// `/projects/42`. Every page is below `/`.
    pub fn section(mut self, section: bool) -> Self {
        if let LinkAction::Route(target) = &mut self.action {
            target.section = section;
        }

        self
    }

    /// When `true` on a router link, clicking replaces the current history entry instead of
    /// pushing a new one.
    pub fn replace(mut self, replace: bool) -> Self {
        if let LinkAction::Route(target) = &mut self.action {
            target.replace = replace;
        }

        self
    }

    /// Overrides the style of this link.
    pub fn style(mut self, style: impl LinkStyle) -> Self {
        self.style = Some(AnyLinkStyle::new(style));

        self
    }
}

impl IntoView for Link {
    fn into_view(self) -> View {
        View::new(LinkNode {
            label: self.label,
            action: self.action,
            style: self.style,
        })
    }
}

impl BasicView for Link {}

struct LinkNode {
    label: View,
    action: LinkAction,
    style: Option<AnyLinkStyle>,
}

struct LiveLinkState {
    action: RefCell<LinkAction>,
    environment: RefCell<EnvironmentValues>,
    version: State<u64>,
}

impl LiveLinkState {
    fn is_active(&self) -> bool {
        self.version.get();

        let action = self.action.borrow().clone();
        let env = self.environment.borrow().clone();

        match action {
            LinkAction::Route(target) => {
                let nav = untrack(|| env.get::<RouterKey>());

                target.is_active(&nav)
            }
            _ => false,
        }
    }

    fn resolved_url(&self) -> Option<String> {
        self.version.get();

        let action = self.action.borrow().clone();
        let env = self.environment.borrow().clone();

        match action {
            LinkAction::Callback(_) => None,
            LinkAction::Url(url) => Some(url),
            LinkAction::Route(target) => {
                let nav = untrack(|| env.get::<RouterKey>());
                let app_url = target.url.to_string();

                Some(nav.external_url(&app_url))
            }
        }
    }
}

impl LinkNode {
    fn resolved_action(&self, environment: &EnvironmentValues) -> PressAction {
        match &self.action {
            LinkAction::Callback(action) => {
                let action = action.clone();

                Rc::new(move |_| action())
            }
            LinkAction::Url(url) => {
                let url = url.clone();
                let opener = untrack(|| environment.get::<OpenUrlKey>());

                Rc::new(move |_| {
                    if let Some(open) = opener.as_ref() {
                        open(&url);
                    } else if let Err(error) = elg_platform::desktop::open_url(&url) {
                        elg_core::log_warning(&format!("could not open link URL: {error}"));
                    }
                })
            }
            LinkAction::Route(target) => {
                let nav = untrack(|| environment.get::<RouterKey>());
                let target = target.clone();

                Rc::new(move |_| target.go(&nav))
            }
        }
    }

    fn control_options(&self, environment: &EnvironmentValues) -> ControlOptions {
        let on_modified_click = match &self.action {
            LinkAction::Route(target) => Some(target.open_elsewhere(environment)),
            LinkAction::Url(url) => {
                let url = url.clone();
                let opener = untrack(|| environment.get::<OpenUrlKey>());

                Some(Rc::new(move |_: elg_platform::Modifiers| {
                    if let Some(open) = opener.as_ref() {
                        open(&url);
                    } else if let Err(error) = elg_platform::desktop::open_url(&url) {
                        elg_core::log_warning(&format!("could not open link URL: {error}"));
                    }
                }) as Rc<dyn Fn(elg_platform::Modifiers)>)
            }
            LinkAction::Callback(_) => None,
        };

        ControlOptions {
            on_modified_click,
            flows_in_text: true,
            pointer_style: Some(PointerStyle::Pointer),
            ..ControlOptions::default()
        }
    }
}

impl ViewNode for LinkNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = self
            .style
            .clone()
            .unwrap_or_else(|| untrack(|| context.environment().get::<LinkStyleKey>()));
        let label_slot = ViewSlot::new(self.label.clone());
        let label = label_slot.view();
        let action = self.resolved_action(context.environment());
        let options = self.control_options(context.environment());

        let live = Rc::new(LiveLinkState {
            action: RefCell::new(self.action.clone()),
            environment: RefCell::new(context.environment().clone()),
            version: State::new(0),
        });

        let active_fn: Rc<dyn Fn() -> bool> = {
            let live = live.clone();
            Rc::new(move || live.is_active())
        };
        let url_fn: Rc<dyn Fn() -> Option<String>> = {
            let live = live.clone();
            Rc::new(move || live.resolved_url())
        };

        let in_text = untrack(|| context.environment().get::<InTextKey>());
        let control_id = lower_control_with(context, "Link", action, options, |state| {
            style.0.make_body(LinkConfiguration {
                label,
                state,
                active: active_fn,
                url: url_fn,
                in_text,
            })
        });

        let describe_live = live.clone();
        let selected_live = live.clone();
        let wrapper_id = wrap_element(
            context,
            control_id,
            AccessibilitySpec {
                role: Some(AccessRole::Link),
                selected: Some(Rc::new(move || untrack(|| selected_live.is_active()))),
                describe: Some(Rc::new(move |info| {
                    if let Some(url) = untrack(|| describe_live.resolved_url()) {
                        info.url = url;
                    }
                })),
                ..AccessibilitySpec::default()
            },
        );

        context
            .tree()
            .keep_binding(wrapper_id, "link_label", Rc::new(label_slot));
        context.tree().keep_binding(wrapper_id, "link_live", live);

        wrapper_id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<LinkNode>())
            .is_none()
        {
            return false;
        }

        let Some(label_slot) = context
            .tree()
            .binding(id, "link_label")
            .and_then(|entry| entry.downcast::<ViewSlot>().ok())
        else {
            return false;
        };

        let Some(live) = context
            .tree()
            .binding(id, "link_live")
            .and_then(|entry| entry.downcast::<LiveLinkState>().ok())
        else {
            return false;
        };

        let children = context.tree().children(id);
        let [control_id] = children[..] else {
            return false;
        };

        let action = self.resolved_action(context.environment());
        let options = self.control_options(context.environment());

        if !update_control(context, control_id, "Link", action, options) {
            return false;
        }

        *live.action.borrow_mut() = self.action.clone();
        *live.environment.borrow_mut() = context.environment().clone();
        live.version.set(live.version.peek().wrapping_add(1));

        label_slot.update(&self.label);

        true
    }
}

/// The default link look: accent-tinted label with a subtle underline when hovered or focused.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultLinkStyle;

impl LinkStyle for DefaultLinkStyle {
    fn make_body(&self, link: LinkConfiguration) -> View {
        let state = link.clone();
        let foreground = Prop::from_environment(move |environment: &EnvironmentValues| {
            if !state.is_enabled() {
                environment.color(ThemeColor::Tertiary)
            } else {
                let tint = environment.get::<TintKey>();
                if state.is_pressed() {
                    tint.with_opacity(0.65)
                } else {
                    tint
                }
            }
        });

        let state = link.clone();
        let underlined = move || state.is_enabled() && (state.is_hovered() || state.is_focused());

        let state = link.clone();
        let underline_shown = underlined.clone();
        let underline = Prop::from_environment(move |environment: &EnvironmentValues| {
            if underline_shown() {
                let tint = environment.get::<TintKey>();
                ShapeStyle::Color(if state.is_pressed() {
                    tint.with_opacity(0.65)
                } else {
                    tint
                })
            } else {
                ShapeStyle::Color(Color::CLEAR)
            }
        });

        // In a text it is a word like the others: a line that is drawn with the letters wraps with them.
        if link.is_in_text() {
            return link
                .label()
                .foreground_style(foreground)
                .environment::<UnderlineKey>(Prop::from_environment(move |environment| {
                    environment
                        .get::<UnderlineKey>()
                        .or_else(|| underlined().then(TextDecoration::default))
                }));
        }

        let line = Rectangle
            .fill(underline)
            .frame_with(|o| o.width(Length::Fill).height(1.0));

        link.label()
            .foreground_style(foreground)
            .padding_edges(elg_geometry::Edges::BOTTOM, 2.0)
            .overlay_aligned(line, Alignment::BOTTOM)
    }
}

/// Just the label.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainLinkStyle;

impl LinkStyle for PlainLinkStyle {
    fn make_body(&self, link: LinkConfiguration) -> View {
        link.label()
    }
}
