//! What buttons, toggles and check boxes have in common: they run an action when they are clicked or
//! activated with Space or Enter, show whether they are pressed, hovered and focused, and take the
//! presses on what is inside them.

use crate::environment::prop::Prop;
use crate::environment::{Environment, EnvironmentValues};
use crate::events::event_element::{DisabledKey, InControlKey};
use crate::events::focus_ring::Ring;
use crate::events::target::{EventBinding, HandlerRef};
use crate::events::{
    EventHandler, EventResult, HoverDelay, KeyEvent, KeyKind, PointerEvent, PointerKind,
    PointerStyle, PressEvent, contains,
};
use crate::graphics::paint::{DisplayList, corners_of};
use crate::layout::Layout;
use crate::styles::redacted::{
    RedactedKey, control_placeholder_radius, paint_placeholder, redaction_prop,
};
use crate::styles::theme::{ColorSchemeKey, ThemeColor};
use crate::styles::tokens::TokensKey;
use crate::tree::{Change, ElementId, ElementKind, WeakTreeRef};
use crate::view::{LowerContext, View};
use elg_animation::Animation;
use elg_geometry::{Point, ProposedSize, Rect, Size};
use elg_paint::{Color, Shadow, ShapeStyle};
use elg_platform::{Key, PointerButton};
use elg_reactive::{Binding, Computed, State, untrack};
use std::cell::RefCell;
use std::rc::Rc;

/// What a style of a control looks at: whether it is pressed, hovered, focused and enabled. The
/// reads are tracked, so use them in reactive arguments; the body of a style is made once.
#[derive(Clone)]
pub(crate) struct ControlState {
    pub pressed: State<bool>,
    pub hovered: State<bool>,
    pub focused: State<bool>,
    pub enabled: Rc<dyn Fn() -> bool>,
}

impl ControlState {
    fn new(environment: &EnvironmentValues) -> Self {
        let environment = environment.clone();

        Self {
            pressed: State::new(false),
            hovered: State::new(false),
            focused: State::new(false),
            enabled: Rc::new(move || {
                !environment.get::<DisabledKey>() && !environment.get::<RedactedKey>()
            }),
        }
    }
}

struct ControlRuntime {
    action: Rc<dyn Fn()>,
    environment: EnvironmentValues,
    options: ControlOptions,
    tree: WeakTreeRef,
    /// The control, once it is made.
    id: Option<ElementId>,
}

/// Runs the action of a control, and then what hears its presses around it.
fn run_press(runtime: &RefCell<ControlRuntime>, press: &PressEvent) {
    let (action, tree, id) = {
        let runtime = runtime.borrow();

        (runtime.action.clone(), runtime.tree.upgrade(), runtime.id)
    };
    // Looked up first, as the action can take the control away.
    let heard = tree
        .zip(id)
        .map(|(tree, id)| tree.press_actions_on(id))
        .unwrap_or_default();

    action();

    for heard in heard {
        heard(press);
    }
}

/// The behaviour of a control that runs an action when it is clicked or activated with the keyboard:
/// the state its style looks at, and what presses and keys do. A disabled control still takes a
/// press, so that it blocks what is behind it.
pub(crate) struct ControlHandler {
    runtime: Rc<RefCell<ControlRuntime>>,
    pressed: State<bool>,
    hovered: State<bool>,
    focused: State<bool>,
    /// The pointer went down on it and has not come up.
    down: bool,
    /// Space went down while it had focus: the action runs when it comes up.
    space_down: bool,
}

/// What a control does besides the usual.
#[derive(Default)]
pub(crate) struct ControlOptions {
    /// The control shows focus by its look, not with a ring.
    pub no_ring: bool,
    /// A key that runs the action as Enter does.
    pub extra_key: Option<Key>,
    /// Told when the pointer enters or leaves, with the control.
    pub on_hover: Option<Rc<dyn Fn(bool, ElementId)>>,
    /// Called instead of the primary action on Cmd/Ctrl+click or middle-click (for example,
    /// opening a link in a new window or tab).
    pub on_modified_click: Option<Rc<dyn Fn(elg_platform::Modifiers)>>,
    /// What closes the control, where it can be closed: a middle click, Delete and Backspace do it.
    pub on_close: Option<Rc<dyn Fn()>>,
    /// The controls inside it take the presses on them and the keys while they have focus, and a screen reader is told
    /// of them. Without it all of the control is one thing.
    pub holds_controls: bool,
    /// In a `Text`, what the control shows flows and wraps with what is written around it.
    pub flows_in_text: bool,
    /// The shape of the pointer over it while it is enabled. What its style gives the views in it does
    /// nothing, as the control has the pointer.
    pub pointer_style: Option<PointerStyle>,
}

