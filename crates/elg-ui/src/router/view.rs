//! [`Router`]: top-level declarative view hosting URL-path routing, persistent stacked layouts,
//! `Navigator` environment injection, route title sync, keyboard/mouse navigation shortcuts, and
//! OS deep-link handoff.

use crate::environment::EnvironmentValues;
use crate::events::{KeyEvent, KeyKind, PointerEvent, PointerKind};
use crate::ext::BasicView;
use crate::ext::EventExt;
use crate::router::navigator::{
    DeepLinkKey, MAX_REDIRECT_HOPS, NavigateAnswer, NavigateRequest, NavigationDirection,
    NavigationGuard, Navigator, OpenInNewWindowHandler, OpenInNewWindowKey, RouterCore, RouterKey,
};
use crate::router::routable::{Routable, UntypedRoute};
use crate::router::slot::{
    PageBehavior, ResolvedRoute, ResolvedSnapshot, RouterDepthKey, RouterOutlet, RouterOutletKey,
    Slot, SlotTransition,
};
use crate::router::url_path::UrlPath;
use crate::text::Text;
use crate::tree::ElementId;
use crate::view::{IntoView, LowerContext, View, ViewNode};
use crate::window::window_host::WindowKey;
use elg_animation::{Animation, Transition};
use elg_platform::{
    HistoryBackend, HistoryMode, Key, MemoryHistory, PointerButton, apple_keys, system_history,
};
use elg_reactive::{State, effect, on_scope_end, untrack};
use std::cell::RefCell;
use std::rc::Rc;

type RenderOverride<R> = Rc<dyn Fn(&R) -> View>;
type FallbackBuilder = Rc<dyn Fn(&UrlPath) -> View>;
type TitleTemplate = Rc<dyn Fn(&str) -> String>;

/// How many covered pages each slot of a router that says nothing keeps for Back.
const KEPT_PAGES: usize = 10;

/// Declarative URL-path router for a typed [`Routable`] route enum (or [`UntypedRoute`]).
///
/// Provides [`Navigator`] to all descendant views via [`RouterKey`], mounts stacked persistent
/// layouts through [`Slot`], syncs window/tab titles via [`WindowRef`](crate::WindowRef), and
/// connects to the platform's [`HistoryBackend`] on Desktop and Web.
pub struct Router<R: Routable = UntypedRoute> {
    mode: HistoryMode,
    initial_url: Option<String>,
    history: Option<Rc<dyn HistoryBackend>>,
    render: Option<RenderOverride<R>>,
    fallback: Option<FallbackBuilder>,
    guards: Vec<NavigationGuard>,
    sync_title: bool,
    title_template: Option<TitleTemplate>,
    keyboard_shortcuts: bool,
    mouse_navigation: bool,
    deep_links: bool,
    slot_transition: SlotTransition,
    slot_animation: Option<Animation>,
    on_open_new_target: Option<OpenInNewWindowHandler>,
    pages: PageBehavior,
    is_local: bool,
}

impl<R: Routable> Default for Router<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl Router<UntypedRoute> {
    /// Creates an untyped router backed directly by [`UntypedRoute`] / [`UrlPath`].
    pub fn untyped() -> Self {
        Self::new()
    }
}

#[crate::dot_helpers]
impl<R: Routable> Router<R> {
    /// Creates a router for route type `R` using [`HistoryMode::Path`] by default.
    pub fn new() -> Self {
        Self {
            mode: HistoryMode::default(),
            initial_url: None,
            history: None,
            render: None,
            fallback: None,
            guards: Vec::new(),
            sync_title: true,
            title_template: None,
            keyboard_shortcuts: true,
            mouse_navigation: true,
            deep_links: true,
            slot_transition: SlotTransition::None,
            slot_animation: None,
            on_open_new_target: None,
            pages: PageBehavior {
                keep: KEPT_PAGES,
                swipe_back: true,
            },
            is_local: false,
        }
    }

