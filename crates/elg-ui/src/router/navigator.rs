//! Reactive [`Navigator`] (`Environment<RouterKey>`), navigation guards (`on_before_navigate`),
//! deep-link dispatch (`DeepLinkChannel`), and `NavigationStack` bridge.

use crate::controls::control::IntoBinding;
use crate::environment::{EnvironmentKey, EnvironmentValues};
use crate::router::routable::{Routable, RouteParam};
use crate::router::slot::Presence;
use crate::router::url_path::UrlPath;
use elg_core::{AppCode, run_app_code};
use elg_platform::{HistoryBackend, HistoryDirection, HistorySubscription};
use elg_reactive::{
    Binding, DeferEffects, State, effect, has_scope, on_scope_end, untrack, without_scope,
};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// Maximum redirect hops followed during a single navigation before stopping to prevent cycles.
pub(crate) const MAX_REDIRECT_HOPS: usize = 8;

/// Direction of a router navigation, exposed on [`Slot`](crate::Slot) for direction-aware
/// transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavigationDirection {
    /// Pushed a new route or stepped forward in history.
    Forward,
    /// Stepped backward in history.
    Back,
    /// Replaced the current route in place (or initial mount).
    #[default]
    Replace,
}

impl From<HistoryDirection> for NavigationDirection {
    fn from(value: HistoryDirection) -> Self {
        match value {
            HistoryDirection::Forward => Self::Forward,
            HistoryDirection::Back => Self::Back,
            HistoryDirection::Replace => Self::Replace,
        }
    }
}

/// What a navigation guard returns from [`Navigator::on_before_navigate`] or
/// [`Router::on_before_navigate`](crate::Router::on_before_navigate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavigateAnswer {
    /// Allow the navigation to proceed immediately.
    Proceed,
    /// Stay on the current route. The guard may keep the [`NavigateRequest`] and call
    /// [`NavigateRequest::proceed`] later (for example after an async confirmation dialog).
    Stay,
    /// Cancel the requested navigation and redirect to another URL instead.
    Redirect(UrlPath),
}

impl NavigateAnswer {
    /// Redirects to a typed [`Routable`] route.
    pub fn redirect<R: Routable>(route: R) -> Self {
        Self::Redirect(route.to_url())
    }
}

/// Pending navigation passed to an `on_before_navigate` guard. Cheap to clone and hold for async
/// user confirmation, matching `App::on_close_request`.
#[derive(Clone)]
pub struct NavigateRequest {
    from: UrlPath,
    to: UrlPath,
    direction: NavigationDirection,
    commit: Rc<dyn Fn()>,
    committed: Rc<Cell<bool>>,
}

impl std::fmt::Debug for NavigateRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavigateRequest")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("direction", &self.direction)
            .finish_non_exhaustive()
    }
}

impl NavigateRequest {
    /// The URL currently mounted before this navigation.
    pub fn from(&self) -> &UrlPath {
        &self.from
    }

    /// The destination URL being navigated to.
    pub fn to(&self) -> &UrlPath {
        &self.to
    }

    /// Parses [`from`](Self::from) as a typed route `R`.
    pub fn from_route<R: Routable>(&self) -> Option<R> {
        R::from_url(&self.from)
    }

    /// Parses [`to`](Self::to) as a typed route `R`.
    pub fn to_route<R: Routable>(&self) -> Option<R> {
        R::from_url(&self.to)
    }

    /// The direction of the pending navigation.
    pub fn direction(&self) -> NavigationDirection {
        self.direction
    }

    /// Commits the held navigation without asking guards again. Calling more than once is a no-op.
    pub fn proceed(&self) {
        if !self.committed.replace(true) {
            (self.commit)();
        }
    }
}

/// Navigation guard callback type.
pub type NavigationGuard = Rc<dyn Fn(&NavigateRequest) -> NavigateAnswer>;

/// Handle returned by [`Navigator::on_before_navigate`] that can explicitly unregister the guard.
/// Guards registered inside a reactive `Scope` are also automatically removed when the scope ends.
#[derive(Clone)]
pub struct GuardHandle {
    remove: Rc<dyn Fn()>,
}

impl GuardHandle {
    /// Unregisters the navigation guard immediately.
    pub fn remove(&self) {
        (self.remove)();
    }
}

