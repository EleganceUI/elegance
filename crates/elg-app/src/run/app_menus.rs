//! The app's menus where the system shows them (`Platform::shows_menus`): they are given to it when they change,
//! and what is chosen in them is done as the same choice in the bar that a window draws would be.

use super::*;
use elg_ui::{MenuRequest, MenuSource};

/// The menus that the system was given.
#[derive(Default)]
pub(super) struct Given {
    pub(super) revision: Option<u64>,
    source: Option<MenuSource>,
}

impl Run<'_> {
    /// Gives the system the app's menus, if they changed since it was last given them.
    pub(super) fn sync_menus(&mut self) {
        let bar = &self.app.menu_bar;
        let revision = bar.revision();

        if self.native_menus.revision == Some(revision) {
            return;
        }

        let Some(platform) = self.platform.as_deref_mut() else {
            return;
        };

        if !platform.shows_menus() {
            return;
        }

        let entries = bar.native_menus();

        for live in self.live.iter().filter(|w| w.native_menus && !w.closed) {
            platform.set_menus(live.id, &entries);
        }

        self.native_menus = Given {
            revision: Some(revision),
            source: Some(bar.native_source()),
        };
    }

    /// Gives `window` the app's native menus when it opens mid-run, even if the menu bar revision
    /// has not changed since startup.
    pub(super) fn sync_menus_for(&mut self, window: WindowId) {
        let bar = &self.app.menu_bar;
        let revision = bar.revision();

        if self.native_menus.revision != Some(revision) {
            self.sync_menus();

            return;
        }

        let Some(platform) = self.platform.as_deref_mut() else {
            return;
        };

        if !platform.shows_menus() {
            return;
        }

        let entries = bar.native_menus();

        platform.set_menus(window, &entries);
    }

    /// The item with `id` of the menus that the system shows was chosen in `window`.
    pub(super) fn menu_chosen(&mut self, window: WindowId, id: u32) {
        let Some(source) = self.native_menus.source.clone() else {
            return;
        };

        set_frame_time(seconds_now());

        let bar = self.app.menu_bar.clone();

        {
            let _defer = elg_reactive::DeferEffects::new();

            run_app_code(AppCode::EventHandler, || bar.choose(&source, id));
        }

        flush_effects();

        let mut requests = bar.take_requests();

        // Ending the app is the app's, whichever window the item was chosen in.
        if requests.contains(&MenuRequest::Quit) {
            requests.retain(|request| *request != MenuRequest::Quit);
            self.app.handle().quit();
        }

        let Some(index) = self.live_index(window) else {
            return;
        };
        let live = &mut self.live[index];
        let handle = live.handle.clone();

        {
            let _defer = elg_reactive::DeferEffects::new();

            run_app_code(AppCode::EventHandler, || {
                if live.content.serve_menu_requests(&handle, requests) {
                    live.dirty = true;
                }
            });
        }

        flush_effects();

        // What was chosen may have changed the menus, a mark at least.
        self.sync_menus();
    }
}