    /// Creates a router for the steps inside a part of a window, such as a sheet or an inspector, which starts at
    /// `initial_url`. Its history is its own and ends with it: it is not in the address bar of a browser, it does not
    /// set the title of the window, and it takes no deep links. A link that is clicked with a modifier goes to its
    /// route here, as nothing else can show it.
    pub fn local(initial_url: impl Into<String>) -> Self {
        Self {
            history: Some(Rc::new(MemoryHistory::new(initial_url))),
            sync_title: false,
            deep_links: false,
            is_local: true,
            ..Self::new()
        }
    }

    /// Sets the [`HistoryMode`] (`Path` with optional `base_path`, or `Hash`).
    pub fn mode(mut self, mode: HistoryMode) -> Self {
        self.mode = mode;

        self
    }

    /// Configures [`HistoryMode::Path`] rooted under `base_path` (for subpath web deployments).
    pub fn base_path(mut self, base_path: impl Into<String>) -> Self {
        self.mode = HistoryMode::with_base_path(base_path);

        self
    }

    /// Configures [`HistoryMode::Hash`] (`#/...`) for static hosts without SPA fallback.
    pub fn hash_mode(mut self) -> Self {
        self.mode = HistoryMode::Hash;

        self
    }

    /// Sets the initial URL on Desktop (and default in-memory history). On Web, `window.location`
    /// is always authoritative.
    pub fn initial_url(mut self, url: impl Into<String>) -> Self {
        self.initial_url = Some(url.into());

        self
    }

    /// Injects an explicit [`HistoryBackend`] (for example a seeded [`MemoryHistory`](elg_platform::MemoryHistory)
    /// in tests or a shared backend driven from `App::on_open_urls`).
    pub fn history(mut self, backend: Rc<dyn HistoryBackend>) -> Self {
        self.history = Some(backend);

        self
    }

    /// Overrides leaf view rendering with a custom closure (useful when closing over local parent
    /// state or when routes omit `view:` in `#[derive(Route)]`).
    pub fn render<V: IntoView>(mut self, render: impl Fn(&R) -> V + 'static) -> Self {
        self.render = Some(Rc::new(move |route| render(route).into_view()));

        self
    }

    /// DSL block helper: `elg! { Router::<AppRoute> { route in ... } }`.
    #[doc(hidden)]
    pub fn elg_content<V: IntoView>(self, render: impl Fn(&R) -> V + 'static) -> Self {
        self.render(render)
    }

    /// Sets the fallback view shown when an incoming URL does not match any variant of `R`.
    pub fn fallback<V: IntoView>(mut self, fallback: impl Fn(&UrlPath) -> V + 'static) -> Self {
        self.fallback = Some(Rc::new(move |url| fallback(url).into_view()));

        self
    }

    /// Registers a router-level navigation guard invoked before navigations to another path commit
    /// (see [`Navigator::on_before_navigate`]).
    pub fn on_before_navigate(
        mut self,
        guard: impl Fn(&NavigateRequest) -> NavigateAnswer + 'static,
    ) -> Self {
        self.guards.push(Rc::new(guard));

        self
    }

    /// Controls whether route titles (`Routable::title`) automatically sync with the window /
    /// browser tab title (default `true`).
    pub fn sync_title(mut self, sync: bool) -> Self {
        self.sync_title = sync;

        self
    }

    /// Formats route titles before applying them to the window (for example
    /// `|title| format!("{title} - Elegance")`).
    pub fn title_template(mut self, template: impl Fn(&str) -> String + 'static) -> Self {
        self.title_template = Some(Rc::new(template));

        self
    }

    /// Enables or disables OS Back/Forward keyboard shortcuts (`Alt+Left`/`Alt+Right`, and
    /// `Cmd+[/]` on Apple platforms). Default `true`.
    pub fn keyboard_shortcuts(mut self, enabled: bool) -> Self {
        self.keyboard_shortcuts = enabled;

        self
    }

    /// Enables or disables mouse Back/Forward buttons (`PointerButton::Back`/`Forward`). Default
    /// `true`.
    pub fn mouse_navigation(mut self, enabled: bool) -> Self {
        self.mouse_navigation = enabled;

        self
    }

