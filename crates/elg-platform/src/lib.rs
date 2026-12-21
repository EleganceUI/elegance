//! What the rest of Elegance needs of the system: its windows (how to ask for one, what happens to
//! it, and how to wait for that), its desktop services, and its media.
//!
//! The interface is at the root of this crate, and [`desktop`] has the desktop services that apps
//! call. What talks to a system is behind the `system` feature, so that the layers that only need
//! the interface do not build it:
//!
//! - `windowing`: the windows, input, clipboard and the tree for screen readers, with winit.
//! - `desktop::native`: dialogs, notifications, badge and progress, and the tray icon.
//! - `media`: cameras and video.

mod accent;
mod access;
pub mod controls;
pub mod desktop;
mod edges;
mod fonts;
pub mod gpu_image;
mod host;
mod input;
#[cfg(feature = "system")]
pub mod media;
mod menus;
mod system;
// What the window system and the web platform share of how input is told.
mod translate;
mod usage;
pub mod web;
#[cfg(feature = "system")]
pub mod windowing;

pub use accent::{AccentAnswer, request_system_accent_color};
pub use access::{
    AccessNode, AccessRole, AccessSnapshot, AccessibilityAction, AccessibilityActionKind,
    AccessibilityInfo, ToggleState,
};

pub use edges::{RESIZE_MARGIN, ResizeEdge, resize_edge_at};

pub use fonts::{
    emoji_font_candidates, fallback_font_candidates, system_font_candidates, system_font_file,
    warn_no_system_font,
};

pub use host::{Host, HostStep, SystemLoop};
pub use menus::{MenuEntry, MenuShortcut, SystemMenuRole, app_item_title};
pub use system::{
    system_desktop, system_desktop_backend, system_has_display, system_media_backend,
    system_platform,
};
pub use usage::{ProcessUsage, process_usage};

pub use input::{
    DropEvent, GesturePhase, InputEvent, Key, Modifiers, PointerButton, apple_keys,
    primary_modifier, word_modifier,
};

use elg_core::Error;
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Names a window to the platform. Ids are made by the platform and not used again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u32);

/// What makes a window a popup of another: it has no title bar or border, is above its parent, and
/// is not given the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupSpec {
    /// The window that it is a popup of, and that it is placed relative to.
    pub parent: WindowId,
    /// A tooltip, which the window system may treat differently from a menu.
    pub tooltip: bool,
}

/// What the frame of a window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TitleBar {
    /// The window system's own title bar and frame.
    #[default]
    System,
    /// No frame and no title bar: the app draws what it wants, and says which of its views drag the
    /// window and where its edges are. On macOS the window keeps its edges and its shadow, and loses
    /// its title and its buttons.
    Hidden,
    /// The content goes under the title bar and the controls of the system stay over it, as the
    /// traffic lights do on macOS. Where there is no such thing it is the same as `System`.
    Integrated,
}

/// What a window system draws behind a window that is see-through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WindowMaterial {
    #[default]
    None,
    Sidebar,
    UnderWindow,
    Mica,
    Acrylic,
}

/// The shape of the mouse pointer over a window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cursor {
    /// The arrow.
    #[default]
    Default,
    /// A hand, over what can be clicked.
    Pointer,
    /// The I-beam, over text.
    Text,
    Crosshair,
    Move,
    /// Busy: nothing can be done until it is over.
    Wait,
    /// Busy, but input still works.
    Progress,
    ResizeHorizontal,
    ResizeVertical,
    /// The corners from the top left to the bottom right.
    ResizeNwse,
    /// The corners from the top right to the bottom left.
    ResizeNesw,
    NotAllowed,
}

