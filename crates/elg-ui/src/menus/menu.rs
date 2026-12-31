//! Menus: a panel of items that opens near a view, from a submenu row or at the pointer, shown
//! in the layer of the window above the views. Up and Down move through the items, Enter chooses,
//! Escape closes, Left leaves a submenu and Right enters one.

use crate::accessibility::{AccessibilitySpec, with_accessibility};
use crate::controls::button::IntoLabel;
use crate::controls::control::{ControlOptions, PressAction, lower_control_with};
use crate::environment::prop::{IntoProp, Number, Prop};
use crate::environment::{EnvironmentKey, EnvironmentScope, EnvironmentValues};
use crate::events::callback;
use crate::events::event_element::{DisabledKey, handled, handler_ref};
use crate::events::focus::FocusKey;
use crate::events::{
    EventHandler, EventResult, HoverDelay, KeyEvent, KeyKind, PointerEvent, PointerKind,
};
use crate::ext::BasicView;
use crate::ext::{EnvironmentExt, LayoutExt, StyleExt, TextExt};
use crate::floating::floating_layer::MenuLevelKey;
use crate::floating::floating_view::{FloatingContent, FloatingKind, StyleMotion, floating_view};
use crate::floating::opened_at::{Follow, OpenedAt, point};
use crate::floating::popover::panel_shadow;
use crate::floating::{
    FloatingAlignment, FloatingBoundary, FloatingDismiss, FloatingEdge, FloatingOptions,
    FloatingOverflow, FloatingPlacement, PopupMotion,
};
use crate::graphics::icon::{Icon, icon};
use crate::graphics::shapes::Shape;
use crate::layout::frame::Length;
use crate::scroll::ScrollView;
use crate::stacks::{HStack, Spacer, VStack};
use crate::styles::redacted::RedactedKey;
use crate::styles::theme::ThemeColor;
use crate::text::Text;
use crate::text::font::{Font, Weight};
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use crate::view::branch::If;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Alignment, EdgeInsets, HorizontalAlignment, Point, Rect, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{Key, PointerButton};
use elg_reactive::{Binding, State, untrack};
use std::cell::RefCell;
use std::rc::Rc;

/// What a [`MenuStyle`] draws a menu from.
#[derive(Clone)]
pub struct MenuConfiguration {
    items: View,
}

impl MenuConfiguration {
    /// The items of the menu, one under the other.
    pub fn items(&self) -> View {
        self.items.clone()
    }
}

/// What a [`MenuStyle`] draws a menu item from. The reads are tracked, so use them in reactive
/// arguments; the body is made once.
#[derive(Clone)]
pub struct MenuItemConfiguration {
    title: View,
    leading: View,
    trailing: View,
    highlighted: Rc<dyn Fn() -> bool>,
    enabled: Rc<dyn Fn() -> bool>,
    destructive: Rc<dyn Fn() -> bool>,
}

impl MenuItemConfiguration {
    /// The label of the item: text or any view.
    pub fn title(&self) -> View {
        self.title.clone()
    }

    /// What goes before the title, such as a check mark; the empty view if nothing does.
    pub fn leading(&self) -> View {
        self.leading.clone()
    }

    /// What goes after the title, such as a shortcut; the empty view if nothing does.
    pub fn trailing(&self) -> View {
        self.trailing.clone()
    }

    /// The pointer is over the item, or it has focus.
    pub fn is_highlighted(&self) -> bool {
        (self.highlighted)()
    }

    pub fn is_enabled(&self) -> bool {
        (self.enabled)()
    }

    pub fn is_destructive(&self) -> bool {
        (self.destructive)()
    }
}

