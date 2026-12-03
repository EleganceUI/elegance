// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_WINDOW_H
#define ELG_WINDOW_H

// The window a view is in, for custom title bars (design.md §4):
//
//   app.window({.title = "Notes", .title_bar = TitleBar::hidden}, [] {
//       return VStack({.spacing = 0},
//                     HStack(Text("Notes"), Spacer(), WindowControls())
//                         .frame({.height = 32})
//                         .window_drag_area(),
//                     Content());
//   });

#include <elg/app.h>
#include <elg/environment.h>
#include <elg/export.h>
#include <elg/view.h>

#include <functional>
#include <memory>
#include <string_view>

namespace elg {

namespace detail {
struct WindowState;
struct WindowAccess;
} // namespace detail

/// The window a view is in: Environment<WindowKey>(). The readers are tracked reads, so they can
/// drive reactive arguments (e.g. a maximize/restore icon). A default-constructed handle (outside
/// any window) does nothing, and neither does one kept after its window closed. Handles compare
/// equal when they refer to the same window. UI thread only.
class ELG_API WindowHandle {
public:
    /// No window. The framework makes the handles of windows; read them with
    /// Environment<WindowKey>().
    WindowHandle() = default;

    /// Like the system close button: the window closes (the app quits with its last window).
    void close() const;
    /// Minimizes the window.
    void minimize() const;
    /// Maximizes, or restores a maximized window.
    void toggle_maximized() const;

    /// Asks the window system to make the window fullscreen: borderless, on the display the window is on, without
    /// changing any display's mode. It doesn't wait for the window system's answer, and it doesn't fail when the window
    /// system refuses or can't: read is_fullscreen() for the result, which it reports when it has acted. The call
    /// returns once the window system has taken the request; when it is still busy with an earlier request, that takes
    /// as long as it needs to answer it, usually milliseconds. No timeout bounds that wait (it is the window system's,
    /// as when any window changes size), and it is on the UI thread. It is passed on whatever is_fullscreen()
    /// gives, so it can be asked again after a refusal. It replaces a request that hasn't been answered. Does nothing
    /// for a default-constructed handle, a window that closed, the window of a popup (a menu, a popover or a tooltip)
    /// and an embedded UI.
    void enter_fullscreen() const;
    /// Asks the window system to leave fullscreen. The size, position and maximized state the window gets back are
    /// the window system's. Otherwise like enter_fullscreen().
    void leave_fullscreen() const;
    /// Asks for the opposite of the request that hasn't been answered, if there is one, and otherwise of what
    /// is_fullscreen() gives. Otherwise like enter_fullscreen().
    void toggle_fullscreen() const;
    /// Whether the window is fullscreen, as the window system last reported it, whoever changed it: the app, the
    /// user or the system. It is false until the window system reports that the window is fullscreen, also for a
    /// window created with WindowDesc::fullscreen. A tracked read.
    ///
    /// @return true while it's fullscreen; false for a default-constructed handle, a window that closed, the window
    ///   of a popup and an embedded UI.
    [[nodiscard]] bool is_fullscreen() const;

    /// Whether the window is maximized. A tracked read.
    ///
    /// @return true while it's maximized; false for a default-constructed handle.
    [[nodiscard]] bool is_maximized() const;
    /// Whether the window has keyboard focus (title bars usually dim when it doesn't). A tracked
    /// read.
    ///
    /// @return true while it's the active window, and for a default-constructed handle.
    [[nodiscard]] bool is_active() const;
    /// The window's WindowDesc::title_bar.
    ///
    /// @return Its title bar; TitleBar::system for a default-constructed handle.
    [[nodiscard]] TitleBar title_bar() const;
    /// Where the system draws its window controls over the content (the traffic lights of a
    /// TitleBar::integrated window on macOS), in the window's logical points. Empty where it
    /// doesn't (other title bars and platforms, fullscreen). Keep content clear of it:
    ///
    /// @code
    /// VStack(EmptyView().frame([=] { return Size{0, window().system_controls_frame().max_y()}; }),
    ///        content)
    /// @endcode
    ///
    /// A tracked read: it changes as the window enters and leaves fullscreen.
    ///
    /// @return The controls' frame, or an empty Rect.
    [[nodiscard]] Rect system_controls_frame() const;

