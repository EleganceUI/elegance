//! Declarative [`WebView`] view builder, lowering, bounds/visibility synchronization, focus
//! integration, and deterministic teardown.

use super::handle::{WebViewHandle, WebViewHandleInner};
use super::host::WebViewHostKey;
use crate::accessibility::{AccessRole, AccessibilityInfo};
use crate::environment::EnvironmentValues;
use crate::environment::prop::{IntoProp, Prop};
use crate::events::callback;
use crate::events::event_element::DisabledKey;
use crate::events::focus::{FocusKey, FocusManager};
use crate::events::target::EventBinding;
use crate::events::{EventHandler, EventResult, FocusRole};
use crate::ext::BasicView;
use crate::floating::floating_layer::{FloatingLayer, FloatingLayerKey};
use crate::floating::popup_host::{PopupHost, PopupHostKey};
use crate::graphics::paint::DisplayList;
use crate::layout::Layout;
use crate::tree::{Change, ElementId, ElementKind, TreeRef, WeakTreeRef};
use crate::view::{IntoView, LowerContext, View, ViewNode};
use elg_core::{AppCode, run_app_code};
use elg_geometry::{CornerRadii, Point, ProposedSize, Rect, Size};
use elg_paint::{Color, ShapeStyle};
use elg_platform::webview::{
    AutoplayPolicy, CustomProtocolHandler, DownloadDecision, DownloadRequest,
    MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES, MAX_IPC_BYTES, NavigationDecision,
    NavigationDecisionRequest, NewWindowDecision, NewWindowRequest, WebViewBounds,
    WebViewCallbacks, WebViewConfig, WebViewError, WebViewInstance, WebViewLoadEvent,
    WebViewProfile, WebViewRequest, WebViewResponse, WebViewSource, is_safe_external_url,
    sanitize_profile_name, validate_custom_scheme, validate_url,
};
use elg_reactive::{Binding, Computed, Signal, State, untrack};
use elg_render::display::{Command, RectCommand};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// Fallback intrinsic size when a `WebView` is laid out with an unconstrained proposal.
const DEFAULT_SIZE: Size = Size {
    width: 320.0,
    height: 240.0,
};

/// Conversion into a reactive [`Prop<WebViewSource>`] accepted by [`WebView::new`] and `WebView(src)`
/// in `elg!`.
pub trait IntoWebViewSource {
    fn into_webview_source(self) -> Prop<WebViewSource>;
}

impl IntoWebViewSource for WebViewSource {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::Value(self)
    }
}

impl IntoWebViewSource for Prop<WebViewSource> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        self
    }
}

impl IntoWebViewSource for State<WebViewSource> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || self.get())
    }
}

impl IntoWebViewSource for Binding<WebViewSource> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || self.get())
    }
}

impl IntoWebViewSource for Computed<WebViewSource> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || self.get())
    }
}

impl IntoWebViewSource for Signal<WebViewSource> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || self.get())
    }
}

impl IntoWebViewSource for &str {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::Value(WebViewSource::Url(self.to_owned()))
    }
}

impl IntoWebViewSource for String {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::Value(WebViewSource::Url(self))
    }
}

impl IntoWebViewSource for &String {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::Value(WebViewSource::Url(self.clone()))
    }
}

impl IntoWebViewSource for State<String> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || WebViewSource::Url(self.get()))
    }
}

impl IntoWebViewSource for Binding<String> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || WebViewSource::Url(self.get()))
    }
}

impl IntoWebViewSource for Computed<String> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || WebViewSource::Url(self.get()))
    }
}

impl IntoWebViewSource for Signal<String> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        Prop::from_fn(move || WebViewSource::Url(self.get()))
    }
}

impl IntoWebViewSource for Prop<String> {
    fn into_webview_source(self) -> Prop<WebViewSource> {
        match self {
            Prop::Value(url) => Prop::Value(WebViewSource::Url(url)),
            Prop::Reactive(f) => Prop::from_fn(move || WebViewSource::Url(f())),
            Prop::FromEnvironment(f) => {
                Prop::from_environment(move |env| WebViewSource::Url(f(env)))
            }
        }
    }
}

