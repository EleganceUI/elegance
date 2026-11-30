// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Elegance's C API: what the Rust bindings (elegance-rs's elegance-sys) and other languages call.
// It lives here so a change to the C++ API updates it in the same pull request: every build
// compiles it (ELG_C_API), and c/CMakeLists.txt builds it with Elegance into the prebuilt shared
// library that CI publishes (.github/workflows/c-api.yml). elegance-sys declares the same functions
// and structs in Rust, and its tests check the struct layouts (elg_layouts_*).
//
// Every function is `extern "C"` and noexcept in practice: C++ exceptions are caught and recorded
// for elg_take_error(). Rust closures arrive as ElgClosure; a closure that panicked returns false,
// and the shim turns that into a RustPanic exception so Elegance unwinds as it does for its own
// errors.
//
// Ownership: an `elg::View*` (and Text*, Shape*, ...) argument named `take_*` or passed in an
// array is consumed. `const T*` arguments are borrowed. Returned pointers are owned by the caller.
//
// Threads: a function is for the UI thread unless its doc says "Callable from any thread". Called
// on another thread while an App runs, it fails with a UsageError, and what it consumes is
// released on the UI thread.

#ifndef ELG_RUST_SHIM_H
#define ELG_RUST_SHIM_H

#include <elg/elegance.h>

#include "layout_fields.h"

#include <array>
#include <cstddef>
#include <cstdint>
#include <exception>
#include <filesystem>
#include <format>
#include <functional>
#include <initializer_list>
#include <memory>
#include <string>
#include <string_view>
#include <type_traits>
#include <utility>
#include <vector>

// ELG_SHIM_SHARED: the shim and Elegance built into one shared library (c/CMakeLists.txt, the
// prebuilt library), which exports just these functions and ELG_API.
#if defined(ELG_SHIM_SHARED) && defined(_WIN32)
#define ELG_EXPORT extern "C" __declspec(dllexport)
#elif defined(ELG_SHIM_SHARED)
#define ELG_EXPORT extern "C" __attribute__((visibility("default")))
#else
#define ELG_EXPORT extern "C"
#endif