impl ControlHandler {
    fn enabled(&self) -> bool {
        let env = self.runtime.borrow().environment.clone();

        untrack(|| !env.get::<DisabledKey>() && !env.get::<RedactedKey>())
    }

    /// What a middle click does: it closes what can be closed, and else is a modified click.
    fn middle_click(&self) -> Option<Rc<dyn Fn(elg_platform::Modifiers)>> {
        let options = &self.runtime.borrow().options;

        match options.on_close.clone() {
            Some(close) => Some(Rc::new(move |_| close())),
            None => options.on_modified_click.clone(),
        }
    }
}

impl EventHandler for ControlHandler {
    fn yields_double_click(&self) -> bool {
        true
    }

    fn pointer(&mut self, event: &PointerEvent, frame: Rect) -> EventResult {
        if event.kind == PointerKind::Cancel {
            self.down = false;
            self.pressed.set(false);

            return EventResult::NONE;
        }

        if event.button == PointerButton::Middle {
            let Some(on_middle) = self.middle_click() else {
                return EventResult::NONE;
            };

            return match event.kind {
                PointerKind::Down => EventResult {
                    consumed: true,
                    cancellable: true,
                    ..EventResult::NONE
                },
                PointerKind::Up => {
                    if contains(frame, event.location) && self.enabled() {
                        on_middle(event.modifiers);
                    }

                    EventResult::consumed()
                }
                _ => EventResult::NONE,
            };
        }

        if event.button != PointerButton::Left {
            return EventResult::NONE;
        }

        match event.kind {
            PointerKind::Down => {
                // A press of the pointer is the press, and not what a held Space began.
                self.space_down = false;

                if !self.enabled() {
                    return EventResult {
                        consumed: true,
                        cancellable: true,
                        ..EventResult::NONE
                    };
                }

                self.down = true;
                self.pressed.set(true);

                EventResult {
                    consumed: true,
                    cancellable: true,
                    ..EventResult::NONE
                }
            }
            PointerKind::Move => {
                // It looks pressed only while the pointer is over it, like native buttons.
                if self.down {
                    self.pressed.set(contains(frame, event.location));
                }

                EventResult {
                    consumed: true,
                    cancellable: true,
                    ..EventResult::NONE
                }
            }
            PointerKind::Up => {
                let fire = self.down && contains(frame, event.location) && self.enabled();

                self.down = false;
                self.pressed.set(false);

                if fire {
                    let modified = event.modifiers.control || event.modifiers.super_key;
                    let on_modified = modified
                        .then(|| self.runtime.borrow().options.on_modified_click.clone())
                        .flatten();

                    if let Some(handler) = on_modified {
                        handler(event.modifiers);
                    } else {
                        run_press(&self.runtime, &event.into());
                    }
                }

                EventResult::consumed()
            }
            PointerKind::Cancel | PointerKind::Hover => EventResult::NONE,
        }
    }

    fn pointer_style(&self, _: Point) -> PointerStyle {
        let style = self.runtime.borrow().options.pointer_style;

        style
            .filter(|_| self.enabled())
            .unwrap_or(PointerStyle::Automatic)
    }

    fn hover(&mut self, inside: bool) -> EventResult {
        self.hovered.set(inside);

        let (on_hover, id) = {
            let runtime = self.runtime.borrow();

            (runtime.options.on_hover.clone(), runtime.id)
        };

        if let (Some(on_hover), Some(id)) = (on_hover, id) {
            on_hover(inside, id);
        }

        EventResult::NONE
    }

