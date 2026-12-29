//! Active in-app drag session state, floating preview management, dynamic destination
//! retargeting, payload delivery, and cancellation.

use super::*;
use crate::environment::{EnvironmentScope, EnvironmentValues};
use crate::events::drag_drop::{DragOutcome, DragStart, DraggableRuntime, DropDestinationBinding};
use crate::floating::floating_layer::{FloatingLayer, FloatingLayerKey};
use crate::view::LowerContext;
use elg_reactive::{Scope, untrack};
use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// RAII handle for a drag preview mounted in the window's floating layer.
pub(super) struct DragPreviewHandle {
    layer: FloatingLayer,
    token: u64,
    position: Rc<Cell<Point>>,
}

impl DragPreviewHandle {
    fn move_to(&self, position: Point) {
        self.position.set(position);
        self.layer.invalidate_overlay();
    }
}

impl Drop for DragPreviewHandle {
    fn drop(&mut self) {
        self.layer.remove(self.token);
    }
}

/// An active in-app drag session tracked by [`EventDispatcher`].
pub(super) struct InAppDragSession {
    pub(super) source: ElementId,
    pub(super) button: PointerButton,
    pub(super) payload_type: TypeId,
    make_payload: Rc<dyn Fn() -> Box<dyn Any>>,
    payload: Box<dyn Any>,
    pub(super) location: Point,
    pub(super) target: Option<(ElementId, DropDestinationBinding)>,
    runtime: Rc<RefCell<DraggableRuntime>>,
    preview: Option<DragPreviewHandle>,
    /// The scroll view that the drag scrolls.
    scrolls: Option<ElementId>,
}

impl EventDispatcher {
    /// Starts an in-app drag session from `source` using the activated [`DragStart`].
    pub(super) fn begin_in_app_drag(&mut self, source: ElementId, start: DragStart) -> bool {
        if self.in_app_drag.is_some() {
            self.cancel_in_app_drag();
        }

        let mut payload: Option<Box<dyn Any>> = None;

        run_app_code(AppCode::EventHandler, || {
            payload = Some((start.make_payload)());
        });

        let Some(payload) = payload else {
            start.runtime.borrow_mut().active = false;

            return false;
        };

        let dragging = start.runtime.borrow().dragging;

        if let Some(binding) = dragging {
            binding.set(true);
        }

        if let Some(on_begin) = start.on_begin {
            run_app_code(AppCode::EventHandler, || on_begin());
        }

        let preview = start.preview.and_then(|make_preview| {
            let offset = start.runtime.borrow().preview_offset;
            let origin = Point::new(start.location.x + offset.x, start.location.y + offset.y);

            self.mount_drag_preview(&start.environment, make_preview, origin)
        });

        self.in_app_drag = Some(InAppDragSession {
            source,
            button: start.button,
            payload_type: start.payload_type,
            make_payload: start.make_payload,
            payload,
            location: start.location,
            target: None,
            runtime: start.runtime,
            preview,
            scrolls: None,
        });
        self.tree.hold(Some(source));

        self.retarget_in_app_drag(start.location);

        true
    }

    /// Updates the floating drag preview and retargets drop destinations at `location`.
    pub(super) fn move_in_app_drag(&mut self, location: Point) -> bool {
        let Some(session) = &mut self.in_app_drag else {
            return false;
        };

        session.location = location;

        if let Some(preview) = &session.preview {
            let offset = session.runtime.borrow().preview_offset;

            preview.move_to(Point::new(location.x + offset.x, location.y + offset.y));
        }

        self.retarget_in_app_drag(location);

        true
    }

    /// Finishes the active drag at `location`, delivering the payload to the innermost accepting
    /// destination (falling back to enclosing destinations if rejected).
    pub(super) fn finish_in_app_drag(&mut self, location: Point) -> bool {
        let Some(mut session) = self.in_app_drag.take() else {
            return false;
        };

        session.location = location;
        self.let_go(&session);

        // Drop the floating preview immediately before invoking user drop callbacks.
        drop(session.preview.take());

        if let Some((_, binding)) = session.target.take() {
            self.tell_destination_targeted(&binding, false);
        }

        let candidates =
            self.matching_destinations(location, session.payload_type, &*session.payload);
        let mut accepted = false;
        let mut current_payload = Some(session.payload);

        for (index, (id, _, local)) in candidates.iter().enumerate() {
            if !self.tree.contains(*id) {
                continue;
            }

            let Some(fresh) = self
                .tree
                .event_target(*id)
                .and_then(|target| target.drop_destination_binding())
            else {
                continue;
            };

            if fresh.payload_type != session.payload_type {
                continue;
            }

            let payload = match current_payload.take() {
                Some(payload) => payload,
                None => {
                    let mut rebuilt: Option<Box<dyn Any>> = None;

                    run_app_code(AppCode::EventHandler, || {
                        rebuilt = Some((session.make_payload)());
                    });

                    let Some(rebuilt) = rebuilt else {
                        break;
                    };

                    rebuilt
                }
            };

            let mut took = false;

            run_app_code(AppCode::EventHandler, || {
                took = (fresh.on_drop)(payload, *local);
            });

            if took {
                accepted = true;
                break;
            }

            // If no more candidates remain, avoid rebuilding the payload.
            if index + 1 >= candidates.len() {
                break;
            }
        }

        let outcome = if accepted {
            DragOutcome::Dropped
        } else {
            DragOutcome::Missed
        };

        self.end_drag_runtime(&session.runtime, outcome);

        true
    }

