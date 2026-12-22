//! The colour scheme of a Linux desktop, from its portal: the setting `color-scheme` of `org.freedesktop.appearance`
//! (`org.freedesktop.portal.Settings`), 1 for dark, 2 for light and 0 for no preference, which is light. A thread reads
//! it and then follows `SettingChanged`; a desktop with no portal has no scheme here, and its windows are light.

use std::sync::mpsc::sync_channel;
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

pub(super) fn follow(changed: impl Fn(bool) + Send + 'static) {
    let (answered, first) = sync_channel::<()>(1);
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
                super::set(dark);
            }

            let _ = answered.send(());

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
                    changed(dark);
                }
            }
        });

    if started.is_ok() {
        let _ = first.recv_timeout(WAIT_FOR_FIRST);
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