/// How menus look: the panel, and each item in it. The panel is made each time a menu opens, and
/// the items as they are made, where the environment of the view that opens the menu is current.
pub trait MenuStyle: 'static {
    fn make_body(&self, menu: MenuConfiguration) -> View;

    /// How menus come and go, submenus and context menus included: with none, at once.
    fn motion(&self) -> Option<PopupMotion> {
        None
    }

    /// One item. The default is a row of the leading view, the title, space and the trailing view,
    /// in the colour of the item, highlighted on a rounded background.
    fn make_item(&self, item: MenuItemConfiguration) -> View {
        let mut parts = Vec::new();

        if !item.leading().is_empty() {
            parts.push(item.leading());
        }

        parts.push(item.title());

        if !item.trailing().is_empty() {
            parts.push(Spacer::new().min_length(24.0).into_view());
            parts.push(item.trailing());
        }

        let colored = item.clone();
        let highlighted = item.clone();

        HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(8.0)
            .children(parts)
            .padding_insets(EdgeInsets::symmetric(10.0, 6.0))
            .frame_with(|o| o.width(Length::Fill).alignment(Alignment::LEADING))
            .foreground_style(Prop::from_environment(move |environment| {
                if !colored.is_enabled() {
                    environment.color(ThemeColor::Tertiary)
                } else if colored.is_destructive() {
                    environment.color(ThemeColor::Danger)
                } else {
                    environment.color(ThemeColor::Primary)
                }
            }))
            .background_in(
                Prop::from_environment(move |environment| {
                    ShapeStyle::Color(
                        if highlighted.is_enabled() && highlighted.is_highlighted() {
                            environment.color(ThemeColor::Outline).with_opacity(0.55)
                        } else {
                            Color::new(0.0, 0.0, 0.0, 0.0)
                        },
                    )
                }),
                Shape::rounded_rectangle(5.0),
            )
    }
}

crate::environment::define_style_key! {
    any = AnyMenuStyle,
    key = MenuStyleKey,
    trait = MenuStyle,
    name = "elg.menu_style",
    default = DefaultMenuStyle,
    any_doc = "A style of menus as the environment holds it.",
    key_doc = "The style of the menus below.",
}

/// Whether the menu item or submenu row that a view is in is highlighted (hovered or focused,
/// while enabled).
pub struct MenuItemHighlightedKey;

impl EnvironmentKey for MenuItemHighlightedKey {
    type Value = bool;

    const NAME: &'static str = "elg.menu_item_highlighted";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// Whether the menu item that a view is in is marked destructive.
pub struct MenuItemDestructiveKey;

impl EnvironmentKey for MenuItemDestructiveKey {
    type Value = bool;

    const NAME: &'static str = "elg.menu_item_destructive";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// A raised panel with rounded corners, an outline and a shadow, at least 200 points wide, the
/// items with space around them.
#[derive(Debug, Clone, Copy, Default)]
pub struct DefaultMenuStyle;

impl MenuStyle for DefaultMenuStyle {
    fn make_body(&self, menu: MenuConfiguration) -> View {
        menu.items()
            .padding(5.0)
            .frame_with(|o| o.min_width(200.0))
            .background_in(ThemeColor::Surface, Shape::rounded_rectangle(9.0))
            .overlay(Shape::rounded_rectangle(9.0).stroke_border(ThemeColor::Outline, 1.0))
            .shadow(panel_shadow(12.0))
    }
}

/// Just the items.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainMenuStyle;

impl MenuStyle for PlainMenuStyle {
    fn make_body(&self, menu: MenuConfiguration) -> View {
        menu.items()
    }
}

struct MenuPanelSlot {
    body: RefCell<View>,
}

/// A panel of items, the way the style of the environment draws it.
struct MenuPanel {
    items: View,
}

impl MenuPanel {
    fn build(&self, context: &LowerContext) -> View {
        let style = untrack(|| context.environment().get::<MenuStyleKey>());
        let _environment = EnvironmentScope::enter(context.environment());

        style.0.make_body(MenuConfiguration {
            items: self.items.clone(),
        })
    }
}

impl ViewNode for MenuPanel {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let body = self.build(context);
        let id = body.lower(context);

        context.tree().add_component(
            id,
            Rc::new(MenuPanelSlot {
                body: RefCell::new(body),
            }),
        );

        id
    }

    fn update_outcome(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        depth: usize,
        context: &LowerContext,
    ) -> crate::view::update::UpdateOutcome {
        use crate::view::update::UpdateOutcome;

        if old
            .as_any()
            .and_then(|old| old.downcast_ref::<MenuPanel>())
            .is_none()
        {
            return UpdateOutcome::Failed;
        }

        let Some(slot) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<MenuPanelSlot>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        let next = self.build(context);
        let prev = slot.body.borrow().clone();
        let outcome = next.update_outcome(&prev, id, depth + 1, context);

        match outcome {
            UpdateOutcome::Updated => {
                slot.body.replace(next);
                UpdateOutcome::Updated
            }
            UpdateOutcome::Replaced(made) => {
                slot.body.replace(next);
                context.tree().add_component(made, slot);
                UpdateOutcome::Replaced(made)
            }
            UpdateOutcome::Failed => UpdateOutcome::Failed,
        }
    }
}

/// A menu: items, one under the other, in a panel.
#[derive(Default)]
pub struct Menu {
    items: Vec<View>,
    max_height: Option<Prop<f32>>,
    style: Option<AnyMenuStyle>,
}

#[crate::dot_helpers]
impl Menu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn child(mut self, item: impl IntoView) -> Self {
        self.items.push(item.into_view());

