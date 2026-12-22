//! A window of a page: a canvas that fills what is given it, and what the user does over it.

use super::accessibility::{self, PageAccess};
use super::dom::{self, js_error};
use super::drops;
use super::listen::Listener;
use super::shared::{Shared, request_turn};
use super::text_field::TextField;
use super::translate::{
    altgr_text, button_from_dom, field_keeps_key, keeps_key_from_browser, key_from_dom,
    modifiers_from, text_of_input, text_of_key, wheel_points,
};
use crate::translate::{Clicks, key_events};
use crate::{
    Cursor, DropEvent, Event, GesturePhase, Handles, InputEvent, Key, Modifiers, Window,
    WindowDesc, WindowId, primary_modifier,
};
use elg_core::{Error, ErrorKind, seconds_now};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle, WebDisplayHandle, WebWindowHandle};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{
    ClipboardEvent, CompositionEvent, DragEvent, EventTarget, FocusEvent, HtmlCanvasElement,
    KeyboardEvent, MouseEvent, PointerEvent, WheelEvent,
};

/// The look of a canvas that is a window: as large as the element it is in, kept from scrolling the
/// page by touch, and with no outline when it has the keyboard.
const CANVAS_STYLE: &str = "display:block;width:100%;height:100%;touch-action:none;outline:none;";

/// What the listeners and the window both know, which is all of what a window is.
struct State {
    id: WindowId,
    canvas: HtmlCanvasElement,
    shared: Rc<Shared>,
    /// The size of what is drawn on, in device pixels; the canvas has this size as its own.
    pixel_size: Cell<(u32, u32)>,
    scale: Cell<f32>,
    /// Whether the tab is shown to the user.
    tab_visible: Cell<bool>,
    /// Whether the app has the window shown (it is hidden with `display: none`).
    shown: Cell<bool>,
    /// Whether keys make text, which is when something that takes text has the focus.
    text_input: Cell<bool>,
    /// What has the keyboard while text is typed.
    field: TextField,
    /// Something is dragged over the canvas from outside the page.
    dragging: Cell<bool>,
    clicks: RefCell<Clicks>,
    /// The window has the keyboard (`keyboard_is_ours`), as it was last told.
    has_keyboard: Cell<bool>,
    /// The page has the keyboard of the system: from the browser's window having it, or a press or a key in the page,
    /// until the browser's window loses it. Not `Document::has_focus`, which is false in a tab of a browser that runs
    /// without a window, where presses and keys still come.
    page_focused: Cell<bool>,
}

pub(super) struct WebWindow {
    state: Rc<State>,
    access: PageAccess,
    _listeners: Vec<Listener>,
    _observer: Observer,
}

/// Tells when the canvas changes size, until it is dropped.
struct Observer {
    observer: web_sys::ResizeObserver,
    _closure: Closure<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>,
}

impl Drop for Observer {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

impl WebWindow {
    /// Makes the canvas, puts it in `mount`, and starts to listen. The canvas is in the document
    /// when this returns, which the graphics library needs to find it by its handle.
    pub(super) fn create(
        id: WindowId,
        desc: &WindowDesc,
        canvas: HtmlCanvasElement,
        shared: Rc<Shared>,
    ) -> Result<Self, Error> {
        let document = dom::document()?;

        document.set_title(&desc.title);
        hide_canvas(&canvas);

        let field = TextField::make(&canvas)?;
        let access = PageAccess::make(id, &canvas, field.element(), shared.clone());
        let state = Rc::new(State::new(id, canvas, field, shared, desc.size));
        let listeners = state.listen(&document)?;
        let observer = state.observe()?;

        state.refresh_keyboard();

        Ok(Self {
            state,
            access,
            _listeners: listeners,
            _observer: observer,
        })
    }

    /// Gives the screen readers of the page the tree of the window.
    pub(super) fn update_accessibility(&self, tree: &crate::AccessSnapshot) {
        self.access.update(tree);
    }

