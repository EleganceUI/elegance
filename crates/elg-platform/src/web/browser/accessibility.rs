//! A window's tree for the screen readers of a page: elements with ARIA roles (`aria`) over the canvas, one for each
//! node, at its place, which a screen reader reads and moves through as it does a page's.
//!
//! A page cannot tell that a screen reader runs, so the tree is always there: the window asks the app for it as it is
//! made (`Event::AccessibilityRequested`), and the app keeps it up to date as it does for a screen reader of a desktop,
//! no more often than its interval, and only the elements of nodes that changed are touched: an element, or its text,
//! that was made again would lose a screen reader's place in it. A screen reader's click on an element is a click on
//! its node (`Event::AccessRequested`).
//!
//! The focus of the page is the app's: the element of the node that has the app's focus has the page's (where the
//! page has the keyboard), so that a screen reader that follows the focus is where the app is, and one that moves the
//! focus to an element moves the app's there. A node that takes text gives the focus to the window's text field
//! instead, named for it. A focus that no element can take is said in a live region.

use super::dom::{self, js_error};
use super::listen::Listener;
use super::shared::Shared;
use crate::web::aria::{
    aria_attributes, aria_element_id, aria_role, element_text, field_attributes,
    focus_announcement, live_mount_announcements, takes_text,
};
use crate::{
    AccessNode, AccessSnapshot, AccessibilityAction, AccessibilityActionKind, Event, WindowId,
};
use elg_core::{Error, ErrorKind};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::{Element, FocusEvent, FocusOptions, HtmlCanvasElement, HtmlElement, MouseEvent};

/// Seen by screen readers and nothing else.
const UNSEEN: &str = "position:fixed;left:0;top:0;width:1px;height:1px;margin:-1px;padding:0;border:0;\
    overflow:hidden;clip-path:inset(50%);white-space:nowrap;";
/// Over the canvas, at its place, and in the way of nothing. It draws nothing because its text is transparent, and not
/// because it is: an element of `opacity: 0` is invisible to the browser's accessibility, and VoiceOver passes over the
/// text of invisible elements (it read only the controls).
const ROOT_STYLE: &str = "position:fixed;margin:0;padding:0;border:0;pointer-events:none;overflow:hidden;\
    color:transparent;background:transparent;user-select:none;-webkit-user-select:none;caret-color:transparent;";
const NODE_STYLE: &str =
    "position:absolute;margin:0;padding:0;border:0;overflow:hidden;outline:none;";
const ID: &str = "data-access-id";
/// Marks the root of the tree, with the id of the window: what is in it has the window's keyboard.
pub(super) const ROOT: &str = "data-access-root";

pub(super) struct PageAccess {
    id: WindowId,
    shared: Rc<Shared>,
    canvas: HtmlCanvasElement,
    /// The window's text field, which has the focus for a node that takes text.
    field: HtmlElement,
    mirror: RefCell<Option<Mirror>>,
}

/// The elements of the tree, made with the first.
struct Mirror {
    root: HtmlElement,
    live: HtmlElement,
    live_polite: HtmlElement,
    live_assertive: HtmlElement,
    /// The element of each node that is shown, and the node and the corner of its parent as they were given last.
    elements: HashMap<u64, Shown>,
    /// The last tree given, used to announce newly mounted live regions without moving focus.
    previous: Option<AccessSnapshot>,
    field: HtmlElement,
    /// The node that has the focus, as the tree said last or as an element took it.
    focus: Rc<Cell<u64>>,
    _click: Listener,
    _focus_in: Listener,
}

struct Shown {
    element: HtmlElement,
    node: AccessNode,
    origin: (f32, f32),
}

fn element(tag: &str, style: &str) -> Result<HtmlElement, Error> {
    let made: HtmlElement = dom::document()?
        .create_element(tag)
        .map_err(|error| js_error("an element for screen readers was not made", error))?
        .dyn_into()
        .map_err(|_| Error::new(ErrorKind::Platform, "an element is not an HTML element"))?;

    made.style().set_css_text(style);

    Ok(made)
}

impl PageAccess {
    /// The tree of the window `id`, which the app is asked for at once: the next turn gives it.
    pub(super) fn make(
        id: WindowId,
        canvas: &HtmlCanvasElement,
        field: &HtmlElement,
        shared: Rc<Shared>,
    ) -> Self {
        shared.push(Event::AccessibilityRequested(id));

        Self {
            id,
            shared,
            canvas: canvas.clone(),
            field: field.clone(),
            mirror: RefCell::new(None),
        }
    }