    /// Controls whether incoming OS deep-link URLs (`App::on_open_urls` via [`DeepLinkKey`]) are
    /// automatically routed when this window is active (default `true`).
    pub fn deep_links(mut self, enabled: bool) -> Self {
        self.deep_links = enabled;

        self
    }

    /// Sets how many pages each slot of the router keeps alive for Back, with their state and scroll position (default
    /// 10). A page further back is made again when Back comes to it; with 0 every page is.
    pub fn keep_pages(mut self, count: usize) -> Self {
        self.pages.keep = count;

        self
    }

    /// Enables or disables going back with a swipe of two fingers to the right on a touch pad, under which the page
    /// follows the fingers (default `true`). It needs the page before to be kept ([`keep_pages`](Self::keep_pages)).
    pub fn swipe_back(mut self, enabled: bool) -> Self {
        self.pages.swipe_back = enabled;

        self
    }

    /// Slides pages in and out on the router's root [`Slot`] (depth 0): see [`Slot::page_slide`].
    pub fn page_slide(mut self) -> Self {
        self.slot_transition = SlotTransition::PageSlide;

        self
    }

    /// Sets the default [`Transition`] on the router's root [`Slot`] (depth 0).
    pub fn transition(mut self, transition: impl Into<Transition>) -> Self {
        self.slot_transition = SlotTransition::Directional(transition.into());

        self
    }

    /// Sets a direction-aware transition builder on the router's root [`Slot`] (depth 0).
    pub fn transition_for(
        mut self,
        builder: impl Fn(NavigationDirection) -> Transition + 'static,
    ) -> Self {
        self.slot_transition = SlotTransition::Custom(Rc::new(builder));

        self
    }

    /// Sets the default [`Animation`] on the router's root [`Slot`] (depth 0).
    pub fn animation(mut self, animation: impl Into<Animation>) -> Self {
        self.slot_animation = Some(animation.into());

        self
    }

    /// Sets a custom handler invoked when a user modifier-clicks (`Cmd+Click`/`Ctrl+Click`/middle
    /// click) a [`Link::to`](crate::Link::to) inside this router (for example to open a new
    /// window on Desktop).
    pub fn on_open_in_new_window(mut self, handler: impl Fn(&str) + 'static) -> Self {
        self.on_open_new_target = Some(Rc::new(handler));

        self
    }
}

impl<R: Routable> IntoView for Router<R> {
    fn into_view(self) -> View {
        View::new(RouterNode {
            mode: self.mode,
            initial_url: self.initial_url,
            history: self.history,
            render: self.render,
            fallback: self.fallback,
            guards: self.guards,
            sync_title: self.sync_title,
            title_template: self.title_template,
            keyboard_shortcuts: self.keyboard_shortcuts,
            mouse_navigation: self.mouse_navigation,
            deep_links: self.deep_links,
            slot_transition: self.slot_transition,
            slot_animation: self.slot_animation,
            on_open_new_target: self.on_open_new_target,
            pages: self.pages,
            is_local: self.is_local,
        })
    }
}

impl<R: Routable> BasicView for Router<R> {}

struct RouterNode<R: Routable> {
    mode: HistoryMode,
    initial_url: Option<String>,
    history: Option<Rc<dyn HistoryBackend>>,
    render: Option<RenderOverride<R>>,
    fallback: Option<FallbackBuilder>,
    guards: Vec<NavigationGuard>,
    sync_title: bool,
    title_template: Option<TitleTemplate>,
    keyboard_shortcuts: bool,
    mouse_navigation: bool,
    deep_links: bool,
    slot_transition: SlotTransition,
    slot_animation: Option<Animation>,
    on_open_new_target: Option<OpenInNewWindowHandler>,
    pages: PageBehavior,
    is_local: bool,
}

