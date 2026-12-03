// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_APP_H
#define ELG_APP_H

#include <elg/color.h>
#include <elg/events.h>
#include <elg/error.h>
#include <elg/export.h>
#include <elg/move_only_function.h>
#include <elg/view.h>

#include <exception>
#include <functional>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace elg {

/// The window's frame and title bar (WindowDesc::title_bar).
enum class TitleBar {
    system, ///< the platform's title bar and frame
    hidden, ///< none: the content fills the window. Draw your own title bar with
            ///< .window_drag_area() and WindowControls() (elg/window.h); edges still resize.
    /// The content fills the window, and the system's own window controls stay over it, where the
    /// platform has them: the traffic lights on macOS (see WindowDesc::system_controls_position).
    /// Leave room with WindowHandle::system_controls_frame() and drag with .window_drag_area().
    /// Elsewhere the window keeps its system title bar (as TitleBar::system).
    integrated,
};

/// A backdrop the system draws behind the window's content: the desktop and windows below,
/// blurred and tinted. Where the content (and background) isn't opaque, it shows through, as with
/// WindowDesc::transparent. Each platform uses its nearest match:
/// @verbatim
///              macOS (vibrancy)         Windows 11 (22H2 and later)
///   sidebar        sidebar                  Mica Alt (tabbed)
///   under_window   under-window background  Mica
///   mica           under-window background  Mica
///   acrylic        HUD window               Acrylic
/// @endverbatim
/// Elsewhere (Windows 10, Linux, and for now Mikros) the window stays opaque and draws its background as usual.
enum class WindowMaterial { none, sidebar, under_window, mica, acrylic };

/// How App::window() opens a window. Sizes are in logical points.
struct WindowDesc {
    std::string title = "Elegance"; ///< the title bar's text
    int width = 1280; ///< logical points; must be positive
    int height = 720; ///< logical points; must be positive
    bool resizable = true; ///< whether the user can resize it
    /// Smallest size the user can resize to (logical points).
    std::optional<Size> min_size;
    /// Shown where no view draws. Default: the theme's background (ThemeColor::background), or
    /// clear for transparent windows.
    std::optional<Color> background;
    TitleBar title_bar = TitleBar::system; ///< the frame and title bar
    /// TitleBar::integrated: where the system's window controls go, as the first one's top-left
    /// corner in points from the window's top-left corner (the others follow it). Default: where
    /// the system puts them. Only macOS draws its controls over the content, so only macOS uses it.
    std::optional<Point> system_controls_position;
    /// The desktop shows through wherever the window's content (and background) isn't opaque:
    /// rounded or shaped windows, glassy panels. Usually with TitleBar::hidden. Needs a compositing
    /// window system; where transparency isn't available the window stays opaque.
    bool transparent = false;
    /// The system's backdrop behind the content (see WindowMaterial). With one, the default
    /// background is clear where the platform draws it.
    WindowMaterial material = WindowMaterial::none;
    /// The whole window's opacity, 0...1.
    float opacity = 1;
    /// Asks the window system, once, when the window is made, to cover the whole display it opens on, without a frame
    /// (borderless, at the desktop's resolution). Nothing else: whether it is fullscreen is WindowHandle::is_fullscreen(),
    /// which is false until the window system reports it, and the size and position it has when it leaves fullscreen
    /// are the window system's.
    bool fullscreen = false;
};

// --- Menu bar ---

/// A key combination, e.g. {Key::s} for Cmd+S on macOS and Ctrl+S elsewhere, or
/// {Key::s, primary_modifier() | KeyModifiers::shift}.
struct KeyboardShortcut {
    Key key = Key::unknown; ///< the key, by meaning
    KeyModifiers modifiers = primary_modifier(); ///< held with it; default: Cmd on macOS, Ctrl elsewhere
    bool operator==(const KeyboardShortcut&) const = default;
};

/// What a menu item is to the system. Items with a role do the standard thing unless they have
/// an action of their own, and take the standard title and shortcut if they have none.
enum class MenuRole {
    none, ///< an ordinary item or menu
    // Top-level menus.
    app,    ///< macOS's application menu (titled with the app's name; elsewhere its items join the
            ///< first menu)
    window, ///< macOS lists the open windows in it
    help,   ///< macOS adds its search field
    // Items.
    about,        ///< macOS: the standard About panel
    settings,     ///< Cmd+, on macOS
    quit,         ///< App::quit()
    hide,         ///< macOS only (left out elsewhere): hide the app,
    hide_others,  ///< the other apps,
    show_all,     ///< or show them all again
    undo,         ///< these send their shortcut to the focused view (a text field)
    redo,
    cut,
    copy,
    paste,
    select_all,
    minimize,          ///< the active window
    zoom,              ///< maximize or restore it
    toggle_fullscreen, ///< macOS only
};

/// An item of the menu bar: a top-level menu (with a submenu), a command, a check box, or a
/// separator (an empty title and no role).
struct MenuBarItem {
    std::string title; ///< empty: the role's standard title (or, with no role, a separator)
    std::function<void()> action;                  ///< when chosen
    std::optional<bool> checked;                   ///< a check box, initially checked or not
    std::function<void(bool)> toggled;             ///< check boxes: when chosen, with the new state
    bool enabled = true; ///< false: grayed out, and its shortcut does nothing
    std::optional<KeyboardShortcut> shortcut;      ///< also works while the menu is closed
    MenuRole role = MenuRole::none; ///< what it is to the system
    std::vector<MenuBarItem> submenu; ///< a menu's items
};

