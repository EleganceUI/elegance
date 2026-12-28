//! Bidirectional route conversion (`Routable`), typed parameter codecs, stacked layout layers,
//! and untyped URL-path fallback (`UntypedRoute`).

use crate::router::url_path::UrlPath;
use crate::view::View;
use std::fmt::Display;
use std::str::FromStr;

/// One persistent layout layer in a route's stacked layout chain (outermost at index 0).
///
/// Consecutive routes whose layout stacks share a prefix of matching [`LayoutLayer::id`] values
/// keep those ancestor layouts mounted, preserving local `State`, scroll offsets, and animations
/// while updating their props in place via `ViewNode::update`.
pub struct LayoutLayer {
    /// Stable identity of this layout layer (for example `std::any::type_name::<RootLayout>()`).
    pub id: &'static str,
    /// Layout view for the current route. The layout renders `Slot()` where the next layer down
    /// (or the leaf route view) should mount.
    pub view: View,
}

impl LayoutLayer {
    /// Constructs a layout layer with a stable `id` and its `view`.
    pub fn new(id: &'static str, view: impl crate::view::IntoView) -> Self {
        Self {
            id,
            view: view.into_view(),
        }
    }
}

/// Ordered layout stack for a matched route, plus whether ancestor layouts from enclosing
/// `#[child]` parent enums should be cleared (`#[layout(none)]` / `#[layout(reset_to: ...)]`).
#[derive(Default)]
pub struct LayoutStack {
    /// When `true`, enclosing parent layouts are discarded before applying [`layers`](Self::layers).
    pub reset: bool,
    /// Layout layers contributed by this route, outermost first.
    pub layers: Vec<LayoutLayer>,
}

#[crate::dot_helpers]
impl LayoutStack {
    /// An empty layout stack that inherits enclosing ancestor layouts.
    pub fn empty() -> Self {
        Self::default()
    }

    /// A layout stack that inherits enclosing ancestor layouts and appends `layers`.
    pub fn new(layers: Vec<LayoutLayer>) -> Self {
        Self {
            reset: false,
            layers,
        }
    }

    /// A layout stack that clears all enclosing ancestor layouts (`#[layout(none)]` when `layers`
    /// is empty, or `#[layout(reset_to: ...)]` when `layers` is non-empty).
    pub fn reset(layers: Vec<LayoutLayer>) -> Self {
        Self {
            reset: true,
            layers,
        }
    }

    /// Prepends `ancestors` ahead of `self.layers`, unless `self.reset` is `true` in which case
    /// `ancestors` are discarded.
    pub fn with_ancestors(self, mut ancestors: Vec<LayoutLayer>) -> Self {
        if self.reset {
            self
        } else {
            ancestors.extend(self.layers);

            Self {
                reset: false,
                layers: ancestors,
            }
        }
    }
}

/// Bidirectional mapping between a [`UrlPath`] and a strongly-typed Rust route, along with its
/// stacked layouts, leaf view, optional window/tab title, and optional redirect.
///
/// Usually implemented via `#[derive(Route)]`.
pub trait Routable: Clone + PartialEq + 'static {
    /// Parses `url` into a route, or returns `None` if no route matches.
    fn from_url(url: &UrlPath) -> Option<Self>;

    /// Formats this route back into its canonical [`UrlPath`].
    fn to_url(&self) -> UrlPath;

    /// Renders the leaf view for this route (used when `Router<R>()` has no render block override).
    fn render(&self) -> View {
        View::empty()
    }

    /// Returns the stacked layout chain wrapping this route (outermost first) and whether
    /// enclosing layouts should be reset.
    fn layout_stack(&self) -> LayoutStack {
        LayoutStack::empty()
    }

    /// Optional window or browser tab title for this route.
    fn title(&self) -> Option<String> {
        None
    }

    /// Optional redirect target URL. When `Some`, [`Router`](crate::Router) redirects to the
    /// returned URL (up to a safety hop limit to prevent redirect loops).
    fn redirect(&self) -> Option<UrlPath> {
        None
    }

    /// Stable screen identifier for the matched route variant (used to distinguish in-place
    /// query/hash updates on the same route from screen swaps).
    fn route_key(&self) -> &'static str {
        std::any::type_name::<Self>()
    }

    /// Whether a link to `self` is active while `current` is the route that is shown (used by
    /// `Navigator::is_active` and `LinkConfiguration::is_active`): `current` has the same path, and
    /// what `self` names of the query and the hash.
    fn is_active_for(&self, current: &Self) -> bool {
        current.to_url().matches(&self.to_url())
    }
}

/// How a value is written in a URL: as a segment of the path or the value of a query parameter.
///
/// `#[derive(Route)]` uses it for the fields of routes and
/// [`Navigator::query_binding`](crate::Navigator::query_binding) for the query. What has `FromStr` and
/// `Display` has it already; `#[derive(RouteParam)]` makes it for an enum.
pub trait RouteParam: Sized {
    fn from_param(value: &str) -> Option<Self>;
    fn to_param(&self) -> String;
}

impl<T: FromStr + Display> RouteParam for T {
    fn from_param(value: &str) -> Option<Self> {
        value.parse().ok()
    }

    fn to_param(&self) -> String {
        self.to_string()
    }
}

/// Catch-all rest segment codec (`/..rest`) used by `#[derive(Route)]`.
pub trait RouteRestParam: Sized {
    fn from_rest(segments: &[String]) -> Option<Self>;
    fn to_rest(&self) -> Vec<String>;
}