type NavigateHandler = Rc<dyn Fn(&NavigationDecisionRequest) -> NavigationDecision>;
type NewWindowHandler = Rc<dyn Fn(&NewWindowRequest) -> NewWindowDecision>;
type MessageHandler = Rc<dyn Fn(&str)>;
type LoadStateHandler = Rc<dyn Fn(&WebViewLoadEvent)>;
type TitleChangeHandler = Rc<dyn Fn(&str)>;
type DownloadHandler = Rc<dyn Fn(&DownloadRequest) -> DownloadDecision>;

fn decision_handler<Req: ?Sized + 'static, Res: Default + 'static>(
    f: impl FnMut(&Req) -> Res + 'static,
) -> Rc<dyn Fn(&Req) -> Res> {
    let f = RefCell::new(f);

    Rc::new(move |req: &Req| match f.try_borrow_mut() {
        Ok(mut f) => {
            let mut result = Res::default();
            run_app_code(AppCode::EventHandler, || {
                result = f(req);
            });
            result
        }
        Err(_) => Res::default(),
    })
}

/// Declarative view hosting a native or browser-embedded webview.
///
/// ```ignore
/// WebView(url)
///     .controller(web)
///     .profile(.ephemeral)
///     .on_navigate(|req| {
///         if req.url.starts_with("https://") {
///             NavigationDecision::Allow
///         } else {
///             NavigationDecision::Cancel
///         }
///     })
///     .on_message(|payload| println!("JS -> Rust: {payload}"))
/// ```
pub struct WebView {
    source: Prop<WebViewSource>,
    controller: Option<WebViewHandle>,
    profile: WebViewProfile,
    user_agent: Option<String>,
    transparent: Prop<bool>,
    devtools: bool,
    autoplay: AutoplayPolicy,
    context_menu: bool,
    init_scripts: Vec<String>,
    custom_protocols: Vec<(String, CustomProtocolHandler)>,
    on_navigate: Option<NavigateHandler>,
    on_new_window: Option<NewWindowHandler>,
    on_message: Option<MessageHandler>,
    on_load_state: Option<LoadStateHandler>,
    on_title_change: Option<TitleChangeHandler>,
    on_download: Option<DownloadHandler>,
}

impl WebView {
    /// Creates a webview from a URL, reactive URL state, or [`WebViewSource`].
    pub fn new(source: impl IntoWebViewSource) -> Self {
        Self {
            source: source.into_webview_source(),
            controller: None,
            profile: WebViewProfile::Default,
            user_agent: None,
            transparent: Prop::Value(false),
            devtools: false,
            autoplay: AutoplayPolicy::UserGestureRequired,
            context_menu: true,
            init_scripts: Vec::new(),
            custom_protocols: Vec::new(),
            on_navigate: None,
            on_new_window: None,
            on_message: None,
            on_load_state: None,
            on_title_change: None,
            on_download: None,
        }
    }

    /// Creates a webview that loads and reactively tracks `url`.
    pub fn url(url: impl IntoProp<String>) -> Self {
        Self::new(url.into_prop())
    }

    /// Creates a webview that renders inline HTML directly.
    pub fn html(html: impl IntoProp<String>) -> Self {
        let prop = match html.into_prop() {
            Prop::Value(html) => Prop::Value(WebViewSource::Html {
                html,
                base_url: None,
            }),
            Prop::Reactive(f) => Prop::from_fn(move || WebViewSource::Html {
                html: f(),
                base_url: None,
            }),
            Prop::FromEnvironment(f) => Prop::from_environment(move |env| WebViewSource::Html {
                html: f(env),
                base_url: None,
            }),
        };

        Self::new(prop)
    }

    /// Creates a webview that renders inline HTML with `base_url` for resolving relative URLs.
    pub fn html_with_base(html: impl IntoProp<String>, base_url: impl Into<String>) -> Self {
        let base_url = base_url.into();
        let prop = match html.into_prop() {
            Prop::Value(html) => Prop::Value(WebViewSource::Html {
                html,
                base_url: Some(base_url),
            }),
            Prop::Reactive(f) => Prop::from_fn(move || WebViewSource::Html {
                html: f(),
                base_url: Some(base_url.clone()),
            }),
            Prop::FromEnvironment(f) => Prop::from_environment(move |env| WebViewSource::Html {
                html: f(env),
                base_url: Some(base_url.clone()),
            }),
        };

        Self::new(prop)
    }

