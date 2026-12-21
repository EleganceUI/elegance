//! A window's tree for the screen readers of a page: elements with ARIA roles (`aria`) over the canvas, one for each
//! node, at its place, which a screen reader reads and moves through as it does a page's.
//!
//! A page cannot tell that a screen reader runs, and the tree costs the app something to keep, so it is not made
//! until it is asked for: a button that is not seen but that comes first, "Turn on accessibility", which a screen
//! reader finds, asks the app for it (`Event::AccessibilityRequested`). A screen reader's click on an element is a
//! click on its node (`Event::AccessRequested`). The keyboard stays with the canvas, so where the focus goes is said
//! in a live region.

use super::aria::{aria_attributes, aria_role, element_text, focus_announcement};
use super::dom::{self, js_error};
use super::listen::Listener;
use super::shared::Shared;
use crate::{
    AccessNode, AccessSnapshot, AccessibilityAction, AccessibilityActionKind, Event, WindowId,
};
use elg_core::{Error, ErrorKind};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlCanvasElement, HtmlElement, MouseEvent};

/// Seen by screen readers and nothing else.
const UNSEEN: &str = "position:fixed;left:0;top:0;width:1px;height:1px;margin:-1px;padding:0;border:0;\
    overflow:hidden;clip-path:inset(50%);white-space:nowrap;";
/// Over the canvas, at its place, and in the way of nothing.
const ROOT_STYLE: &str =
    "position:fixed;margin:0;padding:0;border:0;pointer-events:none;opacity:0;overflow:hidden;";
const NODE_STYLE: &str = "position:absolute;margin:0;padding:0;border:0;overflow:hidden;";
const ID: &str = "data-access-id";

pub(super) struct PageAccess {
    id: WindowId,
    shared: Rc<Shared>,
    canvas: HtmlCanvasElement,
    _button_click: Listener,
    mirror: RefCell<Option<Mirror>>,
}

/// The elements of the tree, made with the first.
struct Mirror {
    root: HtmlElement,
    live: HtmlElement,
    /// The element of each node that is shown, and the node and the corner of its parent as they were given last.
    elements: HashMap<u64, Shown>,
    focus: u64,
    _click: Listener,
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
    /// Puts the button that turns the tree on before the canvas of the window `id`.
    pub(super) fn make(
        id: WindowId,
        canvas: &HtmlCanvasElement,
        shared: Rc<Shared>,
    ) -> Result<Self, Error> {
        let button = element("button", UNSEEN)?;
        let parent = canvas
            .parent_node()
            .ok_or_else(|| Error::new(ErrorKind::Platform, "the canvas is not in the page"))?;

        button.set_text_content(Some("Turn on accessibility"));
        parent
            .insert_before(&button, Some(canvas))
            .map_err(|error| {
                js_error(
                    "the button for screen readers was not put in the page",
                    error,
                )
            })?;

        let asks = shared.clone();
        let click = Listener::new(button.as_ref(), "click", true, move |event: MouseEvent| {
            asks.push(Event::AccessibilityRequested(id));

            if let Some(button) = event
                .target()
                .and_then(|target| target.dyn_into::<Element>().ok())
            {
                button.remove();
            }
        })?;

        Ok(Self {
            id,
            shared,
            canvas: canvas.clone(),
            _button_click: click,
            mirror: RefCell::new(None),
        })
    }

    /// Makes the elements of the tree that was asked for, and the region that says where the focus is.
    fn make_mirror(&self) -> Result<Mirror, Error> {
        let root = element("div", ROOT_STYLE)?;
        let live = element("div", UNSEEN)?;
        let parent = self
            .canvas
            .parent_node()
            .ok_or_else(|| Error::new(ErrorKind::Platform, "the canvas is not in the page"))?;

        let _ = live.set_attribute("aria-live", "polite");
        let _ = root.set_attribute("role", "group");

        for made in [&root, &live] {
            parent.append_child(made).map_err(|error| {
                js_error("the tree for screen readers was not put in the page", error)
            })?;
        }

        let (id, shared) = (self.id, self.shared.clone());
        let click = Listener::new(root.as_ref(), "click", true, move |event: MouseEvent| {
            let node = event
                .target()
                .and_then(|target| target.dyn_into::<Element>().ok())
                .and_then(|target| target.closest(&format!("[{ID}]")).ok().flatten())
                .and_then(|target| target.get_attribute(ID))
                .and_then(|id| id.parse().ok());

            if let Some(target) = node {
                shared.push(Event::AccessRequested {
                    window: id,
                    target,
                    action: AccessibilityAction::new(AccessibilityActionKind::Click),
                });
            }
        })?;

        Ok(Mirror {
            root,
            live,
            elements: HashMap::new(),
            focus: AccessSnapshot::ROOT,
            _click: click,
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

        if let Some(window) = tree
            .nodes
            .iter()
            .find(|node| node.id == AccessSnapshot::ROOT)
        {
            let _ = self.root.set_attribute("aria-label", &window.info.label);
        }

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
        self.tell_focus(tree);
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

        let Ok(made) = element("div", NODE_STYLE) else {
            return;
        };
        let (element, was) = self.elements.remove(&node.id).map_or_else(
            || {
                let _ = made.set_attribute(ID, &node.id.to_string());

                (made, None)
            },
            |shown| (shown.element, Some(shown.node)),
        );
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

        match aria_role(info.role) {
            Some(role) => {
                let _ = element.set_attribute("role", role);
            }
            None => {
                let _ = element.remove_attribute("role");
            }
        }

        for (name, value) in &attributes {
            let _ = element.set_attribute(name, value);
        }

        // The text of one that has elements inside would take their place; `order` puts them back.
        let leaf = !node.children.iter().any(|child| shown.contains_key(child));
        let text = element_text(info);

        if leaf {
            element.set_text_content(Some(text));
        } else if was.is_some_and(|was| !element_text(&was.info).is_empty()) {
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

    /// Says what has the focus, when it moved.
    fn tell_focus(&mut self, tree: &AccessSnapshot) {
        if tree.focus == self.focus {
            return;
        }

        self.focus = tree.focus;

        if let Some(said) = focus_announcement(tree) {
            self.live.set_text_content(Some(&said));
        }
    }
}

impl Drop for PageAccess {
    fn drop(&mut self) {
        if let Some(mirror) = self.mirror.borrow_mut().take() {
            mirror.root.remove();
            mirror.live.remove();
        }
    }
}