        self
    }

    pub fn children(mut self, items: impl IntoIterator<Item = impl IntoView>) -> Self {
        self.items
            .extend(items.into_iter().map(IntoView::into_view));

        self
    }

    /// The items take no more height than this and scroll where they need more. What the style puts around them comes on
    /// top.
    pub fn max_height(mut self, height: impl IntoProp<f32>) -> Self {
        self.max_height = Some(height.into_prop());

        self
    }

    /// Overrides the style of this menu.
    pub fn style(mut self, style: impl MenuStyle) -> Self {
        self.style = Some(AnyMenuStyle::new(style));

        self
    }
}

impl IntoView for Menu {
    fn into_view(self) -> View {
        let items = VStack::new()
            .alignment(HorizontalAlignment::Leading)
            .spacing(2.0)
            .children(self.items)
            .into_view();
        let panel = View::new(MenuPanel {
            items: match self.max_height {
                Some(height) => ScrollView::new(items)
                    .into_view()
                    .frame_with(|o| o.height(Length::Hug).max_height(height)),
                None => items,
            },
        });

        match self.style {
            Some(style) => panel.environment::<MenuStyleKey>(style),
            None => panel,
        }
    }
}

impl BasicView for Menu {}

struct MenuRowShared {
    title: crate::view::update::ViewSlot,
    leading: Option<crate::view::update::ViewSlot>,
    trailing: Option<crate::view::update::ViewSlot>,
    destructive: RefCell<Prop<bool>>,
    environment: RefCell<EnvironmentValues>,
    swapped: State<u64>,
}

/// A row of a menu: a control that highlights as the pointer is over it or it has focus, takes
/// focus as the pointer comes, and closes the menus deeper than its own while it is hovered.
struct MenuRowNode {
    title: View,
    leading: View,
    trailing: View,
    destructive: Prop<bool>,
    action: Rc<dyn Fn()>,
    extra_key: Option<Key>,
    closes_deeper: bool,
    close_menus_first: bool,
}

impl MenuRowNode {
    fn control_parts(&self, environment: EnvironmentValues) -> (PressAction, ControlOptions) {
        let level = untrack(|| environment.get::<MenuLevelKey>());
        let focus = untrack(|| environment.get::<FocusKey>());
        let closes_deeper = self.closes_deeper;
        let hover_env = environment.clone();
        let on_hover = Rc::new(move |inside: bool, id: ElementId| {
            if !inside {
                return;
            }

            // The keys go on from the row the pointer is on.
            if let Some(focus) = &focus {
                focus.focus(Some(id), false, false);
            }

            if closes_deeper && level >= 0 {
                crate::floating::popup_host::close_menus_from(&hover_env, level + 1);
            }
        });

        let action = self.action.clone();
        let closes_menus = self.close_menus_first.then_some(environment);
        let action: PressAction = Rc::new(move |_| {
            if let Some(environment) = &closes_menus {
                crate::floating::popup_host::close_menus_from(environment, 0);
            }

            action();
        });

        (
            action,
            ControlOptions {
                no_ring: true,
                extra_key: self.extra_key,
                on_hover: Some(on_hover),
                ..ControlOptions::default()
            },
        )
    }
}

