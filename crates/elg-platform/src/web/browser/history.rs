//! Browser History API backend (`pushState`, `replaceState`, `popstate`, `hashchange`,
//! `window.location`) for `wasm32`.

use super::dom;
use super::listen::Listener;
use super::shared::request_turn;
use crate::{
    HistoryBackend, HistoryDirection, HistoryEvent, HistoryListener, HistoryMode,
    HistorySubscription,
};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsValue;

struct WebHistoryState {
    mode: HistoryMode,
    current_index: u32,
    max_index: u32,
    listeners: Vec<(u64, HistoryListener)>,
    next_listener_id: u64,
    _popstate: Option<Listener>,
    _hashchange: Option<Listener>,
}

/// Browser [`HistoryBackend`] synchronized with `window.history` and `window.location`.
#[derive(Clone)]
pub struct WebHistory {
    state: Rc<RefCell<WebHistoryState>>,
}

impl WebHistory {
    /// Creates a browser history backend using `mode` (`Path` with optional `base_path` or `Hash`).
    pub fn new(mode: HistoryMode) -> Self {
        let initial_index = read_state_index().unwrap_or(0);

        // Seed history.state with our numeric index so Back vs Forward can be distinguished on
        // `popstate`.
        if let Ok(window) = dom::window()
            && let Ok(history) = window.history()
        {
            let _ = history.replace_state_with_url(
                &JsValue::from_f64(f64::from(initial_index)),
                "",
                None,
            );
        }

        let state = Rc::new(RefCell::new(WebHistoryState {
            mode: mode.clone(),
            current_index: initial_index,
            max_index: initial_index,
            listeners: Vec::new(),
            next_listener_id: 1,
            _popstate: None,
            _hashchange: None,
        }));

        if let Ok(window) = dom::window() {
            let target: &web_sys::EventTarget = window.as_ref();

            let pop_state = state.clone();
            let popstate = Listener::new(
                target,
                "popstate",
                true,
                move |event: web_sys::PopStateEvent| {
                    let next_index = state_index_from_value(&event.state());
                    let (url, direction, listeners) = {
                        let mut inner = pop_state.borrow_mut();
                        let direction = match next_index {
                            Some(idx) if idx < inner.current_index => {
                                inner.current_index = idx;
                                HistoryDirection::Back
                            }
                            Some(idx) if idx > inner.current_index => {
                                inner.current_index = idx;
                                inner.max_index = inner.max_index.max(idx);
                                HistoryDirection::Forward
                            }
                            _ => HistoryDirection::Replace,
                        };
                        let url = read_location_url(&inner.mode);
                        let listeners: Vec<HistoryListener> = inner
                            .listeners
                            .iter()
                            .map(|(_, listener)| listener.clone())
                            .collect();

                        (url, direction, listeners)
                    };

                    for listener in listeners {
                        listener(HistoryEvent {
                            url: url.clone(),
                            direction,
                        });
                    }

                    request_turn();
                },
            )
            .ok();

            let hashchange = if matches!(mode, HistoryMode::Hash) {
                let hash_state = state.clone();

                Listener::new(target, "hashchange", true, move |_: web_sys::Event| {
                    let (url, listeners) = {
                        let inner = hash_state.borrow();
                        let url = read_location_url(&inner.mode);
                        let listeners: Vec<HistoryListener> = inner
                            .listeners
                            .iter()
                            .map(|(_, listener)| listener.clone())
                            .collect();

                        (url, listeners)
                    };

                    for listener in listeners {
                        listener(HistoryEvent {
                            url: url.clone(),
                            direction: HistoryDirection::Replace,
                        });
                    }

                    request_turn();
                })
                .ok()
            } else {
                None
            };

            let mut inner = state.borrow_mut();
            inner._popstate = popstate;
            inner._hashchange = hashchange;
        }

        Self { state }
    }
}

fn state_index_from_value(value: &JsValue) -> Option<u32> {
    let number = value.as_f64()?;

    if number.is_finite() && number >= 0.0 && number <= f64::from(u32::MAX) {
        Some(number as u32)
    } else {
        None
    }
}

fn read_state_index() -> Option<u32> {
    let window = dom::window().ok()?;
    let history = window.history().ok()?;
    let value = history.state().ok()?;

    state_index_from_value(&value)
}

fn read_location_url(mode: &HistoryMode) -> String {
    let Ok(window) = dom::window() else {
        return "/".to_owned();
    };
    let location = window.location();
    let pathname = location.pathname().unwrap_or_else(|_| "/".to_owned());
    let search = location.search().unwrap_or_default();
    let hash = location.hash().unwrap_or_default();

    mode.from_external(&pathname, &search, &hash)
}

impl HistoryBackend for WebHistory {
    fn current(&self) -> String {
        read_location_url(&self.state.borrow().mode)
    }

    fn push(&self, url: &str) {
        let (external, next_index) = {
            let mut inner = self.state.borrow_mut();
            let next = inner.current_index.saturating_add(1);
            inner.current_index = next;
            inner.max_index = next;
            (inner.mode.to_external(url), next)
        };

        if let Ok(window) = dom::window()
            && let Ok(history) = window.history()
        {
            let _ = history.push_state_with_url(
                &JsValue::from_f64(f64::from(next_index)),
                "",
                Some(&external),
            );
        }
    }

    fn replace(&self, url: &str) {
        let (external, current_index) = {
            let inner = self.state.borrow();
            (inner.mode.to_external(url), inner.current_index)
        };

        if let Ok(window) = dom::window()
            && let Ok(history) = window.history()
        {
            let _ = history.replace_state_with_url(
                &JsValue::from_f64(f64::from(current_index)),
                "",
                Some(&external),
            );
        }
    }

    fn back(&self) -> bool {
        if !self.can_go_back() {
            return false;
        }

        dom::window()
            .ok()
            .and_then(|window| window.history().ok())
            .is_some_and(|history| history.back().is_ok())
    }

    fn forward(&self) -> bool {
        if !self.can_go_forward() {
            return false;
        }

        dom::window()
            .ok()
            .and_then(|window| window.history().ok())
            .is_some_and(|history| history.forward().is_ok())
    }

    fn can_go_back(&self) -> bool {
        self.state.borrow().current_index > 0
    }

    fn can_go_forward(&self) -> bool {
        let inner = self.state.borrow();

        inner.current_index < inner.max_index
    }

    fn position(&self) -> Option<usize> {
        usize::try_from(self.state.borrow().current_index).ok()
    }

    fn external_url(&self, app_url: &str) -> String {
        self.state.borrow().mode.to_external(app_url)
    }

    fn subscribe(&self, listener: HistoryListener) -> HistorySubscription {
        let id = {
            let mut inner = self.state.borrow_mut();
            let id = inner.next_listener_id;

            inner.next_listener_id += 1;
            inner.listeners.push((id, listener));

            id
        };

        let weak = Rc::downgrade(&self.state);

        HistorySubscription::new(move || {
            if let Some(state) = weak.upgrade() {
                state
                    .borrow_mut()
                    .listeners
                    .retain(|(entry_id, _)| *entry_id != id);
            }
        })
    }
}