    /// Creates an empty webview driven imperatively through a [`WebViewHandle`].
    pub fn blank() -> Self {
        Self::new(WebViewSource::Blank)
    }
}

#[crate::dot_helpers]
impl WebView {
    /// Attaches a reactive/imperative [`WebViewHandle`] controller.
    pub fn controller(mut self, handle: WebViewHandle) -> Self {
        self.controller = Some(handle);
        self
    }

    /// Selects the storage/session profile (`.default`, `.ephemeral`, or `WebViewProfile::Named`).
    pub fn profile(mut self, profile: impl Into<WebViewProfile>) -> Self {
        self.profile = profile.into();
        self
    }

    /// Overrides the HTTP `User-Agent` header sent by the webview.
    pub fn user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = Some(ua.into());
        self
    }

    /// Makes the webview canvas transparent so Elegance backgrounds show through.
    pub fn transparent(mut self, transparent: impl IntoProp<bool>) -> Self {
        self.transparent = transparent.into_prop();
        self
    }

    /// Enables or disables browser developer tools (defaults to `false`).
    pub fn devtools(mut self, enabled: bool) -> Self {
        self.devtools = enabled;
        self
    }

    /// Injects JavaScript at document start before page scripts run. Chainable.
    pub fn init_script(mut self, script: impl Into<String>) -> Self {
        self.init_scripts.push(script.into());
        self
    }

    /// Registers a custom URL protocol handler (for example `"app"` for `app://...`). Chainable.
    pub fn custom_protocol(
        mut self,
        scheme: impl Into<String>,
        handler: impl Fn(&WebViewRequest) -> WebViewResponse + 'static,
    ) -> Self {
        let handler = Rc::new(move |req: &WebViewRequest| {
            let mut response = WebViewResponse::not_found();
            run_app_code(AppCode::EventHandler, || {
                response = handler(req);
            });
            if response.body.len() > MAX_CUSTOM_PROTOCOL_RESPONSE_BYTES {
                return WebViewResponse::new(
                    500,
                    "text/plain; charset=utf-8",
                    b"Custom protocol response exceeded maximum size limit".to_vec(),
                );
            }
            response
        });
        self.custom_protocols.push((scheme.into(), handler));
        self
    }

    /// Decides whether each navigation should be allowed, cancelled, or opened externally.
    pub fn on_navigate(
        mut self,
        handler: impl FnMut(&NavigationDecisionRequest) -> NavigationDecision + 'static,
    ) -> Self {
        self.on_navigate = Some(decision_handler(handler));
        self
    }

    /// Decides how `window.open` / `target="_blank"` requests are handled (defaults to `Cancel`).
    pub fn on_new_window(
        mut self,
        handler: impl FnMut(&NewWindowRequest) -> NewWindowDecision + 'static,
    ) -> Self {
        self.on_new_window = Some(decision_handler(handler));
        self
    }

    /// Receives string payloads posted from JavaScript via `window.elegance.postMessage(payload)`.
    pub fn on_message(mut self, handler: impl FnMut(&str) + 'static) -> Self {
        let action = callback::action_with(handler);
        self.on_message = Some(Rc::new(move |payload: &str| {
            if payload.len() <= MAX_IPC_BYTES {
                run_app_code(AppCode::EventHandler, || {
                    action(payload);
                });
            }
        }));
        self
    }

    /// Receives page load lifecycle events (`Started`, `Committed`, `Finished`, `Failed`).
    pub fn on_load_state(mut self, handler: impl FnMut(&WebViewLoadEvent) + 'static) -> Self {
        let action = callback::action_with(handler);
        self.on_load_state = Some(Rc::new(move |event: &WebViewLoadEvent| {
            run_app_code(AppCode::EventHandler, || {
                action(event);
            });
        }));
        self
    }

    /// Receives document title changes.
    pub fn on_title_change(mut self, handler: impl FnMut(&str) + 'static) -> Self {
        let action = callback::action_with(handler);
        self.on_title_change = Some(Rc::new(move |title: &str| {
            run_app_code(AppCode::EventHandler, || {
                action(title);
            });
        }));
        self
    }

    /// Decides whether a download is allowed (and where to save it) or cancelled (default).
    pub fn on_download(
        mut self,
        handler: impl FnMut(&DownloadRequest) -> DownloadDecision + 'static,
    ) -> Self {
        self.on_download = Some(decision_handler(handler));
        self
    }

    /// Sets the media autoplay policy (defaults to `AutoplayPolicy::UserGestureRequired`).
    pub fn autoplay(mut self, policy: impl Into<AutoplayPolicy>) -> Self {
        self.autoplay = policy.into();
        self
    }

    /// Enables or disables the native webview context menu (defaults to `true`).
    pub fn context_menu(mut self, enabled: bool) -> Self {
        self.context_menu = enabled;
        self
    }
}

