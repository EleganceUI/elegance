//! Listeners of events of the page, which end when they are dropped.

use super::dom::js_error;
use elg_core::Error;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// A function that the browser calls for an event, until this is dropped.
pub(super) struct Listener {
    target: web_sys::EventTarget,
    name: &'static str,
    closure: Closure<dyn FnMut(web_sys::Event)>,
}

impl Listener {
    /// Calls `handler` for each `name` event of `target`. `passive: false` is for a listener that
    /// keeps the browser from what it would do (scrolling by the wheel); the browser only allows
    /// that of one that says it is not passive.
    pub(super) fn new<E: JsCast>(
        target: &web_sys::EventTarget,
        name: &'static str,
        passive: bool,
        mut handler: impl FnMut(E) + 'static,
    ) -> Result<Self, Error> {
        let closure = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
            if let Ok(event) = event.dyn_into::<E>() {
                handler(event);
            }
        });

        let options = web_sys::AddEventListenerOptions::new();

        options.set_passive(passive);

        target
            .add_event_listener_with_callback_and_add_event_listener_options(
                name,
                closure.as_ref().unchecked_ref(),
                &options,
            )
            .map_err(|error| js_error("a listener was refused", error))?;

        Ok(Self {
            target: target.clone(),
            name,
            closure,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // Before the closure goes: the browser would call one that is gone.
        let _ = self
            .target
            .remove_event_listener_with_callback(self.name, self.closure.as_ref().unchecked_ref());
    }
}
