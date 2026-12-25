//! Menus: a panel of items that opens from a button, from a submenu row or at the pointer, shown
//! in the layer of the window above the views. Up and Down move through the items, Enter chooses,
//! Escape closes, Left leaves a submenu and Right enters one.

use crate::accessibility::AccessibilityExt;
use crate::controls::button::{ButtonConfiguration, ButtonStyleKey};
use crate::controls::control::{ControlOptions, lower_control_with};
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::{IntoProp, Prop};
use crate::environment::{EnvironmentKey, EnvironmentScope, EnvironmentValues};
use crate::events::callback;
use crate::events::event_element::{DisabledKey, handled, handled_then, handler_ref};
use crate::events::focus::FocusKey;
use crate::events::{
    EventHandler, EventResult, HoverDelay, KeyEvent, KeyKind, PointerEvent, PointerKind,
};
use crate::floating::floating_layer::MenuLevelKey;
use crate::floating::floating_view::{FloatingKind, floating_view};
use crate::floating::opened_at::{Follow, OpenedAt};
use crate::floating::popover::panel_shadow;
use crate::floating::{
    FloatingBoundary, FloatingDismiss, FloatingEdge, FloatingOptions, FloatingPlacement,
    PopupMotion,
};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::icon::{Icon, icon};
use crate::graphics::shapes::Shape;
use crate::layout::modifiers::{FlexibleFrameOptions, ViewExt};
use crate::stacks::{HStack, Spacer, VStack};
use crate::styles::theme::ThemeColor;
use crate::text::Text;
use crate::text::font::{Font, FontExt, Weight};
use crate::tree::{ElementId, TreeRef, WeakTreeRef};
use crate::view::branch::If;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Alignment, EdgeInsets, HorizontalAlignment, Point, Rect, VerticalAlignment};
use elg_paint::{Color, ShapeStyle};
use elg_platform::{AccessRole, Key, PointerButton};
use elg_reactive::{State, untrack};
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
        parts.push(Spacer::new().min_length(24.0).into_view());

        if !item.trailing().is_empty() {
            parts.push(item.trailing());
        }

        let colored = item.clone();
        let highlighted = item.clone();

        HStack::new()
            .alignment(VerticalAlignment::Center)
            .spacing(8.0)
            .children(parts)
            .padding_insets(EdgeInsets::symmetric(10.0, 6.0))
            .frame_flexible(FlexibleFrameOptions {
                max_width: Some(f32::INFINITY),
                alignment: Alignment::LEADING,
                ..FlexibleFrameOptions::default()
            })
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

/// A style of menus as the environment holds it.
#[derive(Clone)]
pub struct AnyMenuStyle(Rc<dyn MenuStyle>);

