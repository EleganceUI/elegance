//! The menu of a tray icon, as the app writes it and as a backend gets it.

use std::collections::HashMap;

/// One entry of the menu of a tray icon. An empty title is a separator.
pub struct TrayMenuItem {
    pub title: String,
    pub(crate) action: Option<Box<dyn FnMut()>>,
    /// A check box, initially checked or not.
    pub checked: Option<bool>,
    pub(crate) toggled: Option<Box<dyn FnMut(bool)>>,
    /// Whether it can be chosen: otherwise it is shown dimmed.
    pub enabled: bool,
    /// Not empty: the entry opens this menu instead.
    pub submenu: Vec<TrayMenuItem>,
}

impl TrayMenuItem {
    /// An entry that does `action` when it is chosen.
    pub fn new(title: impl Into<String>, action: impl FnMut() + 'static) -> Self {
        Self {
            action: Some(Box::new(action)),
            ..Self::blank(title)
        }
    }

    pub fn separator() -> Self {
        Self::blank("")
    }

    /// A check box, which `toggled` is told the new state of when it is chosen.
    pub fn check_box(
        title: impl Into<String>,
        checked: bool,
        toggled: impl FnMut(bool) + 'static,
    ) -> Self {
        Self {
            checked: Some(checked),
            toggled: Some(Box::new(toggled)),
            ..Self::blank(title)
        }
    }

    /// An entry that opens a menu.
    pub fn submenu(title: impl Into<String>, items: Vec<TrayMenuItem>) -> Self {
        Self {
            submenu: items,
            ..Self::blank(title)
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;

        self
    }

    fn blank(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            action: None,
            checked: None,
            toggled: None,
            enabled: true,
            submenu: Vec::new(),
        }
    }
}

/// An entry of a menu as a backend gets it: a number to say what was chosen by, and no callbacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayEntry {
    /// From 1, in the order the entries are in, those of a submenu after the entry that opens it.
    pub id: u32,
    pub title: String,
    pub enabled: bool,
    pub kind: TrayEntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayEntryKind {
    Separator,
    Action,
    /// The state it starts in; a backend flips it when it is chosen.
    Check {
        checked: bool,
    },
    Submenu(Vec<TrayEntry>),
}

/// What an entry does when it is chosen.
#[derive(Default)]
pub struct Handler {
    pub action: Option<Box<dyn FnMut()>>,
    pub toggled: Option<Box<dyn FnMut(bool)>>,
}

/// The entries that a backend is given for a menu, and the callbacks of each, by the number of its
/// entry. An entry with no title is a separator; one with a submenu opens it, whatever else it was
/// made as.
pub fn menu_entries(items: Vec<TrayMenuItem>) -> (Vec<TrayEntry>, HashMap<u32, Handler>) {
    let mut handlers = HashMap::new();
    let mut next = 1;
    let entries = convert(items, &mut next, &mut handlers);

    (entries, handlers)
}

fn convert(
    items: Vec<TrayMenuItem>,
    next: &mut u32,
    handlers: &mut HashMap<u32, Handler>,
) -> Vec<TrayEntry> {
    items
        .into_iter()
        .map(|item| {
            let id = *next;

            *next = next.saturating_add(1);

            let enabled = item.enabled;
            let title = item.title;
            let kind = if title.is_empty() {
                TrayEntryKind::Separator
            } else if !item.submenu.is_empty() {
                TrayEntryKind::Submenu(convert(item.submenu, next, handlers))
            } else if let Some(checked) = item.checked {
                handlers.insert(
                    id,
                    Handler {
                        action: item.action,
                        toggled: item.toggled,
                    },
                );

                TrayEntryKind::Check { checked }
            } else {
                handlers.insert(
                    id,
                    Handler {
                        action: item.action,
                        toggled: None,
                    },
                );

                TrayEntryKind::Action
            };

            TrayEntry {
                id,
                title,
                enabled,
                kind,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn entries_are_numbered_from_1_in_order_with_a_submenu_after_the_entry_that_opens_it() {
        let (entries, handlers) = menu_entries(vec![
            TrayMenuItem::new("Pause", || {}),
            TrayMenuItem::separator(),
            TrayMenuItem::submenu(
                "More",
                vec![
                    TrayMenuItem::new("One", || {}),
                    TrayMenuItem::new("Two", || {}),
                ],
            ),
            TrayMenuItem::new("Quit", || {}),
        ]);

        assert_eq!(
            entries.iter().map(|e| e.id).collect::<Vec<_>>(),
            [1, 2, 3, 6]
        );

        let TrayEntryKind::Submenu(inner) = &entries[2].kind else {
            panic!("{:?}", entries[2]);
        };

        assert_eq!(inner.iter().map(|e| e.id).collect::<Vec<_>>(), [4, 5]);
        assert_eq!(entries[1].kind, TrayEntryKind::Separator);

        // A separator and a submenu have nothing to do.
        let mut with_handlers: Vec<u32> = handlers.keys().copied().collect();

        with_handlers.sort();

        assert_eq!(with_handlers, [1, 4, 5, 6]);
    }

    #[test]
    fn a_check_box_starts_as_it_was_made_and_its_handlers_are_those_of_its_id() {
        let state = Rc::new(Cell::new(None));
        let seen = state.clone();
        let (entries, mut handlers) = menu_entries(vec![
            TrayMenuItem::check_box("Sync", true, move |on| seen.set(Some(on))),
            TrayMenuItem::new("Off", || {}).enabled(false),
        ]);

        assert_eq!(entries[0].kind, TrayEntryKind::Check { checked: true });
        assert!(entries[0].enabled);
        assert!(!entries[1].enabled);

        (handlers.get_mut(&1).unwrap().toggled.as_mut().unwrap())(false);

        assert_eq!(state.get(), Some(false));
    }

    #[test]
    fn a_submenu_wins_over_a_check_and_a_missing_title_over_both() {
        let mut item = TrayMenuItem::submenu("More", vec![TrayMenuItem::new("One", || {})]);

        item.checked = Some(true);

        let mut nameless = TrayMenuItem::check_box("", true, |_| {});

        nameless.submenu = vec![TrayMenuItem::new("Inner", || {})];

        let (entries, handlers) = menu_entries(vec![item, nameless]);

        assert!(matches!(entries[0].kind, TrayEntryKind::Submenu(_)));
        assert_eq!(entries[1].kind, TrayEntryKind::Separator);
        assert!(!handlers.contains_key(&1));
        assert!(!handlers.contains_key(&3));
    }

    #[test]
    fn an_empty_menu_is_empty() {
        let (entries, handlers) = menu_entries(Vec::new());

        assert!(entries.is_empty() && handlers.is_empty());
    }
}
