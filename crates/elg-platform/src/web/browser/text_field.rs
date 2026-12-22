//! The text field of a window of a page: a `<textarea>` that the page does not show, which has the keyboard while
//! something of the app takes text (from `start_text_input` to `stop_text_input`), placed where the text goes.
//!
//! What a canvas cannot have comes to it: the text of an input method (`composition…` events), what a keyboard of a
//! phone or a dead key types (`input`), and the text of a paste, which the browser gives to what can be edited
//! (Safari to nothing else). It is emptied after each text it gives, so that it never holds what the app edits.

use super::dom::{self, js_error};
use crate::web::translate::byte_of_utf16;
use elg_core::{Error, ErrorKind};
use std::cell::Cell;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{EventTarget, HtmlCanvasElement, HtmlTextAreaElement};

/// Not seen, not in the way of the pointer, and of a size of text (16 px) at which a phone does not zoom the page
/// when it has the keyboard; fixed, so that it is placed in the points of the viewport and never scrolls the page.
const FIELD_STYLE: &str = "position:fixed;left:0;top:0;width:2px;height:20px;margin:0;padding:0;border:0;\
    opacity:0;color:transparent;background:transparent;caret-color:transparent;resize:none;overflow:hidden;\
    white-space:pre;font-size:16px;pointer-events:none;z-index:-1;";

pub(super) struct TextField {
    element: HtmlTextAreaElement,
    /// An input method is composing in it.
    pub(super) composing: Cell<bool>,
    /// When a paste was asked for with its keys, which the app handles itself: the text of its
    /// `paste` event is only kept for it while recent.
    pub(super) paste_by_keys: Cell<Option<f64>>,
}

impl TextField {
    /// Makes the field of the window of `canvas`, beside it.
    pub(super) fn make(canvas: &HtmlCanvasElement) -> Result<Self, Error> {
        let element: HtmlTextAreaElement = dom::document()?
            .create_element("textarea")
            .map_err(|error| js_error("the text field was not made", error))?
            .dyn_into()
            .map_err(|_| Error::new(ErrorKind::Platform, "a textarea is not a textarea"))?;

        // Out of the order of Tab, with nothing that the browser would put in it, and not there for screen readers
        // until it is used (`set_in_use`): the text field that it types into is one of the window's tree.
        for (name, value) in [
            ("aria-hidden", "true"),
            ("tabindex", "-1"),
            ("autocomplete", "off"),
            ("autocorrect", "off"),
            ("autocapitalize", "off"),
            ("spellcheck", "false"),
        ] {
            element
                .set_attribute(name, value)
                .map_err(|error| js_error("the text field was refused an attribute", error))?;
        }

        element.style().set_css_text(FIELD_STYLE);

        let parent = canvas
            .parent_node()
            .ok_or_else(|| Error::new(ErrorKind::Platform, "the canvas is not in the page"))?;

        parent
            .append_child(&element)
            .map_err(|error| js_error("the text field was not put in the page", error))?;

        Ok(Self {
            element,
            composing: Cell::new(false),
            paste_by_keys: Cell::new(None),
        })
    }

    pub(super) fn element(&self) -> &web_sys::HtmlElement {
        &self.element
    }

    pub(super) fn target(&self) -> &EventTarget {
        self.element.as_ref()
    }

    /// Whether `target` is this field.
    pub(super) fn is(&self, target: Option<EventTarget>) -> bool {
        let field: &JsValue = self.element.as_ref();

        target.is_some_and(|target| AsRef::<JsValue>::as_ref(&target) == field)
    }

    /// Whether text is typed with it: only then is it there for screen readers, which are told of what it types.
    pub(super) fn set_in_use(&self, in_use: bool) {
        let _ = if in_use {
            self.element.remove_attribute("aria-hidden")
        } else {
            self.element.set_attribute("aria-hidden", "true")
        };
    }

    pub(super) fn has_focus(&self) -> bool {
        let active = dom::document()
            .ok()
            .and_then(|document| document.active_element())
            .map(EventTarget::from);

        self.is(active)
    }

    pub(super) fn focus(&self) {
        let _ = self.element.focus();
    }

    /// Gives the keyboard back to the page.
    pub(super) fn blur(&self) {
        let _ = self.element.blur();
    }

    /// Empties it, once what it held was given to the app.
    pub(super) fn clear(&self) {
        self.element.set_value("");
    }

    /// Where the cursor is in `text`, the text being composed, which is all the field holds: in bytes.
    pub(super) fn composition_cursor(&self, text: &str) -> usize {
        match self.element.selection_end() {
            Ok(Some(end)) => byte_of_utf16(text, end),
            _ => text.len(),
        }
    }

    /// Puts it where the text goes: `area` is `(x, y, width, height)` in points of the canvas, whose place in the
    /// viewport is `origin`, and `cursor` is where the cursor is across it. An input method shows its words there.
    pub(super) fn place(&self, origin: (f64, f64), area: (f32, f32, f32, f32), cursor: f32) {
        let (x, y, _, height) = area;
        let finite = |value: f32| {
            if value.is_finite() {
                f64::from(value)
            } else {
                0.0
            }
        };
        let left = origin.0 + finite(x) + finite(cursor);
        let top = origin.1 + finite(y);
        let style = self.element.style();

        let _ = style.set_property("left", &format!("{left}px"));
        let _ = style.set_property("top", &format!("{top}px"));
        let _ = style.set_property("height", &format!("{}px", finite(height).max(1.0)));
    }
}

impl Drop for TextField {
    fn drop(&mut self) {
        self.element.remove();
    }
}
