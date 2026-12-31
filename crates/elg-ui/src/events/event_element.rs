//! The element of a view that has a handler of events, and the environment values that say how
//! handlers behave.

use crate::environment::prop::Prop;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::events::focus::FocusManager;
use crate::events::focus_ring::Ring;
use crate::events::target::{EventBinding, HandlerRef};
use crate::events::{EventHandler, HoverDelay, PressEvent, contains};
use crate::ext::ModifierFn;
use crate::graphics::paint::{DisplayList, corners_of};
use crate::layout::Layout;
use crate::tree::{Change, ElementId, ElementKind};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_reactive::untrack;
use std::cell::RefCell;
use std::rc::Rc;

/// Whether the views below are disabled: their handlers hear no presses, keys or text, and focus
/// leaves them.
pub struct DisabledKey;

impl EnvironmentKey for DisabledKey {
    type Value = bool;

    const NAME: &'static str = "elg.disabled";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// The hover delay of the handlers below that have none of their own.
pub struct HoverDelayKey;

impl EnvironmentKey for HoverDelayKey {
    type Value = HoverDelay;

    const NAME: &'static str = "elg.hover_delay";

    fn default_value(_: &EnvironmentValues) -> HoverDelay {
        HoverDelay::default()
    }
}

/// Whether the views below are inside a control that takes the presses on them, as a view with
/// `on_click` is. A selectable `Text` inside one does not select.
pub(crate) struct InControlKey;

impl EnvironmentKey for InControlKey {
    type Value = bool;

    const NAME: &'static str = "elg.in_control";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// Whether a `Text` below was given a shape of the pointer by the view around it, which a
/// selectable `Text` then leaves to it.
pub(crate) struct PointerStyleGivenKey;

impl EnvironmentKey for PointerStyleGivenKey {
    type Value = bool;

    const NAME: &'static str = "elg.pointer_style_given";

    fn default_value(_: &EnvironmentValues) -> bool {
        false
    }
}

/// A view's element that hears events. Layout, painting and hit testing pass through to the
/// content, which is its one child.
pub(crate) struct EventElement {
    pub(crate) binding: EventBinding,
    /// The window's focus, and how the ring is drawn when this element has it.
    pub(crate) focus: Option<(FocusManager, Ring)>,
}

impl EventElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for EventElement {
    fn name(&self) -> &'static str {
        "Event"
    }