    /// Asks to be told whether a frame of this window was presented. `callback` is called once, on the UI thread, at
    /// the next turn between events once the outcome is known, and never inside this call.
    ///
    /// Which frame it is about is settled when the turn in which you ask ends. It is the latest frame that is waiting
    /// to be drawn then: one already posted that has no outcome yet, one built after the ask in that turn, or the next
    /// one if the window has changes or a running animation that no frame has drawn. A frame that changes nothing on
    /// the screen and isn't shown again is passed over, and its callbacks get what the last frame that did change
    /// something got; a window with no such frame yet waits for its first. A frame that is replaced before it is drawn
    /// (a later one took its place, the surface or the device was lost, or the surface was out of date) shares the
    /// result of the frame that replaces it.
    ///
    /// The result is false for a window that is hidden or minimized. A window that closes has its callbacks that were
    /// not called, at the next turn between events, with the result of their frame if it is known and false if not.
    /// A window that closed has them called that way in one more turn before App::run returns, the last window's too;
    /// the callbacks of windows that are still open then are dropped uncalled. Callbacks for one frame are called in
    /// the order they were asked for, and each one is called even when another throws.
    ///
    /// No platform layer reports presentation yet, Mikros's included: on every platform the result is true once
    /// Elegance has submitted the frame for presentation. That doesn't mean that the frame is on the screen.
    ///
    /// A default-constructed handle, one whose window has closed, and any handle while no App runs ignore the call:
    /// the callback is dropped without being called, and it is no error. UI thread only.
    ///
    /// @param callback Gets true if the frame was presented, false if not.
    /// @throws UsageError If `callback` is empty, also while no App runs.
    void on_presented(std::function<void(bool)> callback) const;

    friend bool operator==(const WindowHandle& a, const WindowHandle& b) noexcept { return a.state_ == b.state_; }

private:
    friend struct detail::WindowAccess;
    explicit WindowHandle(std::shared_ptr<detail::WindowState> state) noexcept : state_(std::move(state)) {}

    ELG_PRIVATE_MEMBERS_BEGIN
    std::shared_ptr<detail::WindowState> state_;
    ELG_PRIVATE_MEMBERS_END
};

/// The window the views inside are in. Each window sets it; read it with
/// Environment<WindowKey>().
struct WindowKey {
    /// What the key holds.
    using Value = WindowHandle;
    static constexpr std::string_view name = "elg.window"; ///< Its stable, unique name.
    /// Used outside any window.
    /// @return A default-constructed handle, which does nothing.
    static WindowHandle default_value(const EnvironmentValues&) { return {}; }
};

/// What WindowControls() look like.
enum class WindowControlsStyle {
    automatic,      ///< the platform's: caption buttons on Windows and Linux, traffic lights on macOS
    caption,        ///< minimize / maximize / close buttons, as on Windows
    traffic_lights, ///< three colored circles, as on macOS
};

/// Which WindowControls() show, and how they look. The close button always shows.
struct WindowControlsOptions {
    WindowControlsStyle style = WindowControlsStyle::automatic; ///< how they look
    bool minimize = true; ///< show the minimize button
    /// Show the maximize/restore button. It isn't hidden for windows that can't resize: set false
    /// for those.
    bool maximize = true;
};

/// Minimize, maximize/restore, and close buttons for a custom title bar. They act on the window
/// they're in, and dim while the window isn't active. They never take keyboard focus.
/// With WindowControlsStyle::automatic they show only in TitleBar::hidden windows: wherever the
/// system draws its own controls (TitleBar::system and integrated), this is empty, so the same
/// layout works with either.
///
/// @param options Which buttons show, and their style.
/// @return The buttons in a row, or an empty view.
ELG_API View WindowControls(WindowControlsOptions options = {});

} // namespace elg

#endif // ELG_WINDOW_H