fn resolve_route<R: Routable>(
    core: &Rc<RouterCore>,
    url: &UrlPath,
    prev_url: Option<&UrlPath>,
    generation: u64,
    direction: NavigationDirection,
    render: &Option<RenderOverride<R>>,
    fallback: &Option<FallbackBuilder>,
) -> (ResolvedRoute, Option<String>) {
    let mut active_url = url.clone();
    let mut hops = 0;

    // Follow route-level `#[redirect(...)]` chains safely without risking infinite loops.
    let matched = loop {
        match R::from_url(&active_url) {
            Some(route) => {
                if let Some(target) = route.redirect()
                    && target != active_url
                    && hops < MAX_REDIRECT_HOPS
                {
                    hops += 1;
                    active_url = target;
                    continue;
                }

                break Some(route);
            }
            None => break None,
        }
    };

    if hops > 0 && hops < MAX_REDIRECT_HOPS && active_url != *url {
        // Keep history synchronized with the resolved redirect target without re-running guards.
        core.commit_replace(active_url.clone());
    }

    let in_place_only = prev_url.is_some_and(|prev| prev.same_path(&active_url));

    match matched {
        Some(route) => {
            let layout_stack = route.layout_stack();
            let leaf_view = match render {
                Some(custom) => custom(&route),
                None => route.render(),
            };
            let title = route.title();
            let leaf_identity = format!("{}|{}", route.route_key(), active_url.path());

            (
                ResolvedRoute {
                    generation,
                    layers: layout_stack.layers,
                    leaf_identity,
                    leaf_view,
                    direction,
                    in_place_only,
                    url: core.current_url_peek(),
                    title: title.clone(),
                    position: core.position(),
                },
                title,
            )
        }
        None => {
            let leaf_view = match fallback {
                Some(build) => build(&active_url),
                None => default_fallback(&active_url),
            };

            (
                ResolvedRoute {
                    generation,
                    layers: Vec::new(),
                    leaf_identity: format!("__fallback__|{}", active_url.path()),
                    leaf_view,
                    direction,
                    in_place_only: false,
                    url: core.current_url_peek(),
                    title: None,
                    position: core.position(),
                },
                None,
            )
        }
    }
}

fn default_fallback(url: &UrlPath) -> View {
    Text::new(format!("Not Found: {}", url.path())).into_view()
}

fn is_back_shortcut(event: &KeyEvent) -> bool {
    if event.kind != KeyKind::Down || event.repeat {
        return false;
    }

    let alt_left = event.key == Key::Left
        && event.modifiers.alt
        && !event.modifiers.control
        && !event.modifiers.super_key
        && !event.modifiers.shift;

    let cmd_bracket = apple_keys()
        && event.key == Key::Symbol('[')
        && event.modifiers.super_key
        && !event.modifiers.control
        && !event.modifiers.alt
        && !event.modifiers.shift;

    alt_left || cmd_bracket
}

fn is_forward_shortcut(event: &KeyEvent) -> bool {
    if event.kind != KeyKind::Down || event.repeat {
        return false;
    }

    let alt_right = event.key == Key::Right
        && event.modifiers.alt
        && !event.modifiers.control
        && !event.modifiers.super_key
        && !event.modifiers.shift;

    let cmd_bracket = apple_keys()
        && event.key == Key::Symbol(']')
        && event.modifiers.super_key
        && !event.modifiers.control
        && !event.modifiers.alt
        && !event.modifiers.shift;

    alt_right || cmd_bracket
}

impl<R: Routable> ViewNode for RouterNode<R> {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let backend = self
            .history
            .clone()
            .unwrap_or_else(|| system_history(self.mode.clone(), self.initial_url.as_deref()));

        let open_handler = self
            .on_open_new_target
            .clone()
            .or_else(|| untrack(|| context.environment().get::<OpenInNewWindowKey>()));

        let core = RouterCore::new(backend, open_handler);

        for guard in &self.guards {
            let _ = core.add_guard(guard.clone(), None);
        }

        let navigator = Navigator::from_core(&core);
        let resolved_state = State::new(ResolvedSnapshot::default());

        let mut env: EnvironmentValues = context.environment().clone();
        env.set::<RouterKey>(navigator.clone());
        env.set::<RouterOutletKey>(Some(RouterOutlet {
            resolved: resolved_state,
            behavior: self.pages,
        }));
        env.set::<RouterDepthKey>(0);

