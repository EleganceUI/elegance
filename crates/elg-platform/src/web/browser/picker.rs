//! The browser's picker of files and folders: an `<input type="file">` that the page does not show, which the person
//! chooses in.
//!
//! A browser opens it only for a person who has just clicked, tapped or pressed a key. The app handles that in the turn
//! after the browser's own handler, which is in the few seconds that a browser counts as just after, but not inside the
//! handler. `showPicker` goes by those seconds and throws where the browser refuses; `click` is for a browser that has
//! no `showPicker`, and does nothing where it is refused.

use super::dom::{self, js_error};
use super::given::{files_of, keep_files, keep_folders};
use super::listen::Listener;
use crate::desktop::{DialogFilter, Done};
use crate::web::pick::accept_of;
use elg_core::{Error, ErrorKind, log_warning};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::HtmlInputElement;

/// What the person is asked for.
#[derive(Clone, Copy)]
pub(super) enum Pick<'a> {
    Files {
        multiple: bool,
        filters: &'a [DialogFilter],
    },
    /// A folder with all that is in it: a browser's picker takes one.
    Folder,
}

impl Pick<'_> {
    /// What the app called, for the log.
    fn source(self) -> &'static str {
        match self {
            Self::Files { .. } => "choose_files",
            Self::Folder => "choose_folders",
        }
    }
}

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

/// Opens the picker, and calls `done` once with what was chosen: nothing when it was cancelled or when the browser
/// refused to open it.
pub(super) fn choose(pick: Pick, done: Done<Vec<PathBuf>>) {
    // Dropping `done` without a call answers with nothing.
    if let Err(error) = open(pick, done) {
        close();

        log_warning(&format!(
            "{}: the browser did not open its picker: {error}",
            pick.source()
        ));
    }
}

fn open(pick: Pick, done: Done<Vec<PathBuf>>) -> Result<(), Error> {
    close();

    let input = make_input(pick)?;

    let source = pick.source();
    let folder = matches!(pick, Pick::Folder);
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
                done(if folder {
                    keep_folders(source, files).await
                } else {
                    keep_files(source, files).await
                });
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

    // Last of what can fail: from here on the picker takes it out of the page.
    put_in_page(&input)?;

    OPEN.with(|open| {
        *open.borrow_mut() = Some(Picker {
            input: input.clone(),
            _listeners: listeners,
        });
    });

    show(&input)
}

/// The input that the picker is of, which the page does not show.
fn make_input(pick: Pick) -> Result<HtmlInputElement, Error> {
    let input: HtmlInputElement = dom::document()?
        .create_element("input")
        .map_err(|error| js_error("the input was not made", error))?
        .dyn_into()
        .map_err(|_| Error::new(ErrorKind::Platform, "an input is not an input"))?;

    input.set_type("file");

    input
        .set_attribute("style", "display:none")
        .map_err(|error| js_error("the input was refused its style", error))?;

    ask_for(pick, &input)?;

    Ok(input)
}

/// Some browsers tell an input that is not in the page nothing of what was chosen.
fn put_in_page(input: &HtmlInputElement) -> Result<(), Error> {
    let body = dom::document()?
        .body()
        .ok_or_else(|| Error::new(ErrorKind::Platform, "the page has no body"))?;

    body.append_child(input)
        .map_err(|error| js_error("the input was not put in the page", error))?;

    Ok(())
}

/// Makes `input` one for what `pick` asks for. An error where the browser has no picker of folders, as those of some
/// phones have not: it would ask for a file.
fn ask_for(pick: Pick, input: &HtmlInputElement) -> Result<(), Error> {
    match pick {
        Pick::Files { multiple, filters } => {
            input.set_multiple(multiple);

            if let Some(accept) = accept_of(filters) {
                input.set_accept(&accept);
            }
        }
        Pick::Folder => {
            if !js_sys::Reflect::has(input, &"webkitdirectory".into()).unwrap_or(false) {
                return Err(Error::new(ErrorKind::Platform, "it has none for folders"));
            }

            input.set_webkitdirectory(true);
        }
    }

    Ok(())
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
