//! Popups, which are windows of their own made for content that floats: what a window's views ask
//! for, and what the run keeps of each popup it made.

use crate::window::WindowState;
use elg_geometry::Rect;
use elg_platform::WindowId;
use elg_ui::{FloatingDismiss, FloatingPlacement, PopupHost, PopupRequest};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// What a view asked of the host of popups, until the run does it.
pub(crate) enum PopupOp {
    Open {
        popup: u64,
        request: Box<PopupRequest>,
    },
    Close(u64),
    Move(u64, Rect),
    CloseMenus(i32),
}

/// What the views of one window asked for popups, which belongs to the UI thread.
#[derive(Default)]
pub(crate) struct PopupRequests {
    ops: RefCell<Vec<PopupOp>>,
    next: Cell<u64>,
    /// Whether windows can be made for popups: where not, the views draw what floats themselves.
    supported: Cell<bool>,
}

impl PopupRequests {
    pub fn set_supported(&self, supported: bool) {
        self.supported.set(supported);
    }

    pub fn supported(&self) -> bool {
        self.supported.get()
    }

    pub fn take(&self) -> Vec<PopupOp> {
        std::mem::take(&mut *self.ops.borrow_mut())
    }

    pub fn is_empty(&self) -> bool {
        self.ops.borrow().is_empty()
    }
}

/// The host of the popups of one window, as its views see it.
pub(crate) struct WindowPopups(pub Weak<WindowState>);

impl PopupHost for WindowPopups {
    fn open(&self, request: PopupRequest) -> u64 {
        let Some(state) = self.0.upgrade() else {
            return 0;
        };
        let popup = state.popups.next.get() + 1;

        state.popups.next.set(popup);
        state.popups.ops.borrow_mut().push(PopupOp::Open {
            popup,
            request: Box::new(request),
        });

        popup
    }

    fn close(&self, popup: u64) {
        if let Some(state) = self.0.upgrade() {
            state.popups.ops.borrow_mut().push(PopupOp::Close(popup));
        }
    }

    fn close_menus(&self, from_level: i32) {
        if let Some(state) = self.0.upgrade() {
            state
                .popups
                .ops
                .borrow_mut()
                .push(PopupOp::CloseMenus(from_level));
        }
    }

    fn move_to(&self, popup: u64, anchor: Rect) {
        if let Some(state) = self.0.upgrade() {
            state
                .popups
                .ops
                .borrow_mut()
                .push(PopupOp::Move(popup, anchor));
        }
    }
}

/// What a popup window is, besides a window.
pub(crate) struct PopupLive {
    /// What was shown next in the parent's layer had this name: a sheet from it on is in front of the popup.
    pub since: u64,
    /// A sheet is open in front of it, so that nothing that the user does is for it.
    pub covered: bool,
    pub shown_in: ShownIn,
    /// What it draws, in its own points, and the sheet that this is under, while its parent shows it.
    pub drawn: Vec<elg_render::display::Command>,
    pub under: Option<u64>,
    /// The window whose views asked for it, which the popup is placed relative to.
    pub parent: WindowId,
    /// The name that the parent's views know it by.
    pub popup: u64,
    pub anchor: Rect,
    pub placement: FloatingPlacement,
    pub dismiss: FloatingDismiss,
    /// A tooltip, which goes when the app loses the focus whatever its dismissal says.
    pub tooltip: bool,
    /// A menu, which is modal: it is given the keys, and closes with the others of its kind.
    pub menu: bool,
    /// How deep it is among menus.
    pub level: i32,
    /// What the user closing it does to the views that asked.
    pub on_close: Rc<dyn Fn()>,
    /// Where it was last put, `(x, y, width, height)` in the logical points of the parent.
    pub frame: (f32, f32, f32, f32),
    /// The anchor or the size changed since it was last put.
    pub stale: bool,
}

/// Which window shows a popup: its own, or its parent while a sheet is in front of it there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ShownIn {
    Own,
    /// Its parent shows it, and its own window still does: until the time, on the clock of `seconds_now`, if the frame
    /// with that sequence, the first of its parent that has it, is drawn by then. None before that is posted.
    Joining(Option<(u64, f64)>),
    Parent,
    /// Its own window shows it again, and its parent still does, until then.
    Parting(f64),
}

impl PopupLive {
    /// Whether what it draws goes to its parent, and not to its own window.
    pub fn draws_in_parent(&self) -> bool {
        matches!(self.shown_in, ShownIn::Joining(_) | ShownIn::Parent)
    }

    /// When it is to be looked at whether one of the two windows that show it can stop.
    pub fn due(&self) -> Option<f64> {
        match self.shown_in {
            ShownIn::Joining(first) => first.map(|(_, due)| due),
            ShownIn::Parting(due) => Some(due),
            ShownIn::Own | ShownIn::Parent => None,
        }
    }
}

/// The room around the panel of a popup that its window holds, for what is drawn around it, such as
/// a shadow, which cannot be drawn outside the window.
pub(crate) const POPUP_MARGIN: f32 = 14.0;