    /// Like native buttons: Enter activates on press, and Space looks pressed while held and
    /// activates on release.
    fn key(&mut self, event: &KeyEvent) -> EventResult {
        let (extra_key, holds_controls) = {
            let options = &self.runtime.borrow().options;

            (options.extra_key, options.holds_controls)
        };

        // A key that a control inside it has no use for is not one for this control.
        if holds_controls && !self.focused.peek() {
            return EventResult::NONE;
        }

        if extra_key == Some(event.key) {
            if event.kind == KeyKind::Down && !event.repeat && self.enabled() {
                run_press(&self.runtime, &event.into());
            }

            return EventResult::consumed();
        }

        if matches!(event.key, Key::Delete | Key::Backspace) {
            let on_close = self.runtime.borrow().options.on_close.clone();

            let Some(on_close) = on_close.filter(|_| self.enabled()) else {
                return EventResult::NONE;
            };

            if event.kind == KeyKind::Down && !event.repeat {
                on_close();
            }

            return EventResult::consumed();
        }

        if !matches!(event.key, Key::Space | Key::Enter) || !self.enabled() {
            return EventResult::NONE;
        }

        let down = event.kind == KeyKind::Down;

        if event.key == Key::Enter {
            if down && !event.repeat {
                run_press(&self.runtime, &event.into());
            }

            return EventResult::consumed();
        }

        if down {
            if !event.repeat {
                self.space_down = true;
                self.pressed.set(true);
            }
        } else if std::mem::take(&mut self.space_down) {
            self.pressed.set(false);
            run_press(&self.runtime, &event.into());
        }

        EventResult::consumed()
    }

    fn focusable(&self) -> bool {
        self.enabled()
    }

    fn focus(&mut self, focused: bool) -> EventResult {
        if !focused && std::mem::take(&mut self.space_down) {
            self.pressed.set(false);
        }

        self.focused.set(focused);

        EventResult::NONE
    }

    /// The highlight follows the pointer at once.
    fn hover_delay(&self) -> Option<HoverDelay> {
        Some(HoverDelay::default())
    }
}

/// The element of a control: layout and painting are those of its body, and it is hit over all of
/// its frame, so what is inside never sees the press, unless the control holds controls.
pub(crate) struct ControlElement {
    name: &'static str,
    runtime: Rc<RefCell<ControlRuntime>>,
    binding: EventBinding,
    focus: Option<(crate::events::focus::FocusManager, Ring)>,
    redacted: Option<ShapeStyle>,
    /// Where it is from the corner of its frame, of one that flows in a text: a place on each line that it
    /// is on. Empty: it is all of its frame.
    places: RefCell<Vec<Rect>>,
}

impl ControlElement {
    /// Says on which stretches of the lines of a text it is, from the corner of its frame.
    pub(crate) fn set_places(&self, places: Vec<Rect>) {
        *self.places.borrow_mut() = places;
    }

    fn body(layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        layout.children(id).first().copied()
    }
}

