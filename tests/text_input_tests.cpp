// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// TextField (one line, or a few with line_limit; secure) and TextArea share one TextEditor.

#include "text/text_system.h"
#include "view/text_field.h"
#include "view/view_node.h"
#include "view/window_services.h"

#include <elg/error.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <functional>
#include <string>
#include <vector>

using namespace elg;
using detail::TextEditor;

namespace {

struct Fixture {
    detail::Scope scope;
    detail::Scope::Use use{scope};
    detail::TextSystem text;
    State<std::string> value;
    int submits = 0;

    TextEditor editor(bool area = false) {
        TextEditor made(text, value.binding(), [this] { ++submits; }, nullptr, nullptr, {}, area);
        made.set_font(Font::system(15));
        return made;
    }
};

void type(TextEditor& editor, std::string text) {
    editor.text_input({.kind = TextInputEvent::Kind::commit, .text = std::move(text)});
}

void press(TextEditor& editor, Key key, KeyModifiers modifiers = KeyModifiers::none) {
    editor.key({.kind = KeyEvent::Kind::down, .key = key, .modifiers = modifiers});
}

// The clipboard, and what was written to it.
class Clipboard final : public detail::WindowServices {
public:
    std::string content;
    std::vector<std::string> written;

    void start_text_input(bool) override {}
    void stop_text_input() override {}
    void set_text_input_area(Rect, float) override {}
    std::string clipboard_text() override { return content; }
    void set_clipboard_text(const std::string& text) override { written.push_back(text); }
    void wake_at(double) override {}
    void open_popup(detail::PopupRequest) override {}
    void close_menus(int) override {}
    void close_menus_then(std::function<void()> action) override { action(); }
    void close_tooltip() override {}
    void close_popup(std::uint64_t) override {}
    void move_popup(std::uint64_t, Rect) override {}
    [[nodiscard]] int menu_level() const override { return -1; }
};

} // namespace

TEST_CASE("a secure field hides its text until it's revealed", "[text-input]") {
    Fixture f;
    TextEditor editor = f.editor();
    editor.set_secure(true);
    type(editor, "hunter2");
    CHECK(f.value() == "hunter2");
    CHECK(editor.accessible_text().empty());

    editor.set_secure(false);
    CHECK(editor.accessible_text() == "hunter2");
    CHECK(f.value() == "hunter2"); // revealing doesn't edit
}

TEST_CASE("a field takes new lines only with a line limit, and only with Shift+Enter", "[text-input]") {
    Fixture f;
    TextEditor editor = f.editor();
    type(editor, "one");
    press(editor, Key::enter, KeyModifiers::shift); // one line: it submits like Enter
    CHECK(f.value() == "one");
    CHECK(f.submits == 1);

    editor.set_line_limit(3);
    press(editor, Key::enter, KeyModifiers::shift);
    type(editor, "two");
    CHECK(f.value() == "one\ntwo");
    CHECK(f.submits == 1);
    press(editor, Key::enter);
    CHECK(f.submits == 2);
}

TEST_CASE("a field that becomes one line or secure joins its lines", "[text-input]") {
    Fixture f;
    TextEditor editor = f.editor();
    editor.set_line_limit(3);
    type(editor, "one");
    press(editor, Key::enter, KeyModifiers::shift);
    type(editor, "two");
    REQUIRE(f.value() == "one\ntwo");

    editor.set_secure(true);
    CHECK(f.value().find('\n') == std::string::npos);
}

TEST_CASE("a text area starts new lines on Enter and submits on the primary modifier", "[text-input]") {
    Fixture f;
    TextEditor editor = f.editor(true);
    type(editor, "one");
    press(editor, Key::enter);
    type(editor, "two");
    CHECK(f.value() == "one\ntwo");
    CHECK(f.submits == 0);
    press(editor, Key::enter, primary_modifier());
    CHECK(f.submits == 1);
    CHECK(f.value() == "one\ntwo");
}

TEST_CASE("a text area takes the height it's offered, or its text's", "[text-input]") {
    Fixture f;
    TextEditor editor = f.editor(true);
    const float one_line = editor.measure({200.f, std::nullopt}).height;
    CHECK(one_line > 0);
    type(editor, "one");
    press(editor, Key::enter);
    type(editor, "two");
    CHECK(editor.measure({200.f, std::nullopt}).height > one_line);
    CHECK(editor.measure({200.f, 300.f}).height == 300.f);
}