    fn flows_in_text(&self) -> bool {
        true
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        out.badges.interactive = true;
        if !self.binding.enabled {
            out.property("enabled", "no");
        }
        if self.focus.is_some() {
            out.property("focusable", "yes");
        }
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn accessibility_action(
        &mut self,
        action: &crate::accessibility::AccessibilityAction,
    ) -> Option<Box<dyn FnOnce()>> {
        if action.kind != crate::accessibility::AccessibilityActionKind::Click
            || !self.binding.enabled
        {
            return None;
        }

        let press = self.binding.press_action()?;

        Some(Box::new(move || press(&PressEvent::by_accessibility())))
    }

    fn drag_region_role(&self) -> crate::tree::DragRegionRole {
        match self.binding.handler.try_borrow() {
            Ok(handler) if handler.drags_window() => crate::tree::DragRegionRole::Drag,
            Ok(handler) if handler.covers_frame() => crate::tree::DragRegionRole::Block,
            _ => crate::tree::DragRegionRole::BlockChildren,
        }
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::content(layout, id).map_or(Size::default(), |content| {
            layout.size_that_fits(content, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(content) = Self::content(layout, id) {
            layout.place(content, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        Self::content(layout, id)
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let from = list.commands.len();

        if let Some(content) = Self::content(layout, id) {
            layout.paint(content, list);
        }

        if let Some((focus, ring)) = &self.focus
            && focus.ring_on(id)
        {
            let frame = layout.frame_of(id);
            let corners = corners_of(&list.commands[from..], frame);

            ring.paint(focus, id, frame, corners, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let hit =
            Self::content(layout, id).is_some_and(|content| layout.hit_test(content, point, path));

        // A handler that covers its frame is hit in all of it, where the content is not.
        hit || (self
            .binding
            .handler
            .try_borrow()
            .is_ok_and(|handler| handler.covers_frame())
            && contains(layout.frame_of(id), point))
    }
}

/// What a handler tells what is inside its view: it sets a value of the environment there.
pub(crate) type MarkContent = fn(&mut EnvironmentValues);

/// A view with a handler of events around it.
struct Handled {
    content: View,
    make: Rc<dyn Fn(&LowerContext) -> HandlerRef>,
    /// Set in the environment of the content.
    mark: Option<MarkContent>,
}

impl ViewNode for Handled {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let handler = (self.make)(context);
        let focus = untrack(|| Ring::focus_of(context.environment()));
        let drags_window = handler.borrow().drags_window();

        let id = context.tree().insert(EventElement {
            binding: EventBinding {
                handler,
                enabled: true,
                filtered: true,
                environment: context.environment().clone(),
            },
            focus: focus
                .clone()
                .map(|focus| (focus, untrack(|| Ring::of(context.environment())))),
        });

        if focus.is_some() {
            context.bind_as(
                id,
                "ring",
                Ring::prop(),
                |element: &mut EventElement, ring| match &mut element.focus {
                    Some((_, current)) if *current != ring => {
                        *current = ring;

                        Change::Paint
                    }
                    _ => Change::None,
                },
            );
        }

        // A window drag area moves the window even when it is disabled.
        if !drags_window {
            context.bind_as(
                id,
                "enabled",
                Prop::from_environment(|environment| !environment.get::<DisabledKey>()),
                |element: &mut EventElement, enabled| {
                    element.binding.enabled = enabled;

                    Change::None
                },
            );
        }

        crate::view::update::watch_owned_children(context, id);

        let content = match self.mark {
            Some(mark) => {
                let mut environment = context.environment().clone();

                mark(&mut environment);

                self.content
                    .lower_owned(&context.with_environment(environment))
            }
            None => self.content.lower_owned(context),
        };

        context.tree().attach(id, content);

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Handled>()) else {
            return false;
        };

        match (self.mark, old.mark) {
            (Some(new_mark), Some(old_mark)) if std::ptr::fn_addr_eq(new_mark, old_mark) => {}
            (None, None) => {}
            _ => return false,
        }

        let fresh = (self.make)(context);
        let new_drags = fresh.borrow().drags_window();
        let new_focus = untrack(|| Ring::focus_of(context.environment()));

        let existing = context
            .tree()
            .with_kind_mut(id, |element: &mut EventElement| {
                if element.focus.is_some() != new_focus.is_some() {
                    return None;
                }

                let handler = element.binding.handler.clone();

                element.binding.environment = context.environment().clone();
                if let (Some((current_focus, _)), Some(next_focus)) =
                    (&mut element.focus, new_focus.clone())
                {
                    *current_focus = next_focus;
                }

                Some(handler)
            })
            .flatten();

        let Some(existing) = existing else {
            return false;
        };

        let Ok(mut current) = existing.try_borrow_mut() else {
            return false;
        };
        let fresh_borrowed = fresh.borrow();

        if current.drags_window() != new_drags || !current.update_from(&*fresh_borrowed) {
            return false;
        }

        drop(fresh_borrowed);
        drop(current);

        let mut ok = true;

        if new_focus.is_some() {
            ok &= context.rebind::<EventElement, Ring>(id, "ring", Ring::prop());
        }
        if !new_drags {
            ok &= context.rebind::<EventElement, bool>(
                id,
                "enabled",
                Prop::from_environment(|environment| !environment.get::<DisabledKey>()),
            );
        }

        if !ok {
            return false;
        }

        match self.mark {
            Some(mark) => {
                let mut environment = context.environment().clone();

                mark(&mut environment);

                crate::view::update::update_only_child(
                    &self.content,
                    &old.content,
                    id,
                    &context.with_environment(environment),
                )
            }
            None => {
                crate::view::update::update_only_child(&self.content, &old.content, id, context)
            }
        }
    }
}

/// A handler to share between its element and the dispatcher.
pub(crate) fn handler_ref(handler: impl EventHandler + 'static) -> HandlerRef {
    Rc::new(RefCell::new(handler))
}

/// Puts a handler around `content`. A handler is made for each mount, so it can keep what it
/// needs of a press or a gesture.
pub(crate) fn handled(
    content: impl IntoView,
    make: impl Fn(&LowerContext) -> HandlerRef + 'static,
) -> View {
    View::new(Handled {
        content: content.into_view(),
        make: Rc::new(make),
        mark: None,
    })
}

/// The same, and `mark` is set in the environment of `content`.
pub(crate) fn handled_marking(
    content: impl IntoView,
    make: impl Fn(&LowerContext) -> HandlerRef + 'static,
    mark: MarkContent,
) -> View {
    View::new(Handled {
        content: content.into_view(),
        make: Rc::new(make),
        mark: Some(mark),
    })
}

/// The modifier that gives a view the handler that `make` makes for each mount.
pub(crate) fn handling(make: impl Fn(&LowerContext) -> HandlerRef + 'static) -> impl ModifierFn {
    handling_as(Rc::new(make), None)
}

/// The same, and `mark` is set in the environment of the view.
pub(crate) fn handling_marking(
    make: impl Fn(&LowerContext) -> HandlerRef + 'static,
    mark: MarkContent,
) -> impl ModifierFn {
    handling_as(Rc::new(make), Some(mark))
}

fn handling_as(
    make: Rc<dyn Fn(&LowerContext) -> HandlerRef>,
    mark: Option<MarkContent>,
) -> impl ModifierFn {
    move |content: View| {
        View::new(Handled {
            content,
            make,
            mark,
        })
    }
}