/// How a window is asked for. Sizes are in points.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowDesc {
    pub title: String,
    /// The size of the part of the window that has content, `(width, height)`.
    pub size: (f32, f32),
    /// The smallest the window may be made, if it has one.
    pub min_size: Option<(f32, f32)>,
    /// Where the top left corner of the window's frame goes on the desktop, as [`Window::position`] says where one
    /// was: in the window system's own units, to be given back and not worked out. None: where the window system puts
    /// a new window (Windows puts each a little lower and to the right of the last). A window system that places the
    /// windows itself (Wayland, the web) leaves it.
    pub position: Option<(i32, i32)>,
    pub resizable: bool,
    /// Whether to ask once, as the window is made, for it to be fullscreen. Whether it is is told by
    /// [`Event::FullscreenChanged`].
    pub fullscreen: bool,
    /// Set for a popup, which is borderless, transparent and above its parent, and is placed with
    /// [`Platform::set_popup_frame`]. Only where [`Platform::supports_popups`] says so.
    pub popup: Option<PopupSpec>,
    pub title_bar: TitleBar,
    /// Whether what is behind the content shows through where it is clear. Where the window system
    /// cannot, the window is opaque.
    pub transparent: bool,
    /// What the window system draws behind the content, for a window that is see-through. Not every
    /// platform draws one: it is as `None` where it does not.
    pub material: WindowMaterial,
    /// With [`TitleBar::Integrated`]: where the controls that the window system draws over the content
    /// go, as the first one's top left corner in points from the top left corner of the content (the
    /// others follow it). None: where the system puts them. Only macOS draws its controls over the
    /// content, so only macOS uses it.
    pub system_controls_position: Option<(f32, f32)>,
}

impl Default for WindowDesc {
    fn default() -> Self {
        Self {
            title: "Elegance".into(),
            size: (1280.0, 720.0),
            min_size: None,
            position: None,
            resizable: true,
            fullscreen: false,
            popup: None,
            title_bar: TitleBar::System,
            transparent: false,
            material: WindowMaterial::None,
            system_controls_position: None,
        }
    }
}

/// Something that happened to a window, or to the program.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The program is asked to end.
    Quit,
    /// A thread asked for a turn of the loop with the waker.
    Wake,
    /// The window's content needs to be shown again, whatever the window system's reason.
    Exposed(WindowId),
    /// The display is ready for the next frame of the window: the window system said so, after the frame that
    /// `Window::expect_frame_due` was called for was shown (a Wayland compositor does, by its frame callbacks).
    /// Only a window that has a clock of its own (`Window::has_frame_clock`) is told.
    FrameDue(WindowId),
    /// The window's content is this many pixels across and high now.
    Resized {
        window: WindowId,
        pixel_size: (u32, u32),
    },
    /// The window has this many pixels to a point now.
    ScaleChanged { window: WindowId, scale: f32 },
    /// The user, or the system, asks for the window to close. Nothing has closed yet.
    CloseRequested(WindowId),
    /// The window was moved on the screen.
    Moved(WindowId),
    /// The window has the keyboard focus, or no longer has it.
    FocusChanged { window: WindowId, focused: bool },
    /// The window can be seen, or is hidden or minimized.
    VisibilityChanged { window: WindowId, visible: bool },
    /// The person changed the colour scheme of the system for the window: dark is whether it is the dark
    /// one now.
    DarkModeChanged { window: WindowId, dark: bool },
    /// The window is fullscreen now, or is no longer, whoever changed it: the program, the user or
    /// the system. It is told when the platform says so, and only when that differs from what it
    /// last said, so a request that is refused is not answered.
    FullscreenChanged { window: WindowId, fullscreen: bool },
    /// The window was maximized, or is as it was before it was.
    MaximizedChanged { window: WindowId, maximized: bool },
    /// The user did something with the window: the pointer, the wheel, a key or text.
    Input { window: WindowId, event: InputEvent },
    /// A screen reader wants the tree of the window: it is given by [`Platform::update_accessibility`].
    AccessibilityRequested(WindowId),
    /// The screen readers of the window are gone: nothing more is wanted until one asks again.
    AccessibilityEnded(WindowId),
    /// A screen reader asks for something of a node of the tree that was given.
    AccessRequested {
        window: WindowId,
        target: u64,
        action: AccessibilityAction,
    },
    /// The person chose the item of the menus that has this id (`MenuEntry::id`), in this window: the one that had
    /// the keyboard, where the menus are the app's and not a window's.
    MenuChosen { window: WindowId, id: u32 },
}

/// What wakes the loop from another thread. Calling it makes the waiting call return with
/// [`Event::Wake`] at the latest.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// The handles of a window, which name it to the graphics system without owning it.
#[derive(Clone)]
pub struct Handles {
    pub display: RawDisplayHandle,
    pub window: RawWindowHandle,
    /// How the render thread makes the surface of the window, where the system lets only the thread of the
    /// window touch what a surface is made from (macOS): made here, on that thread.
    pub surface: Option<elg_render::gpu::SurfaceSource>,
    /// Where the frames of the window that are shown in step with a change of the window system go, where that is not
    /// its surface (Windows).
    pub step: Option<std::sync::Arc<dyn elg_render::gpu::StepTarget>>,
}