    /// Looks for a change of the size of the canvas or the scale of the display, which tells of it
    /// when there is one. The browser says of the first itself; the second it does not say.
    pub(super) fn refresh(&self) {
        self.state.refresh();
    }
}

/// Makes the canvas of the window `id` and puts it in `mount`. It is in the document when this
/// returns, which the graphics library needs to find it by its handle, and which is before the
/// window is made: the graphics are chosen for a canvas, so it must be there first.
pub(super) fn make_canvas(
    id: WindowId,
    mount: &web_sys::Element,
) -> Result<HtmlCanvasElement, Error> {
    let canvas: HtmlCanvasElement = dom::document()?
        .create_element("canvas")
        .map_err(|error| js_error("the canvas was not made", error))?
        .dyn_into()
        .map_err(|_| Error::new(ErrorKind::Platform, "a canvas is not a canvas"))?;

    // The handle that wgpu finds the canvas by. The canvas never has the keyboard (see `keyboard_is_ours`).
    canvas
        .set_attribute("data-raw-handle", &id.0.to_string())
        .map_err(|error| js_error("the canvas was refused an attribute", error))?;

    canvas.style().set_css_text(CANVAS_STYLE);
    mount
        .append_child(&canvas)
        .map_err(|error| js_error("the canvas was not put in the page", error))?;

    Ok(canvas)
}

/// Takes the canvas out of what screen readers are told: what is in it is told by the elements of the window's tree
/// (`accessibility`), laid over it. As a picture, or an application, it was one more thing that covered the whole
/// page, which VoiceOver stopped on and asked to be gone into, where its content was not. A browser tells of the
/// element that has the keyboard whatever hides it, which is why the canvas never has it.
fn hide_canvas(canvas: &HtmlCanvasElement) {
    let _ = canvas.set_attribute("aria-hidden", "true");
}

/// The handles that name the canvas of the window `id`, which `make_canvas` made.
pub(super) fn canvas_handles(id: WindowId) -> Handles {
    Handles {
        display: RawDisplayHandle::Web(WebDisplayHandle::new()),
        window: RawWindowHandle::Web(WebWindowHandle::new(id.0)),
        surface: None,
        step: None,
    }
}

impl Drop for WebWindow {
    fn drop(&mut self) {
        self.state.clicks.borrow_mut().forget(self.state.id);
        self.state.canvas.remove();
    }
}

impl State {
    fn new(
        id: WindowId,
        canvas: HtmlCanvasElement,
        field: TextField,
        shared: Rc<Shared>,
        wanted: (f32, f32),
    ) -> Self {
        let scale = dom::device_pixel_ratio();
        let rect = canvas.get_bounding_client_rect();

        // A canvas that is not laid out yet, or has no room, is the size that was asked for.
        let (width, height) = if rect.width() >= 1.0 && rect.height() >= 1.0 {
            (rect.width() as f32, rect.height() as f32)
        } else {
            wanted
        };

        let pixels = pixels_of((width, height), scale);

        canvas.set_width(pixels.0);
        canvas.set_height(pixels.1);

        Self {
            id,
            canvas,
            shared,
            pixel_size: Cell::new(pixels),
            scale: Cell::new(scale),
            tab_visible: Cell::new(!dom::tab_hidden()),
            shown: Cell::new(true),
            text_input: Cell::new(false),
            field,
            dragging: Cell::new(false),
            clicks: RefCell::new(Clicks::default()),
            has_keyboard: Cell::new(false),
            page_focused: Cell::new(
                dom::document().is_ok_and(|document| document.has_focus().unwrap_or(false)),
            ),
        }
    }

    fn push(&self, event: InputEvent) {
        self.shared.push(Event::Input {
            window: self.id,
            event,
        });
    }

    /// A drag over the canvas: it begins, and is where it is.
    fn drag_over(&self, event: &DragEvent) {
        drops::allow_drop(event);

        if !self.dragging.replace(true) {
            self.push(InputEvent::Drop(DropEvent::Begin));
        }

        self.push(InputEvent::Drop(DropEvent::Position(self.position(event))));
    }

    fn focus_changed(&self, focused: bool) {
        self.shared.push(Event::FocusChanged {
            window: self.id,
            focused,
        });
    }

    /// Whether the window has the keyboard: the page has it, and in the page nothing has it (its body has it) but the
    /// window's text field. The keys of the window are the page's, then, and an element of a page that the app is
    /// part of keeps the keys it has.
    fn keyboard_is_ours(&self) -> bool {
        let Ok(document) = dom::document() else {
            return false;
        };

        if !self.page_focused.get() {
            return false;
        }

        match document.active_element() {
            Some(active) => self.is_ours(&active),
            None => true,
        }
    }

