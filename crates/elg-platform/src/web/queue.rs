//! The events of the page that wait for the next turn. The listeners of the DOM run when the browser
//! says, between turns and sometimes inside one, and only put what happened here.

use crate::{Event, InputEvent};
use std::collections::VecDeque;

/// Events in the order they happened, where what comes in a flood is kept as one: the pointer moving
/// again, a scroll going on, a window that is resized again.
#[derive(Default)]
pub struct EventQueue {
    events: VecDeque<Event>,
}

impl EventQueue {
    /// Keeps `event` for the next turn, or in the place of the one before it that it only goes on
    /// from.
    pub fn push(&mut self, event: Event) {
        if let Some(last) = self.events.back_mut()
            && merge(last, &event)
        {
            return;
        }

        self.events.push_back(event);
    }

    /// The oldest event that is kept.
    pub fn pop(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// Folds `new` into `last` when it goes on from it, and says whether it did.
fn merge(last: &mut Event, new: &Event) -> bool {
    match (last, new) {
        (
            Event::Resized { window, pixel_size },
            Event::Resized {
                window: new_window,
                pixel_size: new_size,
            },
        ) if window == new_window => {
            *pixel_size = *new_size;

            true
        }
        (
            Event::ScaleChanged { window, scale },
            Event::ScaleChanged {
                window: new_window,
                scale: new_scale,
            },
        ) if window == new_window => {
            *scale = *new_scale;

            true
        }
        (
            Event::Input {
                window,
                event: last_input,
            },
            Event::Input {
                window: new_window,
                event: new_input,
            },
        ) if window == new_window => merge_input(last_input, new_input),
        _ => false,
    }
}

fn merge_input(last: &mut InputEvent, new: &InputEvent) -> bool {
    if let (
        InputEvent::PointerMoved { source, .. },
        InputEvent::PointerMoved {
            source: new_source, ..
        },
    ) = (&*last, new)
        && source == new_source
    {
        *last = new.clone();

        return true;
    }

    match (last, new) {
        (
            InputEvent::Scroll {
                dx,
                dy,
                precise,
                phase,
                momentum,
                position,
                time,
                modifiers,
            },
            InputEvent::Scroll {
                dx: new_dx,
                dy: new_dy,
                precise: new_precise,
                phase: new_phase,
                momentum: new_momentum,
                position: new_position,
                time: new_time,
                modifiers: new_modifiers,
            },
        ) if precise == new_precise
            && phase == new_phase
            && momentum == new_momentum
            && modifiers == new_modifiers =>
        {
            *dx += new_dx;
            *dy += new_dy;
            *position = *new_position;
            *time = *new_time;

            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GesturePhase, Modifiers, PointerButton, PointerSource, WindowId};

    const WINDOW: WindowId = WindowId(1);

    fn moved(x: f32) -> Event {
        Event::Input {
            window: WINDOW,
            event: InputEvent::PointerMoved {
                position: (x, 0.0),
                modifiers: Modifiers::default(),
                source: PointerSource::Mouse,
            },
        }
    }

    fn scrolled(dy: f32, time: f64) -> Event {
        Event::Input {
            window: WINDOW,
            event: InputEvent::Scroll {
                position: (1.0, 2.0),
                dx: 0.0,
                dy,
                precise: true,
                phase: GesturePhase::None,
                momentum: false,
                time,
                modifiers: Modifiers::default(),
            },
        }
    }

    fn drain(queue: &mut EventQueue) -> Vec<Event> {
        std::iter::from_fn(|| queue.pop()).collect()
    }

    #[test]
    fn a_pointer_that_keeps_moving_is_one_event_at_its_last_place() {
        let mut queue = EventQueue::default();

        for x in 1..=50 {
            queue.push(moved(x as f32));
        }

        assert_eq!(drain(&mut queue), vec![moved(50.0)]);
        assert!(queue.is_empty());
    }

    #[test]
    fn a_press_between_moves_keeps_them_apart_and_in_order() {
        let mut queue = EventQueue::default();
        let press = Event::Input {
            window: WINDOW,
            event: InputEvent::PointerButton {
                pressed: true,
                position: (5.0, 0.0),
                button: PointerButton::Left,
                clicks: 1,
                modifiers: Modifiers::default(),
                source: PointerSource::Mouse,
            },
        };

        queue.push(moved(1.0));
        queue.push(moved(5.0));
        queue.push(press.clone());
        queue.push(moved(6.0));
        queue.push(moved(7.0));

        assert_eq!(drain(&mut queue), vec![moved(5.0), press, moved(7.0)]);
    }

    #[test]
    fn moves_from_different_sources_or_around_cancel_stay_separate() {
        let mut queue = EventQueue::default();
        let touch_move = |x| Event::Input {
            window: WINDOW,
            event: InputEvent::PointerMoved {
                position: (x, 0.0),
                modifiers: Modifiers::default(),
                source: PointerSource::Touch,
            },
        };
        let cancel = Event::Input {
            window: WINDOW,
            event: InputEvent::PointerCancel {
                position: (4.0, 0.0),
                button: PointerButton::Left,
                source: PointerSource::Touch,
            },
        };

        queue.push(moved(1.0));
        queue.push(touch_move(2.0));
        queue.push(touch_move(4.0));
        queue.push(cancel.clone());
        queue.push(touch_move(6.0));

        assert_eq!(
            drain(&mut queue),
            vec![moved(1.0), touch_move(4.0), cancel, touch_move(6.0)]
        );
    }

    #[test]
    fn scrolls_of_one_kind_are_added_and_those_of_another_are_not() {
        let mut queue = EventQueue::default();

        queue.push(scrolled(10.0, 1.0));
        queue.push(scrolled(5.0, 2.0));
        queue.push(scrolled(-3.0, 3.0));

        assert_eq!(drain(&mut queue), vec![scrolled(12.0, 3.0)]);

        queue.push(scrolled(10.0, 1.0));
        queue.push(Event::Input {
            window: WINDOW,
            event: InputEvent::Scroll {
                position: (1.0, 2.0),
                dx: 0.0,
                dy: 4.0,
                precise: false,
                phase: GesturePhase::None,
                momentum: false,
                time: 2.0,
                modifiers: Modifiers::default(),
            },
        });

        assert_eq!(
            drain(&mut queue).len(),
            2,
            "a wheel and a touch pad stay two"
        );
    }

    #[test]
    fn a_window_that_is_resized_again_is_one_resize_and_other_windows_are_apart() {
        let mut queue = EventQueue::default();
        let resized = |window: u32, width| Event::Resized {
            window: WindowId(window),
            pixel_size: (width, 100),
        };

        queue.push(resized(1, 100));
        queue.push(resized(1, 200));
        queue.push(resized(2, 300));
        queue.push(Event::ScaleChanged {
            window: WINDOW,
            scale: 1.0,
        });
        queue.push(Event::ScaleChanged {
            window: WINDOW,
            scale: 2.0,
        });

        assert_eq!(
            drain(&mut queue),
            vec![
                resized(1, 200),
                resized(2, 300),
                Event::ScaleChanged {
                    window: WINDOW,
                    scale: 2.0
                }
            ]
        );
    }
}
