#[path = "../support/mod.rs"]
mod support;

use elg_platform::storage::{
    self, Answer, AppId, AppStorage, Secret, SecretAnswer, SecretError, use_storage,
};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::blocking::connection::Builder;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{ObjectServer, fdo};

const NAME: &str = "org.freedesktop.secrets";
const ROOT: &str = "/org/freedesktop/secrets";
const LOGIN: &str = "/org/freedesktop/secrets/collection/login";
const SESSION: &str = "/org/freedesktop/secrets/session/s1";
const PROMPT: &str = "/org/freedesktop/secrets/prompt/p1";

type Attributes = HashMap<String, String>;
type SentSecret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

/// What the made up keyring has, and what the person does when it asks them.
#[derive(Default)]
struct Keyring {
    /// Whether the person has a keyring at all.
    exists: bool,
    locked: bool,
    person: Person,
    items: HashMap<OwnedObjectPath, (Attributes, Vec<u8>)>,
    made: usize,
    questions: usize,
    open_sessions: usize,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Person {
    #[default]
    Allows,
    Dismisses,
    /// Has not answered yet.
    Waits,
}

#[derive(Clone)]
struct Service(Arc<Mutex<Keyring>>);
struct Collection(Service);
struct Item(Service, OwnedObjectPath);
struct Prompt(Service);
struct Session(Service);

impl Service {
    fn lock(&self) -> MutexGuard<'_, Keyring> {
        self.0.lock().unwrap()
    }

    /// The question that has to be answered before a keyring that is locked, or not there, can be used.
    fn question(&self) -> OwnedObjectPath {
        path(PROMPT)
    }
}

fn path(text: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(text).unwrap()
}

fn none() -> OwnedObjectPath {
    path("/")
}

