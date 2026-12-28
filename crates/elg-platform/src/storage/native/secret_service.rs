//! The Secret Service of a Linux desktop, over D-Bus: GNOME Keyring, KWallet, KeePassXC and others.
//!
//! <https://specifications.freedesktop.org/secret-service-spec/latest/>

use super::secrets::Keychain;
use crate::storage::{AppId, Secret, SecretError};
use elg_core::Error;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use zbus::MatchRule;
use zbus::blocking::{Connection, MessageIterator};
use zbus::export::serde::Serialize;
use zbus::message::Type;
use zbus::zvariant::{
    DynamicDeserialize, DynamicType, ObjectPath, OwnedObjectPath, OwnedValue, Value,
};

const NAME: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const COLLECTION: &str = "org.freedesktop.Secret.Collection";
const ITEM: &str = "org.freedesktop.Secret.Item";
const SESSION: &str = "org.freedesktop.Secret.Session";
const PROMPT: &str = "org.freedesktop.Secret.Prompt";
/// The path that stands for no object.
const NOTHING: &str = "/";

/// A secret as it is sent: the session, the parameters of its encryption, the bytes, and what they are.
type SentSecret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);
type Answer<T> = Result<T, SecretError>;

/// The connection is made with the first call, and again after it was lost.
#[derive(Default)]
pub(super) struct SecretService {
    connection: Mutex<Option<Connection>>,
}

impl Keychain for SecretService {
    fn get(&self, app: &AppId, key: &str) -> Answer<Option<Secret>> {
        self.with(|bus| {
            let Some(item) = bus.unlocked_items(app, key)?.into_iter().next() else {
                return Ok(None);
            };
            let session = bus.open_session()?;
            let mut secrets: HashMap<OwnedObjectPath, SentSecret> =
                bus.call(ROOT, SERVICE, "GetSecrets", &(vec![&item], &session.path))?;

            // One that went between the two calls is not in the answer.
            let Some((_, _, bytes, _)) = secrets.remove(&item) else {
                return Ok(None);
            };

            String::from_utf8(bytes)
                .map(|text| Some(Secret::from(text)))
                .map_err(|_| {
                    Error::resource("what the Secret Service has under this key is no text").into()
                })
        })
    }

    fn set(&self, app: &AppId, key: &str, secret: &Secret) -> Answer<()> {
        self.with(|bus| {
            let collection = bus.default_collection()?;

            bus.unlock(&[&collection])?;

            let session = bus.open_session()?;
            let label = format!("{app}: {key}", app = app.as_str());
            let properties = HashMap::from([
                ("org.freedesktop.Secret.Item.Label", Value::from(label)),
                (
                    "org.freedesktop.Secret.Item.Attributes",
                    Value::from(attributes(app.folded(), key)),
                ),
            ]);
            let sent = (
                &session.path,
                &[] as &[u8],
                secret.expose().as_bytes(),
                "text/plain; charset=utf8",
            );
            // In place of the item with the same attributes.
            let replace = true;
            let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = bus.call(
                &collection,
                COLLECTION,
                "CreateItem",
                &(properties, sent, replace),
            )?;

            bus.ask(&prompt).map(|_| ())
        })
    }

    fn remove(&self, app: &AppId, key: &str) -> Answer<()> {
        self.with(|bus| {
            for item in bus.unlocked_items(app, key)? {
                let prompt: OwnedObjectPath = bus.call(&item, ITEM, "Delete", &())?;

                bus.ask(&prompt)?;
            }

            Ok(())
        })
    }
}

impl SecretService {
    fn with<T>(&self, ask: impl FnOnce(&Bus) -> Answer<T>) -> Answer<T> {
        let mut known = self.connection();

        if known.is_none() {
            let connection = Connection::session().map_err(|_| {
                SecretError::Unavailable("there is no session bus to reach a keyring by".to_owned())
            })?;

            *known = Some(connection);
        }

        let Some(connection) = known.as_ref() else {
            return Err(SecretError::Locked);
        };
        let answer = ask(&Bus { connection });

        // The bus can have ended under a connection: the next call makes a new one.
        if matches!(answer, Err(SecretError::Failed(_))) {
            *known = None;
        }

        answer
    }

    fn connection(&self) -> MutexGuard<'_, Option<Connection>> {
        self.connection.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The calls of the service that are needed here.
struct Bus<'a> {
    connection: &'a Connection,
}

/// A session of the service, in which secrets are sent. It is closed when this is dropped.
struct Session<'a> {
    bus: &'a Bus<'a>,
    path: OwnedObjectPath,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let _: Answer<()> = self.bus.call(&self.path, SESSION, "Close", &());
    }
}

