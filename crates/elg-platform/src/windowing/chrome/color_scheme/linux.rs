//! The colour scheme of a Linux desktop, from its portal: the setting `color-scheme` of `org.freedesktop.appearance`
//! (`org.freedesktop.portal.Settings`), 1 for dark, 2 for light and 0 for no preference, which is light. A thread reads
//! it and then follows `SettingChanged`; a desktop with no portal has no scheme here, and its windows are light.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

const DESTINATION: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";

/// How long the platform waits for the first answer as it starts: a portal that is started for it may take longer,
/// and its answer then comes as a change.
const WAIT_FOR_FIRST: Duration = Duration::from_millis(150);

type ChangeCallback = Box<dyn Fn(bool) + Send + 'static>;

/// Single shared callback slot so repeated `WinitPlatform::make()` calls reuse one D-Bus watcher
/// thread instead of leaking a new detached thread and session connection every time.
static LISTENER: OnceLock<Mutex<Option<ChangeCallback>>> = OnceLock::new();
static WATCHER_STARTED: AtomicBool = AtomicBool::new(false);

fn notify_listener(dark: bool) {
    if let Some(slot) = LISTENER.get()
        && let Ok(guard) = slot.lock()
        && let Some(callback) = guard.as_ref()
    {
        callback(dark);
    }
}

pub(super) fn follow(changed: impl Fn(bool) + Send + 'static) {
    let slot = LISTENER.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = Some(Box::new(changed));
    }

    if WATCHER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }

    let (answered, first) = sync_channel::<()>(1);
    let timed_out = Arc::new(AtomicBool::new(false));
    let timed_out_bg = timed_out.clone();
    let started = std::thread::Builder::new()
        .name("Elegance colour scheme".to_owned())
        .spawn(move || {
            let Some(proxy) = settings() else {
                let _ = answered.send(());

                return;
            };
            // Listened to before it is read, so that no change is missed.
            let signals = proxy.receive_signal("SettingChanged");

            if let Some(dark) = read(&proxy) {
                let changed_now = super::set(dark);
                let _ = answered.send(());
                if changed_now && timed_out_bg.load(Ordering::Acquire) {
                    notify_listener(dark);
                }
            } else {
                let _ = answered.send(());
            }

            for message in signals.into_iter().flatten() {
                let Ok((namespace, key, value)) =
                    message.body().deserialize::<(String, String, OwnedValue)>()
                else {
                    continue;
                };

                if namespace == NAMESPACE
                    && key == KEY
                    && let Some(dark) = scheme(&value)
                    && super::set(dark)
                {
                    notify_listener(dark);
                }
            }
        });

    if started.is_ok() {
        if first.recv_timeout(WAIT_FOR_FIRST).is_err() {
            timed_out.store(true, Ordering::Release);
            // If the portal answered right as we timed out, deliver it immediately.
            if let Some(dark) = super::dark() {
                notify_listener(dark);
            }
        }
    } else {
        WATCHER_STARTED.store(false, Ordering::Release);
    }
}

/// The portal's settings, on the session bus; none where there is no bus.
fn settings() -> Option<Proxy<'static>> {
    let connection = Connection::session().ok()?;

    Proxy::new(&connection, DESTINATION, PATH, INTERFACE).ok()
}

/// The scheme now: `ReadOne`, and `Read` of portals older than it, which wraps the value once more.
fn read(proxy: &Proxy<'_>) -> Option<bool> {
    ["ReadOne", "Read"].into_iter().find_map(|method| {
        proxy
            .call::<_, _, OwnedValue>(method, &(NAMESPACE, KEY))
            .ok()
            .and_then(|value| scheme(&value))
    })
}

/// Whether the setting is the dark scheme, through the variants that wrap it.
fn scheme(value: &Value<'_>) -> Option<bool> {
    match value {
        Value::U32(scheme) => Some(*scheme == 1),
        Value::Value(inner) => scheme(inner),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::scheme;
    use zbus::zvariant::Value;

    #[test]
    fn one_is_dark_and_any_other_number_is_light_however_often_it_is_wrapped() {
        assert_eq!(scheme(&Value::U32(1)), Some(true));
        assert_eq!(scheme(&Value::U32(2)), Some(false));
        assert_eq!(scheme(&Value::U32(0)), Some(false));
        assert_eq!(
            scheme(&Value::Value(Box::new(Value::Value(Box::new(Value::U32(
                1
            )))))),
            Some(true)
        );
        assert_eq!(scheme(&Value::Str("dark".into())), None);
    }
}
