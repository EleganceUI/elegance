//! Dynamic multi-window lifecycle: opening, positioning, focusing, reactive `is_open`, `on_close`,
//! cross-window shared state, menus, app events, dark mode, capability checks, and clean teardown.

mod common;

use common::*;
use elg_app::{
    App, AppKey, CloseAnswer, InputEvent, Key, Modifiers, OffscreenBackend, PointerButton,
    PointerSource, Step, ViewContent, WindowDesc, WindowHandle,
};
use elg_core::ErrorKind;
use elg_platform::raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WebDisplayHandle, WebWindowHandle,
};
use elg_platform::{Event, NativeHandles, WindowId};
use elg_reactive::{Scope, State, effect, untrack};
use elg_render::gpu::GpuOptions;
use elg_ui::{
    Button, ColorScheme, ColorSchemeKey, Component, Environment, IntoView, LayoutExt, LifecycleExt,
    MenuBarItem, Text, VStack, WindowKey, WindowRef,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[test]
fn opening_a_window_at_runtime_renders_first_frame_before_showing_and_preserves_position() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let mut h = Harness::new();
    let app_handle = h.app.handle();
    let opened: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let opened_in = opened.clone();
    let open_while_queued = Rc::new(Cell::new(false));
    let open_while_queued_in = open_while_queued.clone();
    let secondary_built = Rc::new(Cell::new(0_usize));
    let secondary_built_in = secondary_built.clone();

    h.app.window(
        WindowDesc::new("Primary").size(200, 150),
        Counting::new(Rc::default(), move |n, req| {
            if n == 1 {
                let built = secondary_built_in.clone();
                let secondary = app_handle
                    .open_window(
                        WindowDesc::new("Settings").size(320, 240).position(120, 80),
                        Counting::new(Rc::default(), move |m, _| {
                            built.set(m);
                            false
                        }),
                    )
                    .expect("runtime window queued");

                open_while_queued_in.set(secondary.is_open());
                secondary.set_title("Preferences");
                secondary.focus();
                *opened_in.borrow_mut() = Some(secondary);
                req.window.request_frame();
            } else if n == 2 {
                req.window.request_frame();
            } else if n == 3 {
                app_handle.quit();
            }
            false
        }),
    );

    h.run().expect("run succeeds");

    assert!(
        open_while_queued.get(),
        "handle reports open immediately while queued"
    );

    let created = h.control.created.borrow();
    assert_eq!(created.len(), 2);
    assert_eq!(created[0].1, "Primary");
    assert_eq!(created[1].1, "Settings");

    let descs = h.control.descs.borrow();
    assert_eq!(descs[1].position, Some((120, 80)));

    let secondary_id = created[1].0;
    let log = h.control.log(secondary_id);
    assert!(log.shown.get(), "secondary window shown");
    assert!(
        log.images_when_shown.get().unwrap_or(0) >= 1,
        "first frame rendered before secondary window was shown"
    );
    assert_eq!(*log.titles.borrow(), vec!["Preferences"]);
    assert!(
        log.chrome_requests.borrow().contains(&"focus"),
        "focus request delivered to secondary window: {:?}",
        log.chrome_requests.borrow()
    );
    assert!(secondary_built.get() >= 1);

    let handle = opened.borrow().clone().expect("secondary handle");
    assert!(!handle.is_open(), "handle reads closed once run finishes");
}