    /// Whether `element` is the page itself: what has the keyboard where no element has it.
    fn is_the_page(&self, element: &web_sys::Element) -> bool {
        let Ok(document) = dom::document() else {
            return false;
        };
        let element: &wasm_bindgen::JsValue = element.as_ref();
        let is = |other: Option<&wasm_bindgen::JsValue>| other == Some(element);

        is(document.body().as_ref().map(AsRef::as_ref))
            || is(document.document_element().as_ref().map(AsRef::as_ref))
    }

    /// Whether `element` having the keyboard is the window having it: the page itself, the window's text field, or an
    /// element of its tree for screen readers.
    fn is_ours(&self, element: &web_sys::Element) -> bool {
        let tree = format!("[{}=\"{}\"]", accessibility::ROOT, self.id.0);

        self.is_the_page(element)
            || self.field.is(Some(element.clone().into()))
            || element.closest(&tree).ok().flatten().is_some()
    }

    /// Tells the app whether the window has the keyboard, where that changed.
    fn refresh_keyboard(&self) {
        let ours = self.keyboard_is_ours();

        if self.has_keyboard.replace(ours) != ours {
            self.focus_changed(ours);
        }
    }

    /// Gives the window the keyboard, as a press on it does: an element of the page that has it lets go of it.
    fn take_keyboard(&self) {
        let active = dom::document()
            .ok()
            .and_then(|document| document.active_element());

        self.page_focused.set(true);

        if let Some(active) = active
            && !self.is_ours(&active)
            && let Ok(active) = active.dyn_into::<web_sys::HtmlElement>()
        {
            let _ = active.blur();
        }

        self.refresh_keyboard();
    }

    /// A key of the page, or of an element of the window's tree: the window's while the keyboard is (the keys of the
    /// text field are taken by its own).
    fn page_key(&self, event: &KeyboardEvent, pressed: bool) {
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
        let in_field = self.field.is(target.clone().map(Into::into));
        let on_the_page = !in_field && target.is_some_and(|target| self.is_ours(&target));

        if on_the_page && !self.page_focused.replace(true) {
            self.refresh_keyboard();
        }

        if on_the_page && self.has_keyboard.get() {
            self.key(event, pressed, false);
        }
    }

    /// Brings the size and the scale in line with the page, and tells of what changed.
    fn refresh(&self) {
        let rect = self.canvas.get_bounding_client_rect();

        // A canvas that is hidden or has no room keeps the size it had.
        if rect.width() < 1.0 || rect.height() < 1.0 {
            return;
        }

        let scale = dom::device_pixel_ratio();
        let pixels = pixels_of((rect.width() as f32, rect.height() as f32), scale);
        let scale_changed = scale != self.scale.get();
        let size_changed = pixels != self.pixel_size.get();

        if !scale_changed && !size_changed {
            return;
        }

        self.scale.set(scale);
        self.pixel_size.set(pixels);
        self.canvas.set_width(pixels.0);
        self.canvas.set_height(pixels.1);

        if scale_changed {
            self.shared.push(Event::ScaleChanged {
                window: self.id,
                scale,
            });
        }

        if size_changed {
            self.shared.push(Event::Resized {
                window: self.id,
                pixel_size: pixels,
            });
        }
    }

    /// Where `event` was, in points from the top left corner of the canvas.
    fn position(&self, event: &MouseEvent) -> (f32, f32) {
        let rect = self.canvas.get_bounding_client_rect();

        (
            (f64::from(event.client_x()) - rect.left()) as f32,
            (f64::from(event.client_y()) - rect.top()) as f32,
        )
    }

    fn pointer_moved(&self, event: &PointerEvent) {
        self.push(InputEvent::PointerMoved {
            position: self.position(event),
            modifiers: modifiers_of_mouse(event),
        });
    }

    fn pointer_button(&self, event: &PointerEvent, pressed: bool) {
        let position = self.position(event);
        let button = button_from_dom(event.button());
        let touch = event.pointer_type() != "mouse";

        if pressed {
            // The keyboard goes where the user pressed, and the pointer is the canvas's until the
            // release, wherever it goes.
            self.take_keyboard();
            let _ = self.canvas.set_pointer_capture(event.pointer_id());
        }

        // A finger is not seen before it presses: the app is told where it is.
        if pressed && touch {
            self.push(InputEvent::PointerMoved {
                position,
                modifiers: modifiers_of_mouse(event),
            });
        }

        let clicks = if pressed {
            self.clicks
                .borrow_mut()
                .press(self.id, button, position, seconds_now())
        } else {
            self.clicks.borrow_mut().release(self.id, button)
        };

        self.push(InputEvent::PointerButton {
            pressed,
            position,
            button,
            clicks,
            modifiers: modifiers_of_mouse(event),
        });

        // A finger that is lifted is not over anything, unless another is still on the canvas: only
        // the first finger is the pointer.
        if !pressed && touch && event.is_primary() {
            self.push(InputEvent::PointerLeft);
        }
    }

