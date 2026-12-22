//! Notifications, over `org.freedesktop.Notifications`.
//!
//! One call shows each, and one thread, started with the first that is to be followed, reads the
//! signals of the server and says what became of them.

use super::worker::Bus;
use crate::desktop::{Done, NotificationOutcome, NotificationRequest};
use elg_core::log_warning;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::Value;
use zbus::{MatchRule, message::Type};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const EARLY_LIMIT: usize = 64;

/// The notifications that are waiting to be clicked or closed, plus signals that arrived before
/// `Notify` returned the server-assigned id.
#[derive(Default)]
struct PendingState {
    pending: HashMap<u32, Done<NotificationOutcome>>,
    early: VecDeque<(u32, NotificationOutcome)>,
}

type Pending = Mutex<PendingState>;

pub struct Notifier {
    /// The name of the app, and what the server finds its entry for the desktop by.
    app_id: String,
    pending: Arc<Pending>,
    listening: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    /// Whether the server shows markup in a body, which it is asked the first time it answers.
    markup: Mutex<Option<bool>>,
}

impl Notifier {
    pub fn new(app_id: String) -> Self {
        Self {
            app_id,
            pending: Arc::new(Mutex::new(PendingState::default())),
            listening: Arc::new(AtomicBool::new(false)),
            stopped: Arc::new(AtomicBool::new(false)),
            markup: Mutex::new(None),
        }
    }

    pub fn end_session(&self) {
        self.stopped.store(true, Ordering::Release);

        let mut state = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        state.pending.clear();
        state.early.clear();
    }

    /// Shows a notification, on the worker. When it is followed, `done` is called with what became of it.
    pub fn show(
        &self,
        bus: &mut Bus,
        request: NotificationRequest,
        done: Option<Done<NotificationOutcome>>,
    ) {
        let Some(connection) = bus.connection().cloned() else {
            return;
        };

        self.stopped.store(false, Ordering::Release);

        // The signals are listened to before the notification is shown, so that none is missed.
        if done.is_some() {
            self.listen(&connection);
        }

        let body = if self.shows_markup(&connection) {
            escape_markup(&request.body)
        } else {
            request.body.clone()
        };
        let actions: Vec<&str> = if request.clickable {
            vec!["default", ""]
        } else {
            Vec::new()
        };
        let mut hints: HashMap<&str, Value> = HashMap::new();

        hints.insert("desktop-entry", Value::from(self.app_id.as_str()));

        // Do not hold `self.pending` across the blocking D-Bus RPC (which can wait up to 25s).
        let shown = connection.call_method(
            Some(SERVICE),
            PATH,
            Some(SERVICE),
            "Notify",
            &(
                self.app_id.as_str(),
                0_u32,
                "",
                request.title.as_str(),
                body.as_str(),
                actions,
                hints,
                -1_i32,
            ),
        );

        match shown.and_then(|reply| reply.body().deserialize::<u32>()) {
            Ok(id) => {
                if let Some(done) = done {
                    let early_outcome = {
                        let mut state = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(pos) = state.early.iter().position(|(eid, _)| *eid == id) {
                            state.early.remove(pos).map(|(_, outcome)| outcome)
                        } else {
                            state.pending.insert(id, done);
                            return;
                        }
                    };

                    if let Some(outcome) = early_outcome {
                        done(outcome);
                    }
                }
            }
            Err(error) => {
                log_warning(&format!("desktop: can't show a notification: {error}"));
            }
        }
    }

    /// Whether the server shows markup. A server that is not there says nothing, and is asked again
    /// the next time: one may start after the app.
    fn shows_markup(&self, connection: &Connection) -> bool {
        let mut known = self.markup.lock().unwrap_or_else(|e| e.into_inner());

        if known.is_none() {
            *known = asked_for_markup(connection);
        }

        known.unwrap_or(false)
    }

    /// Starts the thread that reads the signals, retrying if a previous attempt failed or exited.
    fn listen(&self, connection: &Connection) {
        if self.listening.swap(true, Ordering::AcqRel) {
            return;
        }

        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .interface(SERVICE)
            .expect("an interface")
            .build();
        let messages = match MessageIterator::for_match_rule(rule, connection, None) {
            Ok(messages) => messages,
            Err(error) => {
                self.listening.store(false, Ordering::Release);
                log_warning(&format!("desktop: can't follow notifications: {error}"));

                return;
            }
        };
        let pending = self.pending.clone();
        let listening = self.listening.clone();
        let stopped = self.stopped.clone();
        let started = std::thread::Builder::new()
            .name("Elegance notifications".to_owned())
            .spawn(move || {
                struct Reset(Arc<AtomicBool>);
                impl Drop for Reset {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let _reset = Reset(listening);

                for message in messages.flatten() {
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }

                    let header = message.header();
                    let body = message.body();
                    let told = match header.member().map(|member| member.as_str()) {
                        Some("ActionInvoked") => body
                            .deserialize::<(u32, String)>()
                            .ok()
                            .map(|(id, _)| (id, NotificationOutcome::Clicked)),
                        Some("NotificationClosed") => body
                            .deserialize::<(u32, u32)>()
                            .ok()
                            .map(|(id, _)| (id, NotificationOutcome::Dismissed)),
                        _ => None,
                    };

                    // The first thing said of a notification is what became of it: a click is
                    // followed by the closing.
                    if let Some((id, outcome)) = told {
                        let done = {
                            let mut state = pending.lock().unwrap_or_else(|e| e.into_inner());
                            if let Some(done) = state.pending.remove(&id) {
                                Some(done)
                            } else {
                                if !state.early.iter().any(|(eid, _)| *eid == id) {
                                    if state.early.len() >= EARLY_LIMIT {
                                        state.early.pop_front();
                                    }
                                    state.early.push_back((id, outcome));
                                }
                                None
                            }
                        };

                        if let Some(done) = done {
                            done(outcome);
                        }
                    }
                }
            });

        if started.is_err() {
            self.listening.store(false, Ordering::Release);
            log_warning("desktop: can't start the thread that follows notifications");
        }
    }
}

/// Whether the server says it shows markup in the body of a notification, or none if it did not
/// answer.
fn asked_for_markup(connection: &Connection) -> Option<bool> {
    connection
        .call_method(Some(SERVICE), PATH, Some(SERVICE), "GetCapabilities", &())
        .and_then(|reply| reply.body().deserialize::<Vec<String>>())
        .ok()
        .map(|capabilities| capabilities.iter().any(|name| name == "body-markup"))
}

/// A text as markup shows it as it is.
pub fn escape_markup(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());

    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            other => escaped.push(other),
        }
    }

    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_escaped_so_that_a_body_is_shown_as_it_is_written() {
        assert_eq!(
            escape_markup("Tom & Jerry <3 > 2"),
            "Tom &amp; Jerry &lt;3 &gt; 2"
        );
        assert_eq!(escape_markup("plain"), "plain");
        assert_eq!(escape_markup("&amp;"), "&amp;amp;");
        assert_eq!(escape_markup(""), "");
    }
}
