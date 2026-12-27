//! Input through the XTest extension of an X server, which makes it as the keyboard and the mouse of the server do.

use super::{SyntheticKey, failed};
use crate::PointerButton;
use elg_core::Error;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    self, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

const KEYSYM_SHIFT_L: u32 = 0xFFE1;
const KEYSYM_ESCAPE: u32 = 0xFF1B;
const KEYSYM_RETURN: u32 = 0xFF0D;

pub(super) struct Input {
    connection: RustConnection,
    root: xproto::Window,
    first_keycode: u8,
    /// The keysyms of each keycode from `first_keycode`, `per_keycode` of them for each.
    keysyms: Vec<u32>,
    per_keycode: usize,
}

/// Refuses a Wayland session, where the windows are the compositor's and an X server beside it (XWayland) would
/// not have them: input made there would go to windows that the test does not look at.
fn refuse_wayland() -> Result<(), Error> {
    let wayland = ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()));

    if wayland {
        return Err(failed(
            "input",
            "this is a Wayland session, whose windows take no input from a program (the tests run on a virtual X server, with WAYLAND_DISPLAY unset)",
        ));
    }

    Ok(())
}

impl Input {
    pub(super) fn new() -> Result<Self, Error> {
        refuse_wayland()?;

        let (connection, screen) = RustConnection::connect(None)
            .map_err(|error| failed("there is no X server to make input on", error))?;

        // The extension must be there: a server without it cannot be given input.
        connection
            .xtest_get_version(2, 2)
            .map_err(|error| failed("XTest", error))?
            .reply()
            .map_err(|error| failed("the X server has no XTest extension", error))?;

        let setup = connection.setup();
        let root = setup.roots[screen].root;
        let (first_keycode, last_keycode) = (setup.min_keycode, setup.max_keycode);
        let mapping = connection
            .get_keyboard_mapping(first_keycode, last_keycode - first_keycode + 1)
            .map_err(|error| failed("the keyboard mapping", error))?
            .reply()
            .map_err(|error| failed("the keyboard mapping", error))?;

        Ok(Self {
            connection,
            root,
            first_keycode,
            keysyms: mapping.keysyms,
            per_keycode: usize::from(mapping.keysyms_per_keycode).max(1),
        })
    }

    /// The keycode that makes the keysym, if the keyboard has one.
    fn keycode_of(&self, keysym: u32) -> Option<u8> {
        let index = self
            .keysyms
            .chunks(self.per_keycode)
            .position(|keysyms| keysyms.contains(&keysym))?;

        u8::try_from(usize::from(self.first_keycode) + index).ok()
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) -> Result<(), Error> {
        self.connection
            .xtest_fake_input(kind, detail, 0, self.root, x, y, 0)
            .map_err(|error| failed("input", error))?;
        self.connection
            .flush()
            .map_err(|error| failed("input", error))
    }

    pub(super) fn move_pointer_to(&self, x: i32, y: i32) -> Result<(), Error> {
        // Detail 0 is a position on the screen, and not a distance from where the pointer was.
        self.fake(
            MOTION_NOTIFY_EVENT,
            0,
            x.clamp(0, i32::from(i16::MAX)) as i16,
            y.clamp(0, i32::from(i16::MAX)) as i16,
        )
    }

    pub(super) fn button(&self, button: PointerButton, pressed: bool) -> Result<(), Error> {
        let number = match button {
            PointerButton::Left => 1,
            PointerButton::Middle => 2,
            PointerButton::Right => 3,
            PointerButton::Back => 8,
            PointerButton::Forward => 9,
            PointerButton::Other => 8,
        };
        let kind = if pressed {
            BUTTON_PRESS_EVENT
        } else {
            BUTTON_RELEASE_EVENT
        };

        self.fake(kind, number, 0, 0)
    }

    pub(super) fn wheel(&self, notches: i32) -> Result<(), Error> {
        // Buttons 4 and 5 are the wheel, up and down.
        let number = if notches > 0 { 5 } else { 4 };

        for _ in 0..notches.unsigned_abs() {
            self.fake(BUTTON_PRESS_EVENT, number, 0, 0)?;
            self.fake(BUTTON_RELEASE_EVENT, number, 0, 0)?;
        }

        Ok(())
    }

