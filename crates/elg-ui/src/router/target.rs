//! Where a link or a tab leads: a route of the router that it is in.

use crate::environment::EnvironmentValues;
use crate::router::navigator::{Navigator, OpenInNewWindowKey, RouterKey};
use crate::router::routable::Routable;
use crate::router::url_path::UrlPath;
use elg_platform::Modifiers;
use elg_reactive::untrack;
use std::rc::Rc;

type ActiveCheck = Rc<dyn Fn(&Navigator) -> bool>;

#[derive(Clone)]
pub(crate) struct RouteTarget {
    pub url: UrlPath,
    /// Whether it takes the place of the current history entry.
    pub replace: bool,
    /// Whether it is active on the pages below it as well.
    pub section: bool,
    is_active: ActiveCheck,
}

impl RouteTarget {
    pub(crate) fn to_route<R: Routable>(route: R) -> Self {
        Self {
            url: route.to_url(),
            replace: false,
            section: false,
            is_active: Rc::new(move |navigator| navigator.is_active(&route)),
        }
    }

    pub(crate) fn to_url(url: UrlPath) -> Self {
        let target = url.clone();

        Self {
            url,
            replace: false,
            section: false,
            is_active: Rc::new(move |navigator| navigator.is_url_active(&target)),
        }
    }

    /// Whether the router shows where this leads. A tracked read.
    pub(crate) fn is_active(&self, navigator: &Navigator) -> bool {
        navigator.is_connected()
            && if self.section {
                navigator.current_url().is_within(&self.url)
            } else {
                (self.is_active)(navigator)
            }
    }

    /// How well this describes where the router is, for one among several of which one is selected: the more of the
    /// path, the query and the hash it names, the higher. `None` where the router is neither at it nor below it; every
    /// page is below the root, which counts only for itself. A tracked read.
    pub(crate) fn closeness(&self, navigator: &Navigator) -> Option<(usize, usize)> {
        let depth = self.url.segments().len();

        if navigator.is_connected() && (self.is_active)(navigator) {
            let named = self.url.query_pairs().len() + usize::from(self.url.hash().is_some());

            return Some((depth, 1 + named));
        }

        (depth > 0 && navigator.current_url().is_below(&self.url)).then_some((depth, 0))
    }

    pub(crate) fn go(&self, navigator: &Navigator) {
        if self.replace {
            navigator.replace_url(self.url.clone());
        } else {
            navigator.push_url(self.url.clone());
        }
    }

    /// What a click with a modifier, or with the middle button, does: it opens the route in a new window or tab.
    pub(crate) fn open_elsewhere(&self, environment: &EnvironmentValues) -> Rc<dyn Fn(Modifiers)> {
        let (navigator, handler) = untrack(|| {
            (
                environment.get::<RouterKey>(),
                environment.get::<OpenInNewWindowKey>(),
            )
        });
        let url = self.url.to_string();

        Rc::new(move |_| match &handler {
            Some(open) => open(&url),
            None => navigator.open_in_new_target(&url),
        })
    }
}
