//! The layer above the views of a window, where floating content is shown: what a view opens near
//! itself, such as a popover. It is drawn over the content of the window, takes the pointer while
//! something in it closes on a press outside, and closes that on Escape.

use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::event_element::handler_ref;
use crate::events::{
    EventHandler, EventResult, KeyEvent, KeyKind, PointerEvent, PointerKind, contains,
};
use crate::floating::{FloatingDismiss, FloatingPlacement, place_floating};
use crate::layout::Layout;
use crate::paint::DisplayList;
use crate::target::EventBinding;
use crate::tree::{ElementId, ElementKind, TreeRef, WeakTreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_platform::Key;
use elg_reactive::Scope;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Content that is shown in a layer, and what makes it.
struct Panel {
    token: u64,
    /// The element it is shown near.
    anchor: ElementId,
    placement: FloatingPlacement,
    dismiss: FloatingDismiss,
    /// Told that the user closed it. When there is none, closing it removes it.
    dismissed: Option<Rc<dyn Fn()>>,
    /// Whether the pointer reaches it. A tooltip lets it through.
    interactive: bool,
    /// The top of what it shows.
    element: ElementId,
    /// Owns what the content made. Ended before the content is removed.
    scope: Option<Scope>,
}

/// What a view gives the layer to show.
pub(crate) struct NewPanel {
    pub anchor: ElementId,
    pub placement: FloatingPlacement,
    pub dismiss: FloatingDismiss,
    pub dismissed: Option<Rc<dyn Fn()>>,
    pub interactive: bool,
    pub element: ElementId,
    pub scope: Scope,
}

struct LayerInner {
    id: Cell<Option<ElementId>>,
    tree: WeakTreeRef,
    /// Oldest first.
    panels: RefCell<Vec<Panel>>,
    next_token: Cell<u64>,
}

/// The layer of a window, as the views in it reach it.
#[derive(Clone)]
pub struct FloatingLayer(Rc<LayerInner>);

/// The layer of the window that the views below are in.
pub struct FloatingLayerKey;

impl EnvironmentKey for FloatingLayerKey {
    type Value = Option<FloatingLayer>;

    const NAME: &'static str = "elg.floating_layer";

    fn default_value(_: &EnvironmentValues) -> Option<FloatingLayer> {
        None
    }
}

impl FloatingLayer {
    fn new(tree: &TreeRef) -> Self {
        Self(Rc::new(LayerInner {
            id: Cell::new(None),
            tree: tree.downgrade(),
            panels: RefCell::new(Vec::new()),
            next_token: Cell::new(1),
        }))
    }

    /// Shows `panel` above what is in the layer. Returns the token that removes it.
    pub(crate) fn add(&self, panel: NewPanel) -> u64 {
        let token = self.0.next_token.get();

        self.0.next_token.set(token + 1);

        if let (Some(tree), Some(id)) = (self.0.tree.upgrade(), self.0.id.get()) {
            tree.attach(id, panel.element);
            tree.invalidate_layout(id);
        }

        self.0.panels.borrow_mut().push(Panel {
            token,
            anchor: panel.anchor,
            placement: panel.placement,
            dismiss: panel.dismiss,
            dismissed: panel.dismissed,
            interactive: panel.interactive,
            element: panel.element,
            scope: Some(panel.scope),
        });

        token
    }

    /// Ends what the panel shows, and removes it. Content inside that is shown in the layer too is
    /// removed with it, so the panel is out of the list before anything ends.
    pub(crate) fn remove(&self, token: u64) {
        let panel = {
            let mut panels = self.0.panels.borrow_mut();

            panels
                .iter()
                .position(|panel| panel.token == token)
                .map(|index| panels.remove(index))
        };

        let Some(mut panel) = panel else {
            return;
        };

        // What the content made ends before its elements go.
        drop(panel.scope.take());

        if let Some(tree) = self.0.tree.upgrade() {
            tree.remove(panel.element);

            if let Some(id) = self.0.id.get() {
                tree.invalidate_layout(id);
            }
        }
    }

    /// The newest panel that a press outside closes, or that Escape closes.
    fn top(&self, escape: bool) -> Option<usize> {
        self.0.panels.borrow().iter().rposition(|panel| {
            if escape {
                panel.dismiss.escape
            } else {
                panel.dismiss.outside_click
            }
        })
    }

    /// Whether `point`, in the space of the layer, is on a panel from `from` on that the pointer
    /// reaches.
    fn on_panel(&self, from: usize, point: Point) -> bool {
        let Some(tree) = self.0.tree.upgrade() else {
            return false;
        };

        self.0
            .panels
            .borrow()
            .iter()
            .skip(from)
            .filter(|panel| panel.interactive)
            .filter_map(|panel| tree.frame(panel.element))
            .any(|frame| contains(frame, point))
    }

    /// Closes the panel the way the user does: its view is told, and takes it down by its binding,
    /// after the event. A panel nobody follows goes now.
    fn dismiss(&self, index: usize) {
        let (token, dismissed) = {
            let panels = self.0.panels.borrow();

            match panels.get(index) {
                Some(panel) => (panel.token, panel.dismissed.clone()),
                None => return,
            }
        };

        match dismissed {
            Some(dismissed) => dismissed(),
            None => self.remove(token),
        }
    }

    /// What is shown, oldest first: the element and whether the pointer reaches it.
    fn shown(&self) -> Vec<(ElementId, bool)> {
        self.0
            .panels
            .borrow()
            .iter()
            .map(|panel| (panel.element, panel.interactive))
            .collect()
    }
}

/// Closes what is shown in the layer when the user presses outside it or presses Escape.
struct LayerHandler {
    layer: FloatingLayer,
}

impl EventHandler for LayerHandler {
    fn pointer(&mut self, event: &PointerEvent, _frame: Rect) -> EventResult {
        if event.kind != PointerKind::Down {
            return EventResult::NONE;
        }

        let Some(index) = self.layer.top(false) else {
            return EventResult::NONE;
        };

        // A press on a panel, or on a newer one, that nothing in it took is not outside it.
        if self.layer.on_panel(index, event.location) {
            return EventResult::consumed();
        }

        self.layer.dismiss(index);

        EventResult {
            consumed: true,
            redraw: true,
            cancellable: false,
        }
    }

    fn key(&mut self, event: &KeyEvent) -> EventResult {
        if event.kind != KeyKind::Down || event.key != Key::Escape {
            return EventResult::NONE;
        }

        let Some(index) = self.layer.top(true) else {
            return EventResult::NONE;
        };

        self.layer.dismiss(index);

        EventResult {
            consumed: true,
            redraw: true,
            cancellable: false,
        }
    }
}

/// Holds the content of the window, and what is shown above it.
struct FloatingLayerElement {
    layer: FloatingLayer,
    binding: EventBinding,
}

impl FloatingLayerElement {
    fn content(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl FloatingLayerElement {
    /// Puts what is shown where its anchor is now. The anchors are where they are drawn, which a
    /// scrolling view moves without a layout, so this also runs when the layer is painted and hit.
    fn follow_anchors(&self, layout: &mut Layout<'_>, id: ElementId, bounds: Rect) {
        // The anchors are where they are drawn, and what is shown here is drawn moved by what moves
        // this layer, so it is put that much back.
        let moved = layout.drawn_shift(id);
        let panels: Vec<(ElementId, ElementId, FloatingPlacement)> = self
            .layer
            .0
            .panels
            .borrow()
            .iter()
            .map(|panel| (panel.element, panel.anchor, panel.placement))
            .collect();

        for (element, anchor, placement) in panels {
            if !layout.contains(anchor) {
                continue;
            }

            // Its own size, up to the layer's.
            let mut size = layout.size_that_fits(element, ProposedSize::default());

            if size.width > bounds.width || size.height > bounds.height {
                size = layout.size_that_fits(
                    element,
                    ProposedSize {
                        width: Some(size.width.min(bounds.width)),
                        height: Some(size.height.min(bounds.height)),
                    },
                );
            }

            let shift = layout.drawn_shift(anchor);
            let anchor = layout
                .frame_of(anchor)
                .translated(shift.x - moved.x, shift.y - moved.y);
            let origin = place_floating(size, anchor, &placement, bounds);

            layout.place(
                element,
                origin,
                ProposedSize {
                    width: Some(size.width),
                    height: Some(size.height),
                },
            );
        }
    }
}

impl ElementKind for FloatingLayerElement {
    fn name(&self) -> &'static str {
        "FloatingLayer"
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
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

        self.follow_anchors(layout, id, bounds);
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let bounds = layout.frame_of(id);

        self.follow_anchors(layout, id, bounds);

        if let Some(content) = Self::content(layout, id) {
            layout.paint(content, list);
        }

        for (element, _) in self.layer.shown() {
            layout.paint(element, list);
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        let bounds = layout.frame_of(id);

        self.follow_anchors(layout, id, bounds);

        // The newest is in front.
        for (element, interactive) in self.layer.shown().into_iter().rev() {
            if interactive && layout.hit_test(element, point, path) {
                return true;
            }
        }

        // While something closes on a press outside, the press is the layer's.
        if self.layer.top(false).is_some() {
            return true;
        }

        Self::content(layout, id).is_some_and(|content| layout.hit_test(content, point, path))
    }
}

/// A view in a layer for what is shown above it.
struct WindowLayer {
    content: View,
}

impl ViewNode for WindowLayer {
    fn lower(&self, context: &LowerContext) -> ElementId {
        let layer = FloatingLayer::new(context.tree());
        let binding = EventBinding {
            handler: handler_ref(LayerHandler {
                layer: layer.clone(),
            }),
            enabled: true,
            filtered: false,
            environment: context.environment().clone(),
        };
        let id = context.tree().insert(FloatingLayerElement {
            layer: layer.clone(),
            binding,
        });

        layer.0.id.set(Some(id));

        let mut environment = context.environment().clone();

        environment.set::<FloatingLayerKey>(Some(layer));

        let content = self.content.lower(&context.with_environment(environment));

        context.tree().attach(id, content);

        id
    }
}

/// `content` with a layer over it, where the views inside show what floats. A window has one.
pub fn window_layer(content: impl IntoView) -> View {
    View::new(WindowLayer {
        content: content.into_view(),
    })
}