impl std::fmt::Debug for Handles {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Handles")
            .field("display", &self.display)
            .field("window", &self.window)
            .field("surface", &self.surface.is_some())
            .field("step", &self.step.is_some())
            .finish()
    }
}

impl Handles {
    /// The window as the render thread knows it.
    ///
    /// # Safety
    ///
    /// The window and its display must stay valid until after every surface made from it has been dropped.
    pub unsafe fn raw_window(&self) -> elg_render::gpu::RawWindow {
        // SAFETY: the caller keeps the window valid.
        unsafe { elg_render::gpu::RawWindow::new(self.display, self.window) }
            .with_source(self.surface.clone())
            .with_step(self.step.clone())
    }
}

/// A window of the system.
pub trait Window {
    fn id(&self) -> WindowId;

    /// The size of the content in pixels.
    fn pixel_size(&self) -> (u32, u32);

    /// Where the top left corner of the window's frame is on the desktop, for [`WindowDesc::position`] to put a window
    /// there again; none where the window system does not say (Wayland, the web).
    fn position(&self) -> Option<(i32, i32)> {
        None
    }

    /// Pixels to a point.
    fn scale(&self) -> f32;

    /// Whether the window can be seen: it is shown, and not minimized.
    fn visible(&self) -> bool;

    /// Whether the system is set to its dark colour scheme for this window, where the system has one
    /// and says: None where it does not (the content is light then).
    fn dark_mode(&self) -> Option<bool> {
        None
    }

    /// How often the screen the window is on refreshes, in thousandths of a hertz, where the system says.
    fn refresh_millihertz(&self) -> Option<u32> {
        None
    }

    fn set_title(&self, title: &str);

    /// Shows the window. Windows are made hidden, drawn in, and shown once their first frame is in what the window
    /// system shows, so that none appears blank and a window comes up with its content in the window system's
    /// animation of a window that opens. A window that was put on the screen unseen
    /// ([`show_unseen`](Self::show_unseen)) is let be seen.
    fn show(&self);

    /// Called before the first frame of a window is drawn. Where the window system keeps nothing that is drawn in a
    /// window that is not on the screen (X11), the window is put there, unseen where the window system can keep it so,
    /// and [`show`](Self::show) lets it be seen. Nothing elsewhere: the window is drawn in while it is hidden.
    fn show_unseen(&self) {}

    /// The colour that the window system shows in the window where the app has no frame: before the first frame is
    /// shown, while the window opens and closes, and past a frame that is smaller than the window. A colour that is not
    /// opaque is not taken: a window that shows what is behind it has none. Nothing where the window system shows
    /// nothing of a window without a frame.
    fn set_background(&self, _color: elg_paint::Color) {}

    /// Whether the first frame of the window, drawn while it is hidden, is held for the thread of the window to present
    /// as the window is shown (`hand_over` of the render thread's frame), and not presented by the render thread. Where
    /// the window system shows the window's own surface, and not the app's, as it composes a window that it shows anew
    /// (Windows, where the frame is copied into that surface), the window then comes up with its first frame in it.
    fn hands_first_frame_over(&self) -> bool {
        false
    }

    fn hide(&self);

    /// Whether the window has a clock: it says when the display is ready for the next frame of the window
    /// ([`Event::FrameDue`]), once for each frame that was asked for with [`expect_frame_due`](Self::expect_frame_due).
    /// The clock is the window system's where it gives one (a Wayland compositor's frame callbacks), and otherwise the
    /// display's refresh where the system lets a program hear it. Where there is none (the default), whoever builds
    /// the frames keeps the pace.
    fn has_frame_clock(&self) -> bool {
        false
    }

    /// Whether the window system is changing the window now (the person drags it to a new size) and has each frame of
    /// it given by the thread of the window, so that the frame and the change are shown together: while it is, a frame
    /// of the window is built at once for each change ([`Host::frame_in_step`]) and its image is handed back to this
    /// thread to be presented, not presented by the render thread. False by default, and where the system does not.
    fn frames_in_step(&self) -> bool {
        false
    }