extern "C" {

/// UTF-8 text: `len` bytes at `ptr`, not NUL-terminated. A null `ptr` is the empty string.
/// Malformed UTF-8 in text that Elegance shows, edits or exposes to assistive technology reads as
/// U+FFFD, as it does through the C++ API. Passed to Elegance, it's read during the call
/// (Elegance copies what it keeps). Passed to a callback or returned, it points into Elegance's
/// memory: valid during the callback, or as long as the function says.
struct ElgStr {
    const char* ptr; ///< The first byte, or null.
    size_t len;      ///< Length in bytes.
};

/// Bytes: `len` of them at `ptr`. Read during the call or valid during the callback, like ElgStr.
/// A null `ptr` is no bytes.
struct ElgBytes {
    const unsigned char* ptr; ///< The first byte, or null.
    size_t len;               ///< How many bytes.
};

/// Calls a Rust closure. `args` and `ret` point at values whose types depend on the call site.
///
/// @param data The closure's ElgClosure::data.
/// @param args The closure's argument, or null. Each function's doc says what it points to.
/// @param ret Where the closure writes its result, or null. Each function's doc says what it
///   points to.
/// @return false if the closure panicked.
typedef bool (*ElgCallFn)(void* data, void* args, void* ret);

/// Frees a Rust closure that Elegance owns, once Elegance is done with it.
///
/// @param data The closure's ElgClosure::data.
typedef void (*ElgDropFn)(void* data);

/// A Rust closure. `call` null: no closure, which only optional callbacks accept; a function that
/// needs the closure fails with a usage error. `drop` null: borrowed for the duration of the call.
///
/// Elegance calls a closure's `drop` exactly once, when it no longer needs the closure: when the
/// view or object that keeps it goes, right after the call for a closure it only calls during the
/// call, and also when the call fails or doesn't use the closure. Each function's doc says what
/// `args` and `ret` point to.
struct ElgClosure {
    void* data;     ///< The closure's state, passed to `call` and `drop`.
    ElgCallFn call; ///< Runs the closure; null: no closure.
    ElgDropFn drop; ///< Frees `data`; null: nothing to free.
};

/// An exception that escaped app code while the app ran, as elg_app_on_error()'s handler gets it.
struct ElgAppError {
    int32_t kind;   ///< The error's kind, numbered as elg_take_error() numbers them.
    ElgStr message; ///< What it says; valid only during the call.
    /// The kind of app code it escaped, elg::AppCode: 0 a view's body, 1 an effect, 2 an event
    /// handler or action, 3 a task, 4 a timer, 5 on_appear or on_disappear, 6 layout, 7 a Canvas's
    /// drawing, 8 another callback.
    int32_t code;
};

/// Receives a string from Elegance (an error message, a font family, a device's error).
///
/// @param ctx The `ctx` the function was given along with the sink.
/// @param ptr The string's UTF-8 bytes, not NUL-terminated, valid only during the call.
/// @param len Length in bytes.
typedef void (*ElgStrSink)(void* ctx, const char* ptr, size_t len);

/// An elg::Color: sRGB with straight (non-premultiplied) alpha.
struct ElgColor {
    float r, g, b, a; ///< Red, green, blue, and alpha (opacity), each 0 to 1.
};

/// A width and height (elg::Size), in points unless a function says pixels.
struct ElgSize {
    float width, height; ///< Width and height.
};

/// An elg::PixelSize: physical dimensions, unlike the logical points of ElgSize.
struct ElgPixelSize {
    uint32_t width, height; ///< Width and height in pixels.
};

/// Wraps `View::on_size_change()`: calls `on_size_change` after the first layout and whenever the
/// view's size in pixels changes (the display scale included), on the UI thread before paint.
///
/// @param v The view to modify (borrowed).
/// @param on_size_change Consumed closure; args: `ElgPixelSize*`, ret: null. Callback ownership is
///   transferred to the view. The size is ceil(logical size * display scale), before visual
///   transforms, and may be zero.
/// @return The modified view, owned by the caller, or nullptr on failure.
ELG_EXPORT elg::View* elg_mod_on_size_change(const elg::View* v, ElgClosure on_size_change);

/// An elg::Point in points, y growing downward. Where a function says so, a UnitPoint instead:
/// (0, 0) is a view's top-leading corner, (1, 1) its bottom-trailing one.
struct ElgPoint {
    float x, y; ///< Horizontal and vertical position.
};

/// An elg::Rect, in points.
struct ElgRect {
    float x, y, width, height; ///< Top-left corner and size.
};

/// An elg::Font.
struct ElgFont {
    ElgStr family;  ///< A family registered with register_font(); empty: the system font.
    float size;     ///< Size in points.
    int32_t weight; ///< An elg::Weight, 1 to 1000: 400 regular, 700 bold.
    bool italic;    ///< The italic face.
};

/// An elg::GradientStop.
struct ElgGradientStop {
    ElgColor color; ///< The color at this stop.
    float location; ///< Where along the gradient, 0 to 1.
};

/// An elg::ShapeStyle: a color, a gradient or a backdrop. Points are unit points of the filled shape's
/// bounds.
///
/// kind 0: color; 1: linear gradient from (x0, y0) to (x1, y1); 2: radial gradient around (x0, y0)
/// from radius r0 to r1; 3: elliptical gradient around (x0, y0) from radius fraction r0 to r1;
/// 4: angular gradient around (x0, y0) from angle r0 to r1 (degrees); 5: a backdrop (elg::BackdropFill):
/// what's drawn behind, blurred by `blur` points, then adjusted by `saturation`, `brightness` and `noise`.
struct ElgShapeStyle {
    int32_t kind;                 ///< 0 to 5, as above. Other values are a color.
    ElgColor color;               ///< Kind 0: the color.
    const ElgGradientStop* stops; ///< Gradients: the color stops, read during the call.
    size_t stop_count;            ///< Number of `stops`.
    float x0, y0, x1, y1;         ///< Kind 1: the start and end points. Kinds 2 to 4: the center (x0, y0).
    /// Kinds 2 to 4: the start and end radius in points (radial), as a fraction of the bounds' size
    /// (elliptical; 0.5 reaches the edges), or the angles in degrees, clockwise from trailing (angular).
    float r0, r1;
    /// Kind 5: the blur radius in points, the saturation (1 keeps the colors), the brightness added to each
    /// channel (-1 to 1), and the grain (0 to 1).
    float blur, saturation, brightness, noise;
};

/// An elg::EdgeInsets, in points.
struct ElgEdgeInsets {
    float top, leading, bottom, trailing; ///< The inset on each side.
};

/// A reactive argument (an elg::Prop). kind 0: `value` points at the static value (its C form);
/// 1: `fn` returns it (ret: a C++ T*); 2: `fn` takes the environment (args: const
/// EnvironmentValues*); 3: the theme color `theme` (Color and ShapeStyle props), or the theme blur `theme`
/// (float props); 4: `value` points at a
/// prop handle of the same type (ElgPropF32 for float props, ElgPropColor for Color props), which the prop
/// copies, reactive as it is.
struct ElgProp {
    int32_t kind;      ///< 0 to 4, as above.
    int32_t theme;     ///< Kind 3: an elg::ThemeColor, or for float props an elg::ThemeBlur. Props of other
                       ///< types get their default value.
    /// Kind 0: the value's C form (`float*`, `bool*`, `ElgStr*`, `ElgColor*`, ...), read during the
    /// call.
    const void* value;
    /// Consumed. Kinds 1 and 2: runs whenever Elegance reads the prop, and writes the C++ value
    /// into `ret` (strings with elg_string_assign()); a null `call` is a usage error. Other kinds
    /// don't call it, and drop it.
    ElgClosure fn;
};

/// An elg::ProposedSize: the size a parent offers during layout. An unspecified dimension asks
/// for the ideal size, 0 for the minimum, and infinity for the maximum.
struct ElgProposedSize {
    bool has_width;  ///< false: the width is unspecified.
    float width;     ///< The proposed width in points, if `has_width`.
    bool has_height; ///< false: the height is unspecified.
    float height;    ///< The proposed height in points, if `has_height`.
};

/// An optional length (elg::OptionalLength, std::optional<float>).
struct ElgOptLen {
    bool has;    ///< false: none.
    float value; ///< The value, if `has`.
};

/// An elg::Alignment.
struct ElgAlignment {
    int32_t horizontal; ///< An elg::HorizontalAlignment: 0 leading, 1 center, 2 trailing.
    int32_t vertical;   ///< An elg::VerticalAlignment: 0 top, 1 center, 2 bottom.
};

/// An elg::KeyEvent.
struct ElgKeyEvent {
    int32_t kind;       ///< KeyEvent::Kind: 0 down, 1 up.
    int32_t key;        ///< An elg::Key: the key by meaning (layout-mapped), not its position.
    uint32_t modifiers; ///< elg::KeyModifiers bits: 1 shift, 2 control, 4 alt, 8 super (Cmd, the Windows key).
    bool repeat;        ///< Auto-repeat while held.
};

/// An elg::PointerEvent.
struct ElgPointerEvent {
    int32_t kind;             ///< PointerEvent::Kind: 0 down, 1 up, 2 move, 3 cancel, 4 hover.
    /// In points: window coordinates for an event handler, the view's own for View::on_pointer.
    ElgPoint location;
    int32_t button;           ///< An elg::MouseButton: 0 left, 1 middle, 2 right, 3 other.
    int32_t click_count;      ///< 2 for the second click of a double click, ...
    uint32_t modifiers;       ///< elg::KeyModifiers held when the button went down or up (see ElgKeyEvent).
    ElgPoint window_location; ///< Always in the window's coordinates.
};

/// An elg::ScrollEvent: a mouse wheel or trackpad scroll. Deltas are in points, positive toward
/// the end of the content (wheel down: positive dy).
struct ElgScrollEvent {
    /// Where the pointer is: window coordinates for an event handler, the view's own for
    /// View::on_scroll.
    ElgPoint location;
    ElgPoint window_location; ///< Always in the window's coordinates.
    float dx, dy;             ///< How far it scrolled.
    bool precise;             ///< Trackpad-style fine deltas (apply directly) rather than wheel notches.
    uint32_t modifiers;       ///< elg::KeyModifiers held while scrolling (see ElgKeyEvent).
    int32_t phase;            ///< An elg::GesturePhase: 0 none, 1 began, 2 changed, 3 ended, 4 cancelled.
    bool momentum;            ///< The system's momentum after a flick, as the scroll coasts to a stop.
    double time;              ///< When it happened, in seconds on the event source's clock; 0 if unknown.
};

/// An elg::ClickEvent: a click on a view (View::on_click), pressed and released inside it.
struct ElgClickEvent {
    ElgPoint location;        ///< Where it was released, in the view's own coordinates.
    ElgPoint window_location; ///< The same, in the window's.
    int32_t button;           ///< An elg::MouseButton (see ElgPointerEvent).
    uint32_t modifiers;       ///< elg::KeyModifiers held when it was released (see ElgKeyEvent).
    int32_t click_count;      ///< 2 for a double click, ...
};

/// An elg::DragEvent: a drag in progress. Locations are in the view's own coordinates; the
/// translation is measured in the window.
struct ElgDragEvent {
    ElgPoint location;       ///< Where the pointer is now.
    ElgPoint start_location; ///< Where the press went down.
    ElgPoint translation;    ///< How far the pointer has moved since the press.
    ElgPoint velocity;       ///< Points per second, over the last moments of the drag.
    int32_t button;          ///< An elg::MouseButton (see ElgPointerEvent).
    uint32_t modifiers;      ///< elg::KeyModifiers held when the press went down (see ElgKeyEvent).
};

/// An elg::MagnifyEvent: pinching on a trackpad (or a touch screen).
struct ElgMagnifyEvent {
    ElgPoint location; ///< Where the gesture is.
    float scale;       ///< Since the gesture began: 2 is twice as big.
    float delta;       ///< Since the last event, as a factor.
    int32_t phase;     ///< An elg::GesturePhase (see ElgScrollEvent).
};

/// An elg::RotateEvent: turning two fingers on a trackpad.
struct ElgRotateEvent {
    ElgPoint location; ///< Where the gesture is.
    float degrees;     ///< Since the gesture began, clockwise.
    float delta;       ///< Since the last event, in degrees.
    int32_t phase;     ///< An elg::GesturePhase (see ElgScrollEvent).
};

/// An elg::TextInputEvent: text from the keyboard or an input method.
struct ElgTextInputEvent {
    /// TextInputEvent::Kind: 0 commit (insert `text`), 1 composition (an IME's in-progress text,
    /// replacing the previous one; empty ends it).
    int32_t kind;
    ElgStr text;   ///< The text, valid during the call.
    size_t cursor; ///< Composition: the IME's caret, in bytes into `text`.
};

/// One resolved track (`GridTrack`): what elg_resolve_grid_tracks()'s `each` gets.
struct ElgGridTrack {
    float size;             ///< The track's size, in points.
    float spacing;          ///< The space after it, in points.
    bool has_alignment;     ///< `alignment` is set (its item's).
    ElgAlignment alignment; ///< Where views sit in its cells.
};

/// An elg::EventResult: what an event handler did with an event.
struct ElgEventResult {
    /// Stops the event from reaching outer handlers. Consuming a down captures the pointer: the
    /// handler then receives the moves and the up, wherever the pointer goes.
    bool consumed;
    bool redraw; ///< The handler changed how something looks; the window needs a new frame.
    /// With `consumed` on a down: gesture recognizers around the view may take the press over, and
    /// the handler then gets a cancel. For presses that are clicks; handlers that track the pointer
    /// themselves leave it false.
    bool cancellable;
};

/// An event for a Rust event handler (elg_mod_rust_event_modifier()): a call of one of
/// elg::EventHandler's methods.
struct ElgEventCall {
    /// 0 pointer, 1 hover, 2 scroll, 3 key, 4 focusable (ret bool*), 5 focus, 6 accepts_text_input
    /// (ret bool*), 7 text_input, 8 hover_delay (ret ElgOptHoverDelay*), 9 covers_frame (ret bool*),
    /// 10 pointer_style (ret int32_t*), 11 magnify, 12 rotate, 13 two_finger_double_tap, 14 phase (ret
    /// int32_t*: an elg::EventPhase, 0 capture or 1 bubble; left as it is, bubble).
    /// The others: ret ElgEventResult*. `frame`: pointer and scroll.
    int32_t op;
    ElgPointerEvent pointer;   ///< Op 0: the event.
    ElgRect frame;             ///< Ops 0 and 2: the view's current frame, in window coordinates.
    bool flag;                 ///< hover: inside; focus: focused
    ElgScrollEvent scroll;     ///< Op 2: the event.
    ElgKeyEvent key;           ///< Op 3: the event.
    ElgTextInputEvent text;    ///< Op 7: the event; its text is valid during the call.
    ElgPoint location;         ///< pointer_style, two_finger_double_tap
    ElgMagnifyEvent magnify;   ///< Op 11: the event.
    ElgRotateEvent rotate;     ///< Op 12: the event.
};

/// An elg::MenuBarItem: a top-level menu (with a submenu), a command, a check box, or a separator (an
/// empty title and no role). The function that takes the menus consumes its closures.
struct ElgMenuBarItem {
    ElgStr title;                  ///< Empty: the role's standard title, or with no role a separator.
    ElgClosure action;             ///< Runs when chosen (`call` null: none); args and ret: null.
    int32_t checked;               ///< -1: not a check box, 0/1: initially unchecked/checked.
    /// Check boxes: runs when chosen, with the new state (`call` null: none); args: bool*, ret: null.
    ElgClosure toggled;
    bool enabled;                  ///< false: grayed out, and its shortcut does nothing.
    bool has_shortcut;             ///< false: no shortcut.
    int32_t shortcut_key;          ///< The shortcut's elg::Key, by its position in the enum.
    uint32_t shortcut_modifiers;   ///< The shortcut's elg::KeyModifiers (see ElgKeyEvent).
    /// An elg::MenuRole, by its position in the enum: 0 none, 1 app, 2 window, 3 help, 4 about, 5 settings,
    /// 6 quit, 7 hide, 8 hide_others, 9 show_all, 10 undo, 11 redo, 12 cut, 13 copy, 14 paste, 15 select_all,
    /// 16 minimize, 17 zoom, 18 toggle_fullscreen. Other values are none.
    int32_t role;
    const ElgMenuBarItem* submenu; ///< The menu's items, read during the call.
    size_t submenu_count;          ///< Number of `submenu` items; 0: none.
};

/// An elg::WindowDesc: how a window opens (elg_app_window()). Sizes are in logical points.
struct ElgWindowDesc {
    ElgStr title;                      ///< The window's title.
    int32_t width;                     ///< Initial width.
    int32_t height;                    ///< Initial height.
    bool resizable;                    ///< Whether the user can resize it.
    bool has_min_size;                 ///< false: no minimum size.
    ElgSize min_size;                  ///< Smallest size the user can resize to, if `has_min_size`.
    /// false: the default background, the theme's (ThemeColor::background), or clear for
    /// transparent windows.
    bool has_background;
    ElgColor background;               ///< Shown where no view draws, if `has_background`.
    int32_t title_bar;                 ///< An elg::TitleBar: 0 system, 1 hidden, 2 integrated.
    bool has_system_controls_position; ///< false: the system's window controls go where it puts them.
    /// TitleBar::integrated on macOS: where the system's window controls go, as the first one's
    /// top-left corner in points from the window's top-left corner.
    ElgPoint system_controls_position;
    bool transparent;                  ///< The desktop shows through where the content isn't opaque.
    /// An elg::WindowMaterial behind the content: 0 none, 1 sidebar, 2 under_window, 3 mica, 4 acrylic. Other
    /// values are none.
    int32_t material;
    float opacity;                     ///< The whole window's opacity, 0 to 1.
    /// Covers the whole display it opens on, without a frame. `width` and `height` are its size
    /// when it leaves fullscreen.
    bool fullscreen;
};

/// elg::FloatingPlacement: edge (FloatingEdge), alignment (FloatingAlignment), and an optional
/// position instead of an edge.
struct ElgFloatingPlacement {
    /// The anchor's side the content opens on, flipped when there isn't room: 0 bottom, 1 top,
    /// 2 trailing, 3 leading.
    int32_t edge;
    int32_t alignment; ///< Across that edge, lined up with the anchor's: 0 start, 1 center, 2 end.
    float spacing;     ///< Between the anchor and the content, in points (negative: overlapping).
    ElgPoint offset;   ///< Then moved by this, in points.
    bool has_position; ///< Use `position` instead of `edge`.
    ElgPoint position; ///< The content's top-leading corner, in the anchor's coordinates.
};

/// An optional elg::PopupMotion: `has` false is nullopt (the style's); null transition or
/// animation is PopupMotion::none(). Borrowed.
struct ElgPopupMotion {
    bool has;                          ///< false: nullopt.
    const elg::Transition* transition; ///< How the content enters and leaves.
    const elg::Animation* animation;   ///< The transition's timing.
};

/// An elg::HoverDelay: how long the pointer must rest on a view before it counts as hovered, and
/// how long after it leaves before it stops counting.
struct ElgHoverDelay {
    double enter; ///< Seconds before it's hovered.
    double exit;  ///< Seconds before it's no longer hovered.
};

/// An elg::Shadow.
struct ElgShadow {
    ElgColor color;     ///< The shadow's color.
    float radius, x, y; ///< The blur radius and the offset, in points.
    float spread;       ///< Grows (negative: shrinks) a single shape before blurring, in points.
};

/// An elg::FillLayer: a layer of a fill token.
struct ElgFillLayer {
    ElgColor color; ///< The layer's color, with an alpha of its own if it has one.
    float opacity;  ///< From 0 to 1; multiplies the color's alpha.
};

/// An elg::TokenShadow: the value of a shadow token.
struct ElgTokenShadow {
    float x, y;         ///< The offset, in points.
    float blur;         ///< The blur radius, in points.
    ElgColor color;     ///< The shadow's color.
    float opacity;      ///< From 0 to 1; multiplies the color's alpha.
};

/// An elg::StrokeStyle.
struct ElgStrokeStyle {
    float width;       ///< Line width in points.
    int32_t cap;       ///< An elg::LineCap: 0 butt, 1 round, 2 square.
    int32_t join;      ///< An elg::LineJoin: 0 miter, 1 round, 2 bevel.
    float miter_limit; ///< Miter joins longer than this many widths become bevels.
    const float* dash; ///< On, off, on, off... lengths, read during the call; null: solid.
    size_t dash_count; ///< Number of `dash` lengths.
    float dash_phase;  ///< How far into the dash pattern the stroke starts.
};

/// An elg::RunStyle: how a run of text looks. Unset parts come from the environment.
struct ElgRunStyle {
    bool has_weight;     ///< false: the font's weight.
    int32_t weight;      ///< An elg::Weight, if `has_weight`.
    bool italic;         ///< The italic face.
    ElgStr family;       ///< A registered family (e.g. monospace for code); empty: the font's.
    bool has_color;      ///< false: the environment's foreground style.
    ElgColor color;      ///< The text color, if `has_color`.
    bool has_background; ///< false: no highlight.
    ElgColor background; ///< A rounded highlight behind the run (mentions, inline code), if `has_background`.
    bool underline;      ///< Underlined.
    bool strikethrough;  ///< Struck through.
    bool keep_together;  ///< Never broken across lines (implied by a background).
};

/// An elg::ImageSource: an icon, an image file, or image data. Set exactly one of the first three
/// and leave the others empty.
struct ElgImageSource {
    ElgStr system_name; ///< An icon, named as for elg::Image(): "set.icon-name.variant", set and variant optional.
    ElgStr file;        ///< A raster image file's path (PNG, JPEG, ...).
    ElgBytes data;      ///< Encoded image data in memory, in any of those formats (copied).
    float scale;        ///< Raster images: pixels per point, e.g. 2 for double-resolution artwork.
    /// Raster images: the most pixels (width times height) the image may have; one with more isn't
    /// shown. 0: the default, 2^27.
    uint64_t max_pixels;
    /// Raster images: the longest side the image is decoded at; a larger one is scaled down to fit.
    /// 0: the default, 8192.
    uint32_t max_side;
};

/// An elg::Theme: its light colors, then its dark ones (17 each, in elg::ColorTokens' order), then
/// its blur radii (7, in elg::BlurTokens' order).
struct ElgTheme {
    ElgColor colors[34]; ///< `light`, then `dark`.
    float blur[7];       ///< `blur`.
};

/// An elg::LayoutChild, which a custom layout gets an array of: one pointer, Elegance's, only for
/// passing back to the C API.
struct ElgLayoutChild {
    void* element; ///< Elegance's.
};

} // extern "C"

