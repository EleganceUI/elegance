//! The tab view: a strip of tabs bound to a selection value, mounting only the active tab's
//! content. A style draws the tab bar and arranges it around the content.

use crate::accessibility::{AccessRole, AccessibilitySpec, with_accessibility};
use crate::controls::button::{Button, ButtonConfiguration, ButtonExt, ButtonStyle, IntoLabel};
use crate::controls::control::IntoBinding;
use crate::environment::environment_ext::EnvironmentExt;
use crate::environment::prop::Prop;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::handlers::EventExt;
use crate::events::{KeyKind, PointerStyle};
use crate::graphics::decoration::DecorationExt;
use crate::graphics::effects::EffectsExt;
use crate::graphics::paint::DisplayList;
use crate::graphics::shapes::{Rectangle, Shape, ShapeExt};
use crate::layout::Layout;
use crate::layout::container::{ContainerLayout, container};
use crate::layout::modifiers::{FlexibleFrameOptions, LayoutChild, ViewExt};
use crate::stacks::{HStack, Spacer, VStack};
use crate::styles::theme::{ThemeColor, TintKey};
use crate::text::font::{Font, FontExt, Weight};
use crate::tree::{ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::throw_usage;
use elg_geometry::{
    EdgeInsets, HorizontalAlignment, Point, ProposedSize, Rect, Size, VerticalAlignment,
};
use elg_paint::{Color, ShapeStyle};
use elg_platform::Key;
use elg_reactive::{Binding, Scope, effect, on_scope_end, untrack};
use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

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

/// What a [`TabViewStyle`] draws a tab view from: the tab labels, the active tab index, selection
/// callback, placement, and the lazily mounted active content view.
#[derive(Clone)]
pub struct TabViewConfiguration {
    labels: Vec<View>,
    placement: TabPlacement,
    selected: Rc<dyn Fn() -> Option<usize>>,
    select: Rc<dyn Fn(usize)>,
    content: View,
}

impl TabViewConfiguration {
    /// The tab labels, in order.
    pub fn labels(&self) -> &[View] {
        &self.labels
    }

    /// Which side of the content the tab bar sits on.
    pub fn placement(&self) -> TabPlacement {
        self.placement
    }

    /// The index of the currently selected tab, or none if the selection matches no tab. A tracked
    /// read.
    pub fn selected(&self) -> Option<usize> {
        (self.selected)()
    }

    /// Selects the tab at `index`. Out-of-bounds indices are ignored.
    pub fn select(&self, index: usize) {
        if index < self.labels.len() {
            (self.select)(index);
        }
    }

    /// The active tab's content view, switching dynamically as the selection changes.
    pub fn content(&self) -> View {
        self.content.clone()
    }
}

/// How a tab view looks. The tab view owns selection binding and lazy content mounting; the style
/// draws the tab strip and arranges it with the content.
pub trait TabViewStyle: 'static {
    fn make_body(&self, tabs: TabViewConfiguration) -> View;
}

/// A style of tab views as the environment holds it.
#[derive(Clone)]
pub struct AnyTabViewStyle(Rc<dyn TabViewStyle>);

impl AnyTabViewStyle {
    pub fn new(style: impl TabViewStyle) -> Self {
        Self(Rc::new(style))
    }
}

/// The style of the tab views below, which is read when a tab view is made.
pub struct TabViewStyleKey;

impl EnvironmentKey for TabViewStyleKey {
    type Value = AnyTabViewStyle;

    const NAME: &'static str = "elg.tab_view_style";

    fn default_value(_: &EnvironmentValues) -> AnyTabViewStyle {
        AnyTabViewStyle::new(UnderlineTabViewStyle)
    }
}

/// The style of the tab views inside a view.
#[crate::dot_helpers]
pub trait TabViewExt: IntoView + Sized {
    fn tab_view_style(self, style: impl TabViewStyle) -> View {
        self.environment::<TabViewStyleKey>(AnyTabViewStyle::new(style))
    }
}

impl<V: IntoView> TabViewExt for V {}

/// One tab inside a [`TabView`], carrying a selection value, a label, and its content view.
pub struct Tab<T: 'static> {
    value: T,
    label: View,
    content: View,
}

#[crate::dot_helpers]
impl<T: 'static> Tab<T> {
    pub fn new(value: T, label: impl IntoLabel) -> Self {
        Self {
            value,
            label: label.into_label(),
            content: View::empty(),
        }
    }

    /// Sets the content shown while this tab is selected.
    pub fn content(mut self, content: impl IntoView) -> Self {
        self.content = content.into_view();

        self
    }
}

struct TabEntry<T: 'static> {
    value: T,
    label: View,
    content: View,
}

impl<T: 'static> ViewNode for TabEntry<T> {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, _context: &LowerContext) -> ElementId {
        throw_usage("Tab must be placed directly inside a TabView");
    }
}

