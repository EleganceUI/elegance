//! What the platform says the user did, given to the dispatcher as it comes.

mod common;

use common::{Window, square};
use elg_platform::{GesturePhase, InputEvent, Key, Modifiers, PointerButton, PointerSource};
use elg_ui::{
    Button, EventExt, EventHandler, EventResult, LayoutExt, MagnifyEvent, PlainButtonStyle,
    RotateEvent, ScrollEvent,
};
use std::cell::RefCell;
use std::rc::Rc;

type Log = Rc<RefCell<Vec<String>>>;

struct Everything {
    log: Log,
}

impl EventHandler for Everything {
    fn pointer(&mut self, event: &elg_ui::PointerEvent, _: elg_geometry::Rect) -> EventResult {
        self.log.borrow_mut().push(format!(
            "pointer {:?} {:?} {} {}",
            event.kind, event.button, event.click_count, event.modifiers.shift
        ));

        EventResult::NONE
    }

    fn scroll(&mut self, event: &ScrollEvent, _: elg_geometry::Rect) -> EventResult {
        self.log.borrow_mut().push(format!(
            "scroll {} {} {} {:?} {} {}",
            event.dx, event.dy, event.precise, event.phase, event.momentum, event.time
        ));

        EventResult::NONE
    }

    fn magnify(&mut self, event: &MagnifyEvent) -> EventResult {
        self.log
            .borrow_mut()
            .push(format!("magnify {} {}", event.delta, event.scale));

        EventResult::NONE
    }

    fn rotate(&mut self, event: &RotateEvent) -> EventResult {
        self.log
            .borrow_mut()
            .push(format!("rotate {} {}", event.delta, event.degrees));

        EventResult::NONE
    }

    fn key(&mut self, event: &elg_ui::KeyEvent) -> EventResult {
        self.log.borrow_mut().push(format!(
            "key {:?} {:?} {}",
            event.kind, event.key, event.repeat
        ));

        EventResult::NONE
    }

    fn focusable(&self) -> bool {
        true
    }

    fn accepts_text_input(&self) -> bool {
        true
    }

    fn text_input(&mut self, event: &elg_ui::TextInputEvent) -> EventResult {
        self.log.borrow_mut().push(format!("text {event:?}"));

        EventResult::NONE
    }
}

#[test]
fn each_thing_the_platform_reports_goes_to_the_dispatcher_as_the_event_it_is() {
    let log: Log = Rc::default();
    let handler_log = log.clone();
    let mut window = Window::new(square().with_handler(move || Everything {
        log: handler_log.clone(),
    }));
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let events = [
        InputEvent::PointerMoved {
            position: (50.0, 50.0),
            modifiers: shift,
            source: elg_platform::PointerSource::Mouse,
        },
        InputEvent::PointerButton {
            pressed: true,
            position: (50.0, 50.0),
            button: PointerButton::Right,
            clicks: 2,
            modifiers: shift,
            source: elg_platform::PointerSource::Mouse,
        },
        InputEvent::PointerButton {
            pressed: false,
            position: (50.0, 50.0),
            button: PointerButton::Right,
            clicks: 2,
            modifiers: shift,
            source: elg_platform::PointerSource::Mouse,
        },
        InputEvent::Scroll {
            position: (50.0, 50.0),
            dx: 1.0,
            dy: 2.0,
            precise: true,
            phase: GesturePhase::Changed,
            momentum: true,
            time: 7.0,
            modifiers: Modifiers::default(),
        },
        InputEvent::Magnify {
            position: (50.0, 50.0),
            amount: 0.5,
            phase: GesturePhase::Began,
        },
        InputEvent::Rotate {
            position: (50.0, 50.0),
            degrees: 12.0,
            phase: GesturePhase::Began,
        },
        InputEvent::Key {
            pressed: true,
            key: Key::Letter('A'),
            modifiers: Modifiers::default(),
            repeat: true,
        },
        InputEvent::TextCommit("é".to_owned()),
        InputEvent::TextComposition {
            text: "k".to_owned(),
            cursor: 1,
        },
        InputEvent::PointerLeft,
    ];

    // The press gives it focus, so the keys and text that follow are heard.
    for event in &events {
        window.events.input(event);
    }

    assert!(!window.events.pointer_inside());
    assert_eq!(
        *log.borrow(),
        [
            "pointer Hover Left 1 true",
            "pointer Down Right 2 true",
            "pointer Up Right 2 true",
            "scroll 1 2 true Changed true 7",
            "magnify 1.5 1.5",
            "rotate 12 12",
            "key Down Letter('A') true",
            "text Commit(\"é\")",
            "text Composition { text: \"k\", cursor: 1 }",
        ]
    );
}

#[test]
fn an_action_that_gets_no_event_can_ask_which_modifiers_are_held() {
    let held = Rc::new(RefCell::new(Vec::new()));
    let heard = held.clone();
    let mut window = Window::fill(
        Button::new(square().frame(100.0, 100.0), move || {
            heard.borrow_mut().push(Modifiers::held());
        })
        .style(PlainButtonStyle),
    );
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let press = |window: &mut Window, modifiers: Modifiers| {
        for pressed in [true, false] {
            window.events.input(&InputEvent::PointerButton {
                pressed,
                position: (50.0, 50.0),
                button: PointerButton::Left,
                clicks: 1,
                modifiers,
                source: PointerSource::Mouse,
            });
        }
    };

    press(&mut window, shift);
    press(&mut window, Modifiers::default());

    // By a key too, which came up with nothing else held.
    window.focus.focus_next();
    window.press_with(Key::Space, shift);

    assert_eq!(
        *held.borrow(),
        [shift, Modifiers::default(), shift],
        "as each was done"
    );
}