impl ElementKind for ControlElement {
    fn name(&self) -> &'static str {
        self.name
    }

    fn inspect(&self, out: &mut crate::accessibility::inspect::Inspection) {
        out.badges.interactive = true;
        out.property("enabled", if self.binding.enabled { "yes" } else { "no" });
        if self.focus.is_some() {
            out.property("focusable", "yes");
        }
    }

    fn event_binding(&self) -> Option<EventBinding> {
        Some(self.binding.clone())
    }

    fn is_control(&self) -> bool {
        true
    }

    fn flows_in_text(&self) -> bool {
        self.runtime.borrow().options.flows_in_text
    }

    fn accessibility(&self, info: &mut crate::accessibility::AccessibilityInfo) {
        info.role = crate::accessibility::AccessRole::Button;

        // What is inside gives the name; of a control that holds others, those are there themselves too.
        if self.runtime.borrow().options.holds_controls {
            info.covers = true;
        } else {
            info.combine = true;
        }

        info.disabled = !self.binding.enabled;
        info.can_click = !info.disabled;
        info.can_focus = !info.disabled;
    }

    fn accessibility_action(
        &mut self,
        action: &crate::accessibility::AccessibilityAction,
    ) -> Option<Box<dyn FnOnce()>> {
        if action.kind != crate::accessibility::AccessibilityActionKind::Click
            || !self.binding.enabled
        {
            return None;
        }

        let runtime = self.runtime.clone();

        Some(Box::new(move || {
            run_press(&runtime, &PressEvent::by_accessibility());
        }))
    }

    fn wrapped_child(&self, layout: &Layout<'_>, id: ElementId) -> Option<ElementId> {
        Self::body(layout, id)
    }

    fn measure(&mut self, layout: &mut Layout<'_>, id: ElementId, proposal: ProposedSize) -> Size {
        Self::body(layout, id).map_or(Size::default(), |body| {
            layout.size_that_fits(body, proposal)
        })
    }

    fn arrange(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        bounds: Rect,
        proposal: ProposedSize,
    ) {
        if let Some(body) = Self::body(layout, id) {
            layout.place(body, Point::new(bounds.x, bounds.y), proposal);
        }
    }

    fn paint(&mut self, layout: &mut Layout<'_>, id: ElementId, list: &mut DisplayList) {
        if let Some(fill) = &self.redacted {
            let frame = layout.frame_of(id);

            paint_placeholder(frame, fill, control_placeholder_radius(frame), list);

            return;
        }

        let from = list.commands.len();

        if let Some(body) = Self::body(layout, id) {
            layout.paint(body, list);
        }

        if let Some((focus, ring)) = &self.focus
            && focus.ring_on(id)
        {
            let frame = layout.frame_of(id);
            let places = self.places.borrow();

            if places.is_empty() {
                let corners = corners_of(&list.commands[from..], frame);

                ring.paint(focus, id, frame, corners, list);
            }

            for place in places.iter() {
                ring.paint(focus, id, place.translated(frame.x, frame.y), None, list);
            }
        }
    }

    fn hit(
        &mut self,
        layout: &mut Layout<'_>,
        id: ElementId,
        point: Point,
        path: &mut Vec<ElementId>,
    ) -> bool {
        if !contains(layout.frame_of(id), point) {
            return false;
        }

        if self.runtime.borrow().options.holds_controls
            && let Some(body) = Self::body(layout, id)
        {
            layout.hit_test(body, point, path);
        }

        true
    }
}

/// Makes the element of a control, which runs `action` when it is clicked or activated. `body` makes
/// what it looks like from its state, where the environment of the control is current, and is
/// lowered inside it, with the selectable text in it left alone.
pub(crate) fn lower_control(
    context: &LowerContext,
    name: &'static str,
    action: Rc<dyn Fn()>,
    body: impl FnOnce(ControlState) -> View,
) -> ElementId {
    lower_control_with(context, name, action, ControlOptions::default(), body)
}

/// The same, with what else the control does.
pub(crate) fn lower_control_with(
    context: &LowerContext,
    name: &'static str,
    action: Rc<dyn Fn()>,
    options: ControlOptions,
    body: impl FnOnce(ControlState) -> View,
) -> ElementId {
    let environment = context.environment().clone();
    let state = ControlState::new(&environment);
    let body = body(state.clone());

    let no_ring = options.no_ring;
    let runtime = Rc::new(RefCell::new(ControlRuntime {
        action,
        environment: environment.clone(),
        options,
        tree: context.tree().downgrade(),
        id: None,
    }));
    let handler: HandlerRef = Rc::new(RefCell::new(ControlHandler {
        runtime: runtime.clone(),
        pressed: state.pressed,
        hovered: state.hovered,
        focused: state.focused,
        down: false,
        space_down: false,
    }));
    let focus = untrack(|| Ring::focus_of(&environment)).filter(|_| !no_ring);
    let id = context.tree().insert(ControlElement {
        name,
        runtime: runtime.clone(),
        binding: EventBinding {
            handler,
            enabled: true,
            filtered: false,
            environment: environment.clone(),
        },
        focus: focus.map(|focus| (focus, untrack(|| Ring::of(&environment)))),
        redacted: None,
        places: RefCell::default(),
    });

    runtime.borrow_mut().id = Some(id);

    context.bind_as(
        id,
        "enabled",
        Prop::from_environment(|environment| {
            !environment.get::<DisabledKey>() && !environment.get::<RedactedKey>()
        }),
        |element: &mut ControlElement, enabled| {
            element.binding.enabled = enabled;

            Change::None
        },
    );

    context.bind_as(
        id,
        "redacted",
        redaction_prop(),
        |element: &mut ControlElement, redacted| {
            if element.redacted == redacted {
                return Change::None;
            }

            element.redacted = redacted;

            Change::Paint
        },
    );

    context.bind_as(
        id,
        "ring",
        Ring::prop(),
        |element: &mut ControlElement, ring| match &mut element.focus {
            Some((_, current)) if *current != ring => {
                *current = ring;

                Change::Paint
            }
            _ => Change::None,
        },
    );

    crate::view::update::watch_owned_children(context, id);

    let mut inside = environment;

    inside.set::<InControlKey>(true);

    let body = body.lower_owned(&context.with_environment(inside).with_spacer_axis(None));

    context.tree().attach(id, body);

    id
}