// The C structs that stand for C++ ones are laid out as those are, so they convert in place.
static_assert(sizeof(ElgTheme) == sizeof(elg::Theme) && alignof(ElgTheme) == alignof(elg::Theme));
static_assert(offsetof(ElgTheme, blur) == offsetof(elg::Theme, blur));
static_assert(sizeof(ElgLayoutChild) == sizeof(elg::LayoutChild) && alignof(ElgLayoutChild) == alignof(elg::LayoutChild));

namespace elg_shim {

// The C++ objects that ElgTheme and ElgLayoutChild stand for.
inline const elg::Theme& cpp_theme(const ElgTheme& theme) {
    return *reinterpret_cast<const elg::Theme*>(&theme);
}
inline elg::Theme& cpp_theme(ElgTheme& theme) {
    return *reinterpret_cast<elg::Theme*>(&theme);
}
inline const elg::LayoutChild* cpp_children(const ElgLayoutChild* children) {
    return reinterpret_cast<const elg::LayoutChild*>(children);
}
inline const ElgLayoutChild* c_children(const elg::LayoutChild* children) {
    return reinterpret_cast<const ElgLayoutChild*>(children);
}

// Thrown through Elegance when a Rust closure panicked; the panic payload stays on the Rust side.
struct RustPanic final : std::exception {
    [[nodiscard]] const char* what() const noexcept override { return "a Rust callback panicked"; }
};

// Owns a Rust closure.
class RustFn {
public:
    explicit RustFn(ElgClosure closure) noexcept : closure_(closure) {}
    ~RustFn() {
        if (closure_.drop) {
            closure_.drop(closure_.data);
        }
    }
    RustFn(const RustFn&) = delete;
    RustFn& operator=(const RustFn&) = delete;
    RustFn(RustFn&&) = delete;
    RustFn& operator=(RustFn&&) = delete;