    /// Cancels the active in-app drag session, removing the preview, clearing target state, and
    /// reporting [`DragOutcome::Cancelled`].
    pub(super) fn cancel_in_app_drag(&mut self) -> bool {
        let Some(mut session) = self.in_app_drag.take() else {
            return false;
        };

        self.let_go(&session);
        drop(session.preview.take());

        if let Some((_, binding)) = session.target.take() {
            self.tell_destination_targeted(&binding, false);
        }

        self.end_drag_runtime(&session.runtime, DragOutcome::Cancelled);

        true
    }

    /// Untargets the currently targeted destination without ending the drag (e.g. when the pointer
    /// leaves the window).
    pub(super) fn untarget_in_app_drag(&mut self) -> bool {
        let Some(session) = &mut self.in_app_drag else {
            return false;
        };

        if let Some((_, binding)) = session.target.take() {
            self.tell_destination_targeted(&binding, false);

            return true;
        }

        false
    }

    /// Ends what the drag asked of the views that it came from and went over.
    fn let_go(&self, session: &InAppDragSession) {
        self.tree.hold(None);

        if let Some(view) = session.scrolls.and_then(|id| self.tree.event_target(id)) {
            view.drift(Point::default());
        }
    }

    /// Scrolls the innermost view at whose edge the drag is, if there is more of it that way. The one that scrolls and
    /// those that the drag came from also do while it is past their edge, over nothing else that takes it.
    fn scroll_in_app_drag(&mut self, location: Point) {
        let Some(session) = &self.in_app_drag else {
            return;
        };
        let before = session.scrolls;
        let speed = |view: EventTarget| {
            let speed = view.drag_speed(self.tree.map_to_local(view.id(), location));

            (speed != Point::default()).then_some((view, speed))
        };
        let inside = self.scroll_path_at(location).into_iter().rev();
        let left = before.and_then(|id| self.tree.event_target(id));
        let past = left
            .into_iter()
            .chain(self.chain_to(session.source).into_iter().rev());
        let found = inside
            .filter_map(speed)
            .find(|(view, _)| before == Some(view.id()) || self.has_part_in(view.id(), session))
            .or_else(|| {
                past.filter_map(speed).find(|(view, _)| {
                    let around = self.ancestor_ids(view.id());

                    session
                        .target
                        .as_ref()
                        .is_none_or(|(target, _)| around.contains(target))
                })
            });
        let now = found.as_ref().map(|(view, _)| view.id());

        if let Some((view, speed)) = found {
            view.drift(speed);
        }

        if before != now
            && let Some(before) = before.and_then(|id| self.tree.event_target(id))
        {
            before.drift(Point::default());
        }

        if let Some(session) = &mut self.in_app_drag {
            session.scrolls = now;
        }
    }

    /// Whether the drag began in the view, or could be dropped in it or on what is around it.
    fn has_part_in(&self, view: ElementId, session: &InAppDragSession) -> bool {
        let takes = |id: ElementId| {
            self.tree
                .event_target(id)
                .and_then(|target| target.drop_destination_binding())
                .is_some_and(|binding| binding.payload_type == session.payload_type)
        };

        if self.ancestor_ids(session.source).contains(&view)
            || self.ancestor_ids(view).into_iter().any(takes)
        {
            return true;
        }

        let mut inside = self.tree.children(view);

        while let Some(id) = inside.pop() {
            if takes(id) {
                return true;
            }

            inside.extend(self.tree.children(id));
        }

        false
    }

    /// Recomputes the active drop destination under `location` in window coordinates, and what scrolls there.
    pub(super) fn retarget_in_app_drag(&mut self, location: Point) {
        let (found, move_call) = {
            let Some(session) = &self.in_app_drag else {
                return;
            };
            let candidate = self
                .matching_destinations(location, session.payload_type, &*session.payload)
                .into_iter()
                .next();

            match candidate {
                Some((id, binding, local)) => {
                    let on_move = binding.on_move.clone();

                    (Some((id, binding)), on_move.map(|cb| (cb, local)))
                }
                None => (None, None),
            }
        };

        let before = {
            let Some(session) = &mut self.in_app_drag else {
                return;
            };
            let same = match (&session.target, &found) {
                (Some((before, _)), Some((now, _))) => before == now,
                (None, None) => true,
                _ => false,
            };

            if same {
                session.target = found;
                None
            } else {
                Some(std::mem::replace(&mut session.target, found))
            }
        };

        if let Some(before) = before {
            if let Some((_, binding)) = before {
                self.tell_destination_targeted(&binding, false);
            }

            let now = self
                .in_app_drag
                .as_ref()
                .and_then(|session| session.target.as_ref().map(|(_, binding)| binding.clone()));

            if let Some(binding) = now {
                self.tell_destination_targeted(&binding, true);
            }
        }

        if let Some((on_move, local)) = move_call
            && let Some(session) = &self.in_app_drag
        {
            let payload = &*session.payload;

            run_app_code(AppCode::EventHandler, || on_move(payload, local));
        }

        self.scroll_in_app_drag(location);
    }