impl ViewNode for MenuRowNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let environment = context.environment().clone();
        let style = untrack(|| environment.get::<MenuStyleKey>());
        let (action, options) = self.control_parts(environment.clone());
        let shared = Rc::new(MenuRowShared {
            title: crate::view::update::ViewSlot::new(self.title.clone()),
            leading: (!self.leading.is_empty())
                .then(|| crate::view::update::ViewSlot::new(self.leading.clone())),
            trailing: (!self.trailing.is_empty())
                .then(|| crate::view::update::ViewSlot::new(self.trailing.clone())),
            destructive: RefCell::new(self.destructive.clone()),
            environment: RefCell::new(environment.clone()),
            swapped: State::new(0),
        });
        let for_body = shared.clone();

        let id = lower_control_with(context, "MenuItem", action, options, move |state| {
            let (hovered, focused) = (state.hovered, state.focused);
            let enabled_shared = for_body.clone();
            let destructive_shared = for_body.clone();
            let highlighted: Rc<dyn Fn() -> bool> = Rc::new(move || hovered.get() || focused.get());
            let enabled: Rc<dyn Fn() -> bool> = Rc::new(move || {
                enabled_shared.swapped.get();

                let env = enabled_shared.environment.borrow();

                !env.get::<DisabledKey>() && !env.get::<RedactedKey>()
            });
            let destructive: Rc<dyn Fn() -> bool> = Rc::new(move || {
                destructive_shared.swapped.get();

                let env = destructive_shared.environment.borrow();

                destructive_shared.destructive.borrow().get(&env)
            });
            let is_highlighted = {
                let highlighted = highlighted.clone();
                let enabled = enabled.clone();

                Prop::from_fn(move || enabled() && highlighted())
            };
            let is_destructive = {
                let destructive = destructive.clone();

                Prop::from_fn(move || destructive())
            };
            let configuration = MenuItemConfiguration {
                title: for_body.title.view(),
                leading: for_body
                    .leading
                    .as_ref()
                    .map_or_else(View::empty, crate::view::update::ViewSlot::view),
                trailing: for_body
                    .trailing
                    .as_ref()
                    .map_or_else(View::empty, crate::view::update::ViewSlot::view),
                highlighted,
                enabled,
                destructive,
            };
            let mut inside = environment.clone();

            inside.set::<MenuItemHighlightedKey>(is_highlighted.clone());
            inside.set::<MenuItemDestructiveKey>(is_destructive.clone());

            let _environment = EnvironmentScope::enter(&inside);

            style
                .0
                .make_item(configuration)
                .environment::<MenuItemHighlightedKey>(is_highlighted)
                .environment::<MenuItemDestructiveKey>(is_destructive)
        });

        context.tree().keep_binding(id, "menu_row", shared);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old
            .as_any()
            .and_then(|old| old.downcast_ref::<MenuRowNode>())
        else {
            return false;
        };

        if self.leading.is_empty() != old.leading.is_empty()
            || self.trailing.is_empty() != old.trailing.is_empty()
        {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "menu_row")
            .and_then(|shared| shared.downcast::<MenuRowShared>().ok())
        else {
            return false;
        };

        let environment = context.environment().clone();
        let (action, options) = self.control_parts(environment.clone());

        if !crate::controls::control::update_control(context, id, "MenuItem", action, options) {
            return false;
        }

        shared.title.update(&self.title);
        if let Some(leading) = &shared.leading {
            leading.update(&self.leading);
        }
        if let Some(trailing) = &shared.trailing {
            trailing.update(&self.trailing);
        }
        *shared.destructive.borrow_mut() = self.destructive.clone();
        *shared.environment.borrow_mut() = environment;
        shared.swapped.set(shared.swapped.peek() + 1);

        true
    }
}

#[allow(clippy::too_many_arguments)]
fn menu_row(
    title: View,
    leading: View,
    trailing: View,
    destructive: Prop<bool>,
    action: Rc<dyn Fn()>,
    extra_key: Option<Key>,
    closes_deeper: bool,
    close_menus_first: bool,
) -> View {
    View::new(MenuRowNode {
        title,
        leading,
        trailing,
        destructive,
        action,
        extra_key,
        closes_deeper,
        close_menus_first,
    })
}

/// An item of a menu: a label (text or any view) that runs an action when it is chosen, by a
/// click, or by Enter or Space while it has focus. The menus close first. Disable it with
/// `disabled`.
pub struct MenuItem {
    label: View,
    action: Rc<dyn Fn()>,
    shortcut: Prop<String>,
    destructive: Prop<bool>,
    checked: Option<Prop<bool>>,
    image: Option<crate::graphics::image::Image>,
}

impl Default for MenuItem {
    /// A menu item with no label that does nothing: `label` and `action` give it both.
    fn default() -> Self {
        Self::new(View::empty(), || {})
    }
}

#[crate::dot_helpers]
impl MenuItem {
    pub fn new(label: impl IntoLabel, action: impl FnMut() + 'static) -> Self {
        Self {
            label: label.into_label(),
            action: callback::action(action),
            shortcut: String::new().into_prop(),
            destructive: false.into_prop(),
            checked: None,
            image: None,
        }
    }

    /// What it shows: a title or any view.
    pub fn label(mut self, label: impl IntoLabel) -> Self {
        self.label = label.into_label();

        self
    }

    /// What it does when it is chosen.
    pub fn action(mut self, action: impl FnMut() + 'static) -> Self {
        self.action = callback::action(action);

        self
    }

    /// A hint at the end of the row, such as "Ctrl+R". It binds no keys.
    pub fn shortcut(mut self, shortcut: impl IntoProp<String>) -> Self {
        self.shortcut = shortcut.into_prop();

        self
    }