impl IntoView for WebView {
    fn into_view(self) -> View {
        View::new(WebViewNode {
            source: self.source,
            controller: self.controller,
            profile: self.profile,
            user_agent: self.user_agent,
            transparent: self.transparent,
            devtools: self.devtools,
            autoplay: self.autoplay,
            context_menu: self.context_menu,
            init_scripts: self.init_scripts,
            custom_protocols: self.custom_protocols,
            on_navigate: self.on_navigate,
            on_new_window: self.on_new_window,
            on_message: self.on_message,
            on_load_state: self.on_load_state,
            on_title_change: self.on_title_change,
            on_download: self.on_download,
        })
    }
}

impl BasicView for WebView {}

/// Shared mutable user callbacks updated in place when a `WebView` reconciles.
struct LiveHandlers {
    on_navigate: RefCell<Option<NavigateHandler>>,
    on_new_window: RefCell<Option<NewWindowHandler>>,
    on_message: RefCell<Option<MessageHandler>>,
    on_load_state: RefCell<Option<LoadStateHandler>>,
    on_title_change: RefCell<Option<TitleChangeHandler>>,
    on_download: RefCell<Option<DownloadHandler>>,
}

/// Live mounted webview state owned by [`WebViewElement`]. Dropping it deterministically tears
/// down the native controller and detaches the handle.
struct MountedWebView {
    instance: Option<Rc<dyn WebViewInstance>>,
    handle: Option<Rc<WebViewHandleInner>>,
    handlers: Rc<LiveHandlers>,
    last_source: RefCell<WebViewSource>,
    last_bounds: Cell<Option<WebViewBounds>>,
    last_scale: Cell<f32>,
    transparent: Cell<bool>,
    title: RefCell<String>,
    native_focusing: Cell<bool>,
}

impl MountedWebView {
    fn apply_source(&self, source: WebViewSource) {
        if *self.last_source.borrow() == source {
            return;
        }
        *self.last_source.borrow_mut() = source.clone();

        let Some(instance) = &self.instance else {
            return;
        };

        match source {
            WebViewSource::Url(url) => match validate_url(&url) {
                Ok(valid) => {
                    if let Some(handle) = &self.handle {
                        handle.set_error(None);
                    }
                    instance.load_url(valid);
                }
                Err(err) => {
                    if let Some(handle) = &self.handle {
                        handle.set_error(Some(err));
                    }
                }
            },
            WebViewSource::Html { html, base_url } => {
                let valid_base = match base_url.as_deref() {
                    Some(base) => match validate_url(base) {
                        Ok(valid) => Some(valid),
                        Err(err) => {
                            if let Some(handle) = &self.handle {
                                handle.set_error(Some(err));
                            }
                            return;
                        }
                    },
                    None => None,
                };
                if let Some(handle) = &self.handle {
                    handle.set_error(None);
                }
                instance.load_html(&html, valid_base);
            }
            WebViewSource::Blank => {}
        }
    }

    fn apply_transparent(&self, transparent: bool) {
        if self.transparent.replace(transparent) != transparent
            && let Some(instance) = &self.instance
        {
            instance.set_transparent(transparent);
        }
    }

    fn sync_bounds(&self, bounds: WebViewBounds) {
        if self.last_bounds.get() == Some(bounds) {
            return;
        }
        self.last_bounds.set(Some(bounds));

        if let Some(instance) = &self.instance {
            instance.set_bounds(bounds);
        }
    }

    fn focus_native(&self) {
        if self.native_focusing.get() {
            return;
        }
        if let Some(instance) = &self.instance {
            instance.focus();
        }
    }