impl Bus<'_> {
    fn call<B, R>(&self, path: &str, interface: &str, method: &str, body: &B) -> Answer<R>
    where
        B: Serialize + DynamicType,
        R: for<'d> DynamicDeserialize<'d>,
    {
        let answer = self
            .connection
            .call_method(Some(NAME), path, Some(interface), method, body)
            .map_err(|error| error_of(method, &error))?;
        let body = answer.body();

        body.deserialize().map_err(|_| misunderstood(method))
    }

    /// The items of `key`, with the person asked to unlock them where they are locked.
    fn unlocked_items(&self, app: &AppId, key: &str) -> Answer<Vec<OwnedObjectPath>> {
        let app = app.folded();
        let search = || -> Answer<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)> {
            self.call(ROOT, SERVICE, "SearchItems", &(attributes(app, key),))
        };
        let (unlocked, locked) = search()?;

        if locked.is_empty() {
            return Ok(unlocked);
        }

        self.unlock(&locked.iter().collect::<Vec<_>>())?;

        match search()? {
            (unlocked, locked) if locked.is_empty() => Ok(unlocked),
            _ => Err(SecretError::Locked),
        }
    }

    /// Unlocks `objects`, which asks the person where they are locked.
    fn unlock(&self, objects: &[&OwnedObjectPath]) -> Answer<()> {
        let (unlocked, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) =
            self.call(ROOT, SERVICE, "Unlock", &(objects,))?;

        if self.ask(&prompt)?.is_some() || unlocked.len() == objects.len() {
            return Ok(());
        }

        Err(SecretError::Locked)
    }

    /// The collection that new items go to. A person who never had one is asked for the password of a new one.
    fn default_collection(&self) -> Answer<OwnedObjectPath> {
        let known: OwnedObjectPath = self.call(ROOT, SERVICE, "ReadAlias", &("default",))?;

        if known.as_str() != NOTHING {
            return Ok(known);
        }

        let label = HashMap::from([(
            "org.freedesktop.Secret.Collection.Label",
            Value::from("Default keyring"),
        )]);
        let (made, prompt): (OwnedObjectPath, OwnedObjectPath) =
            self.call(ROOT, SERVICE, "CreateCollection", &(label, "default"))?;

        if made.as_str() != NOTHING {
            return Ok(made);
        }

        self.ask(&prompt)?
            .and_then(|made| OwnedObjectPath::try_from(made).ok())
            .ok_or_else(|| misunderstood("CreateCollection"))
    }

    /// A session whose secrets are sent as they are: the bus is the person's own, and what may listen on it may ask the
    /// service itself.
    fn open_session(&self) -> Answer<Session<'_>> {
        let (_, path): (OwnedValue, OwnedObjectPath) =
            self.call(ROOT, SERVICE, "OpenSession", &("plain", Value::from("")))?;

        Ok(Session { bus: self, path })
    }

    /// Shows the question that the service has for the person and waits for the answer, for as long as it takes. None
    /// where there is no question.
    fn ask(&self, prompt: &ObjectPath<'_>) -> Answer<Option<OwnedValue>> {
        if prompt.as_str() == NOTHING {
            return Ok(None);
        }

        let failed = |error: zbus::Error| error_of("Prompt", &error);
        let completed = completed_rule(prompt).map_err(failed)?;
        let gone = gone_rule().map_err(failed)?;

        // Before the question is shown, so that no answer is missed. The two rules have the bus send the signals, and
        // `messages` has whichever comes first.
        let messages = MessageIterator::from(self.connection);
        let wait_for = |rule: &MatchRule<'static>| {
            MessageIterator::for_match_rule(rule.clone(), self.connection, None).map_err(failed)
        };
        let _rules = [wait_for(&completed)?, wait_for(&gone)?];

        // No window is named: the service puts the question in the middle of the screen.
        let () = self.call(prompt, PROMPT, "Prompt", &("",))?;

        for message in messages {
            let message = message.map_err(failed)?;

            if completed.matches(&message).unwrap_or(false) {
                let (dismissed, answer): (bool, OwnedValue) = message
                    .body()
                    .deserialize()
                    .map_err(|_| misunderstood("Prompt"))?;

                return if dismissed {
                    Err(SecretError::Refused)
                } else {
                    Ok(Some(answer))
                };
            }

            if gone.matches(&message).unwrap_or(false) {
                break;
            }
        }

        Err(SecretError::Unavailable(
            "the keyring ended while it asked the person".to_owned(),
        ))
    }
}

/// The signal that the person has answered `prompt`.
fn completed_rule(prompt: &ObjectPath<'_>) -> zbus::Result<MatchRule<'static>> {
    Ok(MatchRule::builder()
        .msg_type(Type::Signal)
        .path(prompt.to_owned())?
        .interface(PROMPT)?
        .member("Completed")?
        .build())
}

/// The signal that the service has left the bus, or that another has taken its place, which knows nothing of the question.
fn gone_rule() -> zbus::Result<MatchRule<'static>> {
    Ok(MatchRule::builder()
        .msg_type(Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(0, NAME)?
        .build())
}

/// What an item is found by.
fn attributes<'a>(app: &'a str, key: &'a str) -> HashMap<&'static str, &'a str> {
    HashMap::from([
        ("xdg:schema", "com.eleganceui.Secret"),
        ("application", app),
        ("key", key),
    ])
}

/// An error of the bus or of the service, by its name alone: its text is of another program.
fn error_of(method: &str, error: &zbus::Error) -> SecretError {
    let zbus::Error::MethodError(name, ..) = error else {
        return Error::platform(format!("the Secret Service, {method}: {error}")).into();
    };

    match name.as_str() {
        "org.freedesktop.DBus.Error.ServiceUnknown"
        | "org.freedesktop.DBus.Error.NameHasNoOwner" => SecretError::Unavailable(
            "no Secret Service is running, such as GNOME Keyring or KWallet".to_owned(),
        ),
        // What the bus answers for a program that left it with a call unanswered.
        "org.freedesktop.DBus.Error.NoReply" => {
            SecretError::Unavailable("the keyring ended before it answered".to_owned())
        }
        name if name.starts_with("org.freedesktop.DBus.Error.Spawn") => {
            SecretError::Unavailable("the Secret Service cannot be started".to_owned())
        }
        "org.freedesktop.Secret.Error.IsLocked" => SecretError::Locked,
        name => Error::platform(format!("the Secret Service refused {method}: {name}")).into(),
    }
}

fn misunderstood(method: &str) -> SecretError {
    Error::platform(format!(
        "the Secret Service answered {method} with something else"
    ))
    .into()
}