    void call(void* args, void* ret) const {
        if (!closure_.call(closure_.data, args, ret)) {
            throw RustPanic();
        }
    }
    [[nodiscard]] void* data() const noexcept { return closure_.data; }

private:
    ElgClosure closure_;
};

using SharedFn = std::shared_ptr<const RustFn>;

// Drops a closure, if it has a drop, and clears it.
inline void release(ElgClosure& closure) noexcept {
    if (closure.drop) {
        closure.drop(closure.data);
    }
    closure = {};
}

// Takes over an optional closure: nullptr for one with a null `call`, which is dropped. Clears
// `closure`, so that Consumed doesn't drop it again.
inline SharedFn share(ElgClosure& closure) {
    if (!closure.call) {
        release(closure);
        return nullptr;
    }
    SharedFn f = std::make_shared<const RustFn>(closure);
    closure = {};
    return f;
}

// Takes over a closure that only carries data for its `data` and `drop`: its `call`, which may be
// null, is never made.
inline SharedFn hold(ElgClosure& closure) {
    SharedFn f = std::make_shared<const RustFn>(closure);
    closure = {};
    return f;
}

// Takes over a closure the call needs. One with a null `call` is dropped, and is a UsageError
// that names it.
inline SharedFn required(ElgClosure& closure, std::string_view name) {
    if (!closure.call) {
        release(closure);
        throw elg::UsageError(std::format("{} is required, but its call is null", name));
    }
    return share(closure);
}

// Calls a borrowed closure (one that lives for the duration of a call).
inline void call_now(const ElgClosure& closure, void* args, void* ret) {
    if (!closure.call(closure.data, args, ret)) {
        throw RustPanic();
    }
}

inline std::string str(ElgStr s) {
    return s.ptr ? std::string(s.ptr, s.len) : std::string();
}

inline std::string_view view(ElgStr s) {
    return s.ptr ? std::string_view(s.ptr, s.len) : std::string_view();
}

inline ElgStr c_str(const std::string& s) {
    return {s.data(), s.size()};
}

inline std::filesystem::path path(ElgStr s) {
    const std::string_view text = view(s);
    return std::filesystem::path(std::u8string_view(reinterpret_cast<const char8_t*>(text.data()), text.size()));
}

inline std::string utf8(const std::filesystem::path& p) {
    const std::u8string text = p.u8string();
    return std::string(reinterpret_cast<const char*>(text.data()), text.size());
}

inline std::span<const unsigned char> bytes(ElgBytes b) {
    return b.ptr ? std::span<const unsigned char>(b.ptr, b.len) : std::span<const unsigned char>();
}

inline void sink(ElgStrSink out, void* ctx, const std::string& s) {
    out(ctx, s.data(), s.size());
}

// --- std::function adapters over Rust closures ---

// Each adapter takes a closure from share() (optional: none gives an empty function) or
// required().
inline std::function<void()> action(SharedFn f) {
    if (!f) {
        return {};
    }
    return [f = std::move(f)] { f->call(nullptr, nullptr); };
}

// A closure returning R, written by the Rust side into a default-constructed R.
template <class R>
std::function<R()> producer(SharedFn f) {
    if (!f) {
        return {};
    }
    return [f = std::move(f)] {
        R result{};
        f->call(nullptr, &result);
        return result;
    };
}

// A closure taking one argument; Rust receives a pointer to `A` (a C type).
template <class A>
std::function<void(A)> consumer(SharedFn f) {
    if (!f) {
        return {};
    }
    return [f = std::move(f)](A value) { f->call(&value, nullptr); };
}

inline std::function<elg::View()> view_builder(SharedFn f) {
    return producer<elg::View>(std::move(f));
}

// --- Conversions between C structs and Elegance values ---

inline elg::Color color(ElgColor c) {
    return {c.r, c.g, c.b, c.a};
}

inline ElgColor c_color(elg::Color c) {
    return {c.r, c.g, c.b, c.a};
}

inline elg::Size size(ElgSize s) {
    return {s.width, s.height};
}

inline elg::Point point(ElgPoint p) {
    return {p.x, p.y};
}

inline elg::Rect rect(ElgRect r) {
    return {r.x, r.y, r.width, r.height};
}

inline ElgRect c_rect(elg::Rect r) {
    return {r.x, r.y, r.width, r.height};
}

inline elg::ProposedSize proposed(ElgProposedSize p) {
    elg::ProposedSize result;
    if (p.has_width) {
        result.width = p.width;
    }
    if (p.has_height) {
        result.height = p.height;
    }
    return result;
}

inline ElgProposedSize c_proposed(elg::ProposedSize p) {
    return {p.width.has_value(), p.width.value_or(0), p.height.has_value(), p.height.value_or(0)};
}

inline elg::OptionalLength length(ElgOptLen l) {
    return l.has ? elg::OptionalLength(l.value) : elg::OptionalLength();
}

inline elg::Alignment alignment(ElgAlignment a) {
    return {static_cast<elg::HorizontalAlignment>(a.horizontal), static_cast<elg::VerticalAlignment>(a.vertical)};
}

inline ElgAlignment c_alignment(elg::Alignment a) {
    return {static_cast<int32_t>(a.horizontal), static_cast<int32_t>(a.vertical)};
}

inline elg::Font font(const ElgFont& f) {
    const auto weight = static_cast<elg::Weight>(f.weight);
    const elg::Font result = f.family.len ? elg::Font::custom(str(f.family), f.size, weight) : elg::Font::system(f.size, weight);
    return result.italic(f.italic);
}

inline std::vector<elg::GradientStop> stops(const ElgShapeStyle& s) {
    std::vector<elg::GradientStop> result;
    result.reserve(s.stop_count);
    for (size_t i = 0; i < s.stop_count; ++i) {
        result.push_back({color(s.stops[i].color), s.stops[i].location});
    }
    return result;
}

inline elg::ShapeStyle shape_style(const ElgShapeStyle& s) {
    switch (s.kind) {
    case 1: return elg::LinearGradient(stops(s), elg::UnitPoint{s.x0, s.y0}, elg::UnitPoint{s.x1, s.y1});
    case 2: return elg::RadialGradient(stops(s), elg::UnitPoint{s.x0, s.y0}, s.r0, s.r1);
    case 3: return elg::EllipticalGradient(stops(s), elg::UnitPoint{s.x0, s.y0}, s.r0, s.r1);
    case 4: return elg::AngularGradient(stops(s), elg::UnitPoint{s.x0, s.y0}, s.r0, s.r1);
    case 5: return elg::BackdropFill{s.blur, s.saturation, s.brightness, s.noise};
    default: return color(s.color);
    }
}

inline elg::EdgeInsets edge_insets(ElgEdgeInsets i) {
    return {i.top, i.leading, i.bottom, i.trailing};
}

// Consumed for a menu, a tree of items (ElgTrayMenuItem or ElgMenuBarItem): take() takes the
// closures over in order (each item's action and toggled, then its submenu's), and on return or throw
// the destructor releases those it hasn't reached. Declare it first, like Consumed.
template <class CItem, class Item>
class ConsumedMenu {
public:
    ConsumedMenu(const CItem* items, size_t count) noexcept : items_(items), count_(count) {}
    ~ConsumedMenu() {
        size_t index = 0;
        release_untaken(items_, count_, index);
    }
    ConsumedMenu(const ConsumedMenu&) = delete;
    ConsumedMenu& operator=(const ConsumedMenu&) = delete;
    ConsumedMenu(ConsumedMenu&&) = delete;
    ConsumedMenu& operator=(ConsumedMenu&&) = delete;