    /// Marks the item as destructive, colouring it in the colour of danger and setting
    /// [`MenuItemDestructiveKey`] for views inside its label.
    pub fn destructive(mut self, destructive: impl IntoProp<bool>) -> Self {
        self.destructive = destructive.into_prop();

        self
    }

    /// An icon in front, after the check mark if there is one: 16 points square, in the font of
    /// an icon of 15 points.
    pub fn image(mut self, image: crate::graphics::image::Image) -> Self {
        self.image = Some(image);

        self
    }

    /// A check mark in front while `checked` is true.
    pub fn checked(mut self, checked: impl IntoProp<bool>) -> Self {
        self.checked = Some(checked.into_prop());

        self
    }
}

impl IntoView for MenuItem {
    fn into_view(self) -> View {
        let check = self.checked.map(|checked| {
            If::new(checked, icon(Icon::Check, 13.0, Weight::Bold))
                .into_view()
                .frame(14.0, 14.0)
        });
        let picture = self.image.map(|image| {
            image
                .into_view()
                .font(Font::platform(15.0, Weight::Regular))
                .frame(16.0, 16.0)
        });
        let leading = match (check, picture) {
            (None, None) => View::empty(),
            (Some(one), None) | (None, Some(one)) => one,
            (Some(check), Some(picture)) => HStack::new()
                .spacing(8.0)
                .child(check)
                .child(picture)
                .into_view(),
        };
        let hint = Text::new(self.shortcut.clone())
            .font(Font::platform(12.0, Weight::Regular))
            .foreground_style(ThemeColor::Tertiary)
            .into_view();
        let trailing = match self.shortcut.static_value() {
            Some(shortcut) if shortcut.is_empty() => View::empty(),
            Some(_) => hint,
            None => {
                let shortcut = self.shortcut.clone();

                If::new(
                    Prop::from_environment(move |environment| {
                        !shortcut.get(environment).is_empty()
                    }),
                    hint,
                )
                .into_view()
            }
        };
        let action = self.action.clone();
        let label = self.label;
        let destructive = self.destructive;

        // The menus close, then the action runs.
        menu_row(
            label,
            leading,
            trailing,
            destructive,
            action,
            None,
            true,
            true,
        )
    }
}

impl BasicView for MenuItem {}

/// Opens its submenu once the pointer has rested on the row.
struct DelayedHover {
    open: State<bool>,
}

impl EventHandler for DelayedHover {
    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay {
            enter: 0.25,
            exit: 0.0,
        })
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        if inside {
            self.open.set(true);
        }

        EventResult::NONE
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        other
            .as_any_handler()
            .is_some_and(|other| other.is::<Self>())
    }
}

/// A row of a menu that opens a menu beside it: by a click, Enter, Space or Right, or after the
/// pointer rests on it.
pub struct Submenu {
    label: View,
    menu: Rc<dyn Fn() -> View>,
}

impl Submenu {
    pub fn new(label: impl IntoLabel, menu: impl Fn() -> View + 'static) -> Self {
        Self {
            label: label.into_label(),
            menu: Rc::new(menu),
        }
    }
}

struct SubmenuShared {
    open: State<bool>,
    inner: RefCell<View>,
}

struct SubmenuNode {
    label: View,
    menu: Rc<dyn Fn() -> View>,
}

impl SubmenuNode {
    fn build(&self, open: State<bool>) -> View {
        let row = menu_row(
            self.label.clone(),
            View::empty(),
            icon(Icon::ChevronRight, 12.0, Weight::Regular),
            false.into_prop(),
            Rc::new(move || open.set(true)),
            Some(Key::Right),
            false,
            false,
        );
        let menu = self.menu.clone();
        let anchor = floating_view(
            row,
            open.binding(),
            Rc::new(move |_| menu()),
            FloatingOptions {
                // Beside the row, overlapping it a little.
                placement: FloatingPlacement {
                    edge: FloatingEdge::Trailing,
                    spacing: -2.0,
                    offset: Point::new(0.0, -4.0),
                    ..FloatingPlacement::default()
                },
                boundary: FloatingBoundary::Screen,
                ..FloatingOptions::default()
            },
            FloatingKind {
                menu: true,
                style_motion: Some(StyleMotion::FromEnvironment(menu_motion)),
                ..FloatingKind::default()
            },
        );

        handled(anchor, move |_| handler_ref(DelayedHover { open }))
    }
}