#[zbus::interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    fn open_session(
        &self,
        algorithm: &str,
        _input: Value<'_>,
    ) -> fdo::Result<(OwnedValue, OwnedObjectPath)> {
        if algorithm != "plain" {
            return Err(fdo::Error::NotSupported(algorithm.to_owned()));
        }

        self.lock().open_sessions += 1;

        Ok((Value::from("").try_to_owned().unwrap(), path(SESSION)))
    }

    fn search_items(&self, wanted: Attributes) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        let keyring = self.lock();
        let found = keyring
            .items
            .iter()
            .filter(|(_, (has, _))| {
                wanted
                    .iter()
                    .all(|(name, value)| has.get(name) == Some(value))
            })
            .map(|(path, _)| path.clone())
            .collect();

        if keyring.locked {
            (Vec::new(), found)
        } else {
            (found, Vec::new())
        }
    }

    fn unlock(&self, objects: Vec<OwnedObjectPath>) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        if self.lock().locked {
            (Vec::new(), self.question())
        } else {
            (objects, none())
        }
    }

    fn get_secrets(
        &self,
        items: Vec<OwnedObjectPath>,
        session: OwnedObjectPath,
    ) -> HashMap<OwnedObjectPath, SentSecret> {
        let keyring = self.lock();

        items
            .into_iter()
            .filter_map(|item| {
                let (_, secret) = keyring.items.get(&item)?;
                let sent = (
                    session.clone(),
                    Vec::new(),
                    secret.clone(),
                    "text/plain".to_owned(),
                );

                Some((item, sent))
            })
            .collect()
    }

    fn read_alias(&self, name: &str) -> OwnedObjectPath {
        if name == "default" && self.lock().exists {
            path(LOGIN)
        } else {
            none()
        }
    }

    fn create_collection(
        &self,
        _properties: HashMap<String, OwnedValue>,
        alias: &str,
    ) -> (OwnedObjectPath, OwnedObjectPath) {
        assert_eq!(alias, "default");

        (none(), self.question())
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    async fn create_item(
        &self,
        properties: HashMap<String, OwnedValue>,
        secret: SentSecret,
        replace: bool,
        #[zbus(object_server)] server: &ObjectServer,
    ) -> fdo::Result<(OwnedObjectPath, OwnedObjectPath)> {
        let attributes: Attributes = properties["org.freedesktop.Secret.Item.Attributes"]
            .try_clone()
            .unwrap()
            .try_into()
            .unwrap();

        assert_eq!(secret.0, path(SESSION));

        let made = {
            let mut keyring = self.0.lock();

            assert!(!keyring.locked && keyring.exists);

            let known = keyring
                .items
                .iter()
                .find(|(_, (known, _))| replace && *known == attributes)
                .map(|(path, _)| path.clone());

            if known.is_none() {
                keyring.made += 1;
            }

            let made = known.unwrap_or_else(|| path(&format!("{LOGIN}/{}", keyring.made)));

            keyring.items.insert(made.clone(), (attributes, secret.2));

            made
        };

        server.at(&made, Item(self.0.clone(), made.clone())).await?;

        Ok((made, none()))
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    fn delete(&self) -> OwnedObjectPath {
        self.0.lock().items.remove(&self.1);

        none()
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Session")]
impl Session {
    fn close(&self) {
        self.0.lock().open_sessions -= 1;
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    /// Asks the person, whose answer is sent after this has returned, as that of a real one is.
    fn prompt(&self, _window: &str, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        let service = self.0.clone();
        let emitter = emitter.to_owned();

        service.lock().questions += 1;

        std::thread::spawn(move || {
            while service.lock().person == Person::Waits {
                std::thread::sleep(Duration::from_millis(5));
            }

            let dismissed = {
                let mut keyring = service.lock();
                let allowed = keyring.person == Person::Allows;

                if allowed {
                    keyring.locked = false;
                    keyring.exists = true;
                }

                !allowed
            };

            // Of a real service it is what was unlocked or made. That a test's own has gone is no error.
            let _ = zbus::block_on(Self::completed(&emitter, dismissed, path(LOGIN).into()));
        });
    }

    #[zbus(signal)]
    async fn completed(
        emitter: &SignalEmitter<'_>,
        dismissed: bool,
        result: Value<'_>,
    ) -> zbus::Result<()>;
}

/// Puts the keyring on the bus.
fn serve(builder: Builder<'_>, keyring: &Arc<Mutex<Keyring>>) -> Connection {
    let service = Service(keyring.clone());

    builder
        .serve_at(ROOT, service.clone())
        .and_then(|builder| builder.serve_at(LOGIN, Collection(service.clone())))
        .and_then(|builder| builder.serve_at(PROMPT, Prompt(service.clone())))
        .and_then(|builder| builder.serve_at(SESSION, Session(service)))
        .and_then(Builder::build)
        .expect("the made up keyring")
}

/// The answer within half a minute.
fn wait<T>(answer: SecretAnswer<T>) -> Result<T, SecretError> {
    let mut answer = answer;
    let start = Instant::now();

    loop {
        if let Some(answer) = answered(&mut answer) {
            return answer;
        }

        assert!(start.elapsed() < Duration::from_secs(30), "no answer");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn answered<T>(answer: &mut Answer<T>) -> Option<T> {
    match Pin::new(answer).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(answer) => Some(answer),
        Poll::Pending => None,
    }
}

fn unavailable<T: std::fmt::Debug>(answer: Result<T, SecretError>) {
    assert!(
        matches!(answer, Err(SecretError::Unavailable(_))),
        "{answer:?}"
    );
}

fn a_secret_is_kept_until_it_is_removed(keyring: &Mutex<Keyring>) {
    let secure = storage::secure();

    assert_eq!(wait(secure.get("token")), Ok(None));
    assert_eq!(wait(secure.set("token", "first")), Ok(()));
    assert_eq!(wait(secure.set("token", "second, ü")), Ok(()));
    assert_eq!(wait(secure.set("other", "third")), Ok(()));
    assert_eq!(
        wait(secure.get("token")),
        Ok(Some(Secret::from("second, ü")))
    );

    // In place of the first, under the id of the app.
    assert_eq!(keyring.lock().unwrap().items.len(), 2);
    assert!(
        keyring
            .lock()
            .unwrap()
            .items
            .values()
            .all(|(attributes, _)| attributes["application"] == "com.example.notes")
    );

    assert_eq!(wait(secure.remove("token")), Ok(()));
    assert_eq!(wait(secure.remove("token")), Ok(()));
    assert_eq!(wait(secure.get("token")), Ok(None));
    assert_eq!(wait(secure.get("other")), Ok(Some(Secret::from("third"))));

    let keyring = keyring.lock().unwrap();

    assert_eq!(keyring.questions, 0);
    assert_eq!(keyring.open_sessions, 0);
}

fn a_locked_keyring_asks_the_person_and_the_caller_does_not_wait(keyring: &Mutex<Keyring>) {
    let secure = storage::secure();
    let lock = |person| {
        let mut keyring = keyring.lock().unwrap();

        keyring.locked = true;
        keyring.person = person;
    };

    lock(Person::Waits);

    let mut answer = secure.get("other");

    while keyring.lock().unwrap().questions == 0 {
        assert!(answered(&mut answer).is_none());
        std::thread::sleep(Duration::from_millis(2));
    }

    // The question is on the screen, and the caller has its thread.
    assert!(answered(&mut answer).is_none());
    keyring.lock().unwrap().person = Person::Allows;
    assert_eq!(wait(answer), Ok(Some(Secret::from("third"))));

    lock(Person::Dismisses);
    assert_eq!(wait(secure.get("other")), Err(SecretError::Refused));
    assert_eq!(wait(secure.set("other", "x")), Err(SecretError::Refused));

    lock(Person::Allows);
    assert_eq!(wait(secure.set("other", "fourth")), Ok(()));
    assert_eq!(wait(secure.get("other")), Ok(Some(Secret::from("fourth"))));
}

fn a_person_without_a_keyring_is_asked_to_make_one(keyring: &Mutex<Keyring>) {
    *keyring.lock().unwrap() = Keyring {
        person: Person::Dismisses,
        ..Keyring::default()
    };

    assert_eq!(
        wait(storage::secure().set("token", "x")),
        Err(SecretError::Refused)
    );

    keyring.lock().unwrap().person = Person::Allows;

    assert_eq!(wait(storage::secure().set("token", "x")), Ok(()));
    assert_eq!(keyring.lock().unwrap().questions, 2);
}

/// Asks for a secret of a locked keyring, whose question is on the screen when this returns.
fn ask_and_leave_the_question(keyring: &Mutex<Keyring>) -> SecretAnswer<Option<Secret>> {
    {
        let mut keyring = keyring.lock().unwrap();

        keyring.locked = true;
        keyring.person = Person::Waits;
        keyring.questions = 0;
    }

    let answer = storage::secure().get("token");

    while keyring.lock().unwrap().questions == 0 {
        std::thread::sleep(Duration::from_millis(2));
    }

    answer
}

pub fn main() {
    let Some(bus) = support::PrivateBus::start("secrets") else {
        return;
    };

    bus.use_it();
    use_storage(AppStorage {
        id: Some(AppId::new("com.Example.Notes")),
        backend: None,
    });

    // There is no keyring on the bus, and the answer says so.
    unavailable(wait(storage::secure().set("token", "x")));
    unavailable(wait(storage::secure().get("token")));

    let keyring = Arc::new(Mutex::new(Keyring {
        exists: true,
        ..Keyring::default()
    }));
    let builder = Builder::session()
        .and_then(|builder| builder.name(NAME))
        .expect("a session bus")
        .allow_name_replacements(true);
    let _replaced = serve(builder, &keyring);

    a_secret_is_kept_until_it_is_removed(&keyring);
    a_locked_keyring_asks_the_person_and_the_caller_does_not_wait(&keyring);
    a_person_without_a_keyring_is_asked_to_make_one(&keyring);

    // Another keyring takes the place of the one whose question is on the screen: nobody waits for ever.
    let answer = ask_and_leave_the_question(&keyring);
    let builder = Builder::session()
        .and_then(|builder| builder.name(NAME))
        .expect("a session bus")
        .replace_existing_names(true);
    let server = serve(builder, &keyring);

    unavailable(wait(answer));

    // And that one ends.
    let answer = ask_and_leave_the_question(&keyring);

    server.close().expect("the end of the keyring");
    unavailable(wait(answer));

    keyring.lock().unwrap().person = Person::Dismisses;

    println!("bus_secrets: ok");
}