    std::vector<Item> take() { return menu(items_, count_); }

private:
    std::vector<Item> menu(const CItem* items, size_t count) {
        std::vector<Item> result;
        result.reserve(count);
        for (size_t i = 0; i < count; ++i) {
            const CItem& c = items[i];
            Item item;
            item.title = str(c.title);
            item.action = action(next(c.action));
            if (c.checked >= 0) {
                item.checked = c.checked != 0;
            }
            item.toggled = consumer<bool>(next(c.toggled));
            item.enabled = c.enabled;
            if constexpr (std::is_same_v<Item, elg::MenuBarItem>) {
                if (c.has_shortcut) {
                    item.shortcut = elg::KeyboardShortcut{static_cast<elg::Key>(c.shortcut_key),
                                                          static_cast<elg::KeyModifiers>(c.shortcut_modifiers)};
                }
                item.role = c.role >= 0 && c.role <= static_cast<int32_t>(elg::MenuRole::toggle_fullscreen)
                                ? static_cast<elg::MenuRole>(c.role)
                                : elg::MenuRole::none;
            }
            item.submenu = menu(c.submenu, c.submenu_count);
            result.push_back(std::move(item));
        }
        return result;
    }
    // share() for the next closure in order.
    SharedFn next(ElgClosure closure) {
        SharedFn f = share(closure);
        ++taken_;
        return f;
    }
    void release_untaken(const CItem* items, size_t count, size_t& index) const noexcept {
        for (size_t i = 0; i < count; ++i) {
            for (ElgClosure closure : {items[i].action, items[i].toggled}) {
                if (index++ >= taken_) {
                    release(closure);
                }
            }
            release_untaken(items[i].submenu, items[i].submenu_count, index);
        }
    }