/// Environment key providing a custom handler for opening a route URL in a new window on Desktop
/// (triggered by Cmd/Ctrl+click or middle-click on [`Link::to`](crate::Link::to)).
pub type OpenInNewWindowHandler = Rc<dyn Fn(&str)>;

/// Environment key overriding how modifier-clicked router links open a new window/tab.
pub struct OpenInNewWindowKey;

impl EnvironmentKey for OpenInNewWindowKey {
    type Value = Option<OpenInNewWindowHandler>;

    const NAME: &'static str = "elg.router.open_in_new_window";

    fn default_value(_: &EnvironmentValues) -> Option<OpenInNewWindowHandler> {
        None
    }
}

/// Broadcast channel for OS deep-link URLs (delivered by `elg-app` when `Event::OpenUrls` arrives).
#[derive(Clone, Default)]
pub struct DeepLinkChannel {
    inner: Rc<RefCell<DeepLinkInner>>,
}

type DeepLinkListener = Rc<dyn Fn(&str)>;

#[derive(Default)]
struct DeepLinkInner {
    listeners: Vec<(u64, DeepLinkListener)>,
    next_id: u64,
}

impl DeepLinkChannel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Dispatches an incoming deep-link URL to all subscribed routers.
    pub fn dispatch(&self, url: &str) {
        let listeners: Vec<DeepLinkListener> = self
            .inner
            .borrow()
            .listeners
            .iter()
            .map(|(_, listener)| listener.clone())
            .collect();

        for listener in listeners {
            listener(url);
        }
    }

    /// Subscribes to incoming deep-link URLs; dropping the returned guard unsubscribes.
    pub fn subscribe(&self, listener: impl Fn(&str) + 'static) -> HistorySubscription {
        let id = {
            let mut inner = self.inner.borrow_mut();
            let id = inner.next_id;
            inner.next_id += 1;
            inner.listeners.push((id, Rc::new(listener)));
            id
        };

        let weak = Rc::downgrade(&self.inner);

        HistorySubscription::new(move || {
            if let Some(inner) = weak.upgrade() {
                inner
                    .borrow_mut()
                    .listeners
                    .retain(|(entry_id, _)| *entry_id != id);
            }
        })
    }
}

/// Environment key carrying the app's [`DeepLinkChannel`] for automatic `App::on_open_urls`
/// handoff into mounted [`Router`](crate::Router) instances.
pub struct DeepLinkKey;

impl EnvironmentKey for DeepLinkKey {
    type Value = Option<DeepLinkChannel>;

    const NAME: &'static str = "elg.router.deep_links";

    fn default_value(_: &EnvironmentValues) -> Option<DeepLinkChannel> {
        None
    }
}

struct Guard {
    id: u64,
    guard: NavigationGuard,
    /// The page that added it.
    page: Option<Rc<Presence>>,
}

/// Shared reactive core owned by a mounted [`Router`](crate::Router).
pub(crate) struct RouterCore {
    backend: Rc<dyn HistoryBackend>,
    current_url: State<UrlPath>,
    can_back: State<bool>,
    can_forward: State<bool>,
    direction: Cell<NavigationDirection>,
    /// Incremented on every committed navigation so consumers know an update occurred even for
    /// equal URLs or replacements.
    generation: State<u64>,
    /// The title of the current route.
    title: State<Option<String>>,
    /// The place of the current entry in the history.
    position: Cell<usize>,
    guards: RefCell<Vec<Guard>>,
    next_guard_id: Cell<u64>,
    open_new_target: RefCell<Option<OpenInNewWindowHandler>>,
    subscription: RefCell<Option<HistorySubscription>>,
    suppress_external: Cell<bool>,
    in_guard: Cell<bool>,
}

impl Drop for RouterCore {
    fn drop(&mut self) {
        self.subscription.borrow_mut().take();
        self.current_url.dispose();
        self.can_back.dispose();
        self.can_forward.dispose();
        self.generation.dispose();
        self.title.dispose();
    }
}

