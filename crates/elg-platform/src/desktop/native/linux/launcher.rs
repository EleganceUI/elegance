//! The badge and the progress bar on the icon of the app, which launchers that follow the Unity
//! LauncherEntry interface (the dock of GNOME and KDE's task manager among them) show.

use super::worker::Bus;
use crate::desktop::ProgressState;
use elg_core::log_warning;
use std::collections::HashMap;
use zbus::zvariant::Value;

const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";

/// What the launcher has been told. It keeps what it was last told of each part, so both are sent
/// with every update.
pub struct Launcher {
    id: String,
    count: Option<i64>,
    progress: Option<f64>,
}

/// One update to send: where, and what the entry says now.
#[derive(Debug, Clone, PartialEq)]
pub struct Update {
    pub path: String,
    pub uri: String,
    pub count: Option<i64>,
    pub progress: Option<f64>,
}

impl Launcher {
    pub fn new(id: String) -> Self {
        Self {
            id,
            count: None,
            progress: None,
        }
    }

    /// The badge is a number where a launcher shows one; other text, and none, removes it.
    pub fn set_badge(&mut self, text: Option<&str>) -> Update {
        self.count = text.and_then(parse_count);

        self.update()
    }

    /// The fraction is shown full while the state is indeterminate, as the C++ documents.
    pub fn set_progress(&mut self, fraction: Option<f64>, state: ProgressState) -> Update {
        self.progress = match (fraction, state) {
            (_, ProgressState::Indeterminate) => Some(1.0),
            (fraction, _) => fraction,
        };

        self.update()
    }

    fn update(&self) -> Update {
        Update {
            path: entry_path(&self.id),
            uri: format!("application://{}.desktop", self.id),
            count: self.count,
            progress: self.progress,
        }
    }
}

/// A count: only ASCII digits, which are trimmed, and a number too large is the largest. Anything
/// else, a minus sign included, is not one.
pub fn parse_count(text: &str) -> Option<i64> {
    let text = text.trim();

    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }

    Some(text.parse().unwrap_or(i64::MAX))
}

/// The path of the object that sends the signal, which is one for each app.
pub fn entry_path(id: &str) -> String {
    // FNV-1a: a path element can only be letters, digits and underscores.
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });

    format!("/com/canonical/unity/launcherentry/{hash}")
}

impl Update {
    /// The properties of the signal.
    pub fn properties(&self) -> HashMap<&'static str, Value<'static>> {
        let mut properties = HashMap::new();

        properties.insert("count", Value::from(self.count.unwrap_or(0)));
        properties.insert("count-visible", Value::from(self.count.is_some()));
        properties.insert("progress", Value::from(self.progress.unwrap_or(0.0)));
        properties.insert("progress-visible", Value::from(self.progress.is_some()));

        properties
    }
}

/// Sends the update, where there is a bus.
pub fn send(bus: &mut Bus, update: Update) {
    let Some(connection) = bus.connection() else {
        return;
    };
    let sent = connection.emit_signal(
        None::<&str>,
        update.path.as_str(),
        INTERFACE,
        "Update",
        &(update.uri.as_str(), update.properties()),
    );

    if let Err(error) = sent {
        log_warning(&format!(
            "desktop: can't update the launcher entry: {error}"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_is_digits_and_nothing_else() {
        assert_eq!(parse_count("7"), Some(7));
        assert_eq!(parse_count("  42 "), Some(42));
        assert_eq!(parse_count("0"), Some(0));
        assert_eq!(parse_count("99999999999999999999999"), Some(i64::MAX));
        assert_eq!(parse_count("-5"), None);
        assert_eq!(parse_count("3 new"), None);
        assert_eq!(parse_count("٣"), None);
        assert_eq!(parse_count(""), None);
        assert_eq!(parse_count("+1"), None);
    }

    #[test]
    fn the_path_and_the_uri_are_those_of_the_app_and_the_path_is_a_valid_path() {
        let mut launcher = Launcher::new("my-app".to_owned());
        let update = launcher.set_badge(Some("3"));

        assert_eq!(update.uri, "application://my-app.desktop");
        assert!(
            update
                .path
                .starts_with("/com/canonical/unity/launcherentry/")
        );
        assert!(
            update
                .path
                .rsplit('/')
                .next()
                .unwrap()
                .bytes()
                .all(|b| b.is_ascii_digit())
        );
        assert_ne!(entry_path("a"), entry_path("b"));
        assert_eq!(entry_path("a"), entry_path("a"));
    }

    #[test]
    fn what_was_told_of_the_badge_is_kept_when_the_progress_changes_and_the_other_way_round() {
        let mut launcher = Launcher::new("x".to_owned());

        launcher.set_badge(Some("5"));

        let update = launcher.set_progress(Some(0.5), ProgressState::Normal);

        assert_eq!((update.count, update.progress), (Some(5), Some(0.5)));

        let update = launcher.set_badge(Some("not a number"));

        assert_eq!((update.count, update.progress), (None, Some(0.5)));

        let update = launcher.set_progress(None, ProgressState::Normal);

        assert_eq!((update.count, update.progress), (None, None));
    }

    #[test]
    fn indeterminate_progress_is_shown_full_whatever_the_fraction() {
        let mut launcher = Launcher::new("x".to_owned());

        assert_eq!(
            launcher
                .set_progress(None, ProgressState::Indeterminate)
                .progress,
            Some(1.0)
        );
        assert_eq!(
            launcher
                .set_progress(Some(0.2), ProgressState::Indeterminate)
                .progress,
            Some(1.0)
        );
        assert_eq!(
            launcher
                .set_progress(Some(0.2), ProgressState::Paused)
                .progress,
            Some(0.2)
        );
    }

    #[test]
    fn the_properties_say_what_is_visible() {
        let mut launcher = Launcher::new("x".to_owned());
        let hidden = launcher.set_badge(None).properties();

        assert_eq!(hidden["count-visible"], Value::from(false));
        assert_eq!(hidden["progress-visible"], Value::from(false));

        let update = launcher.set_badge(Some("9"));
        let shown = update.properties();

        assert_eq!(shown["count"], Value::from(9_i64));
        assert_eq!(shown["count-visible"], Value::from(true));
    }
}
