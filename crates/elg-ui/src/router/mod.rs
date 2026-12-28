//! URL-path router with stacked persistent layouts, layout resets, direction-aware [`Slot`]
//! transitions, typed and untyped `?` query helpers, navigation guards, and platform history
//! synchronization across Desktop and Web.

mod navigator;
mod routable;
mod slot;
mod target;
mod url_path;
mod view;

#[cfg(test)]
mod tests;

pub use navigator::{
    DeepLinkChannel, DeepLinkKey, GuardHandle, NavigateAnswer, NavigateRequest,
    NavigationDirection, NavigationGuard, Navigator, OpenInNewWindowHandler, OpenInNewWindowKey,
    RouterKey, bind_navigation_stack,
};
pub use routable::{
    LayoutLayer, LayoutStack, Routable, RouteParam, RouteRestParam, UntypedRoute, route_helpers,
};
pub use slot::Slot;
pub(crate) use target::RouteTarget;
pub use url_path::{MAX_PATH_SEGMENTS, MAX_QUERY_PARAMS, MAX_URL_LENGTH, UrlPath};
pub use view::Router;