impl RouterCore {
    pub(crate) fn new(
        backend: Rc<dyn HistoryBackend>,
        open_new_target: Option<OpenInNewWindowHandler>,
    ) -> Rc<Self> {
        let initial = UrlPath::parse(&backend.current());
        let can_back = backend.can_go_back();
        let can_forward = backend.can_go_forward();

        let core = Rc::new(Self {
            backend: backend.clone(),
            current_url: without_scope(|| State::new(initial)),
            can_back: without_scope(|| State::new(can_back)),
            can_forward: without_scope(|| State::new(can_forward)),
            direction: Cell::new(NavigationDirection::Replace),
            generation: without_scope(|| State::new(0)),
            title: without_scope(|| State::new(None)),
            position: Cell::new(backend.position().unwrap_or(0)),
            guards: RefCell::new(Vec::new()),
            next_guard_id: Cell::new(1),
            open_new_target: RefCell::new(open_new_target),
            subscription: RefCell::new(None),
            suppress_external: Cell::new(false),
            in_guard: Cell::new(false),
        });

        let weak = Rc::downgrade(&core);
        let sub = backend.subscribe(Rc::new(move |event| {
            let Some(core) = weak.upgrade() else {
                return;
            };

            if core.suppress_external.get() {
                return;
            }

            let target = UrlPath::parse(&event.url);
            let direction = NavigationDirection::from(event.direction);

            core.handle_external_navigation(target, direction);
        }));

        *core.subscription.borrow_mut() = Some(sub);

        core
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.get()
    }

    pub(crate) fn direction(&self) -> NavigationDirection {
        self.direction.get()
    }

    pub(crate) fn current_url(&self) -> UrlPath {
        self.current_url.get()
    }

    pub(crate) fn current_url_peek(&self) -> UrlPath {
        self.current_url.peek()
    }

    pub(crate) fn position(&self) -> usize {
        self.position.get()
    }

    pub(crate) fn set_title(&self, title: Option<String>) {
        self.title.set(title);
    }

    pub(crate) fn can_go_back(&self) -> bool {
        self.can_back.get()
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        self.can_forward.get()
    }

    pub(crate) fn external_url(&self, app_url: &str) -> String {
        self.backend.external_url(app_url)
    }

    pub(crate) fn open_in_new_target(&self, app_url: &str) {
        if let Some(handler) = self.open_new_target.borrow().clone() {
            run_app_code(AppCode::EventHandler, || handler(app_url));

            return;
        }

        let external = self.backend.external_url(app_url);

        if let Err(error) = elg_platform::desktop::open_url(&external) {
            elg_core::log_warning(&format!("could not open route URL in new target: {error}"));
        }
    }