    pub(super) fn focus(&self, window: raw_window_handle::RawWindowHandle) -> Result<(), Error> {
        use raw_window_handle::RawWindowHandle;

        let id: xproto::Window = match window {
            RawWindowHandle::Xlib(handle) => handle.window as xproto::Window,
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            // A window of another kind has the focus by the means of its system.
            _ => return Ok(()),
        };

        self.connection
            .set_input_focus(xproto::InputFocus::POINTER_ROOT, id, x11rb::CURRENT_TIME)
            .map_err(|error| failed("the focus", error))?;
        self.connection
            .flush()
            .map_err(|error| failed("the focus", error))
    }

    pub(super) fn key(&self, key: SyntheticKey, pressed: bool) -> Result<(), Error> {
        let keysym = match key {
            SyntheticKey::Letter(letter) => u32::from(letter.to_ascii_lowercase()),
            SyntheticKey::Digit(digit) => 0x30 + u32::from(digit.min(9)),
            SyntheticKey::Shift => KEYSYM_SHIFT_L,
            SyntheticKey::Escape => KEYSYM_ESCAPE,
            SyntheticKey::Return => KEYSYM_RETURN,
        };
        let keycode = self
            .keycode_of(keysym)
            .ok_or_else(|| failed("the keyboard has no key", format!("{key:?}")))?;
        let kind = if pressed {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };

        self.fake(kind, keycode, 0, 0)
    }
}

/// A connection to look at the windows of the screen with.
pub(super) struct Screen {
    connection: RustConnection,
    root: xproto::Window,
}

impl Screen {
    pub(super) fn new() -> Result<Self, Error> {
        refuse_wayland()?;

        let (connection, screen) = RustConnection::connect(None)
            .map_err(|error| failed("there is no X server to look at", error))?;
        let root = connection.setup().roots[screen].root;

        Ok(Self { connection, root })
    }

    /// The name of the window, by the property of the standard that has it as UTF-8 or by the older one.
    fn title_of(&self, window: xproto::Window) -> Option<String> {
        let atom = |name: &str| {
            self.connection
                .intern_atom(false, name.as_bytes())
                .ok()?
                .reply()
                .ok()
                .map(|reply| reply.atom)
        };

        for (property, kind) in [
            (atom("_NET_WM_NAME")?, atom("UTF8_STRING")?),
            (
                xproto::AtomEnum::WM_NAME.into(),
                xproto::AtomEnum::ANY.into(),
            ),
        ] {
            let reply = self
                .connection
                .get_property(false, window, property, kind, 0, 1024)
                .ok()?
                .reply()
                .ok()?;

            if !reply.value.is_empty() {
                return Some(String::from_utf8_lossy(&reply.value).into_owned());
            }
        }

        None
    }

    fn find_in(&self, window: xproto::Window, title: &str, depth: u32) -> Option<xproto::Window> {
        if self.title_of(window).as_deref() == Some(title) {
            return Some(window);
        }

        if depth == 0 {
            return None;
        }

        let tree = self.connection.query_tree(window).ok()?.reply().ok()?;

        tree.children
            .into_iter()
            .find_map(|child| self.find_in(child, title, depth - 1))
    }

    pub(super) fn find_by_title(&self, title: &str) -> Result<Option<u32>, Error> {
        // The windows of a program are children of the root, or of the frame that a window manager puts around.
        Ok(self.find_in(self.root, title, 3))
    }

    pub(super) fn origin_of(&self, window: u32) -> Result<(i32, i32), Error> {
        let reply = self
            .connection
            .translate_coordinates(window, self.root, 0, 0)
            .map_err(|error| failed("the position of a window", error))?
            .reply()
            .map_err(|error| failed("the position of a window", error))?;

        Ok((i32::from(reply.dst_x), i32::from(reply.dst_y)))
    }

    pub(super) fn windows_on_screen(&self) -> Result<usize, Error> {
        let tree = self
            .connection
            .query_tree(self.root)
            .map_err(|error| failed("the windows of the screen", error))?
            .reply()
            .map_err(|error| failed("the windows of the screen", error))?;

        Ok(tree.children.len())
    }

    pub(super) fn window_under_pointer(&self) -> Result<u32, Error> {
        let reply = self
            .connection
            .query_pointer(self.root)
            .map_err(|error| failed("the pointer", error))?
            .reply()
            .map_err(|error| failed("the pointer", error))?;

        Ok(reply.child)
    }
}