/// Updates an existing `ControlElement` in place: swaps its `action`, `options`, and environment
/// while preserving `ControlState` (`pressed`, `hovered`, `focused`) and active press tracking.
pub(crate) fn update_control(
    context: &LowerContext,
    id: ElementId,
    name: &'static str,
    action: Rc<dyn Fn()>,
    options: ControlOptions,
) -> bool {
    let environment = context.environment().clone();
    let new_focus = untrack(|| Ring::focus_of(&environment)).filter(|_| !options.no_ring);

    let updated = context
        .tree()
        .with_kind_mut(id, |element: &mut ControlElement| {
            if element.name != name || element.focus.is_some() != new_focus.is_some() {
                return false;
            }

            {
                let mut runtime = element.runtime.borrow_mut();

                runtime.action = action;
                runtime.environment = environment.clone();
                runtime.options = options;
            }

            element.binding.environment = environment;
            if let (Some((current_focus, _)), Some(next_focus)) = (&mut element.focus, new_focus) {
                *current_focus = next_focus;
            }

            true
        })
        .unwrap_or(false);

    if !updated {
        return false;
    }

    let mut ok = context.rebind::<ControlElement, bool>(
        id,
        "enabled",
        Prop::from_environment(|environment| {
            !environment.get::<DisabledKey>() && !environment.get::<RedactedKey>()
        }),
    );
    ok &= context.rebind::<ControlElement, Option<ShapeStyle>>(id, "redacted", redaction_prop());
    ok &= context.rebind::<ControlElement, Ring>(id, "ring", Ring::prop());

    ok
}

/// What can stand for the value that a toggle or a check box changes: a binding, or a state.
pub trait IntoBinding<T: 'static> {
    fn into_binding(self) -> Binding<T>;
}

impl<T: 'static> IntoBinding<T> for Binding<T> {
    fn into_binding(self) -> Binding<T> {
        self
    }
}

impl<T: Clone + PartialEq + 'static> IntoBinding<T> for State<T> {
    fn into_binding(self) -> Binding<T> {
        self.binding()
    }
}

/// A computed value is a binding that ignores writes.
impl<T: Clone + 'static> IntoBinding<T> for Computed<T> {
    fn into_binding(self) -> Binding<T> {
        Binding::read_only(move || self.get())
    }
}

/// A closure is a binding that ignores writes: `Toggle("On", move || count.get() > 0)`.
impl<T: 'static, F: Fn() -> T + 'static> IntoBinding<T> for F {
    fn into_binding(self) -> Binding<T> {
        Binding::read_only(self)
    }
}

/// A length token as it is where the control is made.
pub(crate) fn length_here(name: &str) -> f32 {
    let tokens = Environment::<TokensKey>::new().get();

    tokens.length(name, Environment::<ColorSchemeKey>::new().get())
}

/// A shadow token as it is where the control is made.
pub(crate) fn shadow_here(name: &str) -> Shadow {
    let tokens = Environment::<TokensKey>::new().get();
    let token = tokens.shadow(name, Environment::<ColorSchemeKey>::new().get());

    Shadow {
        color: token.color.with_opacity(token.opacity),
        radius: token.blur,
        x: token.x,
        y: token.y,
        spread: 0.0,
    }
}

/// The colour of the label of a control: the primary one, and the tertiary while it is disabled.
pub(crate) fn label_color(state: &ControlState) -> Prop<Color> {
    enabled_foreground(state.enabled.clone())
}