    /// Adds a guard, which is asked only while the page that added it is shown, if one did.
    pub(crate) fn add_guard(
        self: &Rc<Self>,
        guard: NavigationGuard,
        page: Option<Rc<Presence>>,
    ) -> GuardHandle {
        let id = self.next_guard_id.get();
        self.next_guard_id.set(id + 1);
        self.guards.borrow_mut().push(Guard { id, guard, page });

        let weak = Rc::downgrade(self);
        let remove: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(core) = weak.upgrade() {
                core.guards.borrow_mut().retain(|guard| guard.id != id);
            }
        });

        if has_scope() {
            let cleanup = remove.clone();
            on_scope_end(move || cleanup());
        }

        GuardHandle { remove }
    }

    fn sync_flags(&self) {
        self.can_back.set(self.backend.can_go_back());
        self.can_forward.set(self.backend.can_go_forward());
    }

    fn commit_state(&self, url: UrlPath, direction: NavigationDirection) {
        let position = self.position.get();
        let counted = match direction {
            NavigationDirection::Forward => position + 1,
            NavigationDirection::Back => position.saturating_sub(1),
            NavigationDirection::Replace => position,
        };

        self.position
            .set(self.backend.position().unwrap_or(counted));
        self.direction.set(direction);
        self.current_url.set(url);
        self.sync_flags();
        self.generation.set(self.generation.peek().wrapping_add(1));
    }

    /// Commits a push directly (bypassing guards).
    pub(crate) fn commit_push(&self, url: UrlPath) {
        let formatted = url.to_string();

        self.suppress_external.set(true);
        self.backend.push(&formatted);
        self.suppress_external.set(false);
        self.commit_state(url, NavigationDirection::Forward);
    }

    /// Commits a replace directly (bypassing guards).
    pub(crate) fn commit_replace(&self, url: UrlPath) {
        let formatted = url.to_string();

        self.suppress_external.set(true);
        self.backend.replace(&formatted);
        self.suppress_external.set(false);
        self.commit_state(url, NavigationDirection::Replace);
    }

    fn commit_step(&self, direction: NavigationDirection) -> bool {
        self.suppress_external.set(true);
        let moved = match direction {
            NavigationDirection::Back => self.backend.back(),
            NavigationDirection::Forward => self.backend.forward(),
            NavigationDirection::Replace => false,
        };
        self.suppress_external.set(false);

        if moved {
            // For synchronous backends (MemoryHistory), `backend.current()` already reflects the
            // new URL. For asynchronous WebHistory, `popstate` will arrive asynchronously when
            // `suppress_external` is false.
            let next = UrlPath::parse(&self.backend.current());

            if next != self.current_url.peek() {
                self.commit_state(next, direction);
            }
        }

        moved
    }

    fn ask_guards(
        self: &Rc<Self>,
        from: &UrlPath,
        to: &UrlPath,
        direction: NavigationDirection,
        commit: Rc<dyn Fn()>,
    ) -> NavigateAnswer {
        // The page stays when only the query or the hash changes, so there is nothing to guard.
        if self.in_guard.get() || from.same_path(to) {
            return NavigateAnswer::Proceed;
        }

        let guards: Vec<NavigationGuard> = self
            .guards
            .borrow()
            .iter()
            .filter(|guard| untrack(|| guard.page.as_ref().is_none_or(|page| page.is_shown())))
            .map(|guard| guard.guard.clone())
            .collect();

        if guards.is_empty() {
            return NavigateAnswer::Proceed;
        }

        let request = NavigateRequest {
            from: from.clone(),
            to: to.clone(),
            direction,
            commit,
            committed: Rc::new(Cell::new(false)),
        };

        self.in_guard.set(true);

        let mut answer = NavigateAnswer::Proceed;
        let _defer = DeferEffects::new();

        for guard in guards {
            let mut single = NavigateAnswer::Proceed;

            run_app_code(AppCode::EventHandler, || {
                single = guard(&request);
            });

            match single {
                NavigateAnswer::Proceed => {}
                NavigateAnswer::Stay => {
                    answer = NavigateAnswer::Stay;
                    break;
                }
                NavigateAnswer::Redirect(target) => {
                    answer = NavigateAnswer::Redirect(target);
                    break;
                }
            }
        }

        self.in_guard.set(false);

        answer
    }

    pub(crate) fn navigate_push(self: &Rc<Self>, target: UrlPath) {
        self.navigate_with_limit(target, false, 0);
    }

    pub(crate) fn navigate_replace(self: &Rc<Self>, target: UrlPath) {
        self.navigate_with_limit(target, true, 0);
    }

    fn navigate_with_limit(self: &Rc<Self>, target: UrlPath, replace: bool, hops: usize) {
        if hops >= MAX_REDIRECT_HOPS {
            return;
        }

        let from = self.current_url.peek();
        let direction = if replace {
            NavigationDirection::Replace
        } else {
            NavigationDirection::Forward
        };

        let weak = Rc::downgrade(self);
        let commit_target = target.clone();
        let commit: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(core) = weak.upgrade() {
                if replace {
                    core.commit_replace(commit_target.clone());
                } else {
                    core.commit_push(commit_target.clone());
                }
            }
        });

        match self.ask_guards(&from, &target, direction, commit) {
            NavigateAnswer::Proceed => {
                if replace {
                    self.commit_replace(target);
                } else {
                    self.commit_push(target);
                }
            }
            NavigateAnswer::Stay => {}
            NavigateAnswer::Redirect(redirect_to) => {
                self.navigate_with_limit(redirect_to, true, hops + 1);
            }
        }
    }

    pub(crate) fn back(self: &Rc<Self>) -> bool {
        if !self.backend.can_go_back() {
            return false;
        }

        if let Some(peek) = self.backend.peek_back() {
            let from = self.current_url.peek();
            let to = UrlPath::parse(&peek);
            let weak = Rc::downgrade(self);
            let commit: Rc<dyn Fn()> = Rc::new(move || {
                if let Some(core) = weak.upgrade() {
                    core.commit_step(NavigationDirection::Back);
                }
            });

            match self.ask_guards(&from, &to, NavigationDirection::Back, commit) {
                NavigateAnswer::Proceed => self.commit_step(NavigationDirection::Back),
                NavigateAnswer::Stay => false,
                NavigateAnswer::Redirect(target) => {
                    self.navigate_with_limit(target, true, 1);
                    true
                }
            }
        } else {
            // Async history backend (Web): initiate browser `history.back()`, guards run on `popstate`.
            self.backend.back()
        }
    }

    pub(crate) fn forward(self: &Rc<Self>) -> bool {
        if !self.backend.can_go_forward() {
            return false;
        }

        if let Some(peek) = self.backend.peek_forward() {
            let from = self.current_url.peek();
            let to = UrlPath::parse(&peek);
            let weak = Rc::downgrade(self);
            let commit: Rc<dyn Fn()> = Rc::new(move || {
                if let Some(core) = weak.upgrade() {
                    core.commit_step(NavigationDirection::Forward);
                }
            });

            match self.ask_guards(&from, &to, NavigationDirection::Forward, commit) {
                NavigateAnswer::Proceed => self.commit_step(NavigationDirection::Forward),
                NavigateAnswer::Stay => false,
                NavigateAnswer::Redirect(target) => {
                    self.navigate_with_limit(target, true, 1);
                    true
                }
            }
        } else {
            // Async history backend (Web): initiate browser `history.forward()`, guards run on `popstate`.
            self.backend.forward()
        }
    }

    fn handle_external_navigation(
        self: &Rc<Self>,
        target: UrlPath,
        direction: NavigationDirection,
    ) {
        let from = self.current_url.peek();
        let weak = Rc::downgrade(self);
        let commit_target = target.clone();
        let commit: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(core) = weak.upgrade() {
                core.suppress_external.set(true);
                core.backend.replace(&commit_target.to_string());
                core.suppress_external.set(false);
                core.commit_state(commit_target.clone(), direction);
            }
        });

        match self.ask_guards(&from, &target, direction, commit) {
            NavigateAnswer::Proceed => {
                self.commit_state(target, direction);
            }
            NavigateAnswer::Stay => {
                // Restore the previous URL in the platform history backend so the address bar
                // stays synchronized with the kept route.
                self.suppress_external.set(true);
                self.backend.push(&from.to_string());
                self.suppress_external.set(false);
                self.sync_flags();
            }
            NavigateAnswer::Redirect(redirect_to) => {
                self.commit_replace(redirect_to);
            }
        }
    }
}