impl AnyMenuStyle {
    pub fn new(style: impl MenuStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the menus below.
pub struct MenuStyleKey;

impl EnvironmentKey for MenuStyleKey {
    type Value = AnyMenuStyle;

    const NAME: &'static str = "elg.menu_style";

    fn default_value(_: &EnvironmentValues) -> AnyMenuStyle {
        AnyMenuStyle::new(DefaultMenuStyle)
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
            .frame_flexible(FlexibleFrameOptions {
                min_width: Some(200.0),
                ..FlexibleFrameOptions::default()
            })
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

/// A panel of items, the way the style of the environment draws it.
struct MenuPanel {
    items: View,
}

// TODO(update): update in place (`ViewNode::update`): update the items, keeping the one that is highlighted. Until then
// it is made again where its view changes.
impl ViewNode for MenuPanel {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = untrack(|| context.environment().get::<MenuStyleKey>());
        let body = {
            let _environment = EnvironmentScope::enter(context.environment());

            style.0.make_body(MenuConfiguration {
                items: self.items.clone(),
            })
        };

        body.lower(context)
    }
}

/// A menu: items, one under the other, in a panel.
#[derive(Default)]
pub struct Menu {
    items: Vec<View>,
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
}

impl IntoView for Menu {
    fn into_view(self) -> View {
        View::new(MenuPanel {
            items: VStack::new()
                .alignment(HorizontalAlignment::Leading)
                .spacing(2.0)
                .children(self.items)
                .into_view(),
        })
    }
}

/// A view made by a function that lowers it.
struct Lowered(Box<dyn Fn(&LowerContext) -> ElementId>);

// TODO(update): update in place (`ViewNode::update`): update the content of the menu. Until then it is made again where
// its view changes.
impl ViewNode for Lowered {
    fn lower(&self, context: &LowerContext) -> ElementId {
        (self.0)(context)
    }
}

/// A row of a menu: a control that highlights as the pointer is over it or it has focus, takes
/// focus as the pointer comes, and closes the menus deeper than its own while it is hovered.
fn menu_row(
    title: View,
    leading: View,
    trailing: View,
    destructive: Prop<bool>,
    action: Rc<dyn Fn()>,
    extra_key: Option<Key>,
    closes_deeper: bool,
) -> View {
    View::new(Lowered(Box::new(move |context| {
        let environment = context.environment().clone();
        let level = untrack(|| environment.get::<MenuLevelKey>());
        let focus = untrack(|| environment.get::<FocusKey>());
        let style = untrack(|| environment.get::<MenuStyleKey>());

        let row_environment = environment.clone();
        let on_hover = Rc::new(move |inside: bool, id: ElementId| {
            if !inside {
                return;
            }

            // The keys go on from the row the pointer is on.
            if let Some(focus) = &focus {
                focus.focus(Some(id), false, false);
            }

            if closes_deeper && level >= 0 {
                crate::floating::popup_host::close_menus_from(&row_environment, level + 1);
            }
        });
        let (title, leading, trailing) = (title.clone(), leading.clone(), trailing.clone());
        let destructive = destructive.clone();

        lower_control_with(
            context,
            "MenuItem",
            action.clone(),
            ControlOptions {
                no_ring: true,
                extra_key,
                on_hover: Some(on_hover),
            },
            move |state| {
                let (hovered, focused) = (state.hovered, state.focused);
                let row_environment = environment.clone();
                let configuration = MenuItemConfiguration {
                    title,
                    leading,
                    trailing,
                    highlighted: Rc::new(move || hovered.get() || focused.get()),
                    enabled: state.enabled.clone(),
                    destructive: Rc::new(move || destructive.get(&row_environment)),
                };
                let _environment = EnvironmentScope::enter(&environment);

                style.0.make_item(configuration)
            },
        )
    })))
}

/// An item of a menu: a title that runs an action when it is chosen, by a click, or by Enter or
/// Space while it has focus. The menus close first. Disable it with `disabled`.
pub struct MenuItem {
    title: Prop<String>,
    action: Rc<dyn Fn()>,
    shortcut: Prop<String>,
    destructive: Prop<bool>,
    checked: Option<Prop<bool>>,
    image: Option<crate::graphics::image::Image>,
}

#[crate::dot_helpers]
impl MenuItem {
    pub fn new(title: impl IntoProp<String>, action: impl FnMut() + 'static) -> Self {
        Self {
            title: title.into_prop(),
            action: callback::action(action),
            shortcut: String::new().into_prop(),
            destructive: false.into_prop(),
            checked: None,
            image: None,
        }
    }

    /// A hint at the end of the row, such as "Ctrl+R". It binds no keys.
    pub fn shortcut(mut self, shortcut: impl IntoProp<String>) -> Self {
        self.shortcut = shortcut.into_prop();

        self
    }

    /// The title in the colour of danger.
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
        let title = Text::new(self.title).into_view();
        let destructive = self.destructive;

        // The menus close, then the action runs.
        View::new(Lowered(Box::new(move |context| {
            let environment = context.environment().clone();
            let action = action.clone();
            let chosen: Rc<dyn Fn()> = Rc::new(move || {
                crate::floating::popup_host::close_menus_from(&environment, 0);

                action();
            });

            menu_row(
                title.clone(),
                leading.clone(),
                trailing.clone(),
                destructive.clone(),
                chosen,
                None,
                true,
            )
            .lower(context)
        })))
    }
}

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
}

/// A row of a menu that opens a menu beside it: by a click, Enter, Space or Right, or after the
/// pointer rests on it.
pub struct Submenu {
    title: Prop<String>,
    menu: Rc<dyn Fn() -> View>,
}

impl Submenu {
    pub fn new(title: impl IntoProp<String>, menu: impl Fn() -> View + 'static) -> Self {
        Self {
            title: title.into_prop(),
            menu: Rc::new(menu),
        }
    }
}

impl IntoView for Submenu {
    fn into_view(self) -> View {
        let title = self.title;
        let menu = self.menu;

        View::new(Lowered(Box::new(move |context| {
            let open = State::new(false);
            let opener = open;
            let row = menu_row(
                Text::new(title.clone()).into_view(),
                View::empty(),
                icon(Icon::ChevronRight, 12.0, Weight::Regular),
                false.into_prop(),
                Rc::new(move || opener.set(true)),
                Some(Key::Right),
                false,
            );
            let menu = menu.clone();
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
                    dismiss: FloatingDismiss::default(),
                    motion: None,
                },
                FloatingKind {
                    menu: true,
                    style_motion: Some(menu_motion),
                    ..FloatingKind::default()
                },
            );
            let resting = open;

            handled(anchor, move |_| handler_ref(DelayedHover { open: resting })).lower(context)
        })))
    }
}

