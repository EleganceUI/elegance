//! What screen readers are given and ask for.

use super::*;

impl Run<'_> {
    /// Gives the screen readers of the window its tree, if it changed since they were given it.
    pub(super) fn give_accessibility(&mut self, index: usize) {
        let window = self.live[index].id;
        let size = self
            .platform
            .as_deref()
            .and_then(|platform| platform.window(window))
            .map_or((0.0, 0.0), |w| {
                let scale = w.scale().max(f32::MIN_POSITIVE);
                let (width, height) = w.pixel_size();

                (width as f32 / scale, height as f32 / scale)
            });
        let live = &mut self.live[index];
        let mut tree = None;

        run_app_code(AppCode::EventHandler, || {
            tree = live.content.accessibility(&live.title, size);
        });

        live.access_next = seconds_now() + ACCESSIBILITY_INTERVAL;
        live.access_stale = false;

        let Some(tree) = tree else {
            return;
        };

        if live.access_given.as_ref() == Some(&tree) {
            return;
        }

        live.access_given = Some(tree.clone());

        self.platform().update_accessibility(window, &tree);
    }

    /// What a screen reader asks of a node: done by the content, as an event handler, after the
    /// tree was made again, since frames since the last time may have ended the elements it names.
    pub(super) fn perform_accessibility(
        &mut self,
        window: WindowId,
        target: u64,
        action: &AccessibilityAction,
    ) {
        let Some(index) = self.live_index(window) else {
            return;
        };

        if self.live[index].access_stale {
            self.give_accessibility(index);
        }

        set_frame_time(seconds_now());

        let mut done = false;

        {
            let _defer = DeferEffects::new();
            let live = &mut self.live[index];

            run_app_code(AppCode::EventHandler, || {
                done = live.content.perform_accessibility(target, action);
            });
        }

        flush_effects();

        if done {
            self.live[index].dirty = true;
        }
    }

    /// After the frames of a turn: the trees of the windows that screen readers watch.
    pub(super) fn give_accessibility_after_frames(&mut self) {
        elg_core::elg_zone!("accessibility");

        let now = seconds_now();

        for index in 0..self.live.len() {
            if self.live[index].closed || !self.live[index].access_active {
                continue;
            }

            if now >= self.live[index].access_next {
                self.give_accessibility(index);
            } else {
                self.live[index].access_stale = true;
            }
        }
    }
}