    /// Makes the elements of the tree that was asked for, and the regions that announce focus and live updates.
    fn make_mirror(&self) -> Result<Mirror, Error> {
        let root = element("div", ROOT_STYLE)?;
        let live = element("div", UNSEEN)?;
        let live_polite = element("div", UNSEEN)?;
        let live_assertive = element("div", UNSEEN)?;
        let parent = self
            .canvas
            .parent_node()
            .ok_or_else(|| Error::new(ErrorKind::Platform, "the canvas is not in the page"))?;

        let _ = live.set_attribute("aria-live", "polite");
        let _ = live_polite.set_attribute("aria-live", "polite");
        let _ = live_polite.set_attribute("aria-atomic", "true");
        let _ = live_assertive.set_attribute("aria-live", "assertive");
        let _ = live_assertive.set_attribute("aria-atomic", "true");
        let _ = root.set_attribute(ROOT, &self.id.0.to_string());

        let (id, shared) = (self.id, self.shared.clone());
        let click = Listener::new(root.as_ref(), "click", true, move |event: MouseEvent| {
            if let Some(target) = node_of(event.target()) {
                shared.push(Event::AccessRequested {
                    window: id,
                    target,
                    action: AccessibilityAction::new(AccessibilityActionKind::Click),
                });
            }
        })?;

        // A screen reader that moves the focus to an element moves the app's to its node.
        let focus = Rc::new(Cell::new(AccessSnapshot::ROOT));
        let (shared, focused) = (self.shared.clone(), focus.clone());
        let focus_in = Listener::new(root.as_ref(), "focusin", true, move |event: FocusEvent| {
            let Some(target) = node_of(event.target()) else {
                return;
            };

            if focused.replace(target) != target {
                shared.push(Event::AccessRequested {
                    window: id,
                    target,
                    action: AccessibilityAction::new(AccessibilityActionKind::Focus),
                });
            }
        })?;

        parent.append_child(&root).map_err(|error| {
            js_error("the tree for screen readers was not put in the page", error)
        })?;

        for region in [&live, &live_polite, &live_assertive] {
            if let Err(error) = parent.append_child(region) {
                root.remove();
                live.remove();
                live_polite.remove();
                live_assertive.remove();

                return Err(js_error(
                    "the tree for screen readers was not put in the page",
                    error,
                ));
            }
        }

        Ok(Mirror {
            root,
            live,
            live_polite,
            live_assertive,
            elements: HashMap::new(),
            previous: None,
            field: self.field.clone(),
            focus,
            _click: click,
            _focus_in: focus_in,
        })
    }

    /// Brings the elements in line with `tree`.
    pub(super) fn update(&self, tree: &AccessSnapshot) {
        let mut mirror = self.mirror.borrow_mut();

        if mirror.is_none() {
            *mirror = self.make_mirror().ok();
        }

        let Some(mirror) = mirror.as_mut() else {
            return;
        };
        let rect = self.canvas.get_bounding_client_rect();
        let style = mirror.root.style();

        for (name, value) in [
            ("left", rect.left()),
            ("top", rect.top()),
            ("width", rect.width()),
            ("height", rect.height()),
        ] {
            let _ = style.set_property(name, &format!("{value}px"));
        }

        mirror.update(tree);
    }
}

/// Gives `element` the attribute `name` with `value`, or takes it away for none, where that is a change: a browser
/// makes the accessible object of an element again when its role is set, the same or not, and a screen reader on it
/// loses its place.
fn set_attribute(element: &HtmlElement, name: &str, value: Option<&str>) {
    let now = element.get_attribute(name);

    match value {
        Some(value) if now.as_deref() != Some(value) => {
            let _ = element.set_attribute(name, value);
        }
        None if now.is_some() => {
            let _ = element.remove_attribute(name);
        }
        _ => {}
    }
}

/// The node of the element `target` is in.
fn node_of(target: Option<web_sys::EventTarget>) -> Option<u64> {
    target
        .and_then(|target| target.dyn_into::<Element>().ok())
        .and_then(|target| target.closest(&format!("[{ID}]")).ok().flatten())
        .and_then(|target| target.get_attribute(ID))
        .and_then(|id| id.parse().ok())
}