#[test]
fn closing_a_secondary_window_tears_down_scope_and_runs_on_close_without_quitting_app() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let mut h = Harness::new();
    h.app.set_fonts(test_fonts());
    let app_handle = h.app.handle();
    let close_requests = Rc::new(RefCell::new(Vec::<bool>::new()));
    let close_requests_in = close_requests.clone();

    h.app.on_close_request(move |req| {
        close_requests_in.borrow_mut().push(req.ends_app());
        CloseAnswer::Proceed
    });

    let shared = State::new(1_u32);
    let secondary_effect_runs = Rc::new(Cell::new(0_u32));
    let secondary_disappeared = Rc::new(Cell::new(false));
    let on_close_calls = Rc::new(Cell::new(0_u32));
    let open_in_on_close = Rc::new(Cell::new(true));
    let runs_before_mutate = Rc::new(Cell::new(0_u32));
    let runs_after_mutate = Rc::new(Cell::new(0_u32));
    let observed_open = Rc::new(RefCell::new(Vec::<bool>::new()));

    let secondary_handle: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let secondary_handle_in = secondary_handle.clone();
    let observer_scope = Rc::new(Scope::new());
    let observer_scope_in = observer_scope.clone();
    let effect_runs_in = secondary_effect_runs.clone();
    let disappeared_in = secondary_disappeared.clone();
    let on_close_in = on_close_calls.clone();
    let open_in_on_close_in = open_in_on_close.clone();
    let runs_before_in = runs_before_mutate.clone();
    let runs_after_in = runs_after_mutate.clone();
    let observed_open_in = observed_open.clone();

    h.app.window(
        WindowDesc::new("Main").size(200, 150),
        Counting::new(Rc::default(), move |n, req| {
            match n {
                1 => {
                    let runs = effect_runs_in.clone();
                    let disappeared = disappeared_in.clone();
                    let view = VStack::new()
                        .child(Text::new(move || {
                            runs.set(runs.get() + 1);
                            format!("Value {}", shared.get())
                        }))
                        .into_view()
                        .on_disappear(move || disappeared.set(true));

                    let handle = app_handle
                        .open_view(WindowDesc::new("Inspector").size(180, 120), view)
                        .expect("open secondary");

                    let on_close = on_close_in.clone();
                    let open_flag = open_in_on_close_in.clone();
                    let handle_check = handle.clone();
                    handle.on_close(move || {
                        open_flag.set(handle_check.is_open());
                        on_close.set(on_close.get() + 1);
                    });

                    let obs = observed_open_in.clone();
                    let tracked = handle.clone();
                    observer_scope_in.run(|| {
                        effect(move || obs.borrow_mut().push(tracked.is_open()));
                    });

                    *secondary_handle_in.borrow_mut() = Some(handle);
                    req.window.request_frame();
                }
                2 => {
                    // Close the secondary window via its handle.
                    if let Some(sec) = secondary_handle_in.borrow().as_ref() {
                        sec.close();
                    }
                    req.window.request_frame();
                }
                3 => {
                    // Secondary is now closed and torn down; mutating shared state must not re-run
                    // the secondary window's disposed effect.
                    runs_before_in.set(effect_runs_in.get());
                    shared.set(2);
                    req.window.request_frame();
                }
                4 => {
                    // Effects flushed between frame 3 and frame 4.
                    runs_after_in.set(effect_runs_in.get());
                    // Now close the primary (last) window -> should end app.
                    req.window.close();
                }
                _ => {}
            }
            false
        }),
    );

    h.run().expect("run succeeds");

    assert_eq!(
        runs_after_mutate.get(),
        runs_before_mutate.get(),
        "secondary reactive scope should be disposed after close"
    );
    assert!(
        secondary_disappeared.get(),
        "secondary view on_disappear should have run"
    );
    assert_eq!(on_close_calls.get(), 1, "on_close should have run once");
    assert!(
        !open_in_on_close.get(),
        "is_open() should be false inside on_close"
    );
    assert!(
        h.control.destroyed.borrow().contains(&WindowId(2)),
        "secondary platform window destroyed"
    );

    assert_eq!(
        *close_requests.borrow(),
        vec![false, true],
        "first close was secondary (ends_app = false), second was last (ends_app = true)"
    );
    assert_eq!(
        *observed_open.borrow(),
        vec![true, false],
        "is_open() tracked transition from open to closed"
    );
}