/// How the menu style of the environment says menus come and go.
fn menu_motion(environment: &EnvironmentValues) -> Option<PopupMotion> {
    environment.get::<MenuStyleKey>().0.motion()
}

/// How a menu button is made.
#[derive(Clone)]
pub struct MenuButtonOptions {
    /// Below the button, a little away from it, and above it when there is no room.
    pub placement: FloatingPlacement,
    /// A chevron after the label.
    pub shows_indicator: Prop<bool>,
    /// How the menu comes and goes; with none, what the menu style says.
    pub motion: Option<PopupMotion>,
}

impl Default for MenuButtonOptions {
    fn default() -> Self {
        Self {
            placement: FloatingPlacement {
                spacing: 4.0,
                ..FloatingPlacement::default()
            },
            shows_indicator: true.into_prop(),
            motion: None,
        }
    }
}

/// A button that opens a menu below it, drawn by the button style of the environment.
pub struct MenuButton {
    label: View,
    menu: Rc<dyn Fn() -> View>,
    options: MenuButtonOptions,
    look: Option<MenuButtonLook>,
}

/// What draws a menu button in place of the button style, from the button and whether the menu is open.
type MenuButtonLook = Rc<dyn Fn(ButtonConfiguration, State<bool>) -> View>;

#[crate::dot_helpers]
impl MenuButton {
    pub fn new(
        label: impl crate::controls::button::IntoLabel,
        menu: impl Fn() -> View + 'static,
    ) -> Self {
        Self {
            label: label.into_label(),
            menu: Rc::new(menu),
            options: MenuButtonOptions::default(),
            look: None,
        }
    }

    pub fn options(mut self, options: MenuButtonOptions) -> Self {
        self.options = options;

        self
    }

    pub(super) fn look(
        mut self,
        look: impl Fn(ButtonConfiguration, State<bool>) -> View + 'static,
    ) -> Self {
        self.look = Some(Rc::new(look));

        self
    }
}