/// Builds a window's root view. Called once, on the UI thread, when the window opens.
using ContentFunction = MoveOnlyFunction<View()>;

/// An exception that escaped the app's code while the app ran (App::on_error).
struct AppError {
    std::exception_ptr exception;     ///< what was thrown
    AppCode code = AppCode::callback; ///< the kind of app code it escaped

    /// @return The exception's what(), or a note that its type is unknown.
    [[nodiscard]] ELG_API std::string message() const;
};

/// Owns the application lifetime: windows, the event loop, and the render thread.
///
/// @code
/// App app;
/// app.window({.title = "Hello"}, [] { return Text("Hello"); });
/// return app.run();
/// @endcode
class ELG_API App {
public:
    /// An app with no windows yet. Nothing opens until run().
    App();
    ~App();

    App(const App&) = delete;
    App& operator=(const App&) = delete;
    App(App&&) = delete;
    App& operator=(App&&) = delete;

    /// Adds a window, which opens when run() starts:
    ///
    /// @code
    /// app.window({.title = "Hello"}, ContentView) // or with a lambda returning a View
    /// @endcode
    ///
    /// @param desc Its title, size, title bar and the like.
    /// @param content Builds its root view; must not be empty.
    /// @return This app, for chaining.
    /// @throws UsageError While the app runs (adding windows then isn't supported yet), or when
    ///   `content` is empty.
    App& window(WindowDesc desc, ContentFunction content);

    /// The menu bar: top-level menus with their items (design.md §13.4). macOS: the app's menu bar
    /// at the top of the screen (without one, a minimal app menu). Windows: a menu bar in each
    /// window with a system title bar. Linux: a bar of menus drawn at the top of each window. Its
    /// shortcuts work while a window of the app has the keyboard and no view took the key.
    /// Callable while the app runs, replacing the menus. Item callbacks run on the UI thread.
    ///
    /// @param menus The top-level menus, in order, each with its items as `submenu`.
    /// @return This app, for chaining.
    App& menu_bar(std::vector<MenuBarItem> menus);

    /// Sets the error handler. It hears each exception that escapes the app's code while the app
    /// runs (bodies, effects, handlers, tasks, timers), on the UI thread between events, after the
    /// exception was written to the log. Without a handler the app goes on. A std::bad_alloc ends
    /// the run without reaching it. Callable before or during run().
    ///
    /// @param handler Returns ErrorAction::resume to go on, or ErrorAction::quit to end the run,
    ///   which makes run() throw the exception. What it throws itself is only logged.
    /// @return This app, for chaining.
    App& on_error(std::function<ErrorAction(const AppError&)> handler);

    /// Sets whether the inspector, the developer tool that F12 opens, may open in this app's windows. It is true
    /// until you set it, and the setting holds for every run of this App. With it false, F12 doesn't open the
    /// inspector, and your key handlers and menu shortcuts get it like any key. Set it to false in an app that
    /// you ship if nobody at the keyboard should see the view tree. In a build of the library made without the
    /// inspector (the CMake option ELG_INSPECTOR off) the call has no effect, and still throws while the app runs.
    ///
    /// @param enabled Whether the inspector may open.
    /// @return This app, for chaining.
    /// @throws UsageError While the app runs (the setting can't change then), also from its callbacks.
    App& inspector(bool enabled);

    /// Opens the windows and runs the event loop until the last window closes or quit() is
    /// called. Call it on the main thread, which is the UI thread until it returns. One App runs
    /// at a time.
    /// An exception that escapes the app's code is written to the log and goes to on_error(); the
    /// app goes on, unless the handler ends the run or the exception is a std::bad_alloc. Then,
    /// and for Elegance's own errors, run() throws it after a clean shutdown.
    ///
    /// @return The process exit code: 0.
    /// @throws UsageError When the app is already running, another App is running, it's called
    ///   on a thread other than the main thread, the app has no windows, or a window's WindowDesc
    ///   is invalid (a size that isn't positive).
    int run();

    /// Makes run() return after the current event. Call from the UI thread. Before run(), it has
    /// no effect.
    ///
    /// @throws UsageError while the process has embedded UIs (elg/embedded_host.h), which no app's end ends: nothing
    ///   is destroyed and the host goes on.
    void quit();

private:
    struct Impl;
    ELG_PRIVATE_MEMBERS_BEGIN
    std::unique_ptr<Impl> impl_;
    ELG_PRIVATE_MEMBERS_END
};

/// Runs `task` on the UI thread soon, between events, where state may be written. For results
/// of work done on your own threads (parsing, decoding). Call from any thread; tasks run in the
/// order posted. Posted while no App runs, it waits for the next one.
///
/// @param task The work to run; it's moved to the UI thread.
/// @throws UsageError if `task` is empty.
ELG_API void post_to_ui_thread(std::function<void()> task);

namespace detail {

// For bindings: destroys `object` with `destroy` on the UI thread. Called on another thread while
// an App runs, it hands the object over, and the UI thread destroys it between events or as the
// run ends. Outside a run, the main thread does. Thread-safe.
// NOLINTNEXTLINE(readability-redundant-declaration): Core declares it too, without this header
ELG_API void release_on_ui_thread(void* object, void (*destroy)(void*) noexcept) noexcept;

} // namespace detail

/// Library version string.
///
/// @return The version, e.g. "0.1.0": a static string, never null.
ELG_API const char* version();

} // namespace elg

#endif // ELG_APP_H