#[test]
fn singleton_window_pattern_focuses_existing_window_instead_of_spawning_duplicates() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let mut h = Harness::new();
    h.app.set_fonts(test_fonts());
    let app_handle = h.app.handle();
    let settings_slot: Rc<RefCell<Option<WindowHandle>>> = Rc::default();

    let open_or_focus = {
        let app = app_handle.clone();
        let slot = settings_slot.clone();
        Rc::new(move || {
            if let Some(existing) = slot.borrow().as_ref()
                && existing.is_open()
            {
                existing.focus();
                return;
            }

            let handle = app
                .open_view(
                    WindowDesc::new("Settings").size(200, 150),
                    Text::new("Prefs"),
                )
                .expect("open settings");
            let clear = slot.clone();
            handle.on_close(move || {
                *clear.borrow_mut() = None;
            });
            *slot.borrow_mut() = Some(handle);
        })
    };

    let trigger = open_or_focus.clone();
    let slot_check = settings_slot.clone();
    let cleared_before_reopen = Rc::new(Cell::new(false));
    let cleared_in = cleared_before_reopen.clone();
    h.app.window(
        WindowDesc::new("Main").size(200, 150),
        Counting::new(Rc::default(), move |n, req| {
            match n {
                1 => {
                    // First click: opens Settings.
                    trigger();
                    req.window.request_frame();
                }
                2 => {
                    // Second click while open: focuses existing Settings instead of opening a duplicate.
                    trigger();
                    req.window.request_frame();
                }
                3 => {
                    // Close Settings, then re-open on the next frame.
                    if let Some(existing) = slot_check.borrow().as_ref() {
                        existing.close();
                    }
                    req.window.request_frame();
                }
                4 => {
                    cleared_in.set(slot_check.borrow().is_none());
                    trigger();
                    req.window.request_frame();
                }
                5 => {
                    app_handle.quit();
                }
                _ => {}
            }
            false
        }),
    );

    h.run().expect("run succeeds");

    assert!(cleared_before_reopen.get(), "on_close cleared slot");

    let created = h.control.created.borrow();
    assert_eq!(
        created.len(),
        3,
        "Main + first Settings + reopened Settings (no duplicate on second click): {created:?}"
    );

    let first_settings = h.control.log(created[1].0);
    assert_eq!(
        first_settings
            .chrome_requests
            .borrow()
            .iter()
            .filter(|req| **req == "focus")
            .count(),
        1,
        "second click focused the existing Settings window"
    );
}

