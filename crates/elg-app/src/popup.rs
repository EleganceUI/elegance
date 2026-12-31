//! Popups, which are windows of their own made for content that floats: what a window's views ask
//! for, and what the run keeps of each popup it made.

use crate::window::WindowState;
use elg_geometry::{Point, Rect};
use elg_platform::WindowId;
use elg_reactive::Scope;
use elg_render::display::Command;
use elg_ui::{
    FloatingDismiss, FloatingPlacement, FloatingSide, Inlay, PopupExit, PopupHost, PopupRequest,
};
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
    /// What it draws, and the sheet that this is under, while its parent shows it.
    pub drawn: Drawn,
    pub under: Option<u64>,
    /// The window whose views asked for it, which the popup is placed relative to.
    pub parent: WindowId,
    /// The name that the parent's views know it by.
    pub popup: u64,
    pub anchor: Rect,
    pub placement: FloatingPlacement,
    /// The side of the anchor that it is on since it opened.
    pub side: FloatingSide,
    pub dismiss: FloatingDismiss,
    /// Keys and text are for the window near it, also when a press outside closes it.
    pub leaves_keys: bool,
    /// A tooltip, which goes when the app loses the focus whatever its dismissal says.
    pub tooltip: bool,
    /// A menu, which is modal: it is given the keys, and closes with the others of its kind.
    pub menu: bool,
    /// How deep it is among menus.
    pub level: i32,
    /// What the user closing it does to the views that asked.
    pub on_close: Rc<dyn Fn()>,
    /// How its content goes when it closes.
    pub exit: PopupExit,
    /// It is closed, and stays until its content has gone. Nothing that the user does is for it.
    pub leaving: bool,
    /// Owns what its content was made with, and ends after the views that read that.
    pub scope: Option<Scope>,
    /// Where it was last put, `(x, y, width, height)` in the logical points of the parent.
    pub frame: (f32, f32, f32, f32),
    /// The anchor or the size changed since it was last put.
    pub stale: bool,
    /// The pointer is in the room around the panel, and what it does was last given to the window behind.
    pub gave_behind: bool,
    /// A button went down in the window of the popup, and whether that was given to the window behind.
    pub press_behind: Option<bool>,
}

/// What a popup draws while its parent shows it. A sheet that comes or goes has the parent draw many frames in which
/// nothing of the popup changes: what they show of it is made once.
#[derive(Default)]
pub(crate) struct Drawn {
    /// In the points of the popup.
    commands: Vec<Command>,
    /// What the parent shows of that, and where it has the corner of the popup.
    shown: Option<(Point, Inlay)>,
}

impl Drawn {
    pub fn new(commands: Vec<Command>) -> Self {
        Self {
            commands,
            shown: None,
        }
    }

    /// What the parent draws under the sheet `under`, with the corner of the popup at `origin`.
    pub fn inlay(&mut self, under: Option<u64>, origin: Point) -> Inlay {
        match &mut self.shown {
            Some((at, shown)) if *at == origin => {
                shown.under = under;

                shown.clone()
            }
            _ => {
                let shown = Inlay::new(under, self.commands.clone(), origin);

                self.shown = Some((origin, shown.clone()));

                shown
            }
        }
    }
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
    /// It is given what is typed for as long as it is open, whatever has focus.
    pub fn has_all_keys(&self) -> bool {
        self.menu || self.dismiss.outside_click && !self.leaves_keys
    }

    /// It is given what is typed while a view in it has focus.
    pub fn shares_focus(&self) -> bool {
        !self.has_all_keys() && !self.tooltip && !self.covered && !self.leaving
    }

    /// Whether what it draws goes to its parent, and not to its own window.
    pub fn draws_in_parent(&self) -> bool {
        matches!(self.shown_in, ShownIn::Joining(_) | ShownIn::Parent)
    }

    /// Whether `at`, in the points of the window that it is of, is in the window of the popup.
    pub fn holds(&self, at: (f32, f32)) -> bool {
        let (x, y, width, height) = self.frame;

        at.0 >= x && at.1 >= y && at.0 <= x + width && at.1 <= y + height
    }

    /// Whether the pointer, which is in the room around the panel, is on what is behind it in `window`.
    pub fn shows_pointer_of(&self, window: WindowId) -> bool {
        self.gave_behind && !self.covered && self.parent == window
    }

    /// When it is to be looked at whether it is gone, or whether one of the two windows that show it can stop.
    pub fn due(&self) -> Option<f64> {
        if self.leaving {
            return self.exit.is_over().then_some(0.0);
        }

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

#[cfg(test)]
mod tests {
    use super::*;
    use elg_geometry::CornerRadii;
    use elg_paint::{Color, ShapeStyle};
    use elg_render::display::RectCommand;

    fn square() -> Vec<Command> {
        vec![Command::Rect(RectCommand {
            rect: Rect::new(1.0, 2.0, 30.0, 40.0),
            radii: CornerRadii::default(),
            fill: ShapeStyle::Color(Color::BLACK),
            border: Color::CLEAR,
            border_width: 0.0,
        })]
    }

    fn corner(inlay: &Inlay) -> (f32, f32) {
        match &inlay.commands[..] {
            [Command::Rect(square)] => (square.rect.x, square.rect.y),
            other => panic!("a square: {other:?}"),
        }
    }

    #[test]
    fn what_a_parent_shows_of_a_popup_is_made_again_only_when_it_changes_or_moves() {
        let mut drawn = Drawn::new(square());
        let first = drawn.inlay(Some(1), Point::new(10.0, 20.0));

        assert_eq!(corner(&first), (11.0, 22.0));
        assert_eq!(drawn.inlay(Some(1), Point::new(10.0, 20.0)), first);

        // Under another sheet it is the same picture.
        let under = drawn.inlay(Some(2), Point::new(10.0, 20.0));

        assert_eq!(under.under, Some(2));
        assert!(Rc::ptr_eq(&under.commands, &first.commands));

        let moved = drawn.inlay(Some(2), Point::new(100.0, 200.0));

        assert_eq!(corner(&moved), (101.0, 202.0));

        drawn = Drawn::new(square());

        assert_ne!(drawn.inlay(Some(2), Point::new(100.0, 200.0)), moved);
    }
}