    /// Whether, while its frames are in step ([`frames_in_step`](Self::frames_in_step)), the images of the window are
    /// given to the window system by the thread of the window and not by the render thread: where the window system
    /// takes an image with its change only from that thread (macOS, whose layer then presents in the transaction that
    /// AppKit commits; Windows, whose window manager shows an image of a swapchain of the copy model, presented in its
    /// modal loop, with the size of the window). Elsewhere the render thread presents them, and the thread of the window
    /// waits for that. A
    /// swapchain of DX12 or Vulkan must have every image that it gave presented, so an image is handed over only where
    /// this says so. False by default.
    fn hands_frames_over(&self) -> bool {
        false
    }

    /// Asks for [`Event::FrameDue`] to come when the frame that is about to be posted has been shown and the display
    /// is ready for the one after. Called before the frame is posted, so that the window system ties its answer to
    /// the present of that frame: it does nothing where the window has no clock. Only for a window that is shown
    /// ([`visible`](Self::visible)): the frame of one that is not is never committed, and a tick that is asked for
    /// then would hold back the redraw that showing the window brings.
    fn expect_frame_due(&self) {}

    /// Asks for the content to be this many points across and high. The system may do otherwise;
    /// [`Event::Resized`] says what it did.
    fn request_size(&self, size: (f32, f32));

    /// Asks for the window to be fullscreen, which is the whole of the display it is on without the
    /// decorations of a window, or to be so no longer. It does not wait, and does not say how it
    /// went: [`Event::FullscreenChanged`] does, if the window system changes anything. The size and
    /// the position the window has after leaving fullscreen are the window system's.
    fn request_fullscreen(&self, fullscreen: bool);

    /// Asks for the window to be minimized, as its title bar button does. A window system that has
    /// no such thing leaves it as it is.
    fn request_minimize(&self) {}

    /// Asks for the window to be maximized, or to be as it was if it is: what the zoom button of a
    /// title bar does.
    fn request_toggle_maximize(&self) {}

    /// Sets the shape of the mouse pointer while it is over the window. Where the window system has
    /// no such shape the arrow is shown.
    fn set_cursor(&self, cursor: Cursor) {
        let _ = cursor;
    }

    /// Starts moving the window with the pointer, as a press on its title bar does, and lets it go
    /// when the button is released. Only for a press of the left button that has just happened; a
    /// window system that has no such thing leaves it as it is.
    fn request_drag_move(&self) {}

    /// The same for resizing the window by `edge`.
    fn request_drag_resize(&self, edge: ResizeEdge) {
        let _ = edge;
    }

    /// Whether the window is maximized now, which is what [`Event::MaximizedChanged`] says changed.
    fn is_maximized(&self) -> bool {
        false
    }

    /// What a double press on the title bar of a window does, as the person set it where the system
    /// has a setting for it. Where it has none a double press maximizes.
    fn title_bar_double_click(&self) -> controls::DoubleClick {
        controls::DoubleClick::Maximize
    }

    /// Where the controls that the window system draws over the content are, in points from the top
    /// left corner of the content, for views to leave room for them. Empty where it draws none over
    /// the content, and while the window is fullscreen. It is as the window system has them now, and
    /// is looked at again when asked.
    fn system_controls_frame(&self) -> elg_geometry::Rect {
        elg_geometry::Rect::default()
    }

    /// Asks the window system to bring the person's attention to the app, which is in the
    /// background: the icon bounces, or the button of the taskbar flashes, once or, if `critical`,
    /// until the app is active. A window system that has no such thing leaves it as it is.
    fn request_attention(&self, critical: bool) {
        let _ = critical;
    }

    /// Starts text input in the window, so that [`InputEvent::TextCommit`] and
    /// [`InputEvent::TextComposition`] come for what the user types. `secure`: what is typed is not
    /// to be learned by the system, as for a password.
    fn start_text_input(&self, secure: bool);

    /// Ends what [`start_text_input`](Self::start_text_input) started.
    fn stop_text_input(&self);

    /// Says where text is being put, for the system to put what it shows next to it: the rectangle
    /// `(x, y, width, height)` in points, and where the cursor is in it across.
    fn set_text_input_area(&self, area: (f32, f32, f32, f32), cursor: f32);

    /// Asks for the window to close, as the user does: [`Event::CloseRequested`] follows.
    fn request_close(&self);

    /// The handles of the window, for making a surface to draw in.
    fn handles(&self) -> Result<Handles, Error>;
}

/// The system clipboard, as plain text. It belongs to the UI thread.
pub trait Clipboard {
    /// The text on the clipboard; none where there is no text on it.
    fn text(&self) -> Result<Option<String>, Error>;