#[test]
fn dynamic_windows_receive_app_key_shared_state_menus_app_events_and_dark_mode() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let (backend, shown) = OffscreenBackend::new(GpuOptions::from_env());
    let (platform, control) = FakePlatform::new(shown);
    control.hosted.set(true);
    control.shows_menus.set(true);

    let app = App::new();
    app.set_fonts(test_fonts());
    app.standard_menus(false);

    let shared_counter = State::new(0_u32);
    let primary_seen = Rc::new(Cell::new(0_u32));
    let secondary_dark = Rc::new(Cell::new(false));
    let secondary_has_app_key = Rc::new(Cell::new(false));
    let app_keys_seen = Rc::new(RefCell::new(Vec::<Key>::new()));

    let keys_in = app_keys_seen.clone();
    app.on_key(move |event| {
        keys_in.borrow_mut().push(event.key);
        false
    });

    app.menu_bar(vec![
        MenuBarItem::new("File").submenu([MenuBarItem::new("Noop").action(|| {})]),
    ]);

    let app_handle = app.handle();
    let secondary_dark_in = secondary_dark.clone();
    let secondary_has_app_key_in = secondary_has_app_key.clone();
    let primary_seen_in = primary_seen.clone();

    // Primary view uses Environment::<AppKey> inside a Component to open a secondary window.
    struct ChildView {
        shared_counter: State<u32>,
        dark_out: Rc<Cell<bool>>,
        key_out: Rc<Cell<bool>>,
    }

    impl Component for ChildView {
        fn body(&self) -> impl IntoView {
            let scheme = Environment::<ColorSchemeKey>::new();
            let app = Environment::<AppKey>::new();
            let counter = self.shared_counter;
            let dark_out = self.dark_out.clone();
            let key_out = self.key_out.clone();

            VStack::new()
                .child(Text::new(move || {
                    dark_out.set(scheme.get() == ColorScheme::Dark);
                    key_out.set(app.get().is_some());
                    format!("Child {}", counter.get())
                }))
                .into_view()
        }
    }

    struct PrimaryView {
        shared_counter: State<u32>,
        primary_seen: Rc<Cell<u32>>,
        secondary_dark: Rc<Cell<bool>>,
        secondary_has_app_key: Rc<Cell<bool>>,
    }

    impl Component for PrimaryView {
        fn body(&self) -> impl IntoView {
            let app_env = Environment::<AppKey>::new();
            let counter = self.shared_counter;
            let primary_seen = self.primary_seen.clone();
            let secondary_dark = self.secondary_dark.clone();
            let secondary_has_app_key = self.secondary_has_app_key.clone();

            VStack::new()
                .spacing(0.0)
                .child(
                    Text::new(move || {
                        let value = counter.get();
                        primary_seen.set(value);
                        format!("Primary {value}")
                    })
                    .frame(240.0, 80.0),
                )
                .child(
                    Button::new("Open Child", move || {
                        let app = app_env.get().expect("AppKey present in primary window");
                        let child_view = ChildView {
                            shared_counter: counter,
                            dark_out: secondary_dark.clone(),
                            key_out: secondary_has_app_key.clone(),
                        }
                        .into_view();

                        app.open_view(WindowDesc::new("Child").size(200, 140), child_view)
                            .expect("open child from view callback");
                    })
                    .frame(240.0, 80.0),
                )
                .frame(240.0, 160.0)
                .into_view()
        }
    }

    let primary_view = PrimaryView {
        shared_counter,
        primary_seen: primary_seen_in,
        secondary_dark: secondary_dark_in,
        secondary_has_app_key: secondary_has_app_key_in,
    }
    .into_view();

    let content = ViewContent::new(primary_view).with_environment(elg_ui::EnvironmentValues::new());
    app.window(WindowDesc::new("Primary").size(240, 160), content);

    let mut run = app
        .start_stepped(Box::new(platform), Box::new(backend.inline()))
        .expect("start stepped");

    let _ = run.step();

    // Click the "Open Child" button occupying the lower half of the primary window.
    let click = |pressed| Event::Input {
        window: WindowId(1),
        event: InputEvent::PointerButton {
            pressed,
            position: (120.0, 120.0),
            button: PointerButton::Left,
            clicks: 1,
            modifiers: Modifiers::default(),
            source: PointerSource::Mouse,
        },
    };
    control.send(click(true));
    control.send(click(false));
    let _ = run.step();
    let _ = run.step();

    assert_eq!(
        control.created.borrow().len(),
        2,
        "button inside view opened secondary window via AppKey"
    );
    let child_id = control.created.borrow()[1].0;
    assert!(
        secondary_has_app_key.get(),
        "AppKey is injected into dynamically opened windows"
    );
    assert!(
        control
            .menus
            .borrow()
            .iter()
            .any(|(id, entries)| *id == child_id && !entries.is_empty()),
        "native menus pushed to dynamically opened window: {:?}",
        control.menus.borrow()
    );

    // Send a key event to the secondary window -> app-level on_key sees it.
    control.send(Event::Input {
        window: child_id,
        event: InputEvent::Key {
            pressed: true,
            key: Key::Letter('K'),
            modifiers: Modifiers::default(),
            repeat: false,
        },
    });
    // Toggle dark mode on the secondary window -> ColorSchemeKey updates.
    control.set_dark_mode(child_id, true);
    // Update shared reactive state -> primary window observes it.
    shared_counter.set(42);
    let _ = run.step();
    let _ = run.step();

    assert!(
        app_keys_seen.borrow().contains(&Key::Letter('K')),
        "app-level on_key received key event from dynamic window"
    );
    assert!(
        secondary_dark.get(),
        "dynamic window reacted to DarkModeChanged"
    );
    assert_eq!(
        primary_seen.get(),
        42,
        "shared reactive state updated across windows"
    );

    app_handle.quit();
    while matches!(run.step(), Step::Next(_)) {}
}