impl ViewNode for SubmenuNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let open = State::new(false);
        let inner = self.build(open);
        let id = inner.lower(context);

        context.tree().keep_binding(
            id,
            "submenu",
            Rc::new(SubmenuShared {
                open,
                inner: RefCell::new(inner),
            }),
        );

        id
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
            .and_then(|old| old.downcast_ref::<SubmenuNode>())
            .is_none()
        {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "submenu")
            .and_then(|shared| shared.downcast::<SubmenuShared>().ok())
        else {
            return false;
        };

        let next = self.build(shared.open);
        let prev = shared.inner.borrow().clone();

        if matches!(
            next.update_outcome(&prev, id, 0, context),
            crate::view::update::UpdateOutcome::Updated
        ) {
            shared.inner.replace(next);

            true
        } else {
            false
        }
    }
}

impl IntoView for Submenu {
    fn into_view(self) -> View {
        View::new(SubmenuNode {
            label: self.label,
            menu: self.menu,
        })
    }
}

impl BasicView for Submenu {}

/// How the menu style of the environment says menus come and go.
pub(crate) fn menu_motion(environment: &EnvironmentValues) -> Option<PopupMotion> {
    environment.get::<MenuStyleKey>().0.motion()
}

/// How a menu that opens near a view is shown.
#[derive(Clone)]
pub struct MenuOptions {
    /// Below the view, a little away from it, and above it when there is no room.
    pub placement: FloatingPlacement,
    /// The place in the view that it is near instead of all of it.
    pub at: Option<Prop<Rect>>,
    /// What closes the menu, besides choosing an item.
    pub dismiss: FloatingDismiss,
    /// How the menu comes and goes; with none, what the menu style says.
    pub motion: Option<PopupMotion>,
    /// Optional style override for this menu; unset inherits [`MenuStyleKey`].
    pub style: Option<AnyMenuStyle>,
}

impl Default for MenuOptions {
    fn default() -> Self {
        Self {
            placement: FloatingPlacement {
                spacing: 4.0,
                ..FloatingPlacement::default()
            },
            at: None,
            dismiss: FloatingDismiss::default(),
            motion: None,
            style: None,
        }
    }
}

#[crate::dot_helpers]
impl MenuOptions {
    /// Where it goes, as `placement` changes the placement it has.
    pub fn placement(
        mut self,
        placement: impl FnOnce(FloatingPlacement) -> FloatingPlacement,
    ) -> Self {
        self.placement = placement(self.placement);

        self
    }

    /// The side of the view it is on.
    pub fn edge(mut self, edge: impl Into<FloatingEdge>) -> Self {
        self.placement.edge = edge.into();

        self
    }

    /// How it lines up with the view along that side.
    pub fn alignment(mut self, alignment: impl Into<FloatingAlignment>) -> Self {
        self.placement.alignment = alignment.into();

        self
    }

    /// What it does when the room on that side runs out while it is open.
    pub fn overflow(mut self, overflow: impl Into<FloatingOverflow>) -> Self {
        self.placement.overflow = overflow.into();

        self
    }

    /// The space between it and the view, in points.
    pub fn spacing(mut self, spacing: impl Number) -> Self {
        self.placement.spacing = spacing.to_f32();

        self
    }

    /// How far it is moved after it was placed, in points.
    pub fn offset(mut self, offset: impl Into<Point>) -> Self {
        self.placement.offset = offset.into();

        self
    }

    /// The place in the view that it is near instead of all of it, from the top left corner of the view. It goes with
    /// a place that moves while it is open.
    pub fn at(mut self, at: impl IntoProp<Rect>) -> Self {
        self.at = Some(at.into_prop());

        self
    }

    /// What closes it, besides choosing an item. Where a press outside does not, the rest of the window stays usable
    /// while it is open.
    pub fn dismiss(mut self, dismiss: impl Into<FloatingDismiss>) -> Self {
        self.dismiss = dismiss.into();

        self
    }

    /// What it does as it comes and goes.
    pub fn motion(mut self, motion: PopupMotion) -> Self {
        self.motion = Some(motion);

        self
    }

    /// Overrides the style of this menu.
    pub fn style(mut self, style: impl MenuStyle) -> Self {
        self.style = Some(AnyMenuStyle::new(style));

        self
    }
}

/// What makes a menu in the style that it is given, if it is given one, and how that comes and goes.
fn styled(
    menu: Rc<dyn Fn() -> View>,
    style: Option<AnyMenuStyle>,
) -> (FloatingContent, StyleMotion) {
    let motion = match &style {
        Some(style) => StyleMotion::Fixed(style.0.motion()),
        None => StyleMotion::FromEnvironment(menu_motion),
    };
    let content = Rc::new(move |_: &EnvironmentValues| match &style {
        Some(style) => menu().environment::<MenuStyleKey>(style.clone()),
        None => menu(),
    });

    (content, motion)
}