    /// Puts `text` on the clipboard.
    fn set_text(&self, text: &str) -> Result<(), Error>;
}

/// The system's windows and the events that happen to them.
///
/// There is one platform to a process, made on the thread that is the UI thread. The graphics
/// system refers to its windows and to the connection to the display by handles that own nothing,
/// so they must be ended in this order: the graphics system stops drawing in a window (and the
/// render thread, when it is stopped), then the window is destroyed, then the platform goes.
pub trait Platform {
    /// Makes a window, hidden. It is there when this returns.
    fn create_window(&mut self, desc: &WindowDesc) -> Result<WindowId, Error>;

    /// Destroys a window. Whatever draws in it must be done with it first.
    fn destroy_window(&mut self, window: WindowId);

    fn window(&self, window: WindowId) -> Option<&dyn Window>;

    /// Waits for an event, for `timeout` or for as long as it takes when there is none. `None`
    /// when the time passed first.
    fn wait_event(&mut self, timeout: Option<Duration>) -> Option<Event>;

    /// The next event if there is one, without waiting.
    fn poll_event(&mut self) -> Option<Event>;

    /// What wakes [`wait_event`](Self::wait_event) from another thread.
    fn waker(&self) -> Waker;

    /// Gives the window system now what this thread gave it (an image of a window whose frames are in step,
    /// [`Window::frames_in_step`]), where it would otherwise keep it until the end of the loop's turn, by when it may
    /// have changed the window again. Not called from inside its handling of a change ([`Host::frame_in_step`]),
    /// which gives both at its end. Nothing to do by default.
    fn commit_shown(&mut self) {}

    /// The system clipboard, which is the same one each time it is asked for. None where there is
    /// no clipboard.
    fn clipboard(&mut self) -> Option<Rc<dyn Clipboard>> {
        None
    }

    /// Asks for the accent colour of the system and gives it to `done` when it is known (on any
    /// thread): `None` where the system has none. A platform that has no word from the system
    /// answers `None` at once.
    fn request_accent_color(&self, done: AccentAnswer) {
        done(None);
    }

    /// Gives the screen readers of the window its tree, or what changed of it since the last: a call
    /// that no screen reader wants is ignored, and none is made before
    /// [`Event::AccessibilityRequested`].
    fn update_accessibility(&mut self, _window: WindowId, _tree: &AccessSnapshot) {}

    /// Whether windows can be made as popups of others: windows without a border that are placed
    /// relative to their parent, by the app (X11) or by the window system from where the app says
    /// (Wayland), and are not given the keyboard. Where they cannot, content that would be in one is
    /// drawn in the window it belongs to.
    fn supports_popups(&self) -> bool {
        false
    }

    /// Puts a popup where `frame` says, which is `(x, y, width, height)` in the logical points of
    /// its parent, relative to the part of the parent that has content. The window system may do
    /// otherwise (on Wayland it moves a popup that would be off the screen onto it); nothing says how
    /// it went.
    fn set_popup_frame(&self, _popup: WindowId, _frame: (f32, f32, f32, f32)) {}

    /// The part of the display that `window` is on that popups can use, in the logical points of
    /// the window relative to its content, as `(x, y, width, height)`. None where it is not known.
    fn usable_area(&self, _window: WindowId) -> Option<(f32, f32, f32, f32)> {
        None
    }

    /// Whether the system shows the app's menus ([`set_menus`](Self::set_menus)): where it does not, the app draws
    /// them in its windows.
    fn shows_menus(&self) -> bool {
        false
    }

    /// Shows `menus` as the menus of `window`; on a system whose menu bar is the app's and not a window's (macOS),
    /// as the app's. Where the system shows none, nothing is done.
    fn set_menus(&mut self, _window: WindowId, _menus: &[MenuEntry]) {}

    /// Whether [`wait_event`](Self::wait_event) can wait. It cannot where the host runs the loop of
    /// the program itself and calls it a turn at a time, as a page does: a thread that waited there
    /// would stop the page.
    fn can_wait(&self) -> bool {
        true
    }
}

/// When a host that runs the turns of an app one at a time should run the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NextTurn {
    /// At once: something animates, or waits to be drawn or answered. A host with a display runs it
    /// at the pace of the display.
    Now,
    /// At this time on the clock of `elg_core::seconds_now`, or sooner if something happens.
    At(f64),
    /// When something happens: an event, or a call of the waker of the platform.
    OnEvent,
}