#[test]
fn opening_a_replacement_window_and_closing_the_last_window_in_same_turn_keeps_app_alive() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let mut h = Harness::new();
    let app_handle = h.app.handle();
    let main_frames = Rc::new(Cell::new(0_usize));
    let main_frames_in = main_frames.clone();

    h.app.window(
        WindowDesc::new("Welcome").size(200, 150),
        Counting::new(Rc::default(), move |n, req| {
            if n == 1 {
                let frames = main_frames_in.clone();
                let quit = app_handle.clone();
                app_handle
                    .open_window(
                        WindowDesc::new("Main").size(300, 200),
                        Counting::new(Rc::default(), move |m, main_req| {
                            frames.set(m);
                            if m == 2 {
                                quit.quit();
                            } else {
                                main_req.window.request_frame();
                            }
                            false
                        }),
                    )
                    .expect("open replacement");

                // Close the only initial window in the exact same turn.
                req.window.close();
            }
            false
        }),
    );

    h.run().expect("run succeeds");

    assert_eq!(h.control.created.borrow().len(), 2);
    assert!(
        main_frames.get() >= 2,
        "replacement window stayed alive after welcome window closed: {} frames",
        main_frames.get()
    );
}

#[test]
fn single_window_platform_reports_capability_false_and_rejects_open_window() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let mut h = Harness::new();
    h.control.single_window.set(true);

    let app_handle = h.app.handle();
    let supported = Rc::new(Cell::new(true));
    let open_err_kind = Rc::new(Cell::new(None));
    let off_thread_err_kind = Rc::new(Cell::new(None));

    let supported_in = supported.clone();
    let open_err_in = open_err_kind.clone();
    let off_thread_in = off_thread_err_kind.clone();

    h.app.window(
        WindowDesc::new("WebLike").size(200, 150),
        Counting::new(Rc::default(), move |n, _| {
            if n == 1 {
                supported_in.set(app_handle.supports_multiple_windows());

                let err = app_handle
                    .open_view(WindowDesc::new("Second"), Text::new("Nope"))
                    .expect_err("single-window platform must reject second window");
                open_err_in.set(Some(err.kind()));

                // Also verify off-thread open_window returns Usage error cleanly.
                let bg_handle = app_handle.clone();
                let bg_kind = std::thread::spawn(move || {
                    bg_handle
                        .open_window(
                            WindowDesc::new("OffThread"),
                            Counting::new(Rc::default(), |_, _| false),
                        )
                        .expect_err("off-thread open must fail")
                        .kind()
                })
                .join()
                .expect("bg thread joined");
                off_thread_in.set(Some(bg_kind));

                app_handle.quit();
            }
            false
        }),
    );

    h.run().expect("run succeeds");

    assert!(!supported.get());
    assert_eq!(open_err_kind.get(), Some(ErrorKind::Usage));
    assert_eq!(off_thread_err_kind.get(), Some(ErrorKind::Usage));
    assert_eq!(h.control.created.borrow().len(), 1);
}

#[test]
fn failed_platform_window_creation_marks_handle_closed_and_fires_on_close() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let mut h = Harness::new();
    h.app.set_fonts(test_fonts());
    h.control.window_limit.set(Some(1));

    let app_handle = h.app.handle();
    let closed_called = Rc::new(Cell::new(false));
    let handle_slot: Rc<RefCell<Option<WindowHandle>>> = Rc::default();

    let closed_in = closed_called.clone();
    let slot_in = handle_slot.clone();

    h.app.window(
        WindowDesc::new("Main").size(200, 150),
        Counting::new(Rc::default(), move |n, req| {
            if n == 1 {
                let handle = app_handle
                    .open_view(WindowDesc::new("Doomed"), Text::new("Hi"))
                    .expect("queued");
                let flag = closed_in.clone();
                handle.on_close(move || flag.set(true));
                *slot_in.borrow_mut() = Some(handle);
                req.window.request_frame();
            } else if n == 2 {
                req.window.request_frame();
            } else if n == 3 {
                app_handle.quit();
            }
            false
        }),
    );

    h.run().expect("run succeeds");

    assert!(
        closed_called.get(),
        "on_close ran when OS window creation failed"
    );
    assert!(
        !untrack(|| handle_slot.borrow().as_ref().expect("handle").is_open()),
        "failed window handle transitions to closed"
    );
    assert_eq!(h.control.created.borrow().len(), 1);
}