/// Reactive handle to the nearest enclosing [`Router`](crate::Router), retrieved via
/// `Environment::<RouterKey>::new().get()`.
///
/// Outside any router, [`Navigator::none`] is returned and all operations are safe no-ops.
///
/// Inside a page it is the navigator of that page: while the page is covered, kept for Back, it goes on reading the URL
/// that the page was left at, changes nothing of the query, which is another page's, and asks none of the page's guards.
#[derive(Clone, Default)]
pub struct Navigator {
    core: Option<Weak<RouterCore>>,
    page: Option<Rc<Presence>>,
}

impl std::fmt::Debug for Navigator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.is_connected() {
            "Navigator(connected)"
        } else {
            "Navigator(none)"
        })
    }
}

impl Navigator {
    /// A disconnected navigator whose methods are safe no-ops.
    pub fn none() -> Self {
        Self::default()
    }

    pub(crate) fn from_core(core: &Rc<RouterCore>) -> Self {
        Self {
            core: Some(Rc::downgrade(core)),
            page: None,
        }
    }

    /// This navigator for what is in `page`.
    pub(crate) fn in_page(&self, page: Rc<Presence>) -> Self {
        Self {
            core: self.core.clone(),
            page: Some(page),
        }
    }

    pub(crate) fn page(&self) -> Option<Rc<Presence>> {
        self.page.clone()
    }

    /// Whether the page that this navigator was read in is shown, and not covered by one that Back returns from. For
    /// what is to rest meanwhile, such as a video. Outside a page it is true. Tracked reactive read.
    pub fn is_page_shown(&self) -> bool {
        self.page.as_ref().is_none_or(|page| page.is_shown())
    }

    /// The core, for a change of the query of the page that this is in.
    fn core_of_shown_page(&self) -> Option<Rc<RouterCore>> {
        untrack(|| self.is_page_shown())
            .then(|| self.core())
            .flatten()
    }

    /// Whether this navigator is attached to a live [`Router`](crate::Router).
    pub fn is_connected(&self) -> bool {
        self.core.as_ref().and_then(Weak::upgrade).is_some()
    }

    fn core(&self) -> Option<Rc<RouterCore>> {
        self.core.as_ref().and_then(Weak::upgrade)
    }

    /// Pushes a typed route onto the history stack.
    pub fn push<R: Routable>(&self, route: R) {
        self.push_url(route.to_url());
    }