impl RouteRestParam for Vec<String> {
    fn from_rest(segments: &[String]) -> Option<Self> {
        Some(segments.to_vec())
    }

    fn to_rest(&self) -> Vec<String> {
        self.clone()
    }
}

impl RouteRestParam for String {
    fn from_rest(segments: &[String]) -> Option<Self> {
        Some(segments.join("/"))
    }

    fn to_rest(&self) -> Vec<String> {
        self.split('/')
            .filter(|segment| !segment.is_empty())
            .map(str::to_owned)
            .collect()
    }
}

/// Untyped [`Routable`] wrapper around a raw [`UrlPath`] for dynamic or ad-hoc routing without
/// defining a typed route enum.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct UntypedRoute(pub UrlPath);

impl UntypedRoute {
    pub fn new(url: impl Into<UrlPath>) -> Self {
        Self(url.into())
    }

    pub fn url(&self) -> &UrlPath {
        &self.0
    }
}

impl Routable for UntypedRoute {
    fn from_url(url: &UrlPath) -> Option<Self> {
        Some(Self(url.clone()))
    }

    fn to_url(&self) -> UrlPath {
        self.0.clone()
    }

    fn route_key(&self) -> &'static str {
        "UntypedRoute"
    }
}

/// Helper functions called by `#[derive(Route)]` generated code.
#[doc(hidden)]
pub mod route_helpers {
    use super::{Routable, RouteParam, RouteRestParam};
    use crate::router::url_path::UrlPath;

    pub fn parse_param<T: RouteParam>(segment: &str) -> Option<T> {
        T::from_param(segment)
    }

    pub fn format_param<T: RouteParam>(value: &T) -> String {
        value.to_param()
    }

    pub fn parse_rest<T: RouteRestParam>(segments: &[String]) -> Option<T> {
        T::from_rest(segments)
    }

    pub fn format_rest<T: RouteRestParam>(value: &T) -> Vec<String> {
        value.to_rest()
    }

    pub fn parse_query_required<T: RouteParam>(url: &UrlPath, key: &str) -> Option<T> {
        url.query(key).and_then(T::from_param)
    }

    pub fn parse_query_default<T: RouteParam + Default>(url: &UrlPath, key: &str) -> T {
        url.query(key).and_then(T::from_param).unwrap_or_default()
    }

    pub fn parse_query_option<T: RouteParam>(url: &UrlPath, key: &str) -> Option<T> {
        url.query(key).and_then(T::from_param)
    }

    pub fn parse_query_vec<T: RouteParam>(url: &UrlPath, key: &str) -> Vec<T> {
        url.query_all(key)
            .into_iter()
            .filter_map(T::from_param)
            .collect()
    }

    pub fn write_query_value<T: RouteParam>(url: &mut UrlPath, key: &str, value: &T) {
        url.push_query_pair(key, value.to_param());
    }

    /// Writes `value` unless it is what a URL without `key` stands for.
    pub fn write_query_default<T: RouteParam + Default>(url: &mut UrlPath, key: &str, value: &T) {
        let param = value.to_param();

        if param != T::default().to_param() {
            url.push_query_pair(key, param);
        }
    }

    pub fn write_query_option<T: RouteParam>(url: &mut UrlPath, key: &str, value: &Option<T>) {
        if let Some(value) = value {
            url.push_query_pair(key, value.to_param());
        }
    }

    pub fn write_query_vec<T: RouteParam>(url: &mut UrlPath, key: &str, values: &[T]) {
        for value in values {
            url.push_query_pair(key, value.to_param());
        }
    }

    pub fn parse_hash_option<T: RouteParam>(url: &UrlPath) -> Option<T> {
        url.hash().and_then(T::from_param)
    }

    pub fn parse_hash_default<T: RouteParam + Default>(url: &UrlPath) -> T {
        url.hash().and_then(T::from_param).unwrap_or_default()
    }

    pub fn write_hash_option<T: RouteParam>(url: &mut UrlPath, value: &Option<T>) {
        if let Some(value) = value {
            url.set_hash(Some(value.to_param()));
        }
    }

    pub fn write_hash_value<T: RouteParam>(url: &mut UrlPath, value: &T) {
        let formatted = value.to_param();

        if !formatted.is_empty() {
            url.set_hash(Some(formatted));
        }
    }

    /// Autoref dispatch wrapper so `#[redirect(...)]` accepts a `&str`, `String`, `UrlPath`, or
    /// any `Routable` route value seamlessly.
    pub struct RedirectValue<'a, T: ?Sized>(pub &'a T);

    pub trait RedirectFromRoutable {
        fn to_redirect_url(&self) -> UrlPath;
    }

    impl<R: Routable> RedirectFromRoutable for RedirectValue<'_, R> {
        fn to_redirect_url(&self) -> UrlPath {
            self.0.to_url()
        }
    }

    pub trait RedirectFromUrlPath {
        fn to_redirect_url(&self) -> UrlPath;
    }

    impl RedirectFromUrlPath for &RedirectValue<'_, UrlPath> {
        fn to_redirect_url(&self) -> UrlPath {
            self.0.clone()
        }
    }

    pub trait RedirectFromStr {
        fn to_redirect_url(&self) -> UrlPath;
    }

    impl<S: AsRef<str> + ?Sized> RedirectFromStr for &&RedirectValue<'_, S> {
        fn to_redirect_url(&self) -> UrlPath {
            UrlPath::parse(self.0.as_ref())
        }
    }
}