TEST_CASE("a fixed secure field can't have several lines", "[text-input]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const State<std::string> password;
    CHECK_THROWS_AS(TextField("Password", password.binding(), {.secure = true, .line_limit = 3}), UsageError);
    CHECK_NOTHROW(TextField("Password", password.binding(), {.secure = true}));
    CHECK_NOTHROW(TextArea("Notes", password.binding()));
}

TEST_CASE("a secure field has no undo or redo", "[text-input][secure]") {
    Fixture f;
    TextEditor editor = f.editor();
    editor.set_secure(true);
    type(editor, "hunter2");
    press(editor, Key::backspace);
    REQUIRE(f.value() == "hunter");
    press(editor, Key::z, primary_modifier());
    CHECK(f.value() == "hunter");
    press(editor, Key::z, primary_modifier() | KeyModifiers::shift);
    CHECK(f.value() == "hunter");
    press(editor, Key::y, primary_modifier());
    CHECK(f.value() == "hunter");
    // A key that undoes in other fields is still taken by this one.
    CHECK(editor.key({.kind = KeyEvent::Kind::down, .key = Key::z, .modifiers = primary_modifier()}).consumed);
}

TEST_CASE("a field that becomes secure loses its history", "[text-input][secure]") {
    Fixture f;
    TextEditor editor = f.editor();
    type(editor, "abc");
    press(editor, Key::backspace);
    editor.set_secure(true);
    press(editor, Key::z, primary_modifier());
    CHECK(f.value() == "ab");
    // Revealed again, the field doesn't get its earlier texts back.
    editor.set_secure(false);
    press(editor, Key::z, primary_modifier());
    CHECK(f.value() == "ab");
    // From here on it keeps history again.
    type(editor, "c");
    press(editor, Key::z, primary_modifier());
    CHECK(f.value() == "ab");
}

TEST_CASE("setting a secure field's text to empty clears it and writes nothing back", "[text-input][secure]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    detail::TextSystem text;
    std::string stored;
    int writes = 0;
    const Binding<std::string> binding([&] { return stored; }, [&](std::string value) {
        stored = std::move(value);
        ++writes;
    });
    TextEditor editor(text, binding, [] {}, nullptr, nullptr, {}, false);
    editor.set_font(Font::system(15));
    editor.set_secure(true);
    type(editor, "hunter2");
    press(editor, Key::a, primary_modifier()); // everything selected
    const int writes_before = writes;

    editor.set_text("");
    CHECK(writes == writes_before); // the field didn't write an earlier text, or this one, back
    CHECK(stored == "hunter2");     // what the app set is the app's to keep
    CHECK(editor.accessible_text().empty());
    press(editor, Key::z, primary_modifier());
    CHECK(writes == writes_before); // nothing to undo to
    // The caret is at the start and nothing is selected: typing makes the text, and replaces nothing.
    type(editor, "x");
    CHECK(stored == "x");
    type(editor, "y");
    CHECK(stored == "xy");
}

TEST_CASE("a secure field takes pasted, committed and assistive-technology text but gives none away",
          "[text-input][secure]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    detail::TextSystem text;
    State<std::string> value;
    Clipboard clipboard;
    TextEditor editor(text, value.binding(), [] {}, &clipboard, nullptr, {}, false);
    editor.set_font(Font::system(15));
    editor.set_secure(true);

    clipboard.content = "pasted";
    press(editor, Key::v, primary_modifier());
    CHECK(value() == "pasted");
    type(editor, "+typed");
    CHECK(value() == "pasted+typed");

    press(editor, Key::a, primary_modifier());
    press(editor, Key::c, primary_modifier());
    press(editor, Key::x, primary_modifier());
    CHECK(clipboard.written.empty());
    CHECK(value() == "pasted+typed"); // cut didn't erase

    CHECK(editor.accessible_text().empty());
    editor.replace_all("from a screen reader");
    CHECK(value() == "from a screen reader");
    CHECK(editor.accessible_text().empty());
}