    /// Replaces the current history entry with `route` without adding a Back step.
    pub fn replace<R: Routable>(&self, route: R) {
        self.replace_url(route.to_url());
    }

    /// Pushes a raw or parsed URL onto the history stack.
    pub fn push_url(&self, url: impl Into<UrlPath>) {
        if let Some(core) = self.core() {
            core.navigate_push(url.into());
        }
    }

    /// Replaces the current history entry with a raw or parsed URL.
    pub fn replace_url(&self, url: impl Into<UrlPath>) {
        if let Some(core) = self.core() {
            core.navigate_replace(url.into());
        }
    }

    /// Steps backward one entry in history if possible.
    pub fn back(&self) -> bool {
        self.core().is_some_and(|core| core.back())
    }

    /// Steps forward one entry in history if possible.
    pub fn forward(&self) -> bool {
        self.core().is_some_and(|core| core.forward())
    }

    /// The current [`UrlPath`]. This is a tracked reactive read.
    pub fn current_url(&self) -> UrlPath {
        self.read(RouterCore::current_url, Presence::url)
            .unwrap_or_else(UrlPath::root)
    }

    /// The title of the current route, which the window has too unless
    /// [`Router::sync_title`](crate::Router::sync_title) is off: for a title bar of the app's own. Tracked reactive
    /// read.
    pub fn title(&self) -> Option<String> {
        self.read(|core| core.title.get(), Presence::title)
            .flatten()
    }

    /// What the router is at `now`, or for what is in a covered page what it was at as the page was `last` shown. What
    /// is in a covered page does not run again as the router goes on. `None` without a router.
    fn read<T>(
        &self,
        now: impl FnOnce(&RouterCore) -> T,
        last: impl FnOnce(&Presence) -> T,
    ) -> Option<T> {
        let core = self.core()?;
        let Some(page) = &self.page else {
            return Some(now(&core));
        };

        let is_covered = untrack(|| !page.is_shown()) && !page.is_shown();

        if !is_covered && page.follows(&core.current_url()) {
            Some(now(&core))
        } else {
            Some(last(page))
        }
    }

    /// The current URL parsed as typed route `R`. This is a tracked reactive read.
    pub fn current<R: Routable>(&self) -> Option<R> {
        let url = self.current_url();

        R::from_url(&url)
    }

    /// Whether [`back`](Self::back) can step backward. Tracked reactive read.
    pub fn can_go_back(&self) -> bool {
        self.core().is_some_and(|core| core.can_go_back())
    }

    /// Whether [`forward`](Self::forward) can step forward. Tracked reactive read.
    pub fn can_go_forward(&self) -> bool {
        self.core().is_some_and(|core| core.can_go_forward())
    }

    /// Direction of the most recent navigation.
    pub fn direction(&self) -> NavigationDirection {
        self.core()
            .map_or(NavigationDirection::Replace, |core| core.direction())
    }

    /// Whether the current route is at `route`: it has the same path, and what `route` names of the query and the
    /// hash. Tracked reactive read.
    pub fn is_active<R: Routable>(&self, route: &R) -> bool {
        let url = self.current_url();

        R::from_url(&url).is_some_and(|current| route.is_active_for(&current))
    }

    /// Whether the current route is at `route`, whatever the query and the hash of the two are. Tracked reactive
    /// read.
    pub fn is_path_active<R: Routable>(&self, route: &R) -> bool {
        self.current_url().same_path(&route.to_url())
    }

    /// Whether the current route is at `route`, or on a page below it. Tracked reactive read.
    pub fn is_section_active<R: Routable>(&self, route: &R) -> bool {
        self.current_url().is_within(&route.to_url())
    }

    /// [`is_active`](Self::is_active) for a URL. Tracked reactive read.
    pub fn is_url_active(&self, url: &UrlPath) -> bool {
        self.current_url().matches(url)
    }

    /// Reads the first value of query parameter `key` on the current URL. Tracked reactive read.
    pub fn query(&self, key: &str) -> Option<String> {
        self.current_url().query(key).map(str::to_owned)
    }