    fn wheel(&self, event: &WheelEvent) {
        // The browser's own, where Control is held: zooming the page by a pinch.
        if event.ctrl_key() {
            return;
        }

        event.prevent_default();

        let (dx, dy, precise) = wheel_points(event.delta_x(), event.delta_y(), event.delta_mode());

        self.push(InputEvent::Scroll {
            position: self.position(event),
            dx,
            dy,
            precise,
            phase: GesturePhase::None,
            momentum: false,
            time: seconds_now(),
            modifiers: modifiers_of_mouse(event),
        });
    }

    /// A key, of the canvas or of the text field (`in_field`), whose text comes with its own events instead.
    fn key(&self, event: &KeyboardEvent, pressed: bool, in_field: bool) {
        // The keys of an input method that composes are its own.
        if in_field && (event.is_composing() || event.key() == "Process") {
            return;
        }

        let modifiers = modifiers_from(
            event.shift_key(),
            event.ctrl_key(),
            event.alt_key(),
            event.meta_key(),
        );
        let key = key_from_dom(&event.code(), &event.key());
        let kept = if in_field {
            field_keeps_key(key)
        } else {
            keeps_key_from_browser(key, modifiers)
        };

        if kept {
            event.prevent_default();
        }

        if in_field && key == Key::Letter('V') {
            if pressed && modifiers == primary_modifier() {
                self.field.paste_by_keys.set(Some(elg_core::seconds_now()));
            } else if !pressed {
                self.field.paste_by_keys.set(None);
            }
        }

        let key_text = event.key();
        let text = if in_field {
            None
        } else {
            text_of_key(&key_text)
        };
        let events = key_events(
            pressed,
            key,
            event.repeat(),
            text,
            self.text_input.get(),
            modifiers,
        );

        for event in events {
            self.push(event);
        }

        // AltGr can come as Control and Alt, which make no text; what it types is told here.
        let altgr = event.get_modifier_state("AltGraph");

        if pressed
            && !in_field
            && self.text_input.get()
            && let Some(text) = altgr_text(altgr, modifiers, text)
        {
            self.push(InputEvent::TextCommit(text.to_owned()));
        }
    }