/// `view`, with `menu` near it while `is_presented` is true.
pub(crate) fn menu_near(
    view: View,
    is_presented: Binding<bool>,
    menu: Rc<dyn Fn() -> View>,
    options: MenuOptions,
) -> View {
    let (content, style_motion) = styled(menu, options.style);

    floating_view(
        with_accessibility(
            view,
            AccessibilitySpec {
                opens_menu: true,
                ..AccessibilitySpec::default()
            },
        ),
        is_presented,
        content,
        FloatingOptions {
            placement: options.placement,
            at: options.at,
            boundary: FloatingBoundary::Screen,
            dismiss: options.dismiss,
            motion: options.motion,
        },
        FloatingKind {
            menu: true,
            style_motion: Some(style_motion),
            ..FloatingKind::default()
        },
    )
}

/// Opens a menu at the pointer when the right button is released over the view, or from the keyboard
/// with the Menu key or Shift+F10.
struct ContextMenuHandler {
    open: State<bool>,
    reopen: State<u32>,
    at: Rc<RefCell<Option<OpenedAt>>>,
    options: ContextMenuOptions,
    environment: EnvironmentValues,
    /// The tree and the element, which the handler needs for where the view is drawn.
    place: Rc<RefCell<Option<(WeakTreeRef, ElementId)>>>,
}

impl ContextMenuHandler {
    fn disabled(&self) -> bool {
        untrack(|| self.environment.get::<DisabledKey>())
    }

    /// The tree and the view in it, if it has its place there.
    fn view(&self) -> Option<(TreeRef, ElementId, Rect)> {
        let place = self.place.borrow();
        let (tree, id) = place.as_ref()?;
        let tree = tree.upgrade()?;
        let frame = tree.frame(*id)?;

        Some((tree, *id, frame))
    }

    /// The place under the pointer, whose `location` is in the coordinates that the view was laid out in.
    fn at_pointer(&self, location: Point) -> Option<OpenedAt> {
        let (tree, id, frame) = self.view()?;
        let Some(follow) = &self.options.follow else {
            return OpenedAt::pointer(&tree, id, location);
        };
        let from = Point::new(location.x - frame.x, location.y - frame.y);

        Some(OpenedAt::followed(id, from, untrack(|| follow(from))))
    }

    /// Below the bottom leading corner of the view.
    fn below(&self) -> Option<OpenedAt> {
        let (_, id, frame) = self.view()?;

        Some(OpenedAt::for_view(id, Point::new(0.0, frame.height)))
    }

    fn show_at(&self, at: OpenedAt) {
        *self.at.borrow_mut() = Some(at);

        // Bump `reopen` when already open so deferred effects still close and reopen at `at`.
        if self.open.peek() {
            self.reopen.set(self.reopen.peek().wrapping_add(1));
        }

        self.open.set(true);
    }
}

impl EventHandler for ContextMenuHandler {
    fn pointer(&mut self, event: &PointerEvent, _frame: Rect) -> EventResult {
        if event.button != PointerButton::Right || self.disabled() {
            return EventResult::NONE;
        }

        // Opens on release; the press is taken so that nothing else reacts to it.
        if event.kind == PointerKind::Up
            && let Some(at) = self.at_pointer(event.location)
        {
            self.show_at(at);
        }

        EventResult {
            consumed: true,
            cancellable: true,
            ..EventResult::NONE
        }
    }

    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if event.kind != KeyKind::Down || self.disabled() {
            return EventResult::NONE;
        }

        let shift_f10 = event.key == Key::Function(10) && event.modifiers.shift;

        if event.key == Key::Menu || shift_f10 {
            if let Some(at) = self.below() {
                self.show_at(at);
            }

            return EventResult::consumed();
        }

        EventResult::NONE
    }

    fn as_any_handler(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn update_from(&mut self, other: &dyn EventHandler) -> bool {
        let Some(other) = other
            .as_any_handler()
            .and_then(|other| other.downcast_ref::<Self>())
        else {
            return false;
        };

        self.options = other.options.clone();
        self.environment = other.environment.clone();

        true
    }
}

/// Whether `handler` is a user-attached `.context_menu(...)` handler.
pub(crate) fn is_context_menu_handler(handler: &dyn EventHandler) -> bool {
    handler
        .as_any_handler()
        .is_some_and(|handler| handler.is::<ContextMenuHandler>())
}