    const CItem* items_;
    size_t count_;
    size_t taken_ = 0;
};

inline elg::WindowDesc window_desc(const ElgWindowDesc& d) {
    elg::WindowDesc window;
    window.title = str(d.title);
    window.width = d.width;
    window.height = d.height;
    window.resizable = d.resizable;
    if (d.has_min_size) {
        window.min_size = size(d.min_size);
    }
    if (d.has_background) {
        window.background = color(d.background);
    }
    window.title_bar = static_cast<elg::TitleBar>(d.title_bar);
    if (d.has_system_controls_position) {
        window.system_controls_position = point(d.system_controls_position);
    }
    window.transparent = d.transparent;
    window.material = d.material >= 0 && d.material <= 4 ? static_cast<elg::WindowMaterial>(d.material)
                                                         : elg::WindowMaterial::none;
    window.opacity = d.opacity;
    window.fullscreen = d.fullscreen;
    return window;
}

inline elg::FloatingPlacement placement(const ElgFloatingPlacement& p) {
    elg::FloatingPlacement result;
    result.edge = static_cast<elg::FloatingEdge>(p.edge);
    result.alignment = static_cast<elg::FloatingAlignment>(p.alignment);
    result.spacing = p.spacing;
    result.offset = point(p.offset);
    if (p.has_position) {
        result.position = point(p.position);
    }
    return result;
}

inline std::optional<elg::PopupMotion> motion(const ElgPopupMotion& m) {
    if (!m.has) {
        return std::nullopt;
    }
    if (!m.transition || !m.animation) {
        return elg::PopupMotion::none();
    }
    return elg::PopupMotion(*m.transition, *m.animation);
}

inline std::optional<elg::Animation> animation(const elg::Animation* a) {
    return a ? std::optional<elg::Animation>(*a) : std::nullopt;
}

inline elg::UnitPoint unit_point(ElgPoint p) {
    return {p.x, p.y};
}

inline elg::HoverDelay hover_delay(ElgHoverDelay d) {
    return {d.enter, d.exit};
}

inline elg::Shadow shadow(ElgShadow s) {
    return {color(s.color), s.radius, s.x, s.y, s.spread};
}

inline ElgShadow c_shadow(const elg::Shadow& s) {
    return {c_color(s.color), s.radius, s.x, s.y, s.spread};
}

inline elg::StrokeStyle stroke_style(const ElgStrokeStyle& s) {
    elg::StrokeStyle result;
    result.width = s.width;
    result.cap = static_cast<elg::LineCap>(s.cap);
    result.join = static_cast<elg::LineJoin>(s.join);
    result.miter_limit = s.miter_limit;
    if (s.dash) {
        result.dash.assign(s.dash, s.dash + s.dash_count);
    }
    result.dash_phase = s.dash_phase;
    return result;
}

inline elg::RunStyle run_style(const ElgRunStyle& s) {
    elg::RunStyle result;
    if (s.has_weight) {
        result.weight = static_cast<elg::Weight>(s.weight);
    }
    result.italic = s.italic;
    result.family = str(s.family);
    if (s.has_color) {
        result.color = color(s.color);
    }
    if (s.has_background) {
        result.background = color(s.background);
    }
    result.underline = s.underline;
    result.strikethrough = s.strikethrough;
    result.keep_together = s.keep_together;
    return result;
}

inline elg::ImageSource image_source(const ElgImageSource& s) {
    elg::ImageSource result;
    result.system_name = str(s.system_name);
    result.file = path(s.file);
    result.data = bytes(s.data);
    result.scale = s.scale;
    result.max_pixels = s.max_pixels;
    result.max_side = s.max_side;
    return result;
}

inline ElgKeyEvent c_key_event(const elg::KeyEvent& e) {
    return {static_cast<int32_t>(e.kind), static_cast<int32_t>(e.key), static_cast<uint32_t>(e.modifiers), e.repeat};
}

inline ElgPoint c_point(elg::Point p) {
    return {p.x, p.y};
}

inline ElgPointerEvent c_pointer_event(const elg::PointerEvent& e) {
    return {static_cast<int32_t>(e.kind), c_point(e.location), static_cast<int32_t>(e.button), e.click_count,
            static_cast<uint32_t>(e.modifiers), c_point(e.window_location)};
}

inline ElgScrollEvent c_scroll_event(const elg::ScrollEvent& e) {
    return {c_point(e.location), c_point(e.window_location), e.dx, e.dy, e.precise, static_cast<uint32_t>(e.modifiers),
            static_cast<int32_t>(e.phase), e.momentum, e.time};
}

inline ElgClickEvent c_click_event(const elg::ClickEvent& e) {
    return {c_point(e.location), c_point(e.window_location), static_cast<int32_t>(e.button),
            static_cast<uint32_t>(e.modifiers), e.click_count};
}

inline ElgDragEvent c_drag_event(const elg::DragEvent& e) {
    return {c_point(e.location), c_point(e.start_location), c_point(e.translation), c_point(e.velocity),
            static_cast<int32_t>(e.button), static_cast<uint32_t>(e.modifiers)};
}

inline ElgMagnifyEvent c_magnify_event(const elg::MagnifyEvent& e) {
    return {{e.location.x, e.location.y}, e.scale, e.delta, static_cast<int32_t>(e.phase)};
}

inline ElgRotateEvent c_rotate_event(const elg::RotateEvent& e) {
    return {{e.location.x, e.location.y}, e.degrees, e.delta, static_cast<int32_t>(e.phase)};
}

// The C form of each prop value type, for kind 0 (static) props.
template <class T>
struct PropValue;

template <>
struct PropValue<float> {
    static float from(const void* v) { return *static_cast<const float*>(v); }
};
template <>
struct PropValue<bool> {
    static bool from(const void* v) { return *static_cast<const bool*>(v); }
};
template <>
struct PropValue<int> {
    static int from(const void* v) { return *static_cast<const int32_t*>(v); }
};
template <>
struct PropValue<std::int64_t> {
    static std::int64_t from(const void* v) { return *static_cast<const int64_t*>(v); }
};
template <>
struct PropValue<double> {
    static double from(const void* v) { return *static_cast<const double*>(v); }
};
template <>
struct PropValue<elg::Weight> {
    static elg::Weight from(const void* v) { return static_cast<elg::Weight>(*static_cast<const int32_t*>(v)); }
};
template <>
struct PropValue<elg::EdgeInsets> {
    static elg::EdgeInsets from(const void* v) { return edge_insets(*static_cast<const ElgEdgeInsets*>(v)); }
};
template <>
struct PropValue<std::optional<float>> {
    static std::optional<float> from(const void* v) {
        const auto& o = *static_cast<const ElgOptLen*>(v);
        return o.has ? std::optional<float>(o.value) : std::nullopt;
    }
};
template <>
struct PropValue<std::string> {
    static std::string from(const void* v) { return str(*static_cast<const ElgStr*>(v)); }
};
template <>
struct PropValue<elg::Color> {
    static elg::Color from(const void* v) { return color(*static_cast<const ElgColor*>(v)); }
};
template <>
struct PropValue<elg::Size> {
    static elg::Size from(const void* v) { return size(*static_cast<const ElgSize*>(v)); }
};
template <>
struct PropValue<elg::Font> {
    static elg::Font from(const void* v) { return font(*static_cast<const ElgFont*>(v)); }
};
template <>
struct PropValue<elg::ShapeStyle> {
    static elg::ShapeStyle from(const void* v) { return shape_style(*static_cast<const ElgShapeStyle*>(v)); }
};
template <>
struct PropValue<elg::ColorScheme> {
    static elg::ColorScheme from(const void* v) { return static_cast<elg::ColorScheme>(*static_cast<const int32_t*>(v)); }
};
template <>
struct PropValue<elg::PointerStyle> {
    static elg::PointerStyle from(const void* v) { return static_cast<elg::PointerStyle>(*static_cast<const int32_t*>(v)); }
};
template <>
struct PropValue<elg::Theme> {
    static elg::Theme from(const void* v) { return cpp_theme(*static_cast<const ElgTheme*>(v)); }
};
template <>
struct PropValue<elg::HoverDelay> {
    static elg::HoverDelay from(const void* v) { return hover_delay(*static_cast<const ElgHoverDelay*>(v)); }
};

// A style (kind 0: `value` points at its handle, a std::shared_ptr<const Style>).
template <class S>
struct PropValue<std::shared_ptr<const S>> {
    static std::shared_ptr<const S> from(const void* v) { return *static_cast<const std::shared_ptr<const S>*>(v); }
};

template <class T>
struct IsSharedPtr : std::false_type {};
template <class S>
struct IsSharedPtr<std::shared_ptr<S>> : std::true_type {};

// A reactive style's closure must write a style: one that writes none is a UsageError.
template <class T>
void check_written(const T& result) {
    if constexpr (IsSharedPtr<T>::value) {
        if (!result) {
            throw elg::UsageError("a reactive style's fn wrote no style");
        }
    }
}

// ShapeStyle has no default constructor; reactive closures write into one made from a color.
template <class T>
T blank() {
    if constexpr (std::is_same_v<T, elg::ShapeStyle>) {
        return elg::ShapeStyle(elg::Color{});
    } else if constexpr (std::is_same_v<T, elg::Font>) {
        return elg::Font::body;
    } else {
        return T{};
    }
}

// Takes over a prop's closure (kinds 1 and 2 need one); Consumed drops the closure of other kinds.
template <class T>
elg::Prop<T> prop(ElgProp& p) {
    switch (p.kind) {
    case 1: {
        const SharedFn f = required(p.fn, "a reactive prop's fn");
        return elg::Prop<T>([f] {
            T result = blank<T>();
            f->call(nullptr, &result);
            check_written(result);
            return result;
        });
    }
    case 2: {
        const SharedFn f = required(p.fn, "an environment prop's fn");
        return elg::Prop<T>([f](const elg::EnvironmentValues& environment) {
            T result = blank<T>();
            f->call(const_cast<elg::EnvironmentValues*>(&environment), &result);
            check_written(result);
            return result;
        });
    }
    case 4:
        if constexpr (std::is_same_v<T, float> || std::is_same_v<T, elg::Color>) {
            return *static_cast<const elg::Prop<T>*>(p.value);
        } else {
            throw elg::UsageError("a prop of kind 4 must be a float or Color prop");
        }
    case 3:
        if constexpr (std::is_convertible_v<elg::Color, T>) {
            return elg::Prop<T>(static_cast<elg::ThemeColor>(p.theme));
        } else if constexpr (std::is_same_v<T, float>) {
            return elg::Prop<T>(static_cast<elg::ThemeBlur>(p.theme));
        } else {
            return elg::Prop<T>(blank<T>());
        }
    default: return elg::Prop<T>(PropValue<T>::from(p.value));
    }
}

// --- Views across the boundary ---

inline elg::View* out(elg::View view) {
    return new elg::View(std::move(view));
}

// Takes over a consumed view handle, and clears it.
inline elg::View take(elg::View*& view) {
    elg::View result = std::move(*view);
    delete std::exchange(view, nullptr);
    return result;
}

// Takes over a consumed handle of another type (a binding, ...), and clears it.
template <class H>
std::unique_ptr<H> own(H*& handle) noexcept {
    return std::unique_ptr<H>(std::exchange(handle, nullptr));
}

// A consumed array of view handles, taken over in order by take_all().
struct ViewArray {
    elg::View** views = nullptr;
    size_t count = 0;
    size_t taken = 0;
};

inline std::vector<elg::View> take_all(ViewArray& array) {
    std::vector<elg::View> result;
    result.reserve(array.count);
    for (; array.taken < array.count; ++array.taken) {
        result.push_back(std::move(*array.views[array.taken]));
        delete array.views[array.taken];
    }
    return result;
}

// What a C API call consumed but didn't take over, moved out of the call's arguments to be
// released together: closures to drop, and handles to free.
struct Leftovers {
    std::vector<ElgClosure> closures;
    std::vector<std::pair<void*, void (*)(void*) noexcept>> objects; // each with what frees it