    fn blur_native(&self) {
        if self.native_focusing.get() {
            return;
        }
        if let Some(instance) = &self.instance {
            instance.blur();
        }
    }
}

impl Drop for MountedWebView {
    fn drop(&mut self) {
        if let Some(instance) = self.instance.take() {
            if let Some(handle) = &self.handle {
                handle.detach(&instance);
            }
            instance.destroy();
        }
    }
}

/// Focus event handler bridging Elegance's `FocusManager` and the native webview's keyboard focus.
struct WebViewEventHandler {
    mounted: Weak<MountedWebView>,
}

impl EventHandler for WebViewEventHandler {
    fn focusable(&self) -> bool {
        true
    }

    fn focus_role(&self) -> FocusRole {
        FocusRole::Plain
    }

    fn focus(&mut self, focused: bool) -> EventResult {
        if let Some(mounted) = self.mounted.upgrade() {
            if focused {
                mounted.focus_native();
            } else {
                mounted.blur_native();
            }
        }
        EventResult::NONE
    }
}

struct WebViewElement {
    mounted: Rc<MountedWebView>,
    binding: EventBinding,
}

impl ElementKind for WebViewElement {
    fn name(&self) -> &'static str {
        "WebView"
    }

    fn accessibility(&self, info: &mut AccessibilityInfo) {
        info.role = AccessRole::Group;
        info.can_focus = true;
        if info.label.is_empty() {
            let title = self.mounted.title.borrow();
            if !title.is_empty() {
                info.label = title.clone();
            }
        }
    }

    fn measure(&mut self, _: &mut Layout<'_>, _: ElementId, proposal: ProposedSize) -> Size {
        proposal.replacing_unspecified(DEFAULT_SIZE)
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        let scale = if list.scale.is_finite() && list.scale > 0.0 {
            list.scale
        } else {
            1.0
        };
        self.mounted.last_scale.set(scale);

        // Paint a subtle opaque backing rect only when non-transparent and no native backend is
        // mounted (or before the native webview paints its first frame).
        if !self.mounted.transparent.get() && self.mounted.instance.is_none() {
            let frame = layout.frame_of(id);
            list.commands.push(Command::Rect(RectCommand {
                rect: frame,
                radii: CornerRadii::default(),
                fill: ShapeStyle::Color(Color::WHITE),
                border: Color::CLEAR,
                border_width: 0.0,
            }));
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        _: &mut Vec<ElementId>,
    ) -> bool {
        crate::events::contains(layout.frame_of(id), point)
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }
}

fn is_descendant_of(tree: &TreeRef, mut element: ElementId, ancestor: ElementId) -> bool {
    loop {
        if element == ancestor {
            return true;
        }
        match tree.parent(element) {
            Some(parent) => element = parent,
            None => return false,
        }
    }
}

fn is_covered_by_modal(tree: &TreeRef, id: ElementId, layer: Option<&FloatingLayer>) -> bool {
    let Some(layer) = layer else {
        return false;
    };
    if !layer.has_sheet() {
        return false;
    }

    let in_front = layer.in_front();
    !in_front
        .iter()
        .any(|&front| is_descendant_of(tree, id, front))
}

struct WebViewNode {
    source: Prop<WebViewSource>,
    controller: Option<WebViewHandle>,
    profile: WebViewProfile,
    user_agent: Option<String>,
    transparent: Prop<bool>,
    devtools: bool,
    autoplay: AutoplayPolicy,
    context_menu: bool,
    init_scripts: Vec<String>,
    custom_protocols: Vec<(String, CustomProtocolHandler)>,
    on_navigate: Option<NavigateHandler>,
    on_new_window: Option<NewWindowHandler>,
    on_message: Option<MessageHandler>,
    on_load_state: Option<LoadStateHandler>,
    on_title_change: Option<TitleChangeHandler>,
    on_download: Option<DownloadHandler>,
}

impl WebViewNode {
    fn same_creation_config(&self, other: &Self) -> bool {
        self.controller == other.controller
            && self.profile == other.profile
            && self.user_agent == other.user_agent
            && self.devtools == other.devtools
            && self.autoplay == other.autoplay
            && self.context_menu == other.context_menu
            && self.init_scripts == other.init_scripts
            && self.custom_protocols.len() == other.custom_protocols.len()
            && self
                .custom_protocols
                .iter()
                .zip(other.custom_protocols.iter())
                .all(|((s1, _), (s2, _))| s1 == s2)
    }