/// How a context menu is shown.
#[derive(Clone, Default)]
pub struct ContextMenuOptions {
    follow: Option<Rc<dyn Fn(Point) -> Follow>>,
    style: Option<AnyMenuStyle>,
}

#[crate::dot_helpers]
impl ContextMenuOptions {
    /// For a view that scrolls or zooms what is in it by itself, such as a canvas that the app draws: the menu goes
    /// where that goes. `follow` is given where the pointer opened the menu, from the top left corner of the view, and
    /// what it returns says where that is now, or `None` once it is gone, which closes the menu. It is asked in every
    /// frame while the menu is open, and must do nothing else.
    ///
    /// ```
    /// use elg_geometry::Point;
    /// use elg_reactive::State;
    /// use elg_ui::{IntoView, MenuItem, OverlayExt, Rectangle};
    ///
    /// # let _scope = elg_reactive::Scope::new();
    /// let scrolled = State::new(0.0);
    /// let map = Rectangle.context_menu_with(
    ///     || MenuItem::new("Copy", || {}).into_view(),
    ///     move |options| {
    ///         options.follow(move |at| {
    ///             let y = at.y + scrolled.peek();
    ///
    ///             move || Some(Point::new(at.x, y - scrolled.peek()))
    ///         })
    ///     },
    /// );
    /// ```
    pub fn follow<F: Fn() -> Option<Point> + 'static>(
        mut self,
        follow: impl Fn(Point) -> F + 'static,
    ) -> Self {
        self.follow = Some(Rc::new(move |at| {
            let follow = follow(at);

            Rc::new(move || follow().map(point))
        }));

        self
    }

    /// Overrides the style of this context menu.
    pub fn style(mut self, style: impl MenuStyle) -> Self {
        self.style = Some(AnyMenuStyle::new(style));

        self
    }
}

struct ContextMenuShared {
    open: State<bool>,
    reopen: State<u32>,
    at: Rc<RefCell<Option<OpenedAt>>>,
    place: Rc<RefCell<Option<(WeakTreeRef, ElementId)>>>,
    inner: RefCell<View>,
}

pub(crate) struct ContextMenuNode {
    pub(crate) content: View,
    pub(crate) menu: Rc<dyn Fn() -> View>,
    pub(crate) options: ContextMenuOptions,
}

impl ContextMenuNode {
    fn build(&self, shared: &ContextMenuShared) -> View {
        let (menu, style_motion) = styled(self.menu.clone(), self.options.style.clone());
        let anchor = floating_view(
            self.content.clone(),
            shared.open.binding(),
            menu,
            FloatingOptions {
                boundary: FloatingBoundary::Screen,
                ..FloatingOptions::default()
            },
            FloatingKind {
                menu: true,
                at: Some(shared.at.clone()),
                reopen: Some(shared.reopen),
                style_motion: Some(style_motion),
                ..FloatingKind::default()
            },
        );
        let (open, reopen, at, place) = (
            shared.open,
            shared.reopen,
            shared.at.clone(),
            shared.place.clone(),
        );
        let options = self.options.clone();

        handled(anchor, move |context| {
            handler_ref(ContextMenuHandler {
                open,
                reopen,
                at: at.clone(),
                options: options.clone(),
                environment: context.environment().clone(),
                place: place.clone(),
            })
        })
    }
}

impl ViewNode for ContextMenuNode {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let shared = Rc::new(ContextMenuShared {
            open: State::new(false),
            reopen: State::new(0_u32),
            at: Rc::default(),
            place: Rc::default(),
            inner: RefCell::new(View::empty()),
        });
        let inner = self.build(&shared);
        let id = inner.lower(context);

        *shared.place.borrow_mut() = Some((context.tree().downgrade(), id));
        *shared.inner.borrow_mut() = inner;
        context.tree().keep_binding(id, "context_menu", shared);

        id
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
            .and_then(|old| old.downcast_ref::<ContextMenuNode>())
            .is_none()
        {
            return false;
        }

        let Some(shared) = context
            .tree()
            .binding(id, "context_menu")
            .and_then(|shared| shared.downcast::<ContextMenuShared>().ok())
        else {
            return false;
        };

        let next = self.build(&shared);
        let prev = shared.inner.borrow().clone();

        if matches!(
            next.update_outcome(&prev, id, 0, context),
            crate::view::update::UpdateOutcome::Updated
        ) {
            *shared.inner.borrow_mut() = next;

            true
        } else {
            false
        }
    }
}