    [[nodiscard]] bool empty() const noexcept { return closures.empty() && objects.empty(); }
    void release() noexcept {
        for (ElgClosure& closure : closures) {
            elg_shim::release(closure);
        }
        for (const auto& [object, free] : objects) {
            free(object);
        }
        closures.clear();
        objects.clear();
    }
};

// Whether this thread isn't the UI thread of a running App: there, what a call consumed is released
// on the UI thread instead, as closures and handles given to it belong there.
bool off_ui_thread() noexcept;
// Releases `leftovers` on the UI thread: handed over to it between its events (or as its run ends),
// since this is another thread of a running App.
void release_on_ui_thread(Leftovers&& leftovers) noexcept;

// Releases, when a C API call returns or throws, what the call consumes but hasn't taken over:
// closures (also a prop's), handles (`take_*`) and arrays of view handles. share(), required(),
// hold(), prop(), own(), take() and take_all() clear what they take over, so each is released
// exactly once. Off the UI thread of a running App, what's left is released on the UI thread.
// Declare it first, before ELG_TRY (after the copies it guards, which mustn't throw), naming every
// consumed argument (by-value copies of options structs that hold closures, too), so that it
// releases them however the call ends, also when ELG_TRY fails it:
//   const Consumed consumed(take_label, on_click, title);
//   ELG_TRY
template <size_t N>
class Consumed {
public:
    template <class... T>
        requires(sizeof...(T) == N)
    explicit Consumed(T&... items) noexcept : items_{item(items)...} {}
    ~Consumed() {
        if (off_ui_thread()) {
            Leftovers leftovers;
            try {
                for (const Item& item : items_) {
                    item.move_to(item.target, leftovers);
                }
            } catch (...) {
                // Swallowed: out of memory, so what wasn't moved is released here, below, rather than not at all.
            }
            release_on_ui_thread(std::move(leftovers));
        }
        for (const Item& item : items_) {
            item.release(item.target);
        }
    }
    Consumed(const Consumed&) = delete;
    Consumed& operator=(const Consumed&) = delete;
    Consumed(Consumed&&) = delete;
    Consumed& operator=(Consumed&&) = delete;

private:
    struct Item {
        void* target;
        void (*release)(void*) noexcept;
        // Moves what's left of the argument into `leftovers` (clearing it), or throws std::bad_alloc.
        void (*move_to)(void*, Leftovers&);
    };
    static Item item(ElgClosure& closure) noexcept {
        return {&closure, [](void* p) noexcept { elg_shim::release(*static_cast<ElgClosure*>(p)); },
                [](void* p, Leftovers& leftovers) {
                    auto& c = *static_cast<ElgClosure*>(p);
                    if (c.drop) {
                        leftovers.closures.push_back(c);
                    }
                    c = {};
                }};
    }
    static Item item(ElgProp& prop) noexcept { return item(prop.fn); }
    static Item item(ViewArray& array) noexcept {
        return {&array,
                [](void* p) noexcept {
                    auto& a = *static_cast<ViewArray*>(p);
                    for (; a.taken < a.count; ++a.taken) {
                        delete a.views[a.taken];
                    }
                },
                [](void* p, Leftovers& leftovers) {
                    auto& a = *static_cast<ViewArray*>(p);
                    for (; a.taken < a.count; ++a.taken) {
                        leftovers.objects.emplace_back(a.views[a.taken],
                                                       [](void* view) noexcept { delete static_cast<elg::View*>(view); });
                    }
                }};
    }
    template <class H>
    static Item item(H*& handle) noexcept {
        return {static_cast<void*>(&handle),
                [](void* p) noexcept { delete std::exchange(*static_cast<H**>(p), nullptr); },
                [](void* p, Leftovers& leftovers) {
                    H*& h = *static_cast<H**>(p);
                    if (h) {
                        leftovers.objects.emplace_back(const_cast<std::remove_const_t<H>*>(h),
                                                       [](void* object) noexcept { delete static_cast<H*>(object); });
                    }
                    h = nullptr;
                }};
    }