    fn build_validated_config(
        &self,
        initial_source: WebViewSource,
        transparent: bool,
    ) -> Result<WebViewConfig, WebViewError> {
        let profile = match &self.profile {
            WebViewProfile::Default => WebViewProfile::Default,
            WebViewProfile::Ephemeral => WebViewProfile::Ephemeral,
            WebViewProfile::Named(name) => WebViewProfile::Named(sanitize_profile_name(name)?),
        };

        let validated_source = match initial_source {
            WebViewSource::Url(url) => WebViewSource::Url(validate_url(&url)?.to_owned()),
            WebViewSource::Html { html, base_url } => {
                let valid_base = match base_url {
                    Some(base) => Some(validate_url(&base)?.to_owned()),
                    None => None,
                };
                WebViewSource::Html {
                    html,
                    base_url: valid_base,
                }
            }
            WebViewSource::Blank => WebViewSource::Blank,
        };

        let mut custom_protocols = Vec::with_capacity(self.custom_protocols.len());
        for (scheme, handler) in &self.custom_protocols {
            let normalized = validate_custom_scheme(scheme)?;
            custom_protocols.push((normalized, handler.clone()));
        }

        Ok(WebViewConfig {
            initial_source: validated_source,
            profile,
            user_agent: self.user_agent.clone(),
            transparent,
            devtools: self.devtools,
            autoplay: self.autoplay,
            context_menu: self.context_menu,
            init_scripts: self.init_scripts.clone(),
            custom_protocols,
        })
    }
}