impl<T: 'static> IntoView for Tab<T> {
    fn into_view(self) -> View {
        View::new(TabEntry {
            value: self.value,
            label: self.label,
            content: self.content,
        })
    }
}

/// A tabbed container bound to a selection value `T`, displaying one tab's content at a time.
pub struct TabView<T: 'static> {
    selection: Binding<T>,
    placement: TabPlacement,
    tabs: Vec<(T, View, View)>,
}

#[crate::dot_helpers]
impl<T: PartialEq + Clone + 'static> TabView<T> {
    pub fn new(selection: impl IntoBinding<T>) -> Self {
        Self {
            selection: selection.into_binding(),
            placement: TabPlacement::Top,
            tabs: Vec::new(),
        }
    }

    /// Sets which side of the content the tab bar is placed on.
    pub fn placement(mut self, placement: impl Into<TabPlacement>) -> Self {
        self.placement = placement.into();

        self
    }

    /// Appends a tab with `value`, `label`, and `content`.
    pub fn tab(mut self, value: T, label: impl IntoLabel, content: impl IntoView) -> Self {
        self.tabs
            .push((value, label.into_label(), content.into_view()));

        self
    }

    /// Appends tabs built as [`Tab`] views (used by `TabView(selected) { Tab(..) { .. } }` in
    /// `elg!`).
    pub fn tabs(mut self, views: impl IntoIterator<Item = View>) -> Self {
        for view in views {
            if let Some(entry) = view.downcast_node::<TabEntry<T>>() {
                self.tabs.push((
                    entry.value.clone(),
                    entry.label.clone(),
                    entry.content.clone(),
                ));
            } else {
                throw_usage("TabView children must be Tab views matching its selection type");
            }
        }

        self
    }
}

impl<T: PartialEq + Clone + 'static> IntoView for TabView<T> {
    fn into_view(self) -> View {
        let mut values = Vec::with_capacity(self.tabs.len());
        let mut labels = Vec::with_capacity(self.tabs.len());
        let mut contents = Vec::with_capacity(self.tabs.len());

        for (value, label, content) in self.tabs {
            values.push(value);
            labels.push(label);
            contents.push(content);
        }

        let values = Rc::new(values);
        let selected: Rc<dyn Fn() -> Option<usize>> = {
            let (selection, values) = (self.selection, values.clone());
            Rc::new(move || {
                let current = selection.get();
                values.iter().position(|v| *v == current)
            })
        };
        let select: Rc<dyn Fn(usize)> = {
            let selection = self.selection;
            Rc::new(move |index| {
                if let Some(value) = values.get(index) {
                    selection.set(value.clone());
                }
            })
        };
        let content = View::new(ActiveTabContent {
            selected: selected.clone(),
            contents: Rc::new(contents),
        });

        View::new(TabViewNode {
            configuration: TabViewConfiguration {
                labels,
                placement: self.placement,
                selected,
                select,
                content,
            },
        })
    }
}

struct TabViewNode {
    configuration: TabViewConfiguration,
}

// TODO(update): update in place (`ViewNode::update`) by swapping tab entries while preserving the
// active tab's mounted state when its index and content are unchanged.
impl ViewNode for TabViewNode {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let style = untrack(|| context.environment().get::<TabViewStyleKey>());

        style.0.make_body(self.configuration.clone()).lower(context)
    }
}

/// Mounts only the currently selected tab's content view, disposing the previous tab's scope when
/// switching tabs.
struct ActiveTabContent {
    selected: Rc<dyn Fn() -> Option<usize>>,
    contents: Rc<Vec<View>>,
}

#[derive(Default)]
struct ActiveSlot {
    index: Option<usize>,
    scope: Option<Scope>,
    element: Option<ElementId>,
}

struct ActiveTabElement;