        if self.is_local {
            let here = navigator.clone();
            let open_here: OpenInNewWindowHandler = Rc::new(move |url: &str| here.push_url(url));

            env.set::<OpenInNewWindowKey>(Some(open_here));
        }

        let initial_url = core.current_url_peek();
        let (initial_resolved, initial_title) = {
            let _env_scope = crate::environment::EnvironmentScope::enter(&env);
            resolve_route::<R>(
                &core,
                &initial_url,
                None,
                0,
                NavigationDirection::Replace,
                &self.render,
                &self.fallback,
            )
        };

        core.set_title(initial_title.clone());
        resolved_state.set(ResolvedSnapshot(Rc::new(initial_resolved)));

        let window_ref = untrack(|| context.environment().get::<WindowKey>());

        if self.sync_title
            && let Some(title) = initial_title
        {
            let formatted = self
                .title_template
                .as_ref()
                .map_or(title.clone(), |template| template(&title));

            window_ref.set_title(formatted);
        }

        // Reactive route resolution effect whenever the URL or generation changes.
        {
            let core_eff = core.clone();
            let render = self.render.clone();
            let fallback = self.fallback.clone();
            let sync_title = self.sync_title;
            let title_template = self.title_template.clone();
            let window_eff = window_ref.clone();
            let router_env = env.clone();
            let last_url = RefCell::new(Some(core.current_url_peek()));
            let last_gen = RefCell::new(core.generation());

            effect(move || {
                let url = core_eff.current_url();
                let generation = core_eff.generation();

                if *last_gen.borrow() == generation {
                    return;
                }

                *last_gen.borrow_mut() = generation;

                let direction = core_eff.direction();
                let prev = last_url.borrow().clone();

                untrack(|| {
                    let _env_scope = crate::environment::EnvironmentScope::enter(&router_env);
                    let (resolved, title) = resolve_route::<R>(
                        &core_eff,
                        &url,
                        prev.as_ref(),
                        generation,
                        direction,
                        &render,
                        &fallback,
                    );

                    *last_url.borrow_mut() = Some(core_eff.current_url_peek());
                    *last_gen.borrow_mut() = core_eff.generation();
                    core_eff.set_title(title.clone());
                    resolved_state.set(ResolvedSnapshot(Rc::new(resolved)));

                    if sync_title && let Some(title) = title {
                        let formatted = title_template
                            .as_ref()
                            .map_or(title.clone(), |template| template(&title));

                        window_eff.set_title(formatted);
                    }
                });
            });
        }

        // Connect automatic OS deep-link handoff (`App::on_open_urls`) when enabled.
        if self.deep_links
            && let Some(channel) = untrack(|| context.environment().get::<DeepLinkKey>())
        {
            let nav_dl = navigator.clone();
            let window_dl = window_ref.clone();
            let sub = channel.subscribe(move |raw_url| {
                if window_dl.is_active() {
                    nav_dl.push_url(UrlPath::parse(raw_url));
                }
            });

            on_scope_end(move || drop(sub));
        }

        // Keep `core` alive for the lifetime of this mounted router's scope.
        let keep_core = core.clone();
        on_scope_end(move || drop(keep_core));

        let mut root_slot = Slot {
            transition: self.slot_transition.clone(),
            animation: self.slot_animation.clone(),
            catch_bounds: self.mouse_navigation,
        }
        .into_view();

        if self.mouse_navigation {
            let nav = navigator.clone();

            root_slot = root_slot.on_pointer(move |event: &PointerEvent| {
                if event.kind != PointerKind::Down {
                    return false;
                }

                match event.button {
                    PointerButton::Back => nav.back(),
                    PointerButton::Forward => nav.forward(),
                    _ => false,
                }
            });
        }

        if self.keyboard_shortcuts {
            let nav = navigator;

            root_slot = root_slot.on_key(move |event: &KeyEvent| {
                if is_back_shortcut(event) {
                    return nav.back();
                }

                if is_forward_shortcut(event) {
                    return nav.forward();
                }

                false
            });
        }

        root_slot.lower(&context.with_environment(env))
    }
}
