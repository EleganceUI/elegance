//! What a screen reader asks of a window reaches the views of it, through the app's loop: its
//! tree is given when it asks, and what it asks of a node is done.

mod common;

use common::*;
use elg_app::{
    AppHandle, Built, FrameRequest, InputEvent, ViewContent, WindowContent, WindowDesc,
    WindowHandle,
};
use elg_platform::{AccessRole, AccessibilityAction, AccessibilityActionKind, Event, WindowId};
use elg_reactive::State;
use elg_ui::{Button, IntoView, Text, VStack};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// A view's content that lets the test act as frames are built.
struct Scripted {
    inner: ViewContent,
    frames: usize,
    act: Box<dyn FnMut(usize)>,
}

impl WindowContent for Scripted {
    fn build(&mut self, request: &FrameRequest) -> Built {
        self.inner.build(request)
    }

    fn input(&mut self, window: &WindowHandle, event: &InputEvent) -> bool {
        self.inner.input(window, event)
    }

    fn update(&mut self, window: &WindowHandle) -> bool {
        // Each turn of the loop is a step of the script.
        self.frames += 1;
        (self.act)(self.frames);

        self.inner.update(window)
    }

    fn changed(&mut self) -> bool {
        self.inner.changed()
    }

    fn accessibility(
        &mut self,
        title: &str,
        size: (f32, f32),
    ) -> Option<elg_platform::AccessSnapshot> {
        self.inner.accessibility(title, size)
    }

    fn perform_accessibility(&mut self, target: u64, action: &AccessibilityAction) -> bool {
        self.inner.perform_accessibility(target, action)
    }
}

#[test]
fn a_screen_reader_is_given_the_tree_when_it_asks_and_what_it_asks_of_a_button_is_done() {
    if !have_gpu() {
        return;
    }

    let _one = one_at_a_time();
    let mut h = Harness::new();

    h.app.set_fonts(test_fonts());

    let clicks = State::new(0);
    let count = clicks.clone();
    let view = VStack::new()
        .child(Text::new("Title"))
        .child(Button::new("Go", move || count.set(count.get() + 1)))
        .into_view();
    let handle: AppHandle = h.app.handle();
    let target = Rc::new(Cell::new(0_u64));
    let seen = target.clone();
    let log = h.control.clone();
    let send = h.control.sender();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        send(Event::Quit);
    });

    // A screen reader asks as soon as the window is there.
    h.control.send(Event::AccessibilityRequested(WindowId(1)));
    h.app.window(
        WindowDesc::new("Access").size(100, 60),
        Scripted {
            inner: ViewContent::new(view),
            frames: 0,
            act: Box::new(move |frame| match frame {
                2 => {
                    // The tree was given: the button is in it.
                    let (id, label, title) = {
                        let given = log.access.borrow();
                        let (_, tree) = given.last().expect("a tree was given");
                        let button = tree
                            .nodes
                            .iter()
                            .find(|node| node.info.role == AccessRole::Button)
                            .expect("a button");

                        (
                            button.id,
                            button.info.label.clone(),
                            tree.nodes[0].info.label.clone(),
                        )
                    };

                    assert_eq!(label, "Go");
                    assert_eq!(title, "Access");

                    seen.set(id);
                    log.send(Event::AccessRequested {
                        window: WindowId(1),
                        target: id,
                        action: AccessibilityAction::new(AccessibilityActionKind::Click),
                    });
                }
                5 => handle.quit(),
                // Another turn.
                _ => log.send(Event::Wake),
            }),
        },
    );

    h.run().expect("the run ends well");

    assert_ne!(target.get(), 0);
    assert_eq!(clicks.get(), 1);
    assert!(!h.control.access.borrow().is_empty());
}