/// The nodes of `tree` that are shown, with the parent of each: not one that is hidden or inside one, nor inside one
/// whose content gives it its name.
fn shown_nodes(tree: &AccessSnapshot) -> HashMap<u64, u64> {
    let nodes: HashMap<u64, &AccessNode> = tree.nodes.iter().map(|node| (node.id, node)).collect();
    let mut shown = HashMap::new();
    let mut waiting = vec![AccessSnapshot::ROOT];

    while let Some(id) = waiting.pop() {
        let Some(node) = nodes.get(&id) else {
            continue;
        };

        if node.info.combine && id != AccessSnapshot::ROOT {
            continue;
        }

        for child in &node.children {
            if nodes.get(child).is_some_and(|child| !child.info.hidden)
                && !shown.contains_key(child)
            {
                shown.insert(*child, id);
                waiting.push(*child);
            }
        }
    }

    shown
}

impl Mirror {
    fn update(&mut self, tree: &AccessSnapshot) {
        let shown = shown_nodes(tree);
        let bounds: HashMap<u64, _> = tree
            .nodes
            .iter()
            .map(|node| (node.id, node.bounds))
            .collect();

        // Those that are gone, then each that is shown, as it is now.
        let gone: Vec<u64> = self
            .elements
            .keys()
            .filter(|id| !shown.contains_key(id))
            .copied()
            .collect();

        for id in gone {
            if let Some(shown) = self.elements.remove(&id) {
                shown.element.remove();
            }
        }

        for node in tree
            .nodes
            .iter()
            .filter(|node| shown.contains_key(&node.id))
        {
            let origin = shown
                .get(&node.id)
                .and_then(|parent| bounds.get(parent))
                .map_or((0.0, 0.0), |parent| (parent.x, parent.y));

            self.show(node, origin, &shown);
        }

        self.order(tree, &shown);
        self.tell_live(tree);
        self.tell_focus(tree);
    }

    /// Announces live regions that newly appeared or updated outside DOM text content, without
    /// touching focus or the focus announcer.
    fn tell_live(&mut self, tree: &AccessSnapshot) {
        if let Some(previous) = &self.previous {
            let (polite, assertive) = live_mount_announcements(previous, tree);

            if let Some(said) = polite {
                announce_live(&self.live_polite, &said);
            }

            if let Some(said) = assertive {
                announce_live(&self.live_assertive, &said);
            }
        }

        self.previous = Some(tree.clone());
    }

    /// Makes or changes the element of `node`, placed from `origin`, the corner of its parent.
    fn show(&mut self, node: &AccessNode, origin: (f32, f32), shown: &HashMap<u64, u64>) {
        if self
            .elements
            .get(&node.id)
            .is_some_and(|shown| shown.node == *node && shown.origin == origin)
        {
            return;
        }

        let (element, was) = match self.elements.remove(&node.id) {
            Some(shown) => (shown.element, Some(shown.node)),
            None => {
                let Ok(made) = element("div", NODE_STYLE) else {
                    return;
                };
                let _ = made.set_attribute("id", &aria_element_id(node.id));
                let _ = made.set_attribute(ID, &node.id.to_string());

                (made, None)
            }
        };
        let info = &node.info;
        let attributes = aria_attributes(info);
        let names: HashSet<&str> = attributes.iter().map(|(name, _)| *name).collect();

        // What it said before and does not now.
        if let Some(was) = &was {
            for (name, _) in aria_attributes(&was.info) {
                if !names.contains(name) {
                    let _ = element.remove_attribute(name);
                }
            }
        }

        set_attribute(
            &element,
            "role",
            aria_role(info.role, !info.label.is_empty()),
        );

        for (name, value) in &attributes {
            set_attribute(&element, name, Some(value));
        }

        set_attribute(&element, "tabindex", info.can_focus.then_some("-1"));

        // The text of one that has elements inside would take their place; `order` puts them back. A text that is the
        // same is left: one made again would lose a screen reader's place in it.
        let leaf = !node.children.iter().any(|child| shown.contains_key(child));
        let text = element_text(info);

        if leaf && element.text_content().as_deref() != Some(text) {
            element.set_text_content(Some(text));
        } else if !leaf && was.is_some_and(|was| !element_text(&was.info).is_empty()) {
            element.set_text_content(None);
        }

        let style = element.style();
        let place = [
            ("left", node.bounds.x - origin.0),
            ("top", node.bounds.y - origin.1),
            ("width", node.bounds.width),
            ("height", node.bounds.height),
        ];

        for (name, value) in place {
            let value = if value.is_finite() { value } else { 0.0 };
            let _ = style.set_property(name, &format!("{value}px"));
        }

        let node = node.clone();

        self.elements.insert(
            node.id,
            Shown {
                element,
                node,
                origin,
            },
        );
    }