    std::array<Item, N> items_;
};

template <class... T>
Consumed(T&...) -> Consumed<sizeof...(T)>;

// A Rust component: its body runs each time the view is mounted.
struct RustComponent {
    SharedFn body_fn;
    [[nodiscard]] elg::View body() const {
        elg::View result;
        body_fn->call(nullptr, &result);
        return result;
    }
};

// --- Errors ---

// Records the current exception for elg_take_error().
void capture_error() noexcept;
// Throws a UsageError naming `function` when it's called off the UI thread of a running App.
void require_ui_thread(const char* function);
// The kind of `error`, numbered as elg_take_error() numbers them, and its message.
int32_t error_kind(const std::exception_ptr& error, std::string& message) noexcept;

// --- ABI layout ---

// A field of a struct, as layout() reports it.
struct FieldLayout {
    const char* name;
    size_t offset;
};

// One line of an elg_layouts_* function: "name size align", then " field:offset" for each field,
// in order. elegance-sys's layout test compares each struct with its Rust declaration, and the C
// tests with the C header's.
inline void layout(ElgStrSink out, void* ctx, const char* name, size_t size, size_t align,
                   std::initializer_list<FieldLayout> fields) {
    std::string line = std::format("{} {} {}", name, size, align);
    for (const FieldLayout& field : fields) {
        line += std::format(" {}:{}", field.name, field.offset);
    }
    line += '\n';
    sink(out, ctx, line);
}

} // namespace elg_shim

// Reports struct T (in an elg_layouts_* function): its size, alignment and fields, which
// layout_fields.h lists for every struct that crosses the API.
#define ELG_FIELD_LAYOUT(T, field) ::elg_shim::FieldLayout{#field, offsetof(T, field)},
#define ELG_LAYOUT(T) \
    ::elg_shim::layout(out, ctx, #T, sizeof(T), alignof(T), {ELG_FIELDS_##T(ELG_FIELD_LAYOUT)})

// Starts a C API function's try block, which ends with ELG_CATCH or ELG_CATCH_VOID. ELG_TRY, for
// a function of the UI thread, fails the call with a UsageError off the UI thread of a running
// App; ELG_TRY_ANY_THREAD is for one whose doc says "Callable from any thread".
#define ELG_TRY                                \
    try {                                      \
        ::elg_shim::require_ui_thread(__func__);
#define ELG_TRY_ANY_THREAD try {
#define ELG_CATCH(fallback)               \
    }                                     \
    catch (...) {                         \
        ::elg_shim::capture_error();      \
        return fallback;                  \
    }
#define ELG_CATCH_VOID                    \
    }                                     \
    catch (...) {                         \
        ::elg_shim::capture_error();      \
    }

#endif // ELG_RUST_SHIM_H