impl ViewNode for WebViewNode {
    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn lower(&self, context: &LowerContext) -> ElementId {
        let env: EnvironmentValues = context.environment().clone();
        let initial_source = untrack(|| self.source.get(&env));
        let initial_transparent = untrack(|| self.transparent.get(&env));
        let disabled = untrack(|| env.get::<DisabledKey>());
        let handle_inner = self.controller.and_then(|h| h.try_inner());
        let focus_manager: Option<FocusManager> = untrack(|| env.get::<FocusKey>());
        let floating_layer: Option<FloatingLayer> = untrack(|| env.get::<FloatingLayerKey>());
        let popup_host: Option<Rc<dyn PopupHost>> = untrack(|| env.get::<PopupHostKey>());
        let backend = untrack(|| env.get::<WebViewHostKey>());

        let handlers = Rc::new(LiveHandlers {
            on_navigate: RefCell::new(self.on_navigate.clone()),
            on_new_window: RefCell::new(self.on_new_window.clone()),
            on_message: RefCell::new(self.on_message.clone()),
            on_load_state: RefCell::new(self.on_load_state.clone()),
            on_title_change: RefCell::new(self.on_title_change.clone()),
            on_download: RefCell::new(self.on_download.clone()),
        });

        let mounted_slot: Rc<RefCell<Weak<MountedWebView>>> = Rc::new(RefCell::new(Weak::new()));
        let element_id_slot: Rc<Cell<Option<ElementId>>> = Rc::new(Cell::new(None));

        let callbacks = {
            let handle_url = handle_inner.clone();
            let handle_title = handle_inner.clone();
            let handle_loading = handle_inner.clone();
            let handle_progress = handle_inner.clone();
            let handle_history = handle_inner.clone();
            let handle_load = handle_inner.clone();
            let handlers_title = handlers.clone();
            let handlers_load = handlers.clone();
            let handlers_nav = handlers.clone();
            let handlers_new_win = handlers.clone();
            let handlers_msg = handlers.clone();
            let handlers_dl = handlers.clone();
            let mounted_title = mounted_slot.clone();
            let mounted_focus = mounted_slot.clone();
            let focus_cb = focus_manager.clone();
            let id_for_focus = element_id_slot.clone();
            let layer_for_esc = floating_layer.clone();
            let popups_for_esc = popup_host.clone();

            WebViewCallbacks {
                on_url_change: Rc::new(move |url| {
                    if let Some(handle) = &handle_url {
                        handle.set_url(url);
                    }
                }),
                on_title_change: Rc::new(move |title| {
                    if let Some(mounted) = mounted_title.borrow().upgrade() {
                        *mounted.title.borrow_mut() = title.clone();
                    }
                    if let Some(handle) = &handle_title {
                        handle.set_title(title.clone());
                    }
                    if let Some(cb) = handlers_title.on_title_change.borrow().clone() {
                        cb(&title);
                    }
                }),
                on_loading_change: Rc::new(move |loading| {
                    if let Some(handle) = &handle_loading {
                        handle.set_loading(loading);
                    }
                }),
                on_progress_change: Rc::new(move |progress| {
                    if let Some(handle) = &handle_progress {
                        handle.set_progress(progress);
                    }
                }),
                on_history_change: Rc::new(move |can_back, can_forward| {
                    if let Some(handle) = &handle_history {
                        handle.set_history(can_back, can_forward);
                    }
                }),
                on_load_state: Rc::new(move |event| {
                    if let WebViewLoadEvent::Failed { ref error, .. } = event
                        && let Some(handle) = &handle_load
                    {
                        handle.set_error(Some(WebViewError::NavigationFailed(error.clone())));
                    }
                    if let Some(cb) = handlers_load.on_load_state.borrow().clone() {
                        cb(&event);
                    }
                }),
                on_navigate: Rc::new(move |req| {
                    let decision = match handlers_nav.on_navigate.borrow().clone() {
                        Some(cb) => cb(req),
                        None => NavigationDecision::Allow,
                    };
                    if decision == NavigationDecision::OpenExternal
                        && is_safe_external_url(&req.url)
                    {
                        let _ = elg_platform::desktop::open_url(&req.url);
                    }
                    decision
                }),
                on_new_window: Rc::new(move |req| {
                    let decision = match handlers_new_win.on_new_window.borrow().clone() {
                        Some(cb) => cb(req),
                        None => NewWindowDecision::Cancel,
                    };
                    if decision == NewWindowDecision::OpenExternal && is_safe_external_url(&req.url)
                    {
                        let _ = elg_platform::desktop::open_url(&req.url);
                    }
                    decision
                }),
                on_message: Rc::new(move |payload| {
                    if payload.len() <= MAX_IPC_BYTES
                        && let Some(cb) = handlers_msg.on_message.borrow().clone()
                    {
                        cb(payload);
                    }
                }),
                on_download: Rc::new(move |req| match handlers_dl.on_download.borrow().clone() {
                    Some(cb) => cb(req),
                    None => DownloadDecision::Cancel,
                }),
                on_focus_change: Rc::new(move |focused| {
                    let Some(focus) = &focus_cb else {
                        return;
                    };
                    let Some(el_id) = id_for_focus.get() else {
                        return;
                    };
                    let mounted = mounted_focus.borrow().upgrade();
                    if let Some(mounted) = &mounted {
                        mounted.native_focusing.set(true);
                    }
                    if focused {
                        if focus.focused() != Some(el_id) {
                            focus.focus(Some(el_id), false, false);
                        }
                    } else if focus.focused() == Some(el_id) {
                        focus.focus(None, false, false);
                    }
                    if let Some(mounted) = &mounted {
                        mounted.native_focusing.set(false);
                    }
                }),
                on_escape_key: Rc::new(move || {
                    if let Some(popups) = &popups_for_esc {
                        popups.close_menus(0);
                    }
                    if let Some(layer) = &layer_for_esc
                        && layer.closer().is_some()
                    {
                        layer.close_menus_from(0);
                    }
                }),
            }
        };

        let instance: Option<Rc<dyn WebViewInstance>> = match backend {
            Some(backend) => {
                match self.build_validated_config(initial_source.clone(), initial_transparent) {
                    Ok(config) => match backend.create(config, callbacks) {
                        Ok(inst) => {
                            if let Some(handle) = &handle_inner {
                                handle.set_error(None);
                            }
                            Some(Rc::from(inst))
                        }
                        Err(err) => {
                            if let Some(handle) = &handle_inner {
                                handle.set_error(Some(err.clone()));
                            }
                            if let Some(cb) = handlers.on_load_state.borrow().clone() {
                                cb(&WebViewLoadEvent::Failed {
                                    url: match &initial_source {
                                        WebViewSource::Url(u) => u.clone(),
                                        _ => String::new(),
                                    },
                                    error: err.to_string(),
                                });
                            }
                            None
                        }
                    },
                    Err(err) => {
                        if let Some(handle) = &handle_inner {
                            handle.set_error(Some(err));
                        }
                        None
                    }
                }
            }
            None => None,
        };

        if let (Some(handle), Some(inst)) = (&handle_inner, &instance) {
            handle.attach(Rc::downgrade(inst), self.devtools);
        }

        let mounted = Rc::new(MountedWebView {
            instance,
            handle: handle_inner,
            handlers,
            last_source: RefCell::new(initial_source),
            last_bounds: Cell::new(None),
            last_scale: Cell::new(1.0),
            transparent: Cell::new(initial_transparent),
            title: RefCell::new(String::new()),
            native_focusing: Cell::new(false),
        });

        *mounted_slot.borrow_mut() = Rc::downgrade(&mounted);

        let event_handler = Rc::new(RefCell::new(WebViewEventHandler {
            mounted: Rc::downgrade(&mounted),
        }));
        let binding = EventBinding {
            handler: event_handler,
            enabled: !disabled,
            filtered: true,
            environment: env,
        };

        let mounted_for_paint = Rc::downgrade(&mounted);
        let id = context.tree().insert(WebViewElement { mounted, binding });
        element_id_slot.set(Some(id));

        // Track reactive source updates in place without remounting the native webview.
        context.bind_as(
            id,
            "source",
            self.source.clone(),
            |element: &mut WebViewElement, source| {
                element.mounted.apply_source(source);
                Change::None
            },
        );

        // Track reactive transparency updates.
        context.bind_as(
            id,
            "transparent",
            self.transparent.clone(),
            |element: &mut WebViewElement, transparent| {
                element.mounted.apply_transparent(transparent);
                Change::Paint
            },
        );

        // Synchronize drawn_frame, scroll clipping (`frame_in_sight`), and modal scrim occlusion
        // after every paint pass so animated layouts and scroll views move smoothly.
        let weak_tree: WeakTreeRef = context.tree().downgrade();
        context.tree().register_after_paint(
            id,
            Rc::new(move || {
                let Some(tree) = weak_tree.upgrade() else {
                    return;
                };
                let Some(mounted) = mounted_for_paint.upgrade() else {
                    return;
                };
                if !tree.contains(id) {
                    return;
                }

                let drawn_frame = tree.drawn_frame(id).unwrap_or(Rect::default());
                let visible_rect = tree.frame_in_sight(id);
                let covered = is_covered_by_modal(&tree, id, floating_layer.as_ref());
                let visible =
                    !visible_rect.is_empty() && !tree.is_hidden_in_ancestry(id) && !covered;
                let scale = mounted.last_scale.get();

                mounted.sync_bounds(WebViewBounds {
                    drawn_frame,
                    visible_rect,
                    visible,
                    scale,
                });
            }),
        );

        id
    }

