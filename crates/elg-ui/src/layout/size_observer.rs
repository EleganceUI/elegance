//! Telling a view how big it is in device pixels: after it is laid out, and when its size or the
//! scale of the display changes.

use crate::events::callback;
use crate::tree::{ElementId, TreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_geometry::PixelSize;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What one mount of an observed view remembers: what to tell, and what it last told.
pub(crate) struct SizeObserver {
    action: RefCell<Rc<dyn Fn(PixelSize)>>,
    last: Cell<Option<PixelSize>>,
}

impl SizeObserver {
    /// Tells `size` unless it was told last. Returns the action to run, for the caller to run outside
    /// what it holds.
    pub(crate) fn changed(&self, size: PixelSize) -> Option<Box<dyn FnOnce()>> {
        if self.last.replace(Some(size)) == Some(size) {
            return None;
        }

        let action = self.action.borrow().clone();

        Some(Box::new(move || action(size)))
    }
}

/// The size of `length` points at `scale` device pixels to the point, rounded up, held to what a
/// pixel count holds. A length that is not positive is no pixels.
fn pixels(length: f32, scale: f32) -> u32 {
    let pixels = (length * scale).ceil();

    if pixels.is_nan() || pixels <= 0.0 {
        0
    } else {
        pixels.min(u32::MAX as f32) as u32
    }
}

/// The size in device pixels of a frame of `width` by `height` points.
pub(crate) fn pixel_size(width: f32, height: f32, scale: f32) -> PixelSize {
    PixelSize {
        width: pixels(width, scale),
        height: pixels(height, scale),
    }
}

struct Observed {
    content: View,
    action: Rc<dyn Fn(PixelSize)>,
}

impl ViewNode for Observed {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let id = self.content.lower(context);
        let observer = Rc::new(SizeObserver {
            action: RefCell::new(self.action.clone()),
            last: Cell::new(None),
        });

        context.tree().register_size_observer(id, observer.clone());
        context.tree().add_component(id, observer);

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

        let Some(old) = old.as_any().and_then(|old| old.downcast_ref::<Observed>()) else {
            return UpdateOutcome::Failed;
        };

        let Some(observer) = context
            .tree()
            .component(id, depth)
            .and_then(|entry| entry.downcast::<SizeObserver>().ok())
        else {
            return UpdateOutcome::Failed;
        };

        match self
            .content
            .update_outcome(&old.content, id, depth + 1, context)
        {
            UpdateOutcome::Updated => {
                *observer.action.borrow_mut() = self.action.clone();

                UpdateOutcome::Updated
            }
            UpdateOutcome::Replaced(made) => {
                *observer.action.borrow_mut() = self.action.clone();
                context.tree().move_size_observer(id, made, &observer);
                context.tree().add_component(made, observer);

                UpdateOutcome::Replaced(made)
            }
            UpdateOutcome::Failed => UpdateOutcome::Failed,
        }
    }
}

/// The modifier that observes the size of a view in device pixels.
#[doc(alias = "on_size_change")]
#[crate::dot_helpers]
pub trait SizeObserverExt: IntoView + Sized {
    /// Calls `action` with the size of the view in device pixels once it is laid out, and again when
    /// that size changes, as the view is resized or moved to a display of another scale. It is not
    /// called for what is measured on the way to a layout, nor for a change of place alone, and it
    /// asks for no frame of its own.
    fn on_size_change(self, action: impl FnMut(PixelSize) + 'static) -> View {
        View::new(Observed {
            content: self.into_view(),
            action: callback::action_of(action),
        })
    }
}

impl<V: IntoView> SizeObserverExt for V {}

impl TreeRef {
    /// Tells the observers of the sizes of their views at `scale` device pixels to the point: those
    /// that were placed, and whose size in pixels is not what they were told. A scale that is not
    /// positive tells nothing.
    pub fn notify_render_size(&self, scale: f32) {
        if scale.is_nan() || scale <= 0.0 {
            return;
        }

        let observers: Vec<(ElementId, Rc<SizeObserver>)> = self
            .borrow()
            .size_observers
            .iter()
            .flat_map(|(id, list)| list.iter().map(move |observer| (*id, observer.clone())))
            .collect();
        let mut told = Vec::new();

        for (id, observer) in observers {
            let frame = {
                let tree = self.borrow();
                let layout = tree.get(id).map(|content| &content.layout);

                layout
                    .filter(|layout| layout.placed)
                    .map(|layout| layout.frame)
            };

            if let Some(frame) = frame
                && let Some(tell) = observer.changed(pixel_size(frame.width, frame.height, scale))
            {
                told.push(tell);
            }
        }

        for tell in told {
            elg_core::run_app_code(elg_core::AppCode::Layout, tell);
        }
    }

    pub(crate) fn register_size_observer(&self, id: ElementId, observer: Rc<SizeObserver>) {
        self.borrow_mut()
            .size_observers
            .entry(id)
            .or_default()
            .push(observer);
    }
}
