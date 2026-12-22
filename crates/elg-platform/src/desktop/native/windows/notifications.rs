//! Notifications, as toasts (WinRT's `ToastNotificationManager`). Windows shows the toasts of an app whose
//! AppUserModelID it knows: a program that is not a package is given one here, `Elegance.` and the name of its file,
//! registered for the user with the name that its toasts show (`HKCU\Software\Classes\AppUserModelId`), once a run.
//! The process's own id is left as it is, which keeps its windows together on the taskbar. A toast that is followed
//! says when it is clicked (`Activated`) or dismissed (`Dismissed`), for as long as the app runs.

use crate::desktop::{Done, NotificationOutcome, NotificationRequest};
use elg_core::log_warning;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, w};

/// The toasts that are followed: kept, as their events are the toast object's, and removed as soon
/// as they are clicked, dismissed, or the session ends.
static FOLLOWED: OnceLock<Mutex<HashMap<u64, ToastNotification>>> = OnceLock::new();
static NEXT_TOAST_ID: AtomicU64 = AtomicU64::new(1);

/// How many followed toasts are kept; older ones are let go of, and no longer told.
const FOLLOWED_LIMIT: usize = 64;

fn followed() -> &'static Mutex<HashMap<u64, ToastNotification>> {
    FOLLOWED.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn end_session() {
    if let Some(map) = FOLLOWED.get() {
        map.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

struct Work {
    request: NotificationRequest,
    done: Option<Done<NotificationOutcome>>,
}

fn worker() -> Option<&'static Sender<Work>> {
    static WORKER: OnceLock<Option<Sender<Work>>> = OnceLock::new();

    WORKER
        .get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Work>();
            let started = std::thread::Builder::new()
                .name("Elegance notifications".to_owned())
                .spawn(move || {
                    struct ComGuard(bool);
                    impl Drop for ComGuard {
                        fn drop(&mut self) {
                            if self.0 {
                                // SAFETY: paired with a successful `CoInitializeEx` on this thread.
                                unsafe { CoUninitialize() };
                            }
                        }
                    }

                    // SAFETY: initialize MTA COM for WinRT calls on this background thread.
                    let com_ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                    let _com = ComGuard(com_ok);

                    for work in rx {
                        if let Err(error) = try_show(&work.request, work.done) {
                            log_warning(&format!("desktop: can't show a notification: {error}"));
                        }
                    }
                });

            match started {
                Ok(_) => Some(tx),
                Err(_) => {
                    log_warning("desktop: can't start the thread that shows notifications");

                    None
                }
            }
        })
        .as_ref()
}

/// The app's id, registered the first time it is needed.
fn app_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();

    ID.get_or_init(|| {
        let name = std::env::current_exe()
            .ok()
            .and_then(|path| {
                path.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "App".to_owned());
        let clean: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let id = format!("Elegance.{clean}");

        register(&id, &name);

        id
    })
}

/// Makes `id` known to the shell, with the name that its toasts show.
fn register(id: &str, name: &str) {
    let path: Vec<u16> = format!("Software\\Classes\\AppUserModelId\\{id}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let value: Vec<u8> = name
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut key = HKEY::default();

    // SAFETY: a key of the user's, made or opened here and closed here; the strings end with a zero.
    unsafe {
        let made = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(path.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        );

        if made.is_err() {
            log_warning("desktop: can't register the app for notifications");

            return;
        }

        let _ = RegSetValueExW(key, w!("DisplayName"), Some(0), REG_SZ, Some(&value));
        let _ = RegCloseKey(key);
    }
}

/// The text with XML entities escaped and illegal XML 1.0 control characters stripped.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());

    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // XML 1.0 forbids C0 controls other than tab, LF, and CR.
            '\u{0}'..='\u{8}' | '\u{B}' | '\u{C}' | '\u{E}'..='\u{1F}' => {}
            c => out.push(c),
        }
    }

    out
}

pub(super) fn show(request: NotificationRequest, done: Option<Done<NotificationOutcome>>) {
    if let Some(tx) = worker() {
        let _ = tx.send(Work { request, done });
    }
}

fn try_show(
    request: &NotificationRequest,
    done: Option<Done<NotificationOutcome>>,
) -> windows::core::Result<()> {
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escaped(&request.title),
        escaped(&request.body),
    );
    let document = XmlDocument::new()?;

    document.LoadXml(&HSTRING::from(xml))?;

    let toast = ToastNotification::CreateToastNotification(&document)?;

    if let Some(done) = done {
        follow(&toast, done)?;
    }

    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id()))?.Show(&toast)
}

/// Tells `done` the first of a click and a dismissal of the toast.
fn follow(toast: &ToastNotification, done: Done<NotificationOutcome>) -> windows::core::Result<()> {
    let id = NEXT_TOAST_ID.fetch_add(1, Ordering::Relaxed);
    let done = Arc::new(Mutex::new(Some(done)));
    let tell = move |outcome| {
        if let Ok(mut map) = followed().lock() {
            map.remove(&id);
        }

        let done = done.lock().ok().and_then(|mut done| done.take());

        if let Some(done) = done {
            done(outcome);
        }
    };
    let clicked = tell.clone();

    toast.Activated(&TypedEventHandler::new(move |_, _| {
        clicked(NotificationOutcome::Clicked);

        Ok(())
    }))?;
    toast.Dismissed(&TypedEventHandler::new(move |_, _| {
        tell(NotificationOutcome::Dismissed);

        Ok(())
    }))?;

    if let Ok(mut map) = followed().lock() {
        if map.len() >= FOLLOWED_LIMIT
            && let Some(&oldest) = map.keys().min()
        {
            map.remove(&oldest);
        }

        map.insert(id, toast.clone());
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::escaped;

    #[test]
    fn what_xml_gives_a_meaning_is_written_as_entities_and_the_rest_is_left() {
        assert_eq!(
            escaped("Tom & \"Jerry\" <3 'em"),
            "Tom &amp; &quot;Jerry&quot; &lt;3 &apos;em"
        );
        assert_eq!(escaped("Grüße"), "Grüße");
        assert_eq!(escaped("a\x00b\x07c\td\ne\rf\x1Fg"), "abc\td\ne\rfg");
    }
}