impl IntoView for MenuButton {
    fn into_view(self) -> View {
        let shows_indicator = self.options.shows_indicator;
        let placement = self.options.placement;
        let motion = self.options.motion;
        let label = self.label;
        let menu = self.menu;
        let look = self.look;

        View::new(Lowered(Box::new(move |context| {
            let open = State::new(false);
            let opener = open;
            let shown_label = If::new(
                shows_indicator.clone(),
                HStack::new().spacing(6.0).child(label.clone()).child(icon(
                    Icon::ChevronDown,
                    12.0,
                    Weight::Bold,
                )),
            )
            .otherwise(label.clone())
            .into_view();
            let look = look.clone();
            let button = View::new(Lowered(Box::new(move |context| {
                let style = untrack(|| context.environment().get::<ButtonStyleKey>());
                let (label, opener, look) = (shown_label.clone(), opener, look.clone());

                lower_control_with(
                    context,
                    "MenuButton",
                    Rc::new(move || opener.set(true)),
                    ControlOptions::default(),
                    move |state| {
                        let button = ButtonConfiguration::new(label, state);

                        match look {
                            Some(look) => look(button, opener),
                            None => style.make_body(button),
                        }
                    },
                )
            })))
            .accessibility_role(AccessRole::PopupButton);
            let menu = menu.clone();

            floating_view(
                button,
                open.binding(),
                Rc::new(move |_| menu()),
                FloatingOptions {
                    placement,
                    boundary: FloatingBoundary::Screen,
                    dismiss: FloatingDismiss::default(),
                    motion: motion.clone(),
                },
                FloatingKind {
                    menu: true,
                    style_motion: Some(menu_motion),
                    ..FloatingKind::default()
                },
            )
            .lower(context)
        })))
    }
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
}

/// How a context menu is shown.
#[derive(Clone, Default)]
pub struct ContextMenuOptions {
    follow: Option<Rc<dyn Fn(Point) -> Follow>>,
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
    /// use elg_ui::{ContextMenuExt, IntoView, MenuItem, Rectangle};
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
        self.follow = Some(Rc::new(move |at| Rc::new(follow(at))));

        self
    }
}

/// A menu that opens from a view.
#[crate::dot_helpers]
pub trait ContextMenuExt: IntoView + Sized {
    /// Shows `menu` at the pointer when the right button is released over this view, or below it
    /// when the Menu key or Shift+F10 is pressed while it has focus. It moves with what it was opened on, and closes
    /// when that is scrolled out of sight.
    fn context_menu(self, menu: impl Fn() -> View + 'static) -> View {
        self.context_menu_with(menu, |options| options)
    }

    /// The same, with the options that `options` sets on the defaults.
    fn context_menu_with(
        self,
        menu: impl Fn() -> View + 'static,
        options: impl FnOnce(ContextMenuOptions) -> ContextMenuOptions,
    ) -> View {
        let content = self.into_view();
        let options = options(ContextMenuOptions::default());
        let menu: Rc<dyn Fn() -> View> = Rc::new(menu);

        View::new(Lowered(Box::new(move |context| {
            let open = State::new(false);
            let reopen = State::new(0_u32);
            let at: Rc<RefCell<Option<OpenedAt>>> = Rc::default();
            let place: Rc<RefCell<Option<(WeakTreeRef, ElementId)>>> = Rc::default();
            let menu = menu.clone();
            let anchor = floating_view(
                content.clone(),
                open.binding(),
                Rc::new(move |_| menu()),
                FloatingOptions {
                    boundary: FloatingBoundary::Screen,
                    ..FloatingOptions::default()
                },
                FloatingKind {
                    menu: true,
                    at: Some(at.clone()),
                    reopen: Some(reopen),
                    style_motion: Some(menu_motion),
                    ..FloatingKind::default()
                },
            );
            let (handler_place, environment) = (place.clone(), context.environment().clone());
            let (handler_open, handler_reopen, handler_at) = (open, reopen, at.clone());
            let options = options.clone();
            let tree = context.tree().downgrade();

            handled_then(
                anchor,
                move |_| {
                    handler_ref(ContextMenuHandler {
                        open: handler_open,
                        reopen: handler_reopen,
                        at: handler_at.clone(),
                        options: options.clone(),
                        environment: environment.clone(),
                        place: handler_place.clone(),
                    })
                },
                move |_, id| {
                    *place.borrow_mut() = Some((tree.clone(), id));
                },
            )
            .lower(context)
        })))
    }
}

impl<V: IntoView> ContextMenuExt for V {}

/// The style of the menus inside a view.
#[crate::dot_helpers]
pub trait MenuStyleExt: IntoView + Sized {
    fn menu_style(self, style: impl MenuStyle) -> View {
        self.environment::<MenuStyleKey>(AnyMenuStyle::new(style))
    }
}

impl<V: IntoView> MenuStyleExt for V {}