    /// Puts the elements of each node's shown children in it, in their order.
    fn order(&self, tree: &AccessSnapshot, shown: &HashMap<u64, u64>) {
        for node in &tree.nodes {
            let parent: &HtmlElement = if node.id == AccessSnapshot::ROOT {
                &self.root
            } else if let Some(shown) = self.elements.get(&node.id) {
                &shown.element
            } else {
                continue;
            };
            let children = node.children.iter().filter_map(|child| {
                shown
                    .contains_key(child)
                    .then(|| self.elements.get(child))
                    .flatten()
            });

            for (index, child) in children.map(|shown| &shown.element).enumerate() {
                let at = parent.children().item(index as u32);
                let child_node: &web_sys::Node = child.as_ref();

                if at.as_ref().map(AsRef::<web_sys::Node>::as_ref) != Some(child_node) {
                    let _ = parent.insert_before(child, at.as_ref().map(AsRef::as_ref));
                }
            }
        }
    }

    /// Gives the focus of the page to the node that has the app's, when it moved, and keeps the
    /// hidden text field's ARIA attributes (including `aria-activedescendant`) in sync while a
    /// text node holds focus.
    fn tell_focus(&mut self, tree: &AccessSnapshot) {
        let focus_changed = self.focus.replace(tree.focus) != tree.focus;
        let node = tree.nodes.iter().find(|node| node.id == tree.focus);

        // The window gives the field the keyboard as the app asks for text. Keep its attributes
        // updated even when `tree.focus` stays on the same field (for example, as the active row
        // of a field-driven list changes).
        if let Some(node) = node.filter(|node| takes_text(node.info.role)) {
            let attributes = field_attributes(&node.info);
            let mut active = None;

            for (name, value) in &attributes {
                if *name == "aria-activedescendant" {
                    active = Some(value.as_str());
                } else {
                    set_attribute(&self.field, name, Some(value));
                }
            }

            set_attribute(&self.field, "aria-activedescendant", active);

            return;
        }

        set_attribute(&self.field, "aria-activedescendant", None);

        if !focus_changed {
            return;
        }

        if !self.keyboard_in_page() {
            return;
        }

        if let Some(shown) = self.elements.get(&tree.focus) {
            let options = FocusOptions::new();

            options.set_prevent_scroll(true);
            let _ = shown.element.focus_with_options(&options);
            return;
        }

        if tree.focus == AccessSnapshot::ROOT {
            self.let_go_of_focus();
        } else if let Some(said) = focus_announcement(tree) {
            self.live.set_text_content(Some(&said));
        }
    }

    /// Whether the keyboard is the window's: in the page, nothing but the page, the window's text field or an element
    /// of the tree has it.
    fn keyboard_in_page(&self) -> bool {
        let Some(active) = dom::document()
            .ok()
            .and_then(|document| document.active_element())
        else {
            return true;
        };
        let active_node: &web_sys::Node = active.as_ref();
        let field: &web_sys::Node = self.field.as_ref();

        active.tag_name().eq_ignore_ascii_case("body")
            || active.tag_name().eq_ignore_ascii_case("html")
            || active_node == field
            || self.root.contains(Some(active_node))
    }

    /// The element of the tree that has the focus gives it back to the page.
    fn let_go_of_focus(&self) {
        let active = dom::document()
            .ok()
            .and_then(|document| document.active_element());

        if let Some(active) = active
            && self.root.contains(Some(active.as_ref()))
            && let Ok(active) = active.dyn_into::<HtmlElement>()
        {
            let _ = active.blur();
        }
    }
}

impl Drop for PageAccess {
    fn drop(&mut self) {
        if let Some(mirror) = self.mirror.borrow_mut().take() {
            mirror.root.remove();
            mirror.live.remove();
            mirror.live_polite.remove();
            mirror.live_assertive.remove();
        }
    }
}

fn announce_live(element: &HtmlElement, said: &str) {
    if element.text_content().as_deref() == Some(said) {
        element.set_text_content(Some(""));
    }

    element.set_text_content(Some(said));
}
