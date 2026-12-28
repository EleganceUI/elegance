//! The browser's file picker: an `<input type="file">` that the page does not show, which the person chooses files in.
//!
//! A browser opens it only for a person who has just clicked, tapped or pressed a key. The app handles that in the turn
//! after the browser's own handler, which is in the few seconds that a browser counts as just after, but not inside the
//! handler. `showPicker` goes by those seconds and throws where the browser refuses; `click` is for a browser that has
//! no `showPicker`, and does nothing where it is refused.

use super::dom::{self, js_error};
use super::given::{files_of, keep_files};
use super::listen::Listener;
use crate::desktop::{DialogFilter, Done};
use crate::web::pick::accept_of;
use elg_core::{Error, ErrorKind, log_warning};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

/// Says in the log who the files came from.
const SOURCE: &str = "choose_files";

thread_local! {
    /// The picker that is open. A browser shows one at a time, and one that says nothing of being cancelled (browsers
    /// before 2023 do not) is over when the next opens: dropping it answers that nothing was chosen.
    static OPEN: RefCell<Option<Picker>> = const { RefCell::new(None) };
}

struct Picker {
    input: HtmlInputElement,
    _listeners: [Listener; 2],
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.input.remove();
    }
}

/// Opens the picker, and calls `done` once with the files that were chosen: none when it was cancelled or when the
/// browser refused to open it.
pub(super) fn choose(multiple: bool, filters: &[DialogFilter], done: Done<Vec<PathBuf>>) {
    // Dropping `done` without a call answers with no files.
    if let Err(error) = open(multiple, filters, done) {
        close();

        log_warning(&format!(
            "{SOURCE}: the browser did not open its file picker: {error}"
        ));
    }
}

fn open(multiple: bool, filters: &[DialogFilter], done: Done<Vec<PathBuf>>) -> Result<(), Error> {
    close();

    let input = make_input(multiple, accept_of(filters).as_deref())?;
    // Whichever of the two events comes first takes it.
    let done = Rc::new(Cell::new(Some(done)));

    let chosen = {
        let done = done.clone();
        let input = input.clone();

        move |_: web_sys::Event| {
            let Some(done) = done.take() else {
                return;
            };
            let files = files_of(input.files());

            close_after_event();

            wasm_bindgen_futures::spawn_local(async move {
                done(keep_files(SOURCE, files).await);
            });
        }
    };
    let cancelled = move |_: web_sys::Event| {
        if let Some(done) = done.take() {
            close_after_event();
            done(Vec::new());
        }
    };
    let listeners = [
        Listener::new(input.as_ref(), "change", true, chosen)?,
        Listener::new(input.as_ref(), "cancel", true, cancelled)?,
    ];

    OPEN.with(|open| {
        *open.borrow_mut() = Some(Picker {
            input: input.clone(),
            _listeners: listeners,
        });
    });

    show(&input)
}

/// The input that the picker is of, in the page and not shown: some browsers tell one that is not in the page nothing
/// of what was chosen.
fn make_input(multiple: bool, accept: Option<&str>) -> Result<HtmlInputElement, Error> {
    let document = dom::document()?;
    let body = document
        .body()
        .ok_or_else(|| Error::new(ErrorKind::Platform, "the page has no body"))?;
    let input: HtmlInputElement = document
        .create_element("input")
        .map_err(|error| js_error("the input was not made", error))?
        .dyn_into()
        .map_err(|_| Error::new(ErrorKind::Platform, "an input is not an input"))?;

    input.set_type("file");
    input.set_multiple(multiple);

    if let Some(accept) = accept {
        input.set_accept(accept);
    }

    input
        .set_attribute("style", "display:none")
        .map_err(|error| js_error("the input was refused its style", error))?;

    body.append_child(&input)
        .map_err(|error| js_error("the input was not put in the page", error))?;

    Ok(input)
}

fn show(input: &HtmlInputElement) -> Result<(), Error> {
    if js_sys::Reflect::has(input, &"showPicker".into()).unwrap_or(false) {
        return input
            .show_picker()
            .map_err(|error| js_error("it was refused", error));
    }

    input.click();

    Ok(())
}

/// Ends the picker that is open, if one is: an answer that it still owes is that nothing was chosen.
pub(super) fn close() {
    // Dropped outside the borrow: the answer runs what the waker of the app does.
    let picker = OPEN.with(|open| open.borrow_mut().take());

    drop(picker);
}

/// Ends the picker once the browser is done with the event it is telling: the listener that is running goes with it.
fn close_after_event() {
    wasm_bindgen_futures::spawn_local(async { close() });
}