    /// Checks whether the active drag's source or target went away or became disabled.
    pub(super) fn validate_in_app_drag_alive(&mut self, check_enabled: bool) -> bool {
        let Some((source, target, location)) = self.in_app_drag.as_ref().map(|session| {
            (
                session.source,
                session.target.as_ref().map(|(id, _)| *id),
                session.location,
            )
        }) else {
            return false;
        };

        let source_gone = !self.tree.contains(source)
            || (check_enabled
                && !self
                    .tree
                    .event_target(source)
                    .is_some_and(|target| target.enabled()));

        if source_gone {
            self.cancel_in_app_drag();

            return true;
        }

        if let Some(target_id) = target {
            let target_gone = !self.tree.contains(target_id)
                || (check_enabled
                    && self
                        .tree
                        .event_target(target_id)
                        .and_then(|target| target.drop_destination_binding())
                        .is_none());

            if target_gone {
                if let Some(session) = &mut self.in_app_drag
                    && let Some((_, binding)) = session.target.take()
                {
                    self.tell_destination_targeted(&binding, false);
                }

                self.retarget_in_app_drag(location);

                return true;
            }
        }

        false
    }

    fn end_drag_runtime(&self, runtime: &Rc<RefCell<DraggableRuntime>>, outcome: DragOutcome) {
        let (dragging, on_end) = {
            let mut runtime = runtime.borrow_mut();

            runtime.active = false;

            (runtime.dragging, runtime.on_end.clone())
        };

        if let Some(binding) = dragging {
            binding.set(false);
        }

        if let Some(on_end) = on_end {
            run_app_code(AppCode::EventHandler, || on_end(outcome));
        }
    }

    fn tell_destination_targeted(&self, binding: &DropDestinationBinding, targeted: bool) {
        run_app_code(AppCode::EventHandler, || binding.set_targeted(targeted));
    }

    /// All enabled destinations under `location` whose payload type matches `payload_type` and
    /// whose `validate` predicate accepts `payload`, ordered innermost first.
    fn matching_destinations(
        &self,
        location: Point,
        payload_type: TypeId,
        payload: &dyn Any,
    ) -> Vec<(ElementId, DropDestinationBinding, Point)> {
        let ids = self.tree.hit_test(self.root, location);
        let mut matches = Vec::new();

        for id in ids.into_iter().rev() {
            let Some(binding) = self
                .tree
                .event_target(id)
                .and_then(|target| target.drop_destination_binding())
            else {
                continue;
            };

            if binding.payload_type != payload_type {
                continue;
            }

            let local = self.destination_local_point(id, location);

            if let Some(validate) = &binding.validate {
                let mut valid = false;

                run_app_code(AppCode::EventHandler, || {
                    valid = validate(payload, local);
                });

                if !valid {
                    continue;
                }
            }

            matches.push((id, binding, local));
        }

        matches
    }

    /// Converts a window-space pointer point into `id`'s local drawn-frame coordinates, accounting
    /// for scroll offsets and ancestor offsets.
    fn destination_local_point(&self, id: ElementId, window_location: Point) -> Point {
        let frame = self.tree.frame(id).unwrap_or_default();
        let shift = self.tree.drawn_shift(id);

        Point::new(
            window_location.x - shift.x - frame.x,
            window_location.y - shift.y - frame.y,
        )
    }

    fn mount_drag_preview(
        &self,
        environment: &EnvironmentValues,
        make_preview: Rc<dyn Fn() -> crate::view::View>,
        origin: Point,
    ) -> Option<DragPreviewHandle> {
        let layer = untrack(|| environment.get::<FloatingLayerKey>())
            .or_else(|| FloatingLayer::of_window(&self.tree, self.root))?;
        let scope = Scope::new();
        let context = LowerContext::new(self.tree.clone(), environment.clone());

        self.tree.begin_recording();

        let lowered = catch_unwind(AssertUnwindSafe(|| {
            scope.run(|| {
                untrack(|| {
                    let _env = EnvironmentScope::enter(environment);
                    let view = make_preview();

                    view.lower(&context)
                })
            })
        }));
        let made = self.tree.end_recording();

        let element = match lowered {
            Ok(element) => element,
            Err(payload) => {
                drop(scope);

                for id in made {
                    if self.tree.parent(id).is_none() {
                        self.tree.remove(id);
                    }
                }

                report_app_exception(elg_core::AppException::new(payload), AppCode::EventHandler);

                return None;
            }
        };

        let position = Rc::new(Cell::new(origin));
        let token = layer.add_overlay(element, scope, position.clone());

        Some(DragPreviewHandle {
            layer,
            token,
            position,
        })
    }
}