#[test]
fn an_app_has_the_systems_own_handles_of_a_window_from_when_it_is_made_until_it_closes() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let mut h = Harness::new();
    let app_handle = h.app.handle();
    let native = NativeHandles {
        window: RawWindowHandle::Web(WebWindowHandle::new(7)),
        display: RawDisplayHandle::Web(WebDisplayHandle::new()),
    };
    let scope = Scope::new();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let record = heard.clone();
    let destroyed_before_on_close = Rc::new(Cell::new(None));
    let destroyed = destroyed_before_on_close.clone();
    let kept: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let keep = kept.clone();
    let control = h.control.clone();

    h.control.initial_native_handles.set(Some(native));
    h.app.window(
        WindowDesc::new("Primary").size(200, 150),
        Counting::new(Rc::default(), move |number, _| {
            if number > 1 {
                return false;
            }

            let secondary = app_handle
                .open_window(
                    WindowDesc::new("Secondary").size(120, 80),
                    Counting::new(Rc::default(), |number, request| {
                        // Effects hear of a window at the end of a turn.
                        match number {
                            1 => request.window.request_frame(),
                            _ => request.window.close(),
                        }
                        false
                    }),
                )
                .expect("the window is queued");

            // As the views of the window have it.
            let window = WindowRef::new(Rc::new(secondary.clone()));
            let record = record.clone();

            scope.run(|| effect(move || record.borrow_mut().push(window.native_handles())));

            let (app_handle, control, destroyed) =
                (app_handle.clone(), control.clone(), destroyed.clone());

            secondary.on_close(move || {
                destroyed.set(Some(control.destroyed.borrow().len()));
                app_handle.quit();
            });
            *keep.borrow_mut() = Some(secondary);

            false
        }),
    );

    h.run().expect("run succeeds");

    assert_eq!(*heard.borrow(), [None, Some(native), None]);
    assert_eq!(
        destroyed_before_on_close.get(),
        Some(0),
        "the window is still there for whoever ends something with its handles"
    );
    assert!(h.control.destroyed.borrow().len() > 1);
    assert_eq!(kept.borrow().as_ref().unwrap().native_handles(), None);
    assert_eq!(WindowHandle::none().native_handles(), None);
}

#[test]
fn window_key_focus_delegates_to_window_handle() {
    if !have_gpu() {
        return;
    }
    let _one = one_at_a_time();

    let (backend, shown) = OffscreenBackend::new(GpuOptions::from_env());
    let (platform, control) = FakePlatform::new(shown);
    control.hosted.set(true);

    let app = App::new();
    app.set_fonts(test_fonts());
    let app_handle = app.handle();

    struct FocusHostView;

    impl Component for FocusHostView {
        fn body(&self) -> impl IntoView {
            let window = Environment::<WindowKey>::new();

            VStack::new()
                .child(Text::new("Host").on_appear(move || {
                    window.get().focus();
                }))
                .into_view()
        }
    }

    let view = FocusHostView.into_view();

    app.window(
        WindowDesc::new("FocusHost").size(200, 120),
        ViewContent::new(view),
    );

    let mut run = app
        .start_stepped(Box::new(platform), Box::new(backend.inline()))
        .expect("start stepped");

    let _ = run.step();
    let _ = run.step();

    let log = control.log(WindowId(1));
    assert!(
        log.chrome_requests.borrow().contains(&"focus"),
        "WindowRef::focus() reached platform window: {:?}",
        log.chrome_requests.borrow()
    );

    app_handle.quit();
    while matches!(run.step(), Step::Next(_)) {}
}