    fn listen(self: &Rc<Self>, document: &web_sys::Document) -> Result<Vec<Listener>, Error> {
        let canvas: &EventTarget = self.canvas.as_ref();
        let page: &EventTarget = document.as_ref();
        let mut listeners = Vec::new();

        macro_rules! on {
            ($target:expr, $name:literal, $passive:expr, |$s:ident, $e:ident: $ty:ty| $body:expr) => {{
                let $s = self.clone();

                listeners.push(Listener::new($target, $name, $passive, move |$e: $ty| {
                    $body
                })?);
            }};
        }

        on!(canvas, "pointermove", true, |s, e: PointerEvent| s
            .pointer_moved(&e));
        on!(canvas, "dragenter", false, |s, e: DragEvent| s
            .drag_over(&e));
        on!(canvas, "dragover", false, |s, e: DragEvent| s.drag_over(&e));
        on!(canvas, "dragleave", true, |s, _e: DragEvent| {
            if s.dragging.replace(false) {
                s.push(InputEvent::Drop(DropEvent::Cancelled));
            }
        });
        on!(canvas, "drop", false, |s, e: DragEvent| {
            s.dragging.set(false);
            drops::dropped(&e, s.position(&e), s.shared.clone(), s.id);
        });
        on!(canvas, "pointerdown", true, |s, e: PointerEvent| s
            .pointer_button(&e, true));
        on!(canvas, "pointerup", true, |s, e: PointerEvent| s
            .pointer_button(&e, false));
        on!(canvas, "pointercancel", true, |s, e: PointerEvent| s
            .pointer_button(&e, false));
        on!(canvas, "pointerleave", true, |s, e: PointerEvent| {
            if e.pointer_type() == "mouse" && e.buttons() == 0 {
                s.push(InputEvent::PointerLeft);
            }
        });
        on!(canvas, "wheel", false, |s, e: WheelEvent| s.wheel(&e));
        // The menu of the browser is not what a right press is for.
        on!(canvas, "contextmenu", false, |_s, e: web_sys::Event| e
            .prevent_default());
        // A press leaves the keyboard where `take_keyboard` put it, and does not select the page's text.
        on!(canvas, "mousedown", false, |_s, e: MouseEvent| e
            .prevent_default());
        on!(page, "keydown", false, |s, e: KeyboardEvent| s
            .page_key(&e, true));
        on!(page, "keyup", false, |s, e: KeyboardEvent| s
            .page_key(&e, false));
        on!(page, "focusin", true, |s, _e: FocusEvent| s
            .refresh_keyboard());
        on!(page, "focusout", true, |s, _e: FocusEvent| s
            .refresh_keyboard());

        let browser = dom::window()?;
        let browser: &EventTarget = browser.as_ref();

        on!(browser, "focus", true, |s, _e: FocusEvent| {
            s.page_focused.set(true);
            s.refresh_keyboard();
        });
        on!(browser, "blur", true, |s, _e: FocusEvent| {
            s.page_focused.set(false);
            s.refresh_keyboard();
        });

        let field: &EventTarget = self.field.target();

        on!(field, "keydown", false, |s, e: KeyboardEvent| s
            .key(&e, true, true));
        on!(field, "keyup", false, |s, e: KeyboardEvent| s
            .key(&e, false, true));
        on!(
            field,
            "compositionstart",
            true,
            |s, _e: CompositionEvent| s.field.composing.set(true)
        );
        on!(
            field,
            "compositionupdate",
            true,
            |s, e: CompositionEvent| {
                let text = e.data().unwrap_or_default();
                let cursor = s.field.composition_cursor(&text);

                s.push(InputEvent::TextComposition { text, cursor });
            }
        );
        on!(field, "compositionend", true, |s, e: CompositionEvent| {
            s.field.composing.set(false);
            s.push(InputEvent::TextComposition {
                text: String::new(),
                cursor: 0,
            });

            if let Some(text) = e.data().filter(|text| !text.is_empty()) {
                s.push(InputEvent::TextCommit(text));
            }

            s.field.clear();
        });
        on!(field, "input", true, |s, e: web_sys::InputEvent| {
            if e.is_composing() || s.field.composing.get() {
                return;
            }

            if let Some(text) = text_of_input(&e.input_type(), e.data()) {
                s.push(InputEvent::TextCommit(text));
            }

            s.field.clear();
        });
        // The text of a paste is the clipboard's; the app pastes it with its keys, and a paste from the browser's
        // menu, which has none, is typed.
        on!(field, "paste", false, |s, e: ClipboardEvent| {
            e.prevent_default();

            let text = e
                .clipboard_data()
                .and_then(|data| data.get_data("text/plain").ok())
                .unwrap_or_default();

            s.shared.clipboard().received(text.clone());

            let by_keys = s
                .field
                .paste_by_keys
                .replace(None)
                .is_some_and(|at| elg_core::seconds_now() - at < 0.25);

            if !by_keys && !text.is_empty() {
                s.push(InputEvent::TextCommit(text));
            }
        });
        // Zooming the page changes the scale of the display and no element is resized by it.
        let window = dom::window()?;
        let window: &EventTarget = window.as_ref();

        on!(window, "resize", true, |_s, _e: web_sys::Event| {
            request_turn()
        });
        on!(page, "visibilitychange", true, |s, _e: web_sys::Event| {
            let visible = !dom::tab_hidden();

            s.tab_visible.set(visible);
            s.shared.push(Event::VisibilityChanged {
                window: s.id,
                visible,
            });
        });
        on!(page, "fullscreenchange", true, |s, _e: web_sys::Event| {
            let fullscreen =
                dom::document().is_ok_and(|document| document.fullscreen_element().is_some());

            s.shared.push(Event::FullscreenChanged {
                window: s.id,
                fullscreen,
            });
        });

        // The scheme of the system changes while the page is open.
        if let Some(query) = prefers_dark() {
            let target: &EventTarget = query.as_ref();

            on!(target, "change", true, |s, _e: web_sys::Event| {
                s.shared.push(Event::DarkModeChanged {
                    window: s.id,
                    dark: prefers_dark().is_some_and(|query| query.matches()),
                });
            });
        }

        Ok(listeners)
    }