    fn update(
        &self,
        old: &dyn ViewNode,
        id: ElementId,
        _depth: usize,
        context: &LowerContext,
    ) -> bool {
        let Some(old) = old.as_any().and_then(|o| o.downcast_ref::<WebViewNode>()) else {
            return false;
        };

        // Recreate the native webview if creation-time settings (profile, controller, devtools,
        // user agent, autoplay, context menu, init scripts, or custom protocols) changed.
        if !self.same_creation_config(old) {
            return false;
        }

        let handlers = context
            .tree()
            .with_kind_mut::<WebViewElement, _>(id, |el| el.mounted.handlers.clone());

        let Some(handlers) = handlers else {
            return false;
        };

        *handlers.on_navigate.borrow_mut() = self.on_navigate.clone();
        *handlers.on_new_window.borrow_mut() = self.on_new_window.clone();
        *handlers.on_message.borrow_mut() = self.on_message.clone();
        *handlers.on_load_state.borrow_mut() = self.on_load_state.clone();
        *handlers.on_title_change.borrow_mut() = self.on_title_change.clone();
        *handlers.on_download.borrow_mut() = self.on_download.clone();

        context.rebind::<WebViewElement, _>(id, "source", self.source.clone());
        context.rebind::<WebViewElement, _>(id, "transparent", self.transparent.clone());

        true
    }
}