    /// Reads all values of query parameter `key` on the current URL. Tracked reactive read.
    pub fn query_all(&self, key: &str) -> Vec<String> {
        self.current_url()
            .query_all(key)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    /// Replaces query parameter `key` with `value` in place without adding a Back history entry
    /// and without remounting the active view.
    pub fn replace_query(&self, key: impl Into<String>, value: impl Into<String>) {
        if let Some(core) = self.core_of_shown_page() {
            let next = core.current_url_peek().with_query(key, value);

            core.navigate_replace(next);
        }
    }

    /// Updates query parameter `key` to `value` and pushes a new history entry, updating the
    /// active view in place without remounting.
    pub fn push_query(&self, key: impl Into<String>, value: impl Into<String>) {
        if let Some(core) = self.core_of_shown_page() {
            let next = core.current_url_peek().with_query(key, value);

            core.navigate_push(next);
        }
    }

    /// Replaces all occurrences of query parameter `key` with `values` in place without adding a
    /// Back history entry.
    pub fn replace_query_all<I, S>(&self, key: impl Into<String>, values: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if let Some(core) = self.core_of_shown_page() {
            let next = core.current_url_peek().with_query_values(key, values);

            core.navigate_replace(next);
        }
    }

    /// Replaces all occurrences of query parameter `key` with `values` and pushes a new history
    /// entry.
    pub fn push_query_all<I, S>(&self, key: impl Into<String>, values: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if let Some(core) = self.core_of_shown_page() {
            let next = core.current_url_peek().with_query_values(key, values);

            core.navigate_push(next);
        }
    }

    /// Removes all occurrences of query parameter `key` in place without adding a Back history
    /// entry.
    pub fn remove_query(&self, key: &str) {
        if let Some(core) = self.core_of_shown_page() {
            let next = core.current_url_peek().without_query(key);

            core.navigate_replace(next);
        }
    }

    /// Removes all occurrences of query parameter `key` and pushes a new history entry.
    pub fn push_remove_query(&self, key: &str) {
        if let Some(core) = self.core_of_shown_page() {
            let next = core.current_url_peek().without_query(key);

            core.navigate_push(next);
        }
    }

    /// A binding of the query parameter `key`, for a control: what it is set to is written in the URL, and the
    /// control follows the URL.
    ///
    /// The default of `T` stands for a URL without the parameter, and so does a value in the URL that is not one of
    /// `T`. Setting it takes the place of the current history entry; [`push_query_binding`](Self::push_query_binding)
    /// adds one, for Back to undo it.
    ///
    /// `TabView(nav.query_binding::<SettingsTab>("tab")) { .. }`
    pub fn query_binding<T: RouteParam + Default + 'static>(
        &self,
        key: impl Into<String>,
    ) -> Binding<T> {
        self.bind_query(key.into(), false)
    }

    /// [`query_binding`](Self::query_binding) that adds a history entry each time it is set to another value.
    pub fn push_query_binding<T: RouteParam + Default + 'static>(
        &self,
        key: impl Into<String>,
    ) -> Binding<T> {
        self.bind_query(key.into(), true)
    }

    fn bind_query<T: RouteParam + Default + 'static>(&self, key: String, push: bool) -> Binding<T> {
        let (reading, writing) = (self.clone(), self.clone());
        let written = key.clone();

        Binding::new(
            move || {
                reading
                    .query(&key)
                    .and_then(|value| T::from_param(&value))
                    .unwrap_or_default()
            },
            move |value| writing.write_query(&written, &value, push),
        )
    }

    fn write_query<T: RouteParam + Default>(&self, key: &str, value: &T, push: bool) {
        let Some(core) = self.core_of_shown_page() else {
            return;
        };
        let current = core.current_url_peek();
        let param = value.to_param();
        let next = if param == T::default().to_param() {
            current.clone().without_query(key)
        } else {
            current.clone().with_query(key, param)
        };

        if next == current {
            return;
        }

        if push {
            core.navigate_push(next);
        } else {
            core.navigate_replace(next);
        }
    }

    /// Registers a navigation guard invoked before navigations to another path commit. A change of
    /// only the query or the hash leaves the page where it is, and asks no guard.
    ///
    /// When called inside a reactive `Scope` (such as a component body), the guard is removed
    /// automatically when that scope ends. The returned [`GuardHandle`] can also remove it early.
    pub fn on_before_navigate(
        &self,
        guard: impl Fn(&NavigateRequest) -> NavigateAnswer + 'static,
    ) -> GuardHandle {
        match self.core() {
            Some(core) => core.add_guard(Rc::new(guard), self.page.clone()),
            None => GuardHandle {
                remove: Rc::new(|| {}),
            },
        }
    }

    /// Resolves an application-relative URL into its external URL (including `base_path` or `#`
    /// prefix in hash mode).
    pub fn external_url(&self, app_url: &str) -> String {
        self.core().map_or_else(
            || elg_platform::normalize_app_url(app_url),
            |core| core.external_url(app_url),
        )
    }

    /// Opens an application-relative URL in a new target (new tab on Web, or the router's
    /// new-window handler on Desktop).
    pub fn open_in_new_target(&self, app_url: &str) {
        if let Some(core) = self.core() {
            core.open_in_new_target(app_url);
        }
    }

    /// Bridges this router with a [`NavigationStack`](crate::NavigationStack)'s `Binding<Vec<R>>`
    /// so pushes, pops, and swipe-back gestures stay synchronized with URLs.
    pub fn sync_stack<R: Routable>(&self, root: R, path: impl IntoBinding<Vec<R>>) {
        bind_navigation_stack(self.clone(), root, path);
    }
}