    fn observe(self: &Rc<Self>) -> Result<Observer, Error> {
        let state = self.clone();
        let closure = Closure::<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>::new(
            move |_entries, _observer| state.refresh(),
        );
        let observer = web_sys::ResizeObserver::new(closure.as_ref().unchecked_ref())
            .map_err(|error| js_error("the size of the canvas cannot be watched", error))?;

        observer.observe(&self.canvas);

        Ok(Observer {
            observer,
            _closure: closure,
        })
    }
}

fn modifiers_of_mouse(event: &MouseEvent) -> Modifiers {
    modifiers_from(
        event.shift_key(),
        event.ctrl_key(),
        event.alt_key(),
        event.meta_key(),
    )
}

/// The size in device pixels of something `size` points large: at least one pixel each way.
fn pixels_of(size: (f32, f32), scale: f32) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let pixels = |points: f32| {
        if points.is_finite() {
            (points * scale).round().clamp(1.0, 16384.0) as u32
        } else {
            1
        }
    };

    (pixels(size.0), pixels(size.1))
}

/// The media query that says whether the person has set the dark scheme.
fn prefers_dark() -> Option<web_sys::MediaQueryList> {
    web_sys::window()?
        .match_media("(prefers-color-scheme: dark)")
        .ok()
        .flatten()
}

fn css_cursor(cursor: Cursor) -> &'static str {
    match cursor {
        Cursor::Default => "default",
        Cursor::Pointer => "pointer",
        Cursor::Text => "text",
        Cursor::Crosshair => "crosshair",
        Cursor::Move => "move",
        Cursor::Wait => "wait",
        Cursor::Progress => "progress",
        Cursor::ResizeHorizontal => "ew-resize",
        Cursor::ResizeVertical => "ns-resize",
        Cursor::ResizeNwse => "nwse-resize",
        Cursor::ResizeNesw => "nesw-resize",
        Cursor::NotAllowed => "not-allowed",
    }
}

impl Window for WebWindow {
    fn id(&self) -> WindowId {
        self.state.id
    }

    fn pixel_size(&self) -> (u32, u32) {
        self.state.pixel_size.get()
    }

    fn scale(&self) -> f32 {
        self.state.scale.get()
    }

    fn visible(&self) -> bool {
        self.state.shown.get() && self.state.tab_visible.get()
    }

    fn dark_mode(&self) -> Option<bool> {
        prefers_dark().map(|query| query.matches())
    }

    // The title of the page is the title of its window: a page has one.
    fn set_title(&self, title: &str) {
        if let Ok(document) = dom::document() {
            document.set_title(title);
        }
    }

    fn show(&self) {
        self.state.shown.set(true);

        let _ = self.state.canvas.style().remove_property("display");
        let _ = self.state.canvas.style().set_property("display", "block");
    }

    fn hide(&self) {
        self.state.shown.set(false);

        let _ = self.state.canvas.style().set_property("display", "none");
    }

    // The page lays the canvas out, so the size is not the app's to ask for.
    fn request_size(&self, _size: (f32, f32)) {}

    fn request_fullscreen(&self, fullscreen: bool) {
        if fullscreen {
            let _ = self.state.canvas.request_fullscreen();
        } else if let Ok(document) = dom::document() {
            document.exit_fullscreen();
        }
    }

    fn set_cursor(&self, cursor: Cursor) {
        let _ = self
            .state
            .canvas
            .style()
            .set_property("cursor", css_cursor(cursor));
    }

    fn start_text_input(&self, _secure: bool) {
        let state = &self.state;

        state.text_input.set(true);
        state.field.set_in_use(true);

        // The window keeps the keyboard it has; one that has none is not given it.
        if state.has_keyboard.get() {
            state.field.focus();
        }
    }

    fn stop_text_input(&self) {
        let state = &self.state;

        state.text_input.set(false);
        state.field.set_in_use(false);

        if state.field.has_focus() {
            state.field.blur();
        }
    }

    fn set_text_input_area(&self, area: (f32, f32, f32, f32), cursor: f32) {
        let rect = self.state.canvas.get_bounding_client_rect();

        self.state
            .field
            .place((rect.left(), rect.top()), area, cursor);
    }

    fn request_close(&self) {
        self.state.shared.push(Event::CloseRequested(self.state.id));
    }

    fn handles(&self) -> Result<Handles, Error> {
        Ok(canvas_handles(self.state.id))
    }
}