/// Primary theme foreground while `enabled()` is true, tertiary while disabled.
pub(crate) fn enabled_foreground(enabled: Rc<dyn Fn() -> bool>) -> Prop<Color> {
    Prop::from_environment(move |environment| {
        environment.color(if enabled() {
            ThemeColor::Primary
        } else {
            ThemeColor::Tertiary
        })
    })
}

/// Pointing-hand cursor while `enabled()` is true, automatic cursor while disabled.
pub(crate) fn enabled_cursor(enabled: Rc<dyn Fn() -> bool>) -> Prop<PointerStyle> {
    Prop::from_fn(move || {
        if enabled() {
            PointerStyle::Pointer
        } else {
            PointerStyle::Automatic
        }
    })
}

/// Shared motion configuration for toggle/checkbox-style controls: default smooth spring, custom
/// animation, or instant.
#[derive(Clone, Default)]
pub(crate) enum ControlMotion {
    #[default]
    Smooth,
    Animated(Animation),
    Instant,
}

impl ControlMotion {
    /// Resolves this motion into an optional [`Animation`], using `Animation::smooth(default_secs)`
    /// for [`Self::Smooth`].
    pub(crate) fn resolve(&self, default_secs: f64) -> Option<Animation> {
        match self {
            Self::Smooth => Some(Animation::smooth(default_secs)),
            Self::Animated(animation) => Some(animation.clone()),
            Self::Instant => None,
        }
    }
}

/// Maps a typed selection `Binding<T>` and a list of values `Vec<T>` onto tracked index-based
/// read/write closures for [`Picker`](crate::Picker).
#[derive(Clone)]
pub(crate) struct IndexedSelection {
    selected: Rc<dyn Fn() -> Option<usize>>,
    select: Rc<dyn Fn(usize)>,
    len: Rc<dyn Fn() -> usize>,
}

impl IndexedSelection {
    pub(crate) fn new<T: PartialEq + Clone + 'static>(
        selection: Binding<T>,
        values: Vec<T>,
    ) -> Self {
        let len = values.len();
        let values = Rc::new(values);
        let selected: Rc<dyn Fn() -> Option<usize>> = {
            let values = values.clone();

            Rc::new(move || {
                let current = selection.get();

                values.iter().position(|value| *value == current)
            })
        };
        let select: Rc<dyn Fn(usize)> = Rc::new(move |index| {
            if let Some(value) = values.get(index) {
                selection.set(value.clone());
            }
        });

        Self {
            selected,
            select,
            len: Rc::new(move || len),
        }
    }

    pub(crate) fn selected(&self) -> Option<usize> {
        (self.selected)()
    }

    pub(crate) fn select(&self, index: usize) {
        (self.select)(index);
    }

    pub(crate) fn len(&self) -> usize {
        (self.len)()
    }
}

/// Reactive wrapper around [`IndexedSelection`] created inside `lower` so that
/// [`Picker`](crate::Picker) can swap its selection binding and option values in place without
/// rebuilding its style body.
#[derive(Clone)]
pub(crate) struct LiveIndexedSelection {
    inner: Rc<RefCell<IndexedSelection>>,
    version: State<u64>,
}

impl LiveIndexedSelection {
    pub(crate) fn new(initial: IndexedSelection) -> Self {
        Self {
            inner: Rc::new(RefCell::new(initial)),
            version: State::new(0),
        }
    }

    pub(crate) fn as_selection(&self) -> IndexedSelection {
        let inner_read = self.inner.clone();
        let inner_write = self.inner.clone();
        let inner_len = self.inner.clone();
        let version = self.version;

        IndexedSelection {
            selected: Rc::new(move || {
                version.get();

                let current = inner_read.borrow().clone();

                current.selected()
            }),
            select: Rc::new(move |index| {
                let current = inner_write.borrow().clone();

                current.select(index);
            }),
            len: Rc::new(move || inner_len.borrow().len()),
        }
    }

    pub(crate) fn update(&self, next: IndexedSelection) {
        *self.inner.borrow_mut() = next;
        self.version.set(self.version.peek() + 1);
    }
}