/// Environment key providing the active [`Navigator`] inside a [`Router`](crate::Router).
pub struct RouterKey;

impl EnvironmentKey for RouterKey {
    type Value = Navigator;

    const NAME: &'static str = "elg.router";

    fn default_value(_: &EnvironmentValues) -> Navigator {
        Navigator::none()
    }
}

/// Bridges a URL [`Navigator`] with a [`NavigationStack`](crate::NavigationStack)'s
/// `Binding<Vec<R>>`.
///
/// Must be called inside a reactive `Scope` (such as a component body); the synchronization
/// effects clean up automatically when that scope ends.
pub fn bind_navigation_stack<R: Routable>(
    navigator: Navigator,
    root: R,
    path: impl IntoBinding<Vec<R>>,
) {
    let path = path.into_binding();
    let syncing = Rc::new(Cell::new(false));
    let last_len = Rc::new(Cell::new(0_usize));

    // Seed initial stack state from the router's current route.
    untrack(|| {
        if let Some(current) = navigator.current::<R>() {
            syncing.set(true);

            if current == root {
                path.set(Vec::new());
                last_len.set(0);
            } else {
                path.set(vec![current]);
                last_len.set(1);
            }

            syncing.set(false);
        }
    });

    // Router -> NavigationStack.
    {
        let nav = navigator.clone();
        let root = root.clone();
        let syncing = syncing.clone();
        let last_len = last_len.clone();

        effect(move || {
            let url = nav.current_url();

            if syncing.get() {
                return;
            }

            let Some(route) = R::from_url(&url) else {
                return;
            };

            let direction = nav.direction();

            untrack(|| {
                let mut stack = path.get();

                if route == root {
                    if stack.is_empty() {
                        return;
                    }
                    stack.clear();
                } else if stack.last() == Some(&route) {
                    return;
                } else {
                    match direction {
                        NavigationDirection::Forward => {
                            stack.push(route);
                        }
                        NavigationDirection::Back => {
                            if let Some(pos) = stack.iter().rposition(|item| item == &route) {
                                stack.truncate(pos + 1);
                            } else if !stack.is_empty() {
                                stack.pop();
                                if stack.last() != Some(&route) {
                                    stack.push(route);
                                }
                            } else {
                                stack.push(route);
                            }
                        }
                        NavigationDirection::Replace => {
                            if let Some(last) = stack.last_mut() {
                                *last = route;
                            } else {
                                stack.push(route);
                            }
                        }
                    }
                }

                syncing.set(true);
                last_len.set(stack.len());
                path.set(stack);
                syncing.set(false);
            });
        });
    }

    // NavigationStack -> Router.
    {
        let nav = navigator;

        effect(move || {
            let stack = path.get();

            if syncing.get() {
                return;
            }

            let prev_len = last_len.replace(stack.len());

            untrack(|| {
                let target = stack.last().cloned().unwrap_or_else(|| root.clone());
                let current = nav.current::<R>();

                if current.as_ref() == Some(&target) {
                    return;
                }

                syncing.set(true);

                if stack.len() < prev_len {
                    // User popped or swiped back in NavigationStack.
                    if nav.can_go_back() {
                        let target_url = target.to_url();

                        if nav.back() && nav.current_url() != target_url {
                            nav.replace(target);
                        }
                    } else {
                        nav.replace(target);
                    }
                } else if stack.len() > prev_len {
                    nav.push(target);
                } else {
                    nav.replace(target);
                }

                syncing.set(false);
            });
        });
    }
}