impl ElementKind for ActiveTabElement {
    fn name(&self) -> &'static str {
        "TabContent"
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        layout
            .children(id)
            .first()
            .copied()
            .map_or(Size::default(), |child| {
                layout.size_that_fits(child, proposal)
            })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(child) = layout.children(id).first().copied() {
            layout.place(child, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(child) = layout.children(id).first().copied() {
            layout.paint(child, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        layout
            .children(id)
            .first()
            .copied()
            .is_some_and(|child| layout.hit_test(child, point, path))
    }
}

impl ViewNode for ActiveTabContent {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = context.tree().insert(ActiveTabElement);
        let slot: Rc<RefCell<ActiveSlot>> = Rc::default();
        let selected = self.selected.clone();
        let contents = self.contents.clone();
        let context = context.clone();

        let cleanup = slot.clone();
        on_scope_end(move || {
            let mut slot = cleanup.borrow_mut();
            drop(slot.scope.take());
            slot.element = None;
        });

        effect(move || {
            let next = selected();
            let mut active = slot.borrow_mut();

            if active.element.is_some() && active.index == next {
                return;
            }

            // End the previous tab's scope before removing its element tree.
            drop(active.scope.take());
            if let Some(old) = active.element.take() {
                context.tree().remove(old);
            }

            active.index = next;
            if let Some(index) = next
                && let Some(view) = contents.get(index)
            {
                let scope = Scope::new();
                let child = scope.run(|| view.lower(&context));
                context.tree().attach(id, child);
                active.scope = Some(scope);
                active.element = Some(child);
            }

            context.tree().invalidate_layout(id);
        });

        id
    }
}

struct UnderlineTabButtonStyle {
    selected: Rc<dyn Fn() -> bool>,
    placement: TabPlacement,
}

impl ButtonStyle for UnderlineTabButtonStyle {
    fn make_body(&self, button: ButtonConfiguration) -> View {
        let (state, selected) = (button.clone(), self.selected.clone());
        let foreground = Prop::from_environment(move |environment: &EnvironmentValues| {
            if !state.is_enabled() {
                environment.color(ThemeColor::Tertiary)
            } else if selected() || state.is_hovered() {
                environment.color(ThemeColor::Primary)
            } else {
                environment.color(ThemeColor::Secondary)
            }
        });

        let selected_bar = self.selected.clone();
        let indicator = Prop::from_environment(move |environment: &EnvironmentValues| {
            ShapeStyle::Color(if selected_bar() {
                environment.get::<TintKey>()
            } else {
                Color::CLEAR
            })
        });

        let state = button.clone();
        let hover_bg = Prop::from_environment(move |environment: &EnvironmentValues| {
            let color = if !state.is_enabled() {
                Color::CLEAR
            } else if state.is_pressed() {
                environment.color(ThemeColor::Outline).with_opacity(0.32)
            } else if state.is_hovered() {
                environment.color(ThemeColor::Outline).with_opacity(0.16)
            } else {
                Color::CLEAR
            };
            ShapeStyle::Color(color)
        });

        let state = button.clone();
        let cursor = Prop::from_fn(move || {
            if state.is_enabled() {
                PointerStyle::Pointer
            } else {
                PointerStyle::Automatic
            }
        });

        let label = button
            .label()
            .font(Font::platform(13.0, Weight::Medium))
            .foreground_style(foreground)
            .fixed_size_axes(true, false)
            .padding_insets(EdgeInsets::symmetric(12.0, 8.0));

        let body = if self.placement.is_horizontal() {
            let bar = Rectangle
                .fill(indicator)
                .frame_flexible(FlexibleFrameOptions {
                    max_width: Some(f32::INFINITY),
                    min_height: Some(2.0),
                    max_height: Some(2.0),
                    ..FlexibleFrameOptions::default()
                });
            let align = match self.placement {
                TabPlacement::Top => elg_geometry::Alignment::BOTTOM,
                TabPlacement::Bottom => elg_geometry::Alignment::TOP,
                _ => unreachable!(),
            };

            label.overlay_aligned(bar, align)
        } else {
            let bar = Rectangle
                .fill(indicator)
                .frame_flexible(FlexibleFrameOptions {
                    min_width: Some(2.0),
                    max_width: Some(2.0),
                    max_height: Some(f32::INFINITY),
                    ..FlexibleFrameOptions::default()
                });
            let align = match self.placement {
                TabPlacement::Leading => elg_geometry::Alignment::TRAILING,
                TabPlacement::Trailing => elg_geometry::Alignment::LEADING,
                _ => unreachable!(),
            };

            label
                .frame_flexible(FlexibleFrameOptions {
                    max_width: Some(f32::INFINITY),
                    alignment: elg_geometry::Alignment::LEADING,
                    ..FlexibleFrameOptions::default()
                })
                .overlay_aligned(bar, align)
        };

        body.background_in(hover_bg, Shape::rounded_rectangle(6.0))
            .pointer_style(cursor)
    }
}

/// Vertical tab strip layout: sizes horizontally to the widest tab label (clamped to the
/// proposed width) and stretches every tab button to that uniform width so hover fills and
/// indicator bars align flush against the divider.
#[derive(Debug, Clone, Copy, PartialEq)]
struct VerticalTabStripLayout {
    spacing: f32,
}

impl ContainerLayout for VerticalTabStripLayout {
    fn same_as(&self, other: &dyn Any) -> bool {
        crate::view::same_value(self, other)
    }

    fn size_that_fits(
        &self,
        layout: &mut Layout<'_>,
        proposal: ProposedSize,
        children: &[LayoutChild],
    ) -> Size {
        let mut max_w = 0.0_f32;
        let mut total_h = 0.0_f32;

        for (i, child) in children.iter().enumerate() {
            let size = child.size_that_fits(layout, ProposedSize::default());
            max_w = max_w.max(size.width);
            total_h += size.height;
            if i > 0 {
                total_h += self.spacing;
            }
        }

        if let Some(limit) = proposal.width
            && limit.is_finite()
        {
            max_w = max_w.min(limit.max(0.0));
        }

        let height = proposal
            .height
            .filter(|h| h.is_finite())
            .map_or(total_h, |h| h.max(total_h));

        Size::new(max_w, height)
    }

    fn place_children(
        &self,
        layout: &mut Layout<'_>,
        bounds: Rect,
        _proposal: ProposedSize,
        children: &[LayoutChild],
    ) {
        let child_proposal = ProposedSize {
            width: Some(bounds.width.max(0.0)),
            height: None,
        };
        let mut y = bounds.y;

        for child in children {
            let size = child.size_that_fits(layout, child_proposal);
            child.place(layout, Point::new(bounds.x, y), child_proposal);
            y += size.height + self.spacing;
        }
    }
}

/// The default tab view look: a tab strip with an accent indicator bar along the active tab,
/// separated from the content by a thin hairline.
#[derive(Debug, Clone, Copy, Default)]
pub struct UnderlineTabViewStyle;

impl TabViewStyle for UnderlineTabViewStyle {
    fn make_body(&self, tabs: TabViewConfiguration) -> View {
        let count = tabs.labels().len();
        let placement = tabs.placement();

        let buttons: Vec<View> = tabs
            .labels()
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let (chosen, choose) = (tabs.clone(), tabs.clone());
                let is_selected: Rc<dyn Fn() -> bool> =
                    Rc::new(move || chosen.selected() == Some(index));
                let button = Button::new(label.clone(), move || choose.select(index))
                    .into_view()
                    .button_style(UnderlineTabButtonStyle {
                        selected: is_selected.clone(),
                        placement,
                    });

                with_accessibility(
                    button,
                    AccessibilitySpec {
                        role: Some(AccessRole::Tab),
                        selected: Some(is_selected),
                        ..AccessibilitySpec::default()
                    },
                )
            })
            .collect();

        let strip = if placement.is_horizontal() {
            HStack::new()
                .alignment(VerticalAlignment::Center)
                .spacing(2.0)
                .children(buttons)
                .child(Spacer::new())
                .into_view()
        } else {
            container(VerticalTabStripLayout { spacing: 2.0 }, buttons)
        };

        let nav = tabs.clone();
        let horizontal = placement.is_horizontal();
        let strip = strip.on_key(move |event| {
            if event.kind != KeyKind::Down || count == 0 {
                return false;
            }
            let step = match (horizontal, event.key) {
                (true, Key::Right) | (false, Key::Down) => 1isize,
                (true, Key::Left) | (false, Key::Up) => -1isize,
                _ => return false,
            };
            let current = untrack(|| nav.selected()).unwrap_or(0) as isize;
            let next = (current + step).rem_euclid(count as isize) as usize;
            nav.select(next);
            true
        });

        let divider = if horizontal {
            Rectangle
                .fill(ThemeColor::Outline)
                .frame_flexible(FlexibleFrameOptions {
                    max_width: Some(f32::INFINITY),
                    min_height: Some(1.0),
                    max_height: Some(1.0),
                    ..FlexibleFrameOptions::default()
                })
        } else {
            Rectangle
                .fill(ThemeColor::Outline)
                .frame_flexible(FlexibleFrameOptions {
                    min_width: Some(1.0),
                    max_width: Some(1.0),
                    max_height: Some(f32::INFINITY),
                    ..FlexibleFrameOptions::default()
                })
        };

        let content = tabs
            .content()
            .frame_flexible(FlexibleFrameOptions {
                max_width: Some(f32::INFINITY),
                max_height: Some(f32::INFINITY),
                alignment: elg_geometry::Alignment::TOP_LEADING,
                ..FlexibleFrameOptions::default()
            })
            .clipped();

        match placement {
            TabPlacement::Top => VStack::new()
                .alignment(HorizontalAlignment::Leading)
                .spacing(0.0)
                .child(strip)
                .child(divider)
                .child(content)
                .into_view(),
            TabPlacement::Bottom => VStack::new()
                .alignment(HorizontalAlignment::Leading)
                .spacing(0.0)
                .child(content)
                .child(divider)
                .child(strip)
                .into_view(),
            TabPlacement::Leading => HStack::new()
                .alignment(VerticalAlignment::Top)
                .spacing(0.0)
                .child(strip)
                .child(divider)
                .child(content)
                .into_view(),
            TabPlacement::Trailing => HStack::new()
                .alignment(VerticalAlignment::Top)
                .spacing(0.0)
                .child(content)
                .child(divider)
                .child(strip)
                .into_view(),
        }
    }
}
